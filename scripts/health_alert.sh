#!/usr/bin/env bash
# Equinox Core Testnet v0.4 Health & Disk Monitor (run every 5 minutes via cron)
# Example crontab entry:
#   */5 * * * * /opt/equinox/equinox-core/scripts/health_alert.sh >> /var/log/equinox_health.log 2>&1

set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
ENV_FILE="${EQUINOX_ENV_FILE:-${PROJECT_DIR}/.env}"
STATE_FILE="${EQUINOX_STATE_FILE:-/var/tmp/equinox_last_height.state}"
DATA_DIR="${EQUINOX_DATA_DIR:-/opt/equinox/data}"
NODE_CONTAINER="${EQUINOX_NODE_CONTAINER:-equinox_node}"
DISK_THRESHOLD="${DISK_ALERT_THRESHOLD_PCT:-85}"
STALL_IDLE_THRESHOLD="${STALL_IDLE_THRESHOLD_SECS:-0}"

log() {
    printf '[%s] %s\n' "$(date -u '+%Y-%m-%dT%H:%M:%SZ')" "$*"
}

load_env_var() {
    local key="$1"
    local file="$2"
    if [[ ! -f "$file" ]]; then
        return 0
    fi
    local line
    line="$(grep -E "^[[:space:]]*(export[[:space:]]+)?${key}=" "$file" | tail -n 1 || true)"
    if [[ -n "$line" ]]; then
        line="${line#*=}"
        line="${line#"${line%%[![:space:]]*}"}"
        line="${line%"${line##*[![:space:]]}"}"
        line="${line%\"}"
        line="${line#\"}"
        line="${line%\'}"
        line="${line#\'}"
        printf '%s' "$line"
    fi
}

EQUINOX_DOMAIN="${EQUINOX_DOMAIN:-$(load_env_var EQUINOX_DOMAIN "$ENV_FILE")}"
ALERT_WEBHOOK_URL="${ALERT_WEBHOOK_URL:-$(load_env_var ALERT_WEBHOOK_URL "$ENV_FILE")}"

json_escape() {
    local s="$1"
    s="${s//\\/\\\\}"
    s="${s//\"/\\\"}"
    s="${s//$'\n'/\\n}"
    printf '%s' "$s"
}

send_alert() {
    local severity="$1"
    local message="$2"
    log "ALERT [${severity}] ${message}"

    if [[ -z "${ALERT_WEBHOOK_URL}" ]]; then
        log "WARN: ALERT_WEBHOOK_URL is not configured; alert logged locally only."
        return 0
    fi

    local host_name
    host_name="$(hostname -f 2>/dev/null || hostname)"
    local full_msg="[Equinox ${severity}] (${host_name} / ${EQUINOX_DOMAIN:-no-domain}) ${message}"
    local escaped
    escaped="$(json_escape "$full_msg")"
    local payload="{\"content\":\"${escaped}\",\"text\":\"${escaped}\"}"

    if ! curl -fsS --max-time 10 -H "Content-Type: application/json" -d "$payload" "$ALERT_WEBHOOK_URL" >/dev/null; then
        log "ERROR: Failed to deliver alert to configured ALERT_WEBHOOK_URL."
    fi
}

extract_json_field() {
    local json_str="$1"
    local field="$2"
    if command -v python3 >/dev/null 2>&1; then
        python3 -c '
import json, sys
data = json.loads(sys.stdin.read())
val = data.get(sys.argv[1], "")
print("" if val is None else val)
' "$field" <<<"$json_str" 2>/dev/null || true
    elif command -v jq >/dev/null 2>&1; then
        jq -r ".${field} // empty" <<<"$json_str" 2>/dev/null || true
    else
        printf '%s' "$json_str" | sed -nE "s/.*\"${field}\":\"?([^\",}]*)\"?.*/\1/p" | head -n 1
    fi
}

alerts=()

# 1. Disk usage check on persistent data directory
check_path="$DATA_DIR"
if [[ ! -d "$check_path" ]]; then
    check_path="/"
fi
disk_pct="$(df -P "$check_path" | awk 'NR==2 {gsub(/%/, "", $5); print $5}')"
if [[ -z "$disk_pct" || ! "$disk_pct" =~ ^[0-9]+$ ]]; then
    alerts+=("Unable to read disk usage percentage for ${check_path}")
elif (( disk_pct >= DISK_THRESHOLD )); then
    alerts+=("Disk usage critical on ${check_path}: ${disk_pct}% >= ${DISK_THRESHOLD}%")
else
    log "OK: Disk usage on ${check_path} is ${disk_pct}% (< ${DISK_THRESHOLD}%)"
fi

# 2. Fetch local node /health via docker exec (fallback to HTTPS domain /health)
health_json=""
if command -v docker >/dev/null 2>&1; then
    health_json="$(docker exec "$NODE_CONTAINER" curl -fsS --max-time 5 http://127.0.0.1:18545/health 2>/dev/null || true)"
fi

if [[ -z "$health_json" && -n "$EQUINOX_DOMAIN" && "$EQUINOX_DOMAIN" != "rpc-testnet.example.com" ]]; then
    health_json="$(curl -fsS --max-time 8 "https://${EQUINOX_DOMAIN}/health" 2>/dev/null || true)"
fi

if [[ -z "$health_json" ]]; then
    alerts+=("equinox-node /health endpoint unreachable (container=${NODE_CONTAINER})")
else
    node_status="$(extract_json_field "$health_json" "status")"
    height="$(extract_json_field "$health_json" "height")"
    utxo_root="$(extract_json_field "$health_json" "utxo_root")"
    pending_txns="$(extract_json_field "$health_json" "pending_txns")"
    pending_txns="${pending_txns:-0}"

    if [[ "$node_status" != "ok" ]]; then
        alerts+=("Node /health status degraded: status=${node_status:-missing}")
    fi

    if [[ -z "$height" || ! "$height" =~ ^[0-9]+$ ]]; then
        alerts+=("Invalid or missing block height in /health response")
    fi

    if [[ -z "$utxo_root" || ! "$utxo_root" =~ ^[0-9a-fA-F]{64}$ ]]; then
        alerts+=("Invalid or missing 64-hex utxo_root in /health response: '${utxo_root:-empty}'")
    fi

    # 3. Compare height against /var/tmp/equinox_last_height.state for rollback / stall detection
    if [[ "$height" =~ ^[0-9]+$ ]]; then
        now_epoch="$(date +%s)"
        prev_height=""
        prev_change_epoch="$now_epoch"

        if [[ -f "$STATE_FILE" ]]; then
            read -r prev_height prev_change_epoch _ <"$STATE_FILE" || true
        fi

        if [[ "$prev_height" =~ ^[0-9]+$ ]]; then
            if (( height < prev_height )); then
                alerts+=("Chain height REGRESSED: current=${height} < previous=${prev_height} (utxo_root=${utxo_root})")
                prev_change_epoch="$now_epoch"
            elif (( height == prev_height )); then
                idle_secs=$(( now_epoch - prev_change_epoch ))
                if [[ "$pending_txns" =~ ^[0-9]+$ ]] && (( pending_txns > 0 )); then
                    alerts+=("Block production STALLED at height=${height} with pending_txns=${pending_txns} (utxo_root=${utxo_root})")
                elif (( STALL_IDLE_THRESHOLD > 0 && idle_secs >= STALL_IDLE_THRESHOLD )); then
                    alerts+=("No new block sealed at height=${height} for ${idle_secs}s >= ${STALL_IDLE_THRESHOLD}s (utxo_root=${utxo_root})")
                else
                    log "OK: Node healthy at height=${height} (pending_txns=${pending_txns}, utxo_root=${utxo_root:0:16}..)"
                fi
            else
                prev_change_epoch="$now_epoch"
                log "OK: Height advanced ${prev_height} -> ${height} (utxo_root=${utxo_root:0:16}..)"
            fi
        else
            log "OK: Initialized height state at height=${height} (utxo_root=${utxo_root:0:16}..)"
        fi

        tmp_state="${STATE_FILE}.tmp.$$"
        printf '%s %s %s\n' "$height" "$prev_change_epoch" "$utxo_root" >"$tmp_state"
        mv -f "$tmp_state" "$STATE_FILE"
    fi
fi

# 4. Also verify HTTPS public gateway health if EQUINOX_DOMAIN is configured
if [[ -n "$EQUINOX_DOMAIN" && "$EQUINOX_DOMAIN" != "rpc-testnet.example.com" ]]; then
    if ! curl -fsS --max-time 8 "https://${EQUINOX_DOMAIN}/health" >/dev/null 2>&1; then
        alerts+=("Public HTTPS gateway check failed for https://${EQUINOX_DOMAIN}/health")
    fi
fi

if (( ${#alerts[@]} > 0 )); then
    combined="$(IFS=' | '; echo "${alerts[*]}")"
    send_alert "CRITICAL" "$combined"
    exit 1
fi

exit 0
