#![forbid(unsafe_code)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use equinox_consensus::{
    calculate_block_subsidy, ScriptVersion, ATOMIC_UNITS_PER_EQX, EQI_PER_EQX,
    GENESIS_PREMINE_ATOMIC, MAX_SUPPLY_ATOMIC, MAX_SUPPLY_EQI, MINEABLE_SUPPLY_ATOMIC,
    MIN_UTXO_DUST_EQI,
};
use equinox_crypto::pq::{verify_mldsa44, DOMAIN_X402_PAYMENT_V1};
use equinox_crypto::session::{verify_x402_agent_payment, x402_payment_payload, SessionKeyGrant};
use equinox_crypto::signer::constant_time_eq;
use equinox_network::protocol::WireMessage;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::genesis::{from_hex, to_hex};
use crate::runtime::{NetworkMode, NodeState, PeerBroadcaster, SharedNode};
use crate::script::format_eqx_handle;
use crate::tx::{OutputPayload, SignedTransaction, TX_VERSION_V3};

const MAX_HTTP_BYTES: usize = 262_144;

fn extract_header_value<'a>(raw_headers: &'a str, target_name: &str) -> Option<&'a str> {
    for line in raw_headers.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case(target_name) {
                return Some(v.trim());
            }
        }
    }
    None
}

fn is_valid_optional_port(rest: &str) -> bool {
    if rest.is_empty() {
        return true;
    }
    let Some(port_str) = rest.strip_prefix(':') else {
        return false;
    };
    !port_str.is_empty() && port_str.bytes().all(|b| b.is_ascii_digit())
}

pub(crate) fn is_origin_allowlisted(origin: &str) -> bool {
    let clean = origin.trim();
    if clean.is_empty() || clean.eq_ignore_ascii_case("null") {
        return false;
    }
    if let Ok(extra) = std::env::var("EQX_RPC_ALLOWED_ORIGINS") {
        if extra
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
            .any(|allowed| allowed.eq_ignore_ascii_case(clean))
        {
            return true;
        }
    }
    let lower = clean.to_ascii_lowercase();
    let authority = lower
        .strip_prefix("http://")
        .or_else(|| lower.strip_prefix("https://"))
        .or_else(|| lower.strip_prefix("tauri://"));
    let Some(host_port) = authority else {
        return false;
    };
    if let Some(rest) = host_port.strip_prefix("localhost") {
        return is_valid_optional_port(rest);
    }
    if let Some(rest) = host_port.strip_prefix("127.0.0.1") {
        return is_valid_optional_port(rest);
    }
    if let Some(rest) = host_port.strip_prefix("[::1]") {
        return is_valid_optional_port(rest);
    }
    if let Some(rest) = host_port.strip_prefix("tauri.localhost") {
        return is_valid_optional_port(rest);
    }
    false
}

fn is_loopback_host_header(host: &str) -> bool {
    let lower = host.trim().to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("localhost") {
        return is_valid_optional_port(rest);
    }
    if let Some(rest) = lower.strip_prefix("127.0.0.1") {
        return is_valid_optional_port(rest);
    }
    if let Some(rest) = lower.strip_prefix("[::1]") {
        return is_valid_optional_port(rest);
    }
    lower == "::1"
}

fn is_json_content_type(content_type: Option<&str>) -> bool {
    let Some(raw) = content_type else {
        return false;
    };
    let media_type = raw.split(';').next().unwrap_or("").trim();
    media_type.eq_ignore_ascii_case("application/json")
}

pub(crate) fn validate_bind_policy(bind_addr: &str, has_bearer_token: bool) -> Result<bool, String> {
    let address: SocketAddr = bind_addr
        .parse()
        .map_err(|e| format!("Invalid RPC bind address ({}): {}", bind_addr, e))?;
    let is_non_loopback = !address.ip().is_loopback();
    if is_non_loopback && !has_bearer_token {
        return Err("Non-loopback RPC binds require a non-empty bearer token".to_string());
    }
    Ok(is_non_loopback)
}

fn format_http_response_with_headers(
    status: &str,
    content_type: &str,
    extra_headers: &[(String, String)],
    body: &str,
    include_body: bool,
) -> String {
    let content_len = if include_body { body.len() } else { 0 };
    let body_out = if include_body { body } else { "" };
    let mut raw = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\n",
        status, content_type, content_len
    );
    for (name, val) in extra_headers {
        raw.push_str(&format!("{}: {}\r\n", name, val));
    }
    raw.push_str("Connection: close\r\n\r\n");
    raw.push_str(body_out);
    raw
}

fn format_http_response(status: &str, body: &str, include_body: bool) -> String {
    format_http_response_with_headers(status, "application/json", &[], body, include_body)
}

fn send_http_response(stream: &mut TcpStream, status: &str, body: &str) {
    let resp = format_http_response(status, body, !body.is_empty());
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

pub(crate) fn route_http_request_with_headers(
    head: &str,
    body: &[u8],
    node: &SharedNode,
    broadcaster: &Arc<PeerBroadcaster>,
) -> (&'static str, &'static str, Vec<(String, String)>, String, bool) {
    let origin_header = extract_header_value(head, "Origin");
    if let Some(origin) = origin_header {
        if !is_origin_allowlisted(origin) {
            let forbidden = json!({
                "jsonrpc": "2.0",
                "error": {
                    "code": -32003,
                    "message": "Forbidden: cross-site Origin is not allowlisted"
                },
                "id": null
            })
            .to_string();
            return (
                "403 Forbidden",
                "application/json; charset=utf-8",
                Vec::new(),
                forbidden,
                true,
            );
        }
    }

    let mut cors_headers = Vec::new();
    if let Some(origin) = origin_header {
        cors_headers.push(("Access-Control-Allow-Origin".to_string(), origin.to_string()));
        cors_headers.push(("Vary".to_string(), "Origin".to_string()));
    }

    let request_line = head.lines().next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let http_method = parts.next().unwrap_or("");
    let raw_target = parts.next().unwrap_or("/");
    let path = raw_target.split('?').next().unwrap_or("/");

    if http_method == "OPTIONS" {
        cors_headers.push((
            "Access-Control-Allow-Methods".to_string(),
            "POST, GET, OPTIONS, HEAD".to_string(),
        ));
        cors_headers.push((
            "Access-Control-Allow-Headers".to_string(),
            "Content-Type, Authorization".to_string(),
        ));
        cors_headers.push(("Access-Control-Max-Age".to_string(), "600".to_string()));
        return (
            "204 No Content",
            "text/plain; charset=utf-8",
            cors_headers,
            String::new(),
            false,
        );
    }

    if http_method == "HEAD" {
        return (
            "200 OK",
            "application/json",
            cors_headers,
            String::new(),
            false,
        );
    }

    if http_method == "GET" {
        if path == "/health" {
            let health = {
                let st = node.lock().unwrap();
                json!({
                    "status": "ok",
                    "network": st.mode.name(),
                    "chain_id": st.mode.chain_id(),
                    "faucet_enabled": st.mode == NetworkMode::Testnet,
                    "dynamic_fee_tiers_enabled": st.is_testnet_9333(),
                    "swap_hooks_enabled": st.is_testnet_9333(),
                    "fair_launchpad_enabled": st.is_testnet_9333(),
                    "auto_sealer_enabled": st.auto_sealer_enabled,
                    "height": st.storage.tip_height(),
                    "tip_height": st.storage.tip_height(),
                    "finalized_height": st.bft.finalized_height,
                    "tip_hash": to_hex(&st.storage.tip_hash()),
                    "utxo_root": to_hex(&st.storage.compute_utxo_root()),
                    "min_utxo_dust_eqi": MIN_UTXO_DUST_EQI as u64,
                    "script_versions": [
                        ScriptVersion::V1Ed25519.as_u8(),
                        ScriptVersion::V2HybridPq.as_u8()
                    ],
                    "connected_peers": st.slots.total_connected(),
                    "pending_txns": st.mempool.len()
                })
            };
            return (
                "200 OK",
                "application/json",
                cors_headers,
                health.to_string(),
                true,
            );
        }

        if path == "/api/v1/supply" || path == "/api/v1/circulating_supply" {
            let supply_txt = {
                let st = node.lock().unwrap();
                NodeState::format_eqx(st.circulating_supply_atomic())
            };
            return (
                "200 OK",
                "text/plain; charset=utf-8",
                cors_headers,
                supply_txt,
                true,
            );
        }

        if path == "/api/v1/total_supply" || path == "/api/v1/max_supply" {
            return (
                "200 OK",
                "text/plain; charset=utf-8",
                cors_headers,
                NodeState::format_eqx(MAX_SUPPLY_ATOMIC),
                true,
            );
        }

        let auth_check = check_bearer_and_host_auth(head, node);
        if let Err((status, err_body)) = auth_check {
            return (
                status,
                "application/json; charset=utf-8",
                cors_headers,
                err_body,
                true,
            );
        }

        let info = dispatch_rpc(
            br#"{"jsonrpc":"2.0","method":"eqx_getMetrics","params":[],"id":0}"#,
            node,
            broadcaster,
        );
        return (
            "200 OK",
            "application/json",
            cors_headers,
            info.to_string(),
            true,
        );
    }

    if http_method == "POST" {
        let content_type = extract_header_value(head, "Content-Type");
        if !is_json_content_type(content_type) {
            let unsupported = json!({
                "jsonrpc": "2.0",
                "error": {
                    "code": -32600,
                    "message": "Unsupported Media Type: Content-Type must be application/json"
                },
                "id": null
            })
            .to_string();
            return (
                "415 Unsupported Media Type",
                "application/json; charset=utf-8",
                cors_headers,
                unsupported,
                true,
            );
        }
    }

    if let Err((status, err_body)) = check_bearer_and_host_auth(head, node) {
        return (
            status,
            "application/json; charset=utf-8",
            cors_headers,
            err_body,
            true,
        );
    }

    let reply = dispatch_rpc(body, node, broadcaster);
    (
        "200 OK",
        "application/json",
        cors_headers,
        reply.to_string(),
        true,
    )
}

fn check_bearer_and_host_auth(head: &str, node: &SharedNode) -> Result<(), (&'static str, String)> {
    let (required_token, non_loopback_bound) = {
        let st = node.lock().unwrap();
        (
            st.required_api_bearer_token.clone(),
            st.rpc_non_loopback_bound,
        )
    };
    let auth_header = extract_header_value(head, "Authorization");
    if let Some(expected_token) = required_token {
        let expected_header = format!("Bearer {}", expected_token);
        let authorized = auth_header
            .map(|val| constant_time_eq(val.trim().as_bytes(), expected_header.as_bytes()))
            .unwrap_or(false);
        if !authorized {
            return Err((
                "401 Unauthorized",
                json!({
                    "jsonrpc": "2.0",
                    "error": {
                        "code": -32001,
                        "message": "Unauthorized: valid Authorization Bearer token required"
                    },
                    "id": null
                })
                .to_string(),
            ));
        }
        return Ok(());
    }
    if non_loopback_bound {
        return Err((
            "401 Unauthorized",
            json!({
                "jsonrpc": "2.0",
                "error": {
                    "code": -32001,
                    "message": "Unauthorized: non-loopback RPC requires Bearer token"
                },
                "id": null
            })
            .to_string(),
        ));
    }
    if let Some(host_hdr) = extract_header_value(head, "Host") {
        if !is_loopback_host_header(host_hdr) {
            return Err((
                "403 Forbidden",
                json!({
                    "jsonrpc": "2.0",
                    "error": {
                        "code": -32003,
                        "message": "Forbidden: non-loopback Host header rejected without Bearer authentication"
                    },
                    "id": null
                })
                .to_string(),
            ));
        }
    }
    Ok(())
}

pub(crate) fn route_http_request(
    head: &str,
    body: &[u8],
    node: &SharedNode,
    broadcaster: &Arc<PeerBroadcaster>,
) -> (&'static str, String, bool) {
    let (status, _ct, _hdrs, reply_body, include_body) =
        route_http_request_with_headers(head, body, node, broadcaster);
    (status, reply_body, include_body)
}

fn extract_first_string_param(params: &Value) -> Option<String> {
    match params {
        Value::Array(arr) => arr.first()?.as_str().map(|s| s.to_string()),
        Value::String(s) => Some(s.clone()),
        Value::Object(map) => map
            .get("address")
            .or_else(|| map.get("raw_tx"))
            .or_else(|| map.get("txid"))
            .or_else(|| map.get("token"))
            .or_else(|| map.get("query"))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string()),
        _ => None,
    }
}

fn extract_first_u64_param(params: &Value) -> Option<u64> {
    match params {
        Value::Array(arr) => arr.first()?.as_u64(),
        Value::Number(n) => n.as_u64(),
        Value::Object(map) => map.get("height").and_then(|v| v.as_u64()),
        _ => None,
    }
}

fn extract_second_u64_param(params: &Value) -> Option<u64> {
    match params {
        Value::Array(arr) => arr.get(1)?.as_u64(),
        Value::Object(map) => map.get("amount").and_then(|v| v.as_u64()),
        _ => None,
    }
}

fn rpc_param_object(params: &Value) -> Option<&serde_json::Map<String, Value>> {
    match params {
        Value::Object(map) => Some(map),
        Value::Array(arr) => arr.first().and_then(|v| v.as_object()),
        _ => None,
    }
}

fn rpc_parse_u128(v: &Value) -> Option<u128> {
    v.as_u64()
        .map(|n| n as u128)
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u128>().ok()))
}

fn rpc_parse_u64(v: &Value) -> Option<u64> {
    v.as_u64()
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
}

fn rpc_parse_fixed_hex<const N: usize>(
    map: &serde_json::Map<String, Value>,
    field: &str,
) -> Result<[u8; N], String> {
    let raw = map
        .get(field)
        .and_then(|v| v.as_str())
        .ok_or_else(|| format!("Missing or invalid '{}' hex string", field))?;
    let clean = raw
        .trim()
        .strip_prefix("0x")
        .or_else(|| raw.trim().strip_prefix("0X"))
        .unwrap_or(raw.trim());
    let bytes = from_hex(clean)?;
    bytes
        .try_into()
        .map_err(|_| format!("Field '{}' must decode to exactly {} bytes", field, N))
}

fn handle_create_session_grant(params: &Value, id: &Value, st: &mut NodeState) -> Value {
    let Some(map) = rpc_param_object(params) else {
        return json!({
            "jsonrpc": "2.0",
            "error": { "code": -32602, "message": "Expected object params for eqx_createSessionGrant" },
            "id": id
        });
    };

    let active_chain_id = st.mode.chain_id();
    let owner_pubkey = match rpc_parse_fixed_hex::<32>(map, "owner_pubkey") {
        Ok(k) => k,
        Err(e) => {
            return json!({
                "jsonrpc": "2.0",
                "error": { "code": -32602, "message": e },
                "id": id
            });
        }
    };
    let agent_pubkey = match rpc_parse_fixed_hex::<32>(map, "agent_pubkey") {
        Ok(k) => k,
        Err(e) => {
            return json!({
                "jsonrpc": "2.0",
                "error": { "code": -32602, "message": e },
                "id": id
            });
        }
    };
    let owner_signature = match rpc_parse_fixed_hex::<64>(map, "owner_signature") {
        Ok(s) => s,
        Err(e) => {
            return json!({
                "jsonrpc": "2.0",
                "error": { "code": -32602, "message": e },
                "id": id
            });
        }
    };
    let Some(max_spend_per_day) = map.get("max_spend_per_day").and_then(rpc_parse_u128) else {
        return json!({
            "jsonrpc": "2.0",
            "error": { "code": -32602, "message": "Missing or invalid 'max_spend_per_day'" },
            "id": id
        });
    };
    let Some(total_spend_cap) = map.get("total_spend_cap").and_then(rpc_parse_u128) else {
        return json!({
            "jsonrpc": "2.0",
            "error": { "code": -32602, "message": "Missing or invalid 'total_spend_cap'" },
            "id": id
        });
    };
    let Some(expires_at_height) = map.get("expires_at_height").and_then(rpc_parse_u64) else {
        return json!({
            "jsonrpc": "2.0",
            "error": { "code": -32602, "message": "Missing or invalid 'expires_at_height'" },
            "id": id
        });
    };
    let grant_chain_id = map
        .get("chain_id")
        .and_then(rpc_parse_u64)
        .unwrap_or(active_chain_id);

    let grant = SessionKeyGrant {
        owner_pubkey,
        agent_pubkey,
        max_spend_per_day,
        total_spend_cap,
        expires_at_height,
        chain_id: grant_chain_id,
        owner_signature,
    };

    let current_height = st.storage.tip_height();
    let owner_addr = st.format_address(&grant.owner_hash160());
    match st
        .x402_session_tracker
        .register_grant(grant.clone(), current_height, active_chain_id)
    {
        Ok(session_id) => {
            let (spent_today, total_spent) = {
                let rec = st.x402_session_tracker.get(&session_id).unwrap();
                (rec.effective_spent_today(current_height), rec.total_spent)
            };
            if let Err(e) = st.persist_x402_state() {
                return json!({
                    "jsonrpc": "2.0",
                    "error": { "code": -32000, "message": e },
                    "id": id
                });
            }
            json!({
                "jsonrpc": "2.0",
                "result": {
                    "session_id": to_hex(&session_id),
                    "status": "active",
                    "chain_id": active_chain_id,
                    "owner_pubkey": to_hex(&grant.owner_pubkey),
                    "agent_pubkey": to_hex(&grant.agent_pubkey),
                    "owner_address": owner_addr,
                    "max_spend_per_day": grant.max_spend_per_day.to_string(),
                    "total_spend_cap": grant.total_spend_cap.to_string(),
                    "expires_at_height": grant.expires_at_height,
                    "spent_today": spent_today.to_string(),
                    "total_spent": total_spent.to_string(),
                    "remaining_today": grant.max_spend_per_day.saturating_sub(spent_today).to_string(),
                    "remaining_total": grant.total_spend_cap.saturating_sub(total_spent).to_string(),
                    "current_height": current_height
                },
                "id": id
            })
        }
        Err(reason) => json!({
            "jsonrpc": "2.0",
            "error": { "code": -32010, "message": reason },
            "id": id
        }),
    }
}

fn handle_verify_x402_payment(
    params: &Value,
    id: &Value,
    st: &mut NodeState,
    broadcast_tx: &mut Option<Vec<u8>>,
) -> Value {
    let Some(map) = rpc_param_object(params) else {
        return json!({
            "jsonrpc": "2.0",
            "error": { "code": -32602, "message": "Expected object params for eqx_verifyX402Payment" },
            "id": id
        });
    };

    let active_chain_id = st.mode.chain_id();
    let settle = map.get("settle").and_then(|v| v.as_bool()).unwrap_or(true);
    let resource = map
        .get("resource")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();
    let nonce = map
        .get("nonce")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string();

    if let Some(raw_hex) = map.get("raw_tx").and_then(|v| v.as_str()) {
        let clean = raw_hex
            .trim()
            .strip_prefix("0x")
            .or_else(|| raw_hex.trim().strip_prefix("0X"))
            .unwrap_or(raw_hex.trim());
        let raw_bytes = match from_hex(clean) {
            Ok(b) => b,
            Err(e) => {
                return json!({
                    "jsonrpc": "2.0",
                    "error": { "code": -32602, "message": e },
                    "id": id
                });
            }
        };
        let tx = match SignedTransaction::decode_bytes(&raw_bytes) {
            Ok(t) => t,
            Err(e) => {
                return json!({
                    "jsonrpc": "2.0",
                    "error": { "code": -32602, "message": e },
                    "id": id
                });
            }
        };

        if let Some(expected_rec) = map.get("recipient").and_then(|v| v.as_str()) {
            let expected_h160 = match st.decode_network_address(expected_rec) {
                Ok(h) => h,
                Err(e) => {
                    return json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32602, "message": e },
                        "id": id
                    });
                }
            };
            let min_amount = map
                .get("min_amount_atomic")
                .or_else(|| map.get("amount_atomic"))
                .and_then(rpc_parse_u128)
                .unwrap_or(1);
            let paid_to_recipient: u128 = tx
                .outputs
                .iter()
                .filter_map(|o| match &o.payload {
                    OutputPayload::Lock(cond) if cond.script_hash160() == expected_h160 => {
                        Some(o.value_atomic)
                    }
                    _ => None,
                })
                .fold(0u128, |acc, v| acc.saturating_add(v));
            if paid_to_recipient < min_amount {
                return json!({
                    "jsonrpc": "2.0",
                    "error": {
                        "code": -32010,
                        "message": format!(
                            "x402 payment amount insufficient for recipient: paid {}, required {}",
                            paid_to_recipient, min_amount
                        )
                    },
                    "id": id
                });
            }
        }

        let txid = tx.txid();
        let pq_hybrid = tx.version == TX_VERSION_V3;
        if settle {
            match st.submit_transaction(tx.clone()) {
                Ok((_, fee)) => {
                    *broadcast_tx = Some(raw_bytes);
                    return json!({
                        "jsonrpc": "2.0",
                        "result": {
                            "verified": true,
                            "settled": true,
                            "protocol": "x402",
                            "status": "settled_in_mempool",
                            "txid": to_hex(&txid),
                            "tx_version": tx.version,
                            "pq_hybrid_verified": pq_hybrid,
                            "fee_atomic": fee.to_string(),
                            "resource": resource,
                            "nonce": nonce
                        },
                        "id": id
                    });
                }
                Err(reason) => {
                    return json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32010, "message": reason },
                        "id": id
                    });
                }
            }
        } else {
            let sighash = tx.sighash();
            let eval_height = st.storage.tip_height().saturating_add(1);
            let mut input_values = Vec::with_capacity(tx.inputs.len());
            for (idx, inp) in tx.inputs.iter().enumerate() {
                let op = inp.outpoint();
                if st.mempool.has_spent_outpoint(&op) {
                    return json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32010, "message": "Double-spend detected in mempool" },
                        "id": id
                    });
                }
                let Some(utxo) = st.storage.get_utxo(&op) else {
                    return json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32010, "message": "Referenced UTXO does not exist or already spent" },
                        "id": id
                    });
                };
                if let Err(e) = tx.verify_input_proof(
                    idx,
                    &sighash,
                    utxo.script_hash160,
                    utxo.script_version,
                    eval_height,
                ) {
                    return json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32010, "message": e },
                        "id": id
                    });
                }
                input_values.push(utxo.value_atomic);
            }
            if let Some((grant, net_spend)) = tx.session_spend_request(&input_values) {
                if let Err(e) = st.session_tracker.preview_spend_for_grant(
                    &grant,
                    net_spend,
                    eval_height,
                    active_chain_id,
                ) {
                    return json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32010, "message": e },
                        "id": id
                    });
                }
            }
            return json!({
                "jsonrpc": "2.0",
                "result": {
                    "verified": true,
                    "settled": false,
                    "protocol": "x402",
                    "status": "verified_dry_run",
                    "txid": to_hex(&txid),
                    "tx_version": tx.version,
                    "pq_hybrid_verified": pq_hybrid,
                    "resource": resource,
                    "nonce": nonce
                },
                "id": id
            });
        }
    }

    // Session-key micro-payment verification & deterministic settlement
    let session_id = match rpc_parse_fixed_hex::<32>(map, "session_id") {
        Ok(s) => s,
        Err(e) => {
            return json!({
                "jsonrpc": "2.0",
                "error": { "code": -32602, "message": format!("Provide either 'raw_tx' or 'session_id': {}", e) },
                "id": id
            });
        }
    };
    let recipient_str = map
        .get("recipient")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let recipient_h160 = match st.decode_network_address(recipient_str) {
        Ok(h) => h,
        Err(e) => {
            return json!({
                "jsonrpc": "2.0",
                "error": { "code": -32602, "message": e },
                "id": id
            });
        }
    };
    let Some(amount_atomic) = map.get("amount_atomic").and_then(rpc_parse_u128).filter(|&a| a > 0) else {
        return json!({
            "jsonrpc": "2.0",
            "error": { "code": -32602, "message": "Missing or zero 'amount_atomic'" },
            "id": id
        });
    };
    let agent_signature = match rpc_parse_fixed_hex::<64>(map, "agent_signature") {
        Ok(s) => s,
        Err(e) => {
            return json!({
                "jsonrpc": "2.0",
                "error": { "code": -32602, "message": e },
                "id": id
            });
        }
    };

    let Some(rec) = st.x402_session_tracker.get(&session_id).cloned() else {
        return json!({
            "jsonrpc": "2.0",
            "error": { "code": -32004, "message": "Unknown session_id" },
            "id": id
        });
    };

    if verify_x402_agent_payment(
        &rec.grant.agent_pubkey,
        active_chain_id,
        &session_id,
        &recipient_h160,
        amount_atomic,
        &nonce,
        &resource,
        &agent_signature,
    )
    .is_err()
    {
        return json!({
            "jsonrpc": "2.0",
            "error": { "code": -32010, "message": "Invalid x402 agent Ed25519 signature" },
            "id": id
        });
    }

    let pq_pk_hex = map.get("mldsa44_pubkey").and_then(|v| v.as_str());
    let pq_sig_hex = map.get("mldsa44_signature").and_then(|v| v.as_str());
    let pq_hybrid_verified = match (pq_pk_hex, pq_sig_hex) {
        (Some(pk_h), Some(sig_h)) => {
            let Ok(pk_bytes) = from_hex(pk_h) else {
                return json!({
                    "jsonrpc": "2.0",
                    "error": { "code": -32602, "message": "Invalid mldsa44_pubkey hex" },
                    "id": id
                });
            };
            let Ok(sig_bytes) = from_hex(sig_h) else {
                return json!({
                    "jsonrpc": "2.0",
                    "error": { "code": -32602, "message": "Invalid mldsa44_signature hex" },
                    "id": id
                });
            };
            let payload = x402_payment_payload(
                active_chain_id,
                &session_id,
                &recipient_h160,
                amount_atomic,
                &nonce,
                &resource,
            );
            if verify_mldsa44(&pk_bytes, DOMAIN_X402_PAYMENT_V1, &payload, &sig_bytes).is_err() {
                return json!({
                    "jsonrpc": "2.0",
                    "error": { "code": -32010, "message": "Invalid x402 ML-DSA-44 signature" },
                    "id": id
                });
            }
            true
        }
        (None, None) => false,
        _ => {
            return json!({
                "jsonrpc": "2.0",
                "error": { "code": -32602, "message": "Both mldsa44_pubkey and mldsa44_signature must be provided together" },
                "id": id
            });
        }
    };

    if nonce.trim().is_empty() {
        return json!({
            "jsonrpc": "2.0",
            "error": { "code": -32602, "message": "Missing required non-empty 'nonce' for x402 replay protection" },
            "id": id
        });
    }
    let nonce_key = {
        let mut h = Sha256::new();
        h.update(b"EQX_X402_NONCE_V1");
        h.update(&session_id);
        h.update(nonce.as_bytes());
        let key: [u8; 32] = h.finalize().into();
        if st.x402_spent_nonces.contains(&key) {
            return json!({
                "jsonrpc": "2.0",
                "error": { "code": -32010, "message": "x402 payment nonce already settled (replay rejected)" },
                "id": id
            });
        }
        key
    };

    let eval_height = st.storage.tip_height();
    let outcome = if settle {
        st.x402_session_tracker
            .record_spend_by_id(&session_id, amount_atomic, eval_height)
    } else {
        st.x402_session_tracker
            .preview_spend_by_id(&session_id, amount_atomic, eval_height)
    };

    match outcome {
        Ok((remaining_today, remaining_total)) => {
            let (spent_today, total_spent, expires_at_height) = {
                let updated = st.x402_session_tracker.get(&session_id).unwrap();
                (
                    updated.effective_spent_today(eval_height),
                    updated.total_spent,
                    updated.grant.expires_at_height,
                )
            };
            if settle {
                st.x402_spent_nonces.insert(nonce_key);
                if let Err(e) = st.persist_x402_state() {
                    return json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32000, "message": e },
                        "id": id
                    });
                }
            }
            let receipt_hash: [u8; 32] = {
                let mut h = Sha256::new();
                h.update(&x402_payment_payload(
                    active_chain_id,
                    &session_id,
                    &recipient_h160,
                    amount_atomic,
                    &nonce,
                    &resource,
                ));
                h.update(&agent_signature);
                h.finalize().into()
            };
            json!({
                "jsonrpc": "2.0",
                "result": {
                    "verified": true,
                    "settled": settle,
                    "protocol": "x402",
                    "status": if settle { "settled" } else { "verified_dry_run" },
                    "session_id": to_hex(&session_id),
                    "recipient": st.format_address(&recipient_h160),
                    "amount_atomic": amount_atomic.to_string(),
                    "spent_today": spent_today.to_string(),
                    "total_spent": total_spent.to_string(),
                    "remaining_today": remaining_today.to_string(),
                    "remaining_total": remaining_total.to_string(),
                    "expires_at_height": expires_at_height,
                    "pq_hybrid_verified": pq_hybrid_verified,
                    "receipt_hash": to_hex(&receipt_hash),
                    "resource": resource,
                    "nonce": nonce
                },
                "id": id
            })
        }
        Err(reason) => json!({
            "jsonrpc": "2.0",
            "error": { "code": -32010, "message": reason },
            "id": id
        }),
    }
}

fn sum_tx_output_atomic(tx: &SignedTransaction) -> u128 {
    tx.outputs
        .iter()
        .filter_map(|out| match &out.payload {
            OutputPayload::Lock(_) => Some(out.value_atomic),
            OutputPayload::Anchor(_) => None,
        })
        .fold(0u128, |acc, v| acc.saturating_add(v))
}

fn normalize_rpc_method(method: &str) -> &str {
    match method {
        "getblockcount" => "eqx_blockNumber",
        "getbalance" => "eqx_getBalance",
        "listunspent" => "eqx_getAddressUtxos",
        "gettransaction" => "eqx_getTransactionByHash",
        "sendrawtransaction" | "eth_sendRawTransaction" => "eqx_sendRawTransaction",
        "validateaddress" => "eqx_validateAddress",
        "getblockchaininfo" | "eqx_getNodeStatus" => "eqx_getChainInfo",
        other => other,
    }
}

fn dispatch_rpc(body: &[u8], node: &SharedNode, broadcaster: &Arc<PeerBroadcaster>) -> Value {
    let req: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(_) => {
            return json!({
                "jsonrpc": "2.0",
                "error": { "code": -32700, "message": "Malformed JSON payload" },
                "id": null
            });
        }
    };

    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let raw_method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let method = normalize_rpc_method(raw_method);
    let params = req.get("params").cloned().unwrap_or(json!([]));

    let mut broadcast_tx: Option<Vec<u8>> = None;

    let reply = {
        let mut st = node.lock().unwrap();
        let active_chain_id = st.mode.chain_id();
        let faucet_enabled = st.mode == NetworkMode::Testnet;
        let is_testnet_9333 = st.is_testnet_9333();

        if matches!(
            method,
            "eqx_faucet" | "eqx_testMint" | "eqx_faucetMint"
        ) && !faucet_enabled
        {
            return json!({
                "jsonrpc": "2.0",
                "error": {
                    "code": -32601,
                    "message": format!(
                        "Faucet endpoint '{}' is strictly disabled on mainnet (faucet_enabled == false)",
                        method
                    )
                },
                "id": id
            });
        }

        if crate::rpc_defi::is_testnet_defi_method(method) && !is_testnet_9333 {
            return json!({
                "jsonrpc": "2.0",
                "error": {
                    "code": -32601,
                    "message": format!(
                        "Endpoint '{}' is strictly enabled on Testnet (chain_id == 9333) only",
                        method
                    )
                },
                "id": id
            });
        }

        match method {
            "eth_chainId" => json!({
                "jsonrpc": "2.0",
                "result": format!("0x{:x}", active_chain_id),
                "id": id
            }),
            "eqx_chainId" => json!({
                "jsonrpc": "2.0",
                "result": active_chain_id,
                "id": id
            }),
            "net_version" => json!({
                "jsonrpc": "2.0",
                "result": active_chain_id.to_string(),
                "id": id
            }),
            "eth_blockNumber" | "eqx_blockNumber" => json!({
                "jsonrpc": "2.0",
                "result": format!("0x{:x}", st.storage.tip_height()),
                "id": id
            }),
            "eth_gasPrice" | "eqx_minFee" => json!({
                "jsonrpc": "2.0",
                "result": format!("0x{:x}", st.mempool.min_fee_atomic()),
                "id": id
            }),
            "eqx_getFeeEstimate" => {
                let base_fee = st.mempool.min_fee_atomic();
                let mempool_len = st.mempool.len();
                let load_pct = (mempool_len.min(100)) as u64;
                let standard = base_fee;
                let fast = base_fee.saturating_mul(2);
                let economy = base_fee;
                let unit = st.mode.atomic_unit();
                json!({
                    "jsonrpc": "2.0",
                    "result": {
                        "atomic_unit": unit,
                        "fast_fee_atomic": fast.min(u64::MAX as u128) as u64,
                        "standard_fee_atomic": standard.min(u64::MAX as u128) as u64,
                        "economy_fee_atomic": economy.min(u64::MAX as u128) as u64,
                        "fee_eqi": standard.to_string(),
                        "standard_fee_eqi": standard.to_string(),
                        "fast_fee_eqi": fast.to_string(),
                        "economy_fee_eqi": economy.to_string(),
                        "min_relay_fee_eqi": base_fee.to_string(),
                        "mempool_load_percent": load_pct,
                        "min_relay_fee_atomic": base_fee.min(u64::MAX as u128) as u64
                    },
                    "id": id
                })
            }
            "eqx_validateAddress" => {
                let addr_str = extract_first_string_param(&params).unwrap_or_default();
                let trimmed = addr_str.trim();
                let valid = st.decode_network_address(trimmed).is_ok();
                json!({
                    "jsonrpc": "2.0",
                    "result": {
                        "isvalid": valid,
                        "address": trimmed,
                        "network": st.mode.name(),
                        "chain_id": active_chain_id
                    },
                    "id": id
                })
            }
            "eqx_getChainInfo" | "eqx_getMetrics" | "eqx_getExplorerStats" => {
                let query_addr = extract_first_string_param(&params)
                    .unwrap_or_else(|| st.miner_address.clone());
                let bal = match st.decode_network_address(&query_addr) {
                    Ok(h160) => st.balance_for_hash160(&h160),
                    Err(_) => st.balances.get(&query_addr).copied().unwrap_or(0),
                };
                let tip_h = st.storage.tip_height();
                let tip_hash = to_hex(&st.storage.tip_hash());
                let state_root = to_hex(&st.storage.compute_state_root());
                let utxo_root = to_hex(&st.storage.compute_utxo_root());
                let peers = st.slots.total_connected();
                let pending = st.mempool.len();
                let utxo_count = st.storage.utxo_count();
                let mut result_val = json!({
                    "network": st.mode.name(),
                    "chain_id": active_chain_id,
                    "faucet_enabled": faucet_enabled,
                    "dynamic_fee_tiers_enabled": is_testnet_9333,
                    "swap_hooks_enabled": is_testnet_9333,
                    "fair_launchpad_enabled": is_testnet_9333,
                    "auto_sealer_enabled": st.auto_sealer_enabled,
                    "token_name": "Equinox",
                    "symbol": "EQX",
                    "atomic_unit": st.mode.atomic_unit(),
                    "eqi_per_eqx": EQI_PER_EQX.to_string(),
                    "decimals": 8,
                    "height": tip_h,
                    "tip_height": tip_h,
                    "best_height": tip_h,
                    "block_height": tip_h,
                    "finalized_height": st.bft.finalized_height,
                    "tip_hash": tip_hash,
                    "state_root": state_root,
                    "peers": peers,
                    "connected_peers": peers,
                    "active_peers": peers,
                    "pending_txns": pending,
                    "mempool_tx_count": pending,
                    "utxo_count": utxo_count,
                    "total_txns": st.total_txns,
                    "total_addresses": st.balances.len(),
                    "registered_names": st.name_registry.len(),
                    "anchored_proofs": st.document_proofs.len(),
                    "circulating_supply_atomic": st.circulating_supply_atomic().to_string(),
                    "max_supply_atomic": MAX_SUPPLY_ATOMIC.to_string(),
                    "max_supply_eqi": MAX_SUPPLY_EQI.to_string(),
                    "target_block_secs": 15,
                    "miner_address": st.miner_address,
                    "dao_address": st.dao_address,
                    "balance": bal.min(u64::MAX as u128) as u64,
                    "balance_eqi": bal.to_string(),
                    "balance_eqx": NodeState::format_eqx(bal)
                });
                if let Some(obj) = result_val.as_object_mut() {
                    obj.insert("utxo_root".to_string(), json!(utxo_root));
                    obj.insert(
                        "min_utxo_dust_eqi".to_string(),
                        json!(MIN_UTXO_DUST_EQI as u64),
                    );
                    obj.insert(
                        "script_versions".to_string(),
                        json!([
                            ScriptVersion::V1Ed25519.as_u8(),
                            ScriptVersion::V2HybridPq.as_u8()
                        ]),
                    );
                }
                json!({
                    "jsonrpc": "2.0",
                    "result": result_val,
                    "id": id
                })
            }
            "eqx_getMempoolInfo" => json!({
                "jsonrpc": "2.0",
                "result": {
                    "pending_txns": st.mempool.len(),
                    "min_fee_atomic": st.mempool.min_fee_atomic().to_string()
                },
                "id": id
            }),
            "eqx_resolveName" => {
                let query_str = extract_first_string_param(&params).unwrap_or_default();
                match st.resolve_name(&query_str) {
                    Ok(Some(rec)) => {
                        let bal = st.balance_for_hash160(&rec.owner_h160);
                        json!({
                            "jsonrpc": "2.0",
                            "result": {
                                "found": true,
                                "handle": format_eqx_handle(&rec.name),
                                "owner_address": rec.owner_address,
                                "registered_height": rec.registered_height,
                                "expires_height": rec.expires_height,
                                "txid": rec.txid_hex,
                                "atomic_unit": st.mode.atomic_unit(),
                                "balance_atomic": bal.to_string(),
                                "balance_eqi": bal.to_string(),
                                "balance_eqx": NodeState::format_eqx(bal)
                            },
                            "id": id
                        })
                    }
                    Ok(None) => json!({
                        "jsonrpc": "2.0",
                        "result": { "found": false, "query": query_str },
                        "id": id
                    }),
                    Err(msg) => json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32602, "message": msg },
                        "id": id
                    }),
                }
            }
            "eqx_verifyProof" => {
                let hash_hex = extract_first_string_param(&params).unwrap_or_default();
                match from_hex(&hash_hex) {
                    Ok(bytes) if bytes.len() == 32 => {
                        let doc_hash: [u8; 32] = bytes.try_into().unwrap();
                        if let Some(rec) = st.document_proofs.get(&doc_hash) {
                            json!({
                                "jsonrpc": "2.0",
                                "result": {
                                    "verified": true,
                                    "doc_hash": rec.doc_hash_hex,
                                    "metadata": rec.metadata_utf8,
                                    "block_height": rec.block_height,
                                    "timestamp": rec.timestamp,
                                    "txid": rec.txid_hex
                                },
                                "id": id
                            })
                        } else {
                            json!({
                                "jsonrpc": "2.0",
                                "result": { "verified": false, "doc_hash": hash_hex },
                                "id": id
                            })
                        }
                    }
                    _ => json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32602, "message": "Expected 64-char hex SHA-256/pHash" },
                        "id": id
                    }),
                }
            }
            "eqx_getBalance" | "eth_getBalance" => {
                let input = extract_first_string_param(&params).unwrap_or_default();
                let trimmed = input.trim();
                let resolved = if trimmed.starts_with('@') || trimmed.ends_with(".eqx") {
                    match st.resolve_name(trimmed) {
                        Ok(Some(rec)) => Ok((rec.owner_address.clone(), rec.owner_h160)),
                        Ok(None) => Err("Unregistered @name.eqx handle".to_string()),
                        Err(e) => Err(e),
                    }
                } else {
                    st.decode_network_address(trimmed)
                        .map(|h160| (st.format_address(&h160), h160))
                };

                match resolved {
                    Ok((addr, h160)) => {
                        let bal = st.balance_for_hash160(&h160);
                        let utxo_count = st.utxos_for_hash160(&h160).len();
                        let (unconfirmed_incoming, unconfirmed_outgoing) =
                            st.pending_balance_for_hash160(&h160);
                        if raw_method == "eth_getBalance" {
                            json!({
                                "jsonrpc": "2.0",
                                "result": format!("0x{:x}", bal),
                                "id": id
                            })
                        } else {
                            let formatted = NodeState::format_eqx(bal);
                            let unit = st.mode.atomic_unit();
                            json!({
                                "jsonrpc": "2.0",
                                "result": {
                                    "address": addr,
                                    "atomic_unit": unit,
                                    "balance_atomic": bal.to_string(),
                                    "balance_eqi": bal.to_string(),
                                    "balance_eqx": formatted,
                                    "spendable_atomic": bal.min(u64::MAX as u128) as u64,
                                    "locked_atomic": 0u64,
                                    "total_atomic": bal.min(u64::MAX as u128) as u64,
                                    "spendable_eqi": bal.to_string(),
                                    "locked_eqi": "0",
                                    "spendable_eqx": formatted,
                                    "locked_eqx": "0.00000000",
                                    "unconfirmed_incoming": unconfirmed_incoming.to_string(),
                                    "unconfirmed_outgoing": unconfirmed_outgoing.to_string(),
                                    "unconfirmed_incoming_eqx": NodeState::format_eqx(unconfirmed_incoming),
                                    "unconfirmed_outgoing_eqx": NodeState::format_eqx(unconfirmed_outgoing),
                                    "utxo_count": utxo_count,
                                    "block_height": st.storage.tip_height()
                                },
                                "id": id
                            })
                        }
                    }
                    Err(msg) => json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32602, "message": msg },
                        "id": id
                    }),
                }
            }
            "eqx_getAddressUtxos" => {
                let addr = extract_first_string_param(&params).unwrap_or_default();
                let trimmed = addr.trim();
                match st.decode_network_address(trimmed) {
                    Ok(h160) => {
                        let tip_h = st.storage.tip_height();
                        let list: Vec<Value> = st
                            .utxos_for_hash160(&h160)
                            .into_iter()
                            .map(|(op, val)| {
                                json!({
                                    "txid": to_hex(&op.txid),
                                    "vout": op.vout,
                                    "value_atomic": val.to_string(),
                                    "amount_atomic": val as u64,
                                    "amount_eqx": NodeState::format_eqx(val),
                                    "spendable": true
                                })
                            })
                            .collect();
                        json!({
                            "jsonrpc": "2.0",
                            "result": {
                                "address": st.format_address(&h160),
                                "block_height": tip_h,
                                "utxos": list
                            },
                            "id": id
                        })
                    }
                    Err(msg) => json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32602, "message": msg },
                        "id": id
                    }),
                }
            }
            "eqx_getUtxos" => {
                let addr = extract_first_string_param(&params).unwrap_or_default();
                match st.decode_network_address(addr.trim()) {
                    Ok(h160) => {
                        let list: Vec<Value> = st
                            .utxos_for_hash160(&h160)
                            .into_iter()
                            .map(|(op, val)| {
                                json!({
                                    "txid": to_hex(&op.txid),
                                    "vout": op.vout,
                                    "value_atomic": val.to_string()
                                })
                            })
                            .collect();
                        json!({ "jsonrpc": "2.0", "result": list, "id": id })
                    }
                    Err(msg) => json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32602, "message": msg },
                        "id": id
                    }),
                }
            }
            "eqx_getTransactionByHash" => {
                let Some(tx_hex) = extract_first_string_param(&params) else {
                    return json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32602, "message": "Missing TxHash parameter" },
                        "id": id
                    });
                };
                let Ok(bytes) = from_hex(&tx_hex) else {
                    return json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32602, "message": "Invalid hex TxHash" },
                        "id": id
                    });
                };
                if bytes.len() != 32 {
                    return json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32602, "message": "TxHash must be 32 bytes" },
                        "id": id
                    });
                }
                let target_txid: [u8; 32] = bytes.try_into().unwrap();
                if let Some(entry) = st.mempool.get_transaction(&target_txid) {
                    let out_sum = sum_tx_output_atomic(&entry.tx);
                    json!({
                        "jsonrpc": "2.0",
                        "result": {
                            "txid": to_hex(&target_txid),
                            "status": "PENDING_MEMPOOL",
                            "confirmations": 0,
                            "block_height": Value::Null,
                            "atomic_unit": st.mode.atomic_unit(),
                            "fee_atomic": entry.fee_atomic as u64,
                            "fee_eqi": entry.fee_atomic.to_string(),
                            "total_output_atomic": out_sum as u64
                        },
                        "id": id
                    })
                } else {
                    let best_h = st.storage.tip_height();
                    let fin_h = st.bft.finalized_height;
                    let mut found: Option<Value> = None;
                    for (&h, blk) in &st.blocks_by_height {
                        for tx in &blk.txs {
                            if tx.txid() == target_txid {
                                let confs = best_h.saturating_sub(h) + 1;
                                let out_sum = sum_tx_output_atomic(tx);
                                found = Some(json!({
                                    "txid": to_hex(&target_txid),
                                    "status": if h <= fin_h { "FINALIZED" } else { "CONFIRMED" },
                                    "confirmations": confs,
                                    "block_height": h,
                                    "block_hash": to_hex(&blk.pow_hash()),
                                    "total_output_atomic": out_sum as u64,
                                    "timestamp": blk.timestamp
                                }));
                                break;
                            }
                        }
                        if found.is_some() {
                            break;
                        }
                    }
                    match found {
                        Some(res) => json!({ "jsonrpc": "2.0", "result": res, "id": id }),
                        None => json!({
                            "jsonrpc": "2.0",
                            "error": { "code": -32004, "message": "Transaction not found" },
                            "id": id
                        }),
                    }
                }
            }
            "eqx_getBlockByHeight" => {
                let height = extract_first_u64_param(&params).unwrap_or_else(|| st.storage.tip_height());
                let supported_sv = [
                    ScriptVersion::V1Ed25519.as_u8(),
                    ScriptVersion::V2HybridPq.as_u8(),
                ];
                if height == 0 {
                    let gen = &st.genesis_summary;
                    json!({
                        "jsonrpc": "2.0",
                        "result": {
                            "height": 0,
                            "hash": gen.hash_hex,
                            "prev_block_hash": to_hex(&[0u8; 32]),
                            "merkle_root": to_hex(&[0u8; 32]),
                            "utxo_root": gen.utxo_root_hex,
                            "timestamp": gen.timestamp,
                            "nonce": gen.nonce,
                            "tx_count": gen.tx_count,
                            "min_utxo_dust_eqi": MIN_UTXO_DUST_EQI as u64,
                            "script_versions": supported_sv
                        },
                        "id": id
                    })
                } else if let Some(blk) = st.blocks_by_height.get(&height) {
                    json!({
                        "jsonrpc": "2.0",
                        "result": {
                            "height": blk.height,
                            "hash": to_hex(&blk.pow_hash()),
                            "prev_block_hash": to_hex(&blk.prev_hash),
                            "merkle_root": to_hex(&blk.merkle_root),
                            "utxo_root": to_hex(&blk.utxo_root),
                            "state_root": to_hex(&blk.state_root),
                            "timestamp": blk.timestamp,
                            "nonce": blk.nonce,
                            "tx_count": 1 + blk.txs.len(),
                            "min_utxo_dust_eqi": MIN_UTXO_DUST_EQI as u64,
                            "script_versions": supported_sv
                        },
                        "id": id
                    })
                } else {
                    json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32004, "message": format!("Block #{} not found", height) },
                        "id": id
                    })
                }
            }
            "getblockheader" | "eqx_getBlockHeader" => {
                let supported_sv = [
                    ScriptVersion::V1Ed25519.as_u8(),
                    ScriptVersion::V2HybridPq.as_u8(),
                ];
                let target_height = if let Some(h) = extract_first_u64_param(&params) {
                    Some(h)
                } else if let Some(hash_str) = extract_first_string_param(&params) {
                    let clean = hash_str
                        .trim()
                        .strip_prefix("0x")
                        .or_else(|| hash_str.trim().strip_prefix("0X"))
                        .unwrap_or(hash_str.trim())
                        .to_ascii_lowercase();
                    if clean == st.genesis_summary.hash_hex {
                        Some(0)
                    } else {
                        st.blocks_by_height
                            .iter()
                            .find(|(_, blk)| to_hex(&blk.pow_hash()) == clean)
                            .map(|(&h, _)| h)
                    }
                } else {
                    Some(st.storage.tip_height())
                };
                match target_height {
                    Some(0) => {
                        let gen = &st.genesis_summary;
                        json!({
                            "jsonrpc": "2.0",
                            "result": {
                                "height": 0,
                                "hash": gen.hash_hex,
                                "prev_block_hash": to_hex(&[0u8; 32]),
                                "merkle_root": to_hex(&[0u8; 32]),
                                "utxo_root": gen.utxo_root_hex,
                                "timestamp": gen.timestamp,
                                "nonce": gen.nonce,
                                "tx_count": gen.tx_count,
                                "confirmations": st.storage.tip_height().saturating_add(1),
                                "min_utxo_dust_eqi": MIN_UTXO_DUST_EQI as u64,
                                "script_versions": supported_sv
                            },
                            "id": id
                        })
                    }
                    Some(h) => {
                        if let Some(blk) = st.blocks_by_height.get(&h) {
                            json!({
                                "jsonrpc": "2.0",
                                "result": {
                                    "height": blk.height,
                                    "hash": to_hex(&blk.pow_hash()),
                                    "prev_block_hash": to_hex(&blk.prev_hash),
                                    "merkle_root": to_hex(&blk.merkle_root),
                                    "utxo_root": to_hex(&blk.utxo_root),
                                    "state_root": to_hex(&blk.state_root),
                                    "timestamp": blk.timestamp,
                                    "nonce": blk.nonce,
                                    "tx_count": 1 + blk.txs.len(),
                                    "confirmations": st.storage.tip_height().saturating_sub(h).saturating_add(1),
                                    "min_utxo_dust_eqi": MIN_UTXO_DUST_EQI as u64,
                                    "script_versions": supported_sv
                                },
                                "id": id
                            })
                        } else {
                            json!({
                                "jsonrpc": "2.0",
                                "error": { "code": -32004, "message": format!("Block header #{} not found", h) },
                                "id": id
                            })
                        }
                    }
                    None => json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32004, "message": "Block header not found for hash" },
                        "id": id
                    }),
                }
            }
            "eqx_getSupplyInfo" | "eqx_getSupplyReport" => {
                let target_height =
                    extract_first_u64_param(&params).unwrap_or_else(|| st.storage.tip_height());
                let total_minted = st.circulating_supply_atomic();
                let remaining_mineable =
                    MINEABLE_SUPPLY_ATOMIC.saturating_sub(st.already_mined_atomic);
                let current_reward = calculate_block_subsidy(st.already_mined_atomic)
                    .map(|s| s.total_subsidy)
                    .unwrap_or(0);
                json!({
                    "jsonrpc": "2.0",
                    "result": {
                        "token_name": "Equinox",
                        "symbol": "EQX",
                        "atomic_unit": st.mode.atomic_unit(),
                        "decimals": 8,
                        "block_height": target_height,
                        "total_minted_atomic": total_minted as u64,
                        "circulating_atomic": total_minted as u64,
                        "genesis_premine_atomic": GENESIS_PREMINE_ATOMIC as u64,
                        "current_block_reward_atomic": current_reward as u64,
                        "remaining_mineable_atomic": remaining_mineable as u64,
                        "max_supply_atomic": MAX_SUPPLY_ATOMIC as u64,
                        "max_supply_eqi": MAX_SUPPLY_EQI.to_string(),
                        "state_merkle_root": to_hex(&st.storage.compute_state_root())
                    },
                    "id": id
                })
            }
            "eqx_faucet" | "eqx_testMint" | "eqx_faucetMint" => {
                let Some(addr_str) = extract_first_string_param(&params) else {
                    return json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32602, "message": "Missing faucet recipient address" },
                        "id": id
                    });
                };
                let amount_atomic = extract_second_u64_param(&params)
                    .map(|v| (v as u128).max(1))
                    .unwrap_or(10 * ATOMIC_UNITS_PER_EQX);
                match st.faucet_mint(&addr_str, amount_atomic) {
                    Ok((txid, canonical)) => json!({
                        "jsonrpc": "2.0",
                        "result": {
                            "ok": true,
                            "network": st.mode.name(),
                            "chain_id": active_chain_id,
                            "address": canonical,
                            "atomic_unit": st.mode.atomic_unit(),
                            "amount_atomic": amount_atomic as u64,
                            "amount_eqi": amount_atomic.to_string(),
                            "amount_eqx": NodeState::format_eqx(amount_atomic),
                            "txid": to_hex(&txid)
                        },
                        "id": id
                    }),
                    Err(msg) => json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32602, "message": msg },
                        "id": id
                    }),
                }
            }
            "eqx_swiftPreValidate" => {
                let sender = params.as_array().and_then(|a| a.first()).and_then(|v| v.as_str()).unwrap_or("");
                let recipient = params.as_array().and_then(|a| a.get(1)).and_then(|v| v.as_str()).unwrap_or("");
                let amount_atomic = params.as_array().and_then(|a| a.get(2)).and_then(|v| v.as_u64()).unwrap_or(0);
                let asset = params.as_array().and_then(|a| a.get(3)).and_then(|v| v.as_str()).unwrap_or("EQX");

                let sender_valid = st.decode_network_address(sender.trim()).is_ok();
                let recipient_valid = st.decode_network_address(recipient.trim()).is_ok()
                    || (recipient.starts_with("0x") && recipient.len() == 42)
                    || (recipient.starts_with("bc1") && recipient.len() >= 42)
                    || (recipient.starts_with('T') && recipient.len() == 34)
                    || (recipient.len() >= 32 && recipient.len() <= 48);

                let est_fee = st.mempool.min_fee_atomic() as u64;
                let state_root = to_hex(&st.storage.compute_state_root());
                let now_ts = crate::runtime::now_secs();
                let uetr_seed = format!("{}:{}:{}:{}:{}", sender, recipient, amount_atomic, now_ts, state_root);
                let h: [u8; 32] = Sha256::digest(uetr_seed.as_bytes()).into();
                let uetr = format!(
                    "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-4{:01x}{:02x}-8{:01x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
                    h[0], h[1], h[2], h[3], h[4], h[5], h[6] & 0x0f, h[7], h[8] & 0x0f, h[9], h[10], h[11], h[12], h[13], h[14], h[15]
                );

                json!({
                    "jsonrpc": "2.0",
                    "result": {
                        "protocol": "EQUINOX_SWIFT_ISO20022_NON_CUSTODIAL",
                        "uetr": uetr,
                        "bic_routing_code": "EQXINB2LXXX",
                        "chain_id": active_chain_id,
                        "asset": asset,
                        "sender_valid": sender_valid,
                        "recipient_valid": recipient_valid,
                        "amount_atomic": amount_atomic,
                        "amount_eqi": amount_atomic.to_string(),
                        "amount_formatted": NodeState::format_eqx(amount_atomic as u128),
                        "atomic_unit": st.mode.atomic_unit(),
                        "network_fee_atomic": est_fee,
                        "fee_eqi": est_fee.to_string(),
                        "state_merkle_root": state_root,
                        "pre_validation_status": if recipient_valid && amount_atomic > 0 { "READY_FOR_CLIENT_SIGNATURE" } else { "REJECTED_INVALID_PARAMETERS" }
                    },
                    "id": id
                })
            }
            "eqx_sendRawTransaction" => {
                let raw_hex = match extract_first_string_param(&params) {
                    Some(h) => h,
                    None => {
                        return json!({
                            "jsonrpc": "2.0",
                            "error": { "code": -32602, "message": "Expected raw transaction hex string as params[0]" },
                            "id": id
                        });
                    }
                };
                let raw_bytes = match from_hex(&raw_hex) {
                    Ok(b) => b,
                    Err(e) => {
                        return json!({
                            "jsonrpc": "2.0",
                            "error": { "code": -32602, "message": e },
                            "id": id
                        });
                    }
                };
                let tx = match SignedTransaction::decode_bytes(&raw_bytes) {
                    Ok(t) => t,
                    Err(e) => {
                        return json!({
                            "jsonrpc": "2.0",
                            "error": { "code": -32602, "message": e },
                            "id": id
                        });
                    }
                };
                match st.submit_transaction(tx) {
                    Ok((txid, fee)) => {
                        broadcast_tx = Some(raw_bytes);
                        json!({
                            "jsonrpc": "2.0",
                            "result": {
                                "txid": to_hex(&txid),
                                "atomic_unit": st.mode.atomic_unit(),
                                "fee_atomic": fee.to_string(),
                                "fee_eqi": fee.to_string(),
                                "status": "accepted_in_mempool"
                            },
                            "id": id
                        })
                    }
                    Err(reason) => json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32010, "message": reason },
                        "id": id
                    }),
                }
            }
            "eqx_getRecentBlocks" => {
                let blocks: Vec<Value> = st
                    .recent_blocks
                    .iter()
                    .rev()
                    .take(15)
                    .map(|b| {
                        json!({
                            "height": b.height,
                            "hash": b.hash_hex,
                            "utxo_root": b.utxo_root_hex,
                            "nonce": b.nonce,
                            "timestamp": b.timestamp,
                            "miner_reward_eqx": NodeState::format_eqx(b.miner_reward_atomic),
                            "dao_reward_eqx": NodeState::format_eqx(b.dao_reward_atomic),
                            "tx_count": b.tx_count
                        })
                    })
                    .collect();
                json!({ "jsonrpc": "2.0", "result": blocks, "id": id })
            }
            "eqx_createSessionGrant" => handle_create_session_grant(&params, &id, &mut st),
            "eqx_verifyX402Payment" => {
                handle_verify_x402_payment(&params, &id, &mut st, &mut broadcast_tx)
            }
            _ if crate::rpc_defi::is_testnet_defi_method(method) => {
                crate::rpc_defi::dispatch_testnet_defi_rpc(method, &params, &id, &mut st)
            }
            _ => json!({
                "jsonrpc": "2.0",
                "error": { "code": -32601, "message": format!("Method not found: {}", method) },
                "id": id
            }),
        }
    };

    if let Some(raw_tx) = broadcast_tx {
        broadcaster.broadcast(WireMessage::TxData(raw_tx), None);
    }

    reply
}

fn handle_http_client(
    mut stream: TcpStream,
    node: SharedNode,
    broadcaster: Arc<PeerBroadcaster>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let mut expected_total_len: Option<usize> = None;
    let mut header_end: Option<usize> = None;
    let mut content_length: usize = 0;
    let read_deadline = std::time::Instant::now() + Duration::from_secs(10);

    loop {
        if std::time::Instant::now() > read_deadline {
            send_http_response(
                &mut stream,
                "408 Request Timeout",
                r#"{"jsonrpc":"2.0","error":{"code":-32000,"message":"Request timeout"},"id":null}"#,
            );
            return;
        }

        let to_read = match expected_total_len {
            Some(target_len) => {
                let remaining = target_len.saturating_sub(buf.len());
                if remaining == 0 {
                    break;
                }
                remaining.min(chunk.len())
            }
            None => chunk.len(),
        };

        match stream.read(&mut chunk[..to_read]) {
            Ok(0) => break,
            Ok(n) => {
                if buf.len().saturating_add(n) > MAX_HTTP_BYTES {
                    send_http_response(
                        &mut stream,
                        "413 Payload Too Large",
                        r#"{"jsonrpc":"2.0","error":{"code":-32003,"message":"Payload too large"},"id":null}"#,
                    );
                    return;
                }
                buf.extend_from_slice(&chunk[..n]);
                if header_end.is_none() {
                    let sep_opt = buf
                        .windows(4)
                        .position(|w| w == b"\r\n\r\n")
                        .map(|p| (p, 4))
                        .or_else(|| buf.windows(2).position(|w| w == b"\n\n").map(|p| (p, 2)));
                    if let Some((pos, sep_len)) = sep_opt {
                        let h_end = pos + sep_len;
                        header_end = Some(h_end);
                        let headers_str = String::from_utf8_lossy(&buf[..pos]);
                        let mut parsed_len: Option<usize> = None;
                        let mut has_transfer_encoding = false;
                        for line in headers_str.lines().skip(1) {
                            if let Some((k, v)) = line.split_once(':') {
                                if k.trim().eq_ignore_ascii_case("Content-Length") {
                                    if parsed_len.is_some() {
                                        send_http_response(
                                            &mut stream,
                                            "400 Bad Request",
                                            r#"{"jsonrpc":"2.0","error":{"code":-32600,"message":"Duplicate Content-Length header"},"id":null}"#,
                                        );
                                        return;
                                    }
                                    let Ok(len) = v.trim().parse::<usize>() else {
                                        send_http_response(
                                            &mut stream,
                                            "400 Bad Request",
                                            r#"{"jsonrpc":"2.0","error":{"code":-32600,"message":"Invalid Content-Length header"},"id":null}"#,
                                        );
                                        return;
                                    };
                                    parsed_len = Some(len);
                                } else if k.trim().eq_ignore_ascii_case("Transfer-Encoding") {
                                    has_transfer_encoding = true;
                                }
                            }
                        }
                        let is_post = headers_str
                            .lines()
                            .next()
                            .map(|line| line.starts_with("POST "))
                            .unwrap_or(false);
                        if has_transfer_encoding || (is_post && parsed_len.is_none()) {
                            send_http_response(
                                &mut stream,
                                "400 Bad Request",
                                r#"{"jsonrpc":"2.0","error":{"code":-32600,"message":"Unsupported or missing HTTP framing"},"id":null}"#,
                            );
                            return;
                        }
                        content_length = parsed_len.unwrap_or(0);
                        if content_length > MAX_HTTP_BYTES {
                            send_http_response(
                                &mut stream,
                                "413 Payload Too Large",
                                r#"{"jsonrpc":"2.0","error":{"code":-32003,"message":"Content-Length exceeds 256KB limit"},"id":null}"#,
                            );
                            return;
                        }
                        let Some(total_len) = h_end.checked_add(content_length) else {
                            send_http_response(
                                &mut stream,
                                "400 Bad Request",
                                r#"{"jsonrpc":"2.0","error":{"code":-32600,"message":"Content-Length overflow"},"id":null}"#,
                            );
                            return;
                        };
                        if total_len > MAX_HTTP_BYTES {
                            send_http_response(
                                &mut stream,
                                "413 Payload Too Large",
                                r#"{"jsonrpc":"2.0","error":{"code":-32003,"message":"Payload too large"},"id":null}"#,
                            );
                            return;
                        }
                        expected_total_len = Some(total_len);
                    }
                }
                if let Some(target_len) = expected_total_len {
                    if buf.len() > target_len {
                        send_http_response(
                            &mut stream,
                            "400 Bad Request",
                            r#"{"jsonrpc":"2.0","error":{"code":-32600,"message":"Unexpected trailing bytes after HTTP body"},"id":null}"#,
                        );
                        return;
                    }
                    if buf.len() == target_len {
                        break;
                    }
                }
            }
            Err(ref e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                send_http_response(
                    &mut stream,
                    "408 Request Timeout",
                    r#"{"jsonrpc":"2.0","error":{"code":-32000,"message":"Socket read timed out"},"id":null}"#,
                );
                return;
            }
            Err(_) => return,
        }
    }

    let Some(h_end) = header_end else {
        return;
    };
    if let Some(target_len) = expected_total_len {
        if buf.len() < target_len {
            send_http_response(
                &mut stream,
                "400 Bad Request",
                r#"{"jsonrpc":"2.0","error":{"code":-32600,"message":"Incomplete HTTP request body"},"id":null}"#,
            );
            return;
        }
    }
    let head = String::from_utf8_lossy(&buf[..h_end]);
    let body = &buf[h_end..buf.len().min(h_end + content_length)];
    let (status, content_type, extra_headers, reply_body, include_body) =
        route_http_request_with_headers(&head, body, &node, &broadcaster);
    let resp = format_http_response_with_headers(
        status,
        content_type,
        &extra_headers,
        &reply_body,
        include_body,
    );
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

pub fn spawn_rpc_server(
    bind_addr: &str,
    node: SharedNode,
    broadcaster: Arc<PeerBroadcaster>,
    shutdown: Arc<AtomicBool>,
) -> Result<SocketAddr, String> {
    let has_bearer_token = {
        let st = node
            .lock()
            .map_err(|_| "RPC state lock poisoned while checking bind policy".to_string())?;
        st.required_api_bearer_token
            .as_ref()
            .map(|t| !t.trim().is_empty())
            .unwrap_or(false)
    };
    let is_non_loopback = validate_bind_policy(bind_addr, has_bearer_token)?;
    if let Ok(mut st) = node.lock() {
        st.rpc_non_loopback_bound = is_non_loopback;
    }
    let listener =
        TcpListener::bind(bind_addr).map_err(|e| format!("RPC bind {} failed: {}", bind_addr, e))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("RPC nonblocking error: {}", e))?;
    let local_addr = listener.local_addr().map_err(|e| e.to_string())?;

    struct HttpClientGuard {
        counter: Arc<AtomicUsize>,
    }
    impl Drop for HttpClientGuard {
        fn drop(&mut self) {
            self.counter.fetch_sub(1, Ordering::Relaxed);
        }
    }

    let active_http_clients = Arc::new(AtomicUsize::new(0));
    const MAX_HTTP_CLIENTS: usize = 128;

    thread::spawn(move || {
        while !shutdown.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    if active_http_clients.load(Ordering::Relaxed) >= MAX_HTTP_CLIENTS {
                        let _ = stream.shutdown(std::net::Shutdown::Both);
                        continue;
                    }
                    let n = Arc::clone(&node);
                    let b = Arc::clone(&broadcaster);
                    let counter = Arc::clone(&active_http_clients);
                    counter.fetch_add(1, Ordering::Relaxed);
                    thread::spawn(move || {
                        let _guard = HttpClientGuard { counter };
                        handle_http_client(stream, n, b);
                    });
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(30));
                }
                Err(_) => {
                    thread::sleep(Duration::from_millis(100));
                }
            }
        }
    });

    Ok(local_addr)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::fs;
    use std::sync::Mutex;
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::runtime::NetworkMode;

    fn test_node(label: &str) -> (SharedNode, Arc<PeerBroadcaster>, std::path::PathBuf) {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let wal = env::temp_dir().join(format!("eqx_rpc_http_{}_{}.wal", label, nanos));
        let state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        (Arc::new(Mutex::new(state)), PeerBroadcaster::new(), wal)
    }

    fn cleanup(wal: &std::path::Path) {
        let _ = fs::remove_file(wal);
        let _ = fs::remove_file(wal.with_extension("blocks"));
        let _ = fs::remove_file(wal.with_extension("sessions"));
        let _ = fs::remove_file(wal.with_extension("faucet"));
        let _ = fs::remove_file(wal.with_extension("x402_sessions"));
        let _ = fs::remove_file(wal.with_extension("x402_nonces"));
    }

    #[test]
    fn test_get_health_and_root_return_200_ok_json() {
        let (node, bc, wal) = test_node("health_root");

        let (status_health, ct_health, hdrs_health, body_health, inc_health) =
            route_http_request_with_headers(
                "GET /health HTTP/1.1\r\nHost: localhost\r\nOrigin: http://localhost:3000\r\n\r\n",
                b"",
                &node,
                &bc,
            );
        assert_eq!(status_health, "200 OK");
        assert!(inc_health);
        let json_health: Value = serde_json::from_str(&body_health).unwrap();
        assert_eq!(json_health["status"], "ok");
        assert_eq!(json_health["network"], "equinox-testnet");
        assert_eq!(json_health["chain_id"], 9333);
        assert_eq!(json_health["faucet_enabled"], true);

        let raw_health = format_http_response_with_headers(
            status_health,
            ct_health,
            &hdrs_health,
            &body_health,
            inc_health,
        );
        assert!(raw_health.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(raw_health.contains("Content-Type: application/json\r\n"));
        assert!(!raw_health.contains("Access-Control-Allow-Origin: *"));
        assert!(raw_health.contains("Access-Control-Allow-Origin: http://localhost:3000\r\n"));
        assert!(raw_health.contains("Vary: Origin\r\n"));

        let (status_opts, ct_opts, hdrs_opts, body_opts, inc_opts) =
            route_http_request_with_headers(
                "OPTIONS / HTTP/1.1\r\nHost: localhost\r\nOrigin: http://127.0.0.1:8080\r\n\r\n",
                b"",
                &node,
                &bc,
            );
        assert_eq!(status_opts, "204 No Content");
        assert!(!inc_opts);
        let raw_opts = format_http_response_with_headers(
            status_opts,
            ct_opts,
            &hdrs_opts,
            &body_opts,
            inc_opts,
        );
        assert!(!raw_opts.contains("Access-Control-Allow-Origin: *"));
        assert!(raw_opts.contains("Access-Control-Allow-Origin: http://127.0.0.1:8080\r\n"));
        assert!(raw_opts.contains("Access-Control-Allow-Methods: POST, GET, OPTIONS, HEAD\r\n"));
        assert!(raw_opts.contains("Access-Control-Allow-Headers: Content-Type, Authorization\r\n"));

        let (status_root, body_root, inc_root) =
            route_http_request("GET / HTTP/1.1\r\nHost: localhost\r\n\r\n", b"", &node, &bc);
        assert_eq!(status_root, "200 OK");
        assert!(inc_root);
        let json_root: Value = serde_json::from_str(&body_root).unwrap();
        assert_eq!(json_root["jsonrpc"], "2.0");
        assert_eq!(json_root["result"]["network"], "equinox-testnet");
        assert_eq!(json_root["result"]["chain_id"], 9333);

        let (status_head, body_head, inc_head) =
            route_http_request("HEAD /health HTTP/1.1\r\nHost: localhost\r\n\r\n", b"", &node, &bc);
        assert_eq!(status_head, "200 OK");
        assert!(!inc_head);
        assert!(body_head.is_empty());

        let (status_post, body_post, inc_post) = route_http_request(
            "POST / HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\n\r\n",
            br#"{"jsonrpc":"2.0","method":"eqx_getChainInfo","params":[],"id":1}"#,
            &node,
            &bc,
        );
        assert_eq!(status_post, "200 OK");
        assert!(inc_post);
        let json_post: Value = serde_json::from_str(&body_post).unwrap();
        assert_eq!(json_post["result"]["network"], "equinox-testnet");
        assert_eq!(json_post["result"]["chain_id"], 9333);

        cleanup(&wal);
    }

    #[test]
    fn test_rpc_parity_chain_id_address_prefix_and_methods() {
        use equinox_crypto::address::{
            encode_address_for_network, encode_mainnet_address, hash160, AddressNetwork,
        };
        use equinox_crypto::signer::SecretSeed;
        use equinox_storage::types::OutPoint;
        use crate::tx::TxOutput;

        let (node, bc, wal) = test_node("parity");
        let seed = SecretSeed::generate();
        let pk = seed.public_key_bytes();
        let wallet_e_addr = encode_mainnet_address(&pk);
        let testnet_teqx_addr = encode_address_for_network(&pk, AddressNetwork::Testnet);
        let mainnet_eqx_addr = encode_address_for_network(&pk, AddressNetwork::Mainnet);
        assert!(wallet_e_addr.starts_with('E'));
        assert!(testnet_teqx_addr.starts_with("teqx"));
        assert!(mainnet_eqx_addr.starts_with("eqx"));

        let rpc = |payload: Value| -> Value {
            let body = payload.to_string();
            let (_, resp_str, _) = route_http_request(
                "POST / HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\n\r\n",
                body.as_bytes(),
                &node,
                &bc,
            );
            serde_json::from_str(&resp_str).unwrap()
        };

        // 1. Public Testnet Chain ID = 9333 / 0x2475
        assert_eq!(rpc(json!({"jsonrpc":"2.0","method":"eth_chainId","params":[],"id":1}))["result"], "0x2475");
        assert_eq!(rpc(json!({"jsonrpc":"2.0","method":"eqx_chainId","params":[],"id":2}))["result"], 9333);
        assert_eq!(rpc(json!({"jsonrpc":"2.0","method":"net_version","params":[],"id":3}))["result"], "9333");

        // 2. Address prefix validation: both teqx... and standard E... accepted on Testnet; eqx... rejected
        let val_teqx = rpc(json!({"jsonrpc":"2.0","method":"eqx_validateAddress","params":[testnet_teqx_addr],"id":4}));
        assert_eq!(val_teqx["result"]["isvalid"], true);
        assert_eq!(val_teqx["result"]["chain_id"], 9333);

        let val_e = rpc(json!({"jsonrpc":"2.0","method":"validateaddress","params":[wallet_e_addr],"id":5}));
        assert_eq!(val_e["result"]["isvalid"], true);

        let val_main_on_test = rpc(json!({"jsonrpc":"2.0","method":"validateaddress","params":[mainnet_eqx_addr],"id":6}));
        assert_eq!(val_main_on_test["result"]["isvalid"], false);

        // 3. Faucet mint with both E... and teqx... succeeds; eqx... rejected
        let faucet_bad = rpc(json!({"jsonrpc":"2.0","method":"eqx_faucet","params":[mainnet_eqx_addr, 50_000_000],"id":7}));
        assert!(faucet_bad["error"].is_object());

        let faucet_ok = rpc(json!({"jsonrpc":"2.0","method":"eqx_faucet","params":[testnet_teqx_addr, 500_000_000],"id":8}));
        assert_eq!(faucet_ok["result"]["ok"], true);
        assert_eq!(faucet_ok["result"]["chain_id"], 9333);
        assert_eq!(faucet_ok["result"]["address"], testnet_teqx_addr);

        let faucet_e_ok = rpc(json!({"jsonrpc":"2.0","method":"eqx_faucet","params":[wallet_e_addr, 100_000_000],"id":9}));
        assert_eq!(faucet_e_ok["result"]["ok"], true);
        assert_eq!(faucet_e_ok["result"]["address"], wallet_e_addr);

        let test_mint_ok = rpc(json!({"jsonrpc":"2.0","method":"eqx_testMint","params":[wallet_e_addr, 50_000_000],"id":90}));
        assert_eq!(test_mint_ok["result"]["ok"], true);
        assert_eq!(test_mint_ok["result"]["chain_id"], 9333);

        // 4. eqx_getBalance, eth_getBalance, eqx_getAddressUtxos, listunspent, eqx_getUtxos
        let bal_res = rpc(json!({"jsonrpc":"2.0","method":"getbalance","params":[wallet_e_addr],"id":10}));
        assert_eq!(bal_res["result"]["atomic_unit"], "teqi");
        assert_eq!(bal_res["result"]["balance_atomic"], "650000000");
        assert_eq!(bal_res["result"]["balance_eqi"], "650000000");
        assert_eq!(bal_res["result"]["spendable_atomic"], 650_000_000);
        assert_eq!(bal_res["result"]["utxo_count"], 3);

        let fee_res = rpc(json!({"jsonrpc":"2.0","method":"eqx_getFeeEstimate","params":[],"id":101}));
        assert_eq!(fee_res["result"]["atomic_unit"], "teqi");
        assert!(fee_res["result"]["fee_eqi"].as_str().is_some());

        let eth_bal = rpc(json!({"jsonrpc":"2.0","method":"eth_getBalance","params":[testnet_teqx_addr],"id":11}));
        assert_eq!(eth_bal["result"], "0x26be3680");

        let utxos_res = rpc(json!({"jsonrpc":"2.0","method":"eqx_getAddressUtxos","params":[testnet_teqx_addr],"id":12}));
        let utxos_arr = utxos_res["result"]["utxos"].as_array().unwrap();
        assert_eq!(utxos_arr.len(), 3);
        let utxo_txid = utxos_arr[0]["txid"].as_str().unwrap().to_string();

        let listunspent_res = rpc(json!({"jsonrpc":"2.0","method":"listunspent","params":[wallet_e_addr],"id":13}));
        assert_eq!(listunspent_res["result"]["utxos"].as_array().unwrap().len(), 3);

        let legacy_utxos = rpc(json!({"jsonrpc":"2.0","method":"eqx_getUtxos","params":[wallet_e_addr],"id":14}));
        assert_eq!(legacy_utxos["result"].as_array().unwrap().len(), 3);

        // 5. Full field compatibility across eqx_getNodeStatus, eqx_getChainInfo, and eqx_getMetrics
        for method in ["eqx_getNodeStatus", "eqx_getChainInfo", "eqx_getMetrics"] {
            let status_res = rpc(json!({"jsonrpc":"2.0","method":method,"params":[],"id":15}));
            let res = &status_res["result"];
            assert_eq!(res["chain_id"], 9333, "missing chain_id in {}", method);
            assert!(res["tip_height"].is_u64(), "missing tip_height in {}", method);
            assert!(res["best_height"].is_u64(), "missing best_height in {}", method);
            assert!(res["finalized_height"].is_u64(), "missing finalized_height in {}", method);
            assert!(res["connected_peers"].is_u64(), "missing connected_peers in {}", method);
            assert!(res["active_peers"].is_u64(), "missing active_peers in {}", method);
            assert!(res["pending_txns"].is_u64(), "missing pending_txns in {}", method);
            assert!(res["mempool_tx_count"].is_u64(), "missing mempool_tx_count in {}", method);
            assert!(res["utxo_count"].is_u64(), "missing utxo_count in {}", method);
            assert_eq!(res["tip_height"], res["best_height"]);
            assert_eq!(res["connected_peers"], res["active_peers"]);
            assert_eq!(res["pending_txns"], res["mempool_tx_count"]);
        }

        // 6. Block, supply, fee, & pre-validate endpoints
        assert_eq!(rpc(json!({"jsonrpc":"2.0","method":"getblockcount","params":[],"id":16}))["result"], "0x0");
        assert_eq!(rpc(json!({"jsonrpc":"2.0","method":"eqx_blockNumber","params":[],"id":17}))["result"], "0x0");
        assert_eq!(rpc(json!({"jsonrpc":"2.0","method":"eth_blockNumber","params":[],"id":18}))["result"], "0x0");
        assert!(rpc(json!({"jsonrpc":"2.0","method":"eqx_getFeeEstimate","params":[],"id":19}))["result"]["min_relay_fee_atomic"].as_u64().unwrap() > 0);
        assert_eq!(rpc(json!({"jsonrpc":"2.0","method":"eqx_getBlockByHeight","params":[0],"id":20}))["result"]["height"], 0);
        assert_eq!(rpc(json!({"jsonrpc":"2.0","method":"eqx_getSupplyInfo","params":[],"id":21}))["result"]["symbol"], "EQX");
        assert_eq!(rpc(json!({"jsonrpc":"2.0","method":"getblockchaininfo","params":[],"id":22}))["result"]["faucet_enabled"], true);

        let swift = rpc(json!({"jsonrpc":"2.0","method":"eqx_swiftPreValidate","params":[wallet_e_addr, testnet_teqx_addr, 100_000_000, "EQX"],"id":23}));
        assert_eq!(swift["result"]["sender_valid"], true);
        assert_eq!(swift["result"]["recipient_valid"], true);
        assert_eq!(swift["result"]["chain_id"], 9333);
        assert_eq!(swift["result"]["pre_validation_status"], "READY_FOR_CLIENT_SIGNATURE");

        // 7. Send signed tx with Testnet chain_id 9333 via eth_sendRawTransaction & query via gettransaction & eqx_getBalance
        let txid_bytes: [u8; 32] = from_hex(&utxo_txid).unwrap().try_into().unwrap();
        let recipient_seed = SecretSeed::generate();
        let recipient_h160 = hash160(&recipient_seed.public_key_bytes());
        let recipient_addr = encode_address_for_network(&recipient_seed.public_key_bytes(), AddressNetwork::Testnet);
        let signed = SignedTransaction::sign_transfer(
            &seed,
            9333,
            vec![OutPoint { txid: txid_bytes, vout: 0 }],
            vec![TxOutput::p2pkh(400_000_000, recipient_h160)],
        )
        .unwrap();
        let raw_hex = format!("0X{}", to_hex(&signed.encode_bytes()));
        let send_res = rpc(json!({"jsonrpc":"2.0","method":"eth_sendRawTransaction","params":[raw_hex],"id":24}));
        assert_eq!(send_res["result"]["status"], "accepted_in_mempool");
        let sent_txid = send_res["result"]["txid"].as_str().unwrap();

        let tx_res = rpc(json!({"jsonrpc":"2.0","method":"gettransaction","params":[sent_txid],"id":25}));
        assert_eq!(tx_res["result"]["status"], "PENDING_MEMPOOL");

        let sender_pending_bal = rpc(json!({"jsonrpc":"2.0","method":"eqx_getBalance","params":[wallet_e_addr],"id":26}));
        assert_eq!(sender_pending_bal["result"]["balance_atomic"], "650000000");
        assert_eq!(sender_pending_bal["result"]["unconfirmed_incoming"], "0");
        assert_eq!(sender_pending_bal["result"]["unconfirmed_outgoing"], "500000000");

        let recip_pending_bal = rpc(json!({"jsonrpc":"2.0","method":"eqx_getBalance","params":[recipient_addr],"id":27}));
        assert_eq!(recip_pending_bal["result"]["balance_atomic"], "0");
        assert_eq!(recip_pending_bal["result"]["unconfirmed_incoming"], "400000000");
        assert_eq!(recip_pending_bal["result"]["unconfirmed_outgoing"], "0");

        // Auto-sealer confirms mempool tx -> unconfirmed fields reset to 0 and recipient confirmed balance updates
        let shutdown_flag = std::sync::atomic::AtomicBool::new(false);
        let sealed = crate::miner::seal_one_testnet_block(&node, &shutdown_flag).unwrap().unwrap();
        assert_eq!(sealed.0.height, 1);

        let recip_confirmed_bal = rpc(json!({"jsonrpc":"2.0","method":"eqx_getBalance","params":[recipient_addr],"id":28}));
        assert_eq!(recip_confirmed_bal["result"]["balance_atomic"], "400000000");
        assert_eq!(recip_confirmed_bal["result"]["unconfirmed_incoming"], "0");
        assert_eq!(recip_confirmed_bal["result"]["unconfirmed_outgoing"], "0");

        let sender_confirmed_bal = rpc(json!({"jsonrpc":"2.0","method":"eqx_getBalance","params":[wallet_e_addr],"id":29}));
        assert_eq!(sender_confirmed_bal["result"]["balance_atomic"], "150000000");
        assert_eq!(sender_confirmed_bal["result"]["unconfirmed_incoming"], "0");
        assert_eq!(sender_confirmed_bal["result"]["unconfirmed_outgoing"], "0");

        // 8. REST supply endpoints
        let (sup_status, sup_body, _) = route_http_request(
            "GET /api/v1/total_supply HTTP/1.1\r\nHost: localhost\r\n\r\n",
            b"",
            &node,
            &bc,
        );
        assert_eq!(sup_status, "200 OK");
        assert_eq!(sup_body, "21000000.00000000");

        cleanup(&wal);
    }

    #[test]
    fn test_security_audit_l1_session_txid_x402_and_wal_recovery() {
        use equinox_crypto::address::{encode_address_for_network, hash160, AddressNetwork};
        use equinox_crypto::pq::{MlDsa44KeyPair, DOMAIN_PQ_HYBRID_TX_V3};
        use equinox_crypto::session::{sign_x402_agent_payment, SessionKeyGrant};
        use equinox_crypto::signer::SecretSeed;
        use equinox_storage::types::OutPoint;
        use crate::tx::{SignedTransaction, TxOutput, UnlockProof};

        let (node, bc, wal) = test_node("audit_l1_sec");
        let rpc = |payload: Value| -> Value {
            let body = payload.to_string();
            let (_, resp_str, _) = route_http_request(
                "POST / HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\n\r\n",
                body.as_bytes(),
                &node,
                &bc,
            );
            serde_json::from_str(&resp_str).unwrap()
        };

        let owner_seed = SecretSeed::generate();
        let agent_seed = SecretSeed::generate();
        let owner_h160 = hash160(&owner_seed.public_key_bytes());
        let owner_addr = encode_address_for_network(&owner_seed.public_key_bytes(), AddressNetwork::Testnet);

        let recip_seed = SecretSeed::generate();
        let recip_h160 = hash160(&recip_seed.public_key_bytes());
        let recip_addr = encode_address_for_network(&recip_seed.public_key_bytes(), AddressNetwork::Testnet);

        // 1. Fund owner via Testnet faucet and confirm a block.
        let faucet = rpc(json!({"jsonrpc":"2.0","method":"eqx_faucet","params":[owner_addr, 500_000_000],"id":1}));
        assert_eq!(faucet["result"]["ok"], true);
        let utxos_val = rpc(json!({"jsonrpc":"2.0","method":"eqx_getAddressUtxos","params":[owner_addr],"id":2}));
        let faucet_txid: [u8; 32] = from_hex(utxos_val["result"]["utxos"][0]["txid"].as_str().unwrap())
            .unwrap()
            .try_into()
            .unwrap();

        // 2. Witness-free txid immutability + SessionSpend ML-DSA-44 key-substitution rejection.
        let grant = SessionKeyGrant::sign_grant(
            &owner_seed,
            agent_seed.public_key_bytes(),
            300_000_000,
            600_000_000,
            10_000,
            9333,
        )
        .unwrap();
        let pq_a = MlDsa44KeyPair::generate().unwrap();
        let pq_b = MlDsa44KeyPair::generate().unwrap();
        let mut session_tx = SignedTransaction::sign_session_v3_transfer(
            grant.clone(),
            &agent_seed,
            &pq_a,
            9333,
            vec![OutPoint { txid: faucet_txid, vout: 0 }],
            vec![TxOutput::p2pkh(400_000_000, recip_h160)],
        )
        .unwrap();
        let orig_txid = session_tx.txid();
        let sighash = session_tx.sighash();

        let digest_b = SignedTransaction::session_spend_signing_digest(&sighash, pq_b.public_key_bytes());
        let swapped_pq_sig = pq_b
            .sign_domain(DOMAIN_PQ_HYBRID_TX_V3, &digest_b)
            .unwrap();
        if let UnlockProof::SessionSpend {
            ref mut mldsa44_pubkey,
            ref mut mldsa44_signature,
            ..
        } = session_tx.inputs[0].proof
        {
            *mldsa44_pubkey = pq_b.public_key_bytes().to_vec();
            *mldsa44_signature = swapped_pq_sig;
        }
        // Mutating witness must NOT change txid, and attacker ML-DSA-44 key swap must fail verify.
        assert_eq!(session_tx.txid(), orig_txid);
        assert!(session_tx
            .verify_input_proof(0, &sighash, owner_h160, 1, 1)
            .is_err());

        // 3. eqx_verifyX402Payment must reject empty nonce (anti-replay) and isolate off-chain x402 state.
        let grant_rpc = rpc(json!({
            "jsonrpc":"2.0",
            "method":"eqx_createSessionGrant",
            "params":{
                "owner_pubkey": to_hex(&grant.owner_pubkey),
                "agent_pubkey": to_hex(&grant.agent_pubkey),
                "max_spend_per_day": grant.max_spend_per_day.to_string(),
                "total_spend_cap": grant.total_spend_cap.to_string(),
                "expires_at_height": grant.expires_at_height,
                "owner_signature": to_hex(&grant.owner_signature),
            },
            "id":3
        }));
        assert_eq!(grant_rpc["result"]["status"], "active");
        let sid_hex = grant_rpc["result"]["session_id"].as_str().unwrap();
        let empty_nonce_sig = sign_x402_agent_payment(
            &agent_seed,
            9333,
            &grant.session_id(),
            &recip_h160,
            1_000,
            "",
            "/api/test",
        );
        let empty_nonce_res = rpc(json!({
            "jsonrpc":"2.0",
            "method":"eqx_verifyX402Payment",
            "params":{
                "session_id": sid_hex,
                "recipient_address": recip_addr,
                "amount_atomic": "1000",
                "nonce": "",
                "resource": "/api/test",
                "agent_signature": to_hex(&empty_nonce_sig),
            },
            "id":4
        }));
        assert!(empty_nonce_res["error"].is_object());

        // Settle a valid x402 payment and verify flat-file persistence across restart.
        let valid_x402_sig = sign_x402_agent_payment(
            &agent_seed,
            9333,
            &grant.session_id(),
            &recip_h160,
            1_000,
            "persisted-nonce-1",
            "/api/test",
        );
        let valid_x402_payload = json!({
            "jsonrpc":"2.0",
            "method":"eqx_verifyX402Payment",
            "params":{
                "session_id": sid_hex,
                "recipient": recip_addr,
                "amount_atomic": "1000",
                "nonce": "persisted-nonce-1",
                "resource": "/api/test",
                "agent_signature": to_hex(&valid_x402_sig),
            },
            "id":5
        });
        let settled_res = rpc(valid_x402_payload.clone());
        assert_eq!(settled_res["result"]["settled"], true, "settled_res={:?}", settled_res);

        // 4. Mine block #1 and verify NodeState::bootstrap cleanly recovers UTXOs, balances, and x402 state.
        let shutdown = std::sync::atomic::AtomicBool::new(false);
        let _ = crate::miner::seal_one_testnet_block(&node, &shutdown).unwrap();
        let height_before;
        let bal_before;
        {
            let st = node.lock().unwrap();
            height_before = st.storage.tip_height();
            bal_before = *st.balances.get(&owner_addr).unwrap_or(&0);
        }
        drop(node);

        let reopened = NodeState::bootstrap(
            crate::runtime::NetworkMode::Testnet,
            &wal,
            None,
        )
        .expect("reopen WAL state after block commit");
        assert_eq!(reopened.storage.tip_height(), height_before);
        assert_eq!(*reopened.balances.get(&owner_addr).unwrap_or(&0), bal_before);
        assert!(reopened.utxo_index.contains_key(&owner_h160));
        assert_eq!(
            reopened
                .x402_session_tracker
                .get(&grant.session_id())
                .unwrap()
                .total_spent,
            1_000
        );

        let reopened_node = Arc::new(Mutex::new(reopened));
        let replay_body = valid_x402_payload.to_string();
        let (_, replay_str, _) = route_http_request(
            "POST / HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\n\r\n",
            replay_body.as_bytes(),
            &reopened_node,
            &bc,
        );
        let replay_res: Value = serde_json::from_str(&replay_str).unwrap();
        assert!(
            replay_res["error"]["message"]
                .as_str()
                .unwrap_or("")
                .contains("replay"),
            "persisted x402 nonce must block replay after restart: {:?}",
            replay_res
        );
        drop(reopened_node);

        cleanup(&wal);
    }

    #[test]
    fn test_e2e_live_node_boot_tx_double_spend_reject_and_restart_recovery() {
        use equinox_crypto::address::{encode_address_for_network, hash160, AddressNetwork};
        use equinox_crypto::signer::SecretSeed;
        use equinox_storage::types::OutPoint;
        use crate::tx::{SignedTransaction, TxOutput};

        // 1. Boot live Testnet node + real TCP HTTP RPC server in isolated temp directory
        let (node, bc, wal) = test_node("a2z_smoke_live");
        let shutdown = Arc::new(AtomicBool::new(false));
        let rpc_addr = spawn_rpc_server(
            "127.0.0.1:0",
            Arc::clone(&node),
            Arc::clone(&bc),
            Arc::clone(&shutdown),
        )
        .expect("spawn live TCP RPC server");

        let http_call = |method_line: &str, body_bytes: &[u8]| -> (String, String) {
            let mut stream = TcpStream::connect(rpc_addr).expect("connect to live RPC");
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let req_head = format!(
                "{}\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                method_line,
                rpc_addr,
                body_bytes.len()
            );
            stream.write_all(req_head.as_bytes()).unwrap();
            stream.write_all(body_bytes).unwrap();
            stream.flush().unwrap();
            let mut raw_resp = String::new();
            stream.read_to_string(&mut raw_resp).unwrap();
            let (head, body) = raw_resp
                .split_once("\r\n\r\n")
                .unwrap_or((raw_resp.as_str(), ""));
            let status_line = head.lines().next().unwrap_or("").to_string();
            (status_line, body.to_string())
        };
        let post_rpc = |payload: Value| -> Value {
            let body = payload.to_string();
            let (status, resp_body) = http_call("POST / HTTP/1.1", body.as_bytes());
            assert!(
                status.contains("200"),
                "Unexpected HTTP status {} body={}",
                status,
                resp_body
            );
            serde_json::from_str(&resp_body).expect("valid JSON-RPC response")
        };

        // 2. Verify genesis state, atomic unit ("teqi"), and MAX_SUPPLY_EQI over live HTTP
        let (health_status, health_body) = http_call("GET /health HTTP/1.1", b"");
        assert!(health_status.contains("200"));
        let health_json: Value = serde_json::from_str(&health_body).unwrap();
        assert_eq!(health_json["status"], "ok");
        assert_eq!(health_json["network"], "equinox-testnet");
        assert_eq!(health_json["chain_id"], 9333);

        let chain_info = post_rpc(json!({"jsonrpc":"2.0","method":"eqx_getChainInfo","params":[],"id":1}));
        assert_eq!(chain_info["result"]["atomic_unit"], "teqi");
        assert_eq!(chain_info["result"]["eqi_per_eqx"], EQI_PER_EQX.to_string());
        assert_eq!(chain_info["result"]["max_supply_eqi"], MAX_SUPPLY_EQI.to_string());
        assert_eq!(chain_info["result"]["height"], 0);

        // 3. Faucet fund Alice (500,000,000 teqi = 5.0 tEQX) and sign valid tx to Bob with 10,000 teqi fee
        let alice_seed = SecretSeed::generate();
        let alice_h160 = hash160(&alice_seed.public_key_bytes());
        let alice_addr =
            encode_address_for_network(&alice_seed.public_key_bytes(), AddressNetwork::Testnet);

        let bob_seed = SecretSeed::generate();
        let bob_h160 = hash160(&bob_seed.public_key_bytes());
        let bob_addr =
            encode_address_for_network(&bob_seed.public_key_bytes(), AddressNetwork::Testnet);

        let faucet_res = post_rpc(json!({
            "jsonrpc": "2.0",
            "method": "eqx_faucet",
            "params": [&alice_addr, 500_000_000u64],
            "id": 2
        }));
        assert_eq!(faucet_res["result"]["ok"], true);

        let utxos = post_rpc(json!({
            "jsonrpc": "2.0",
            "method": "eqx_getAddressUtxos",
            "params": [&alice_addr],
            "id": 3
        }));
        let utxo_txid: [u8; 32] = from_hex(utxos["result"]["utxos"][0]["txid"].as_str().unwrap())
            .unwrap()
            .try_into()
            .unwrap();
        let utxo_vout = utxos["result"]["utxos"][0]["vout"].as_u64().unwrap() as u32;

        // Send 300,000,000 teqi to Bob + 199,990,000 teqi change to Alice -> 10,000 teqi fee
        let send_tx = SignedTransaction::sign_transfer(
            &alice_seed,
            9333,
            vec![OutPoint { txid: utxo_txid, vout: utxo_vout }],
            vec![
                TxOutput::p2pkh(300_000_000, bob_h160),
                TxOutput::p2pkh(199_990_000, alice_h160),
            ],
        )
        .unwrap();
        let tx_hex = to_hex(&send_tx.encode_bytes());

        let send_resp = post_rpc(json!({
            "jsonrpc": "2.0",
            "method": "eqx_sendRawTransaction",
            "params": [&tx_hex],
            "id": 4
        }));
        assert!(
            send_resp["result"]["txid"].is_string(),
            "Valid signed tx must enter mempool: {:?}",
            send_resp
        );
        assert_eq!(send_resp["result"]["atomic_unit"], "teqi");
        assert_eq!(send_resp["result"]["fee_eqi"], "10000");

        // 4. Mine/seal Block #1 and verify confirmed balances in eqi
        let sealed = crate::miner::seal_one_testnet_block(&node, &shutdown)
            .unwrap()
            .expect("seal block #1");
        assert_eq!(sealed.0.height, 1);

        let alice_bal = post_rpc(json!({"jsonrpc":"2.0","method":"eqx_getBalance","params":[&alice_addr],"id":5}));
        let bob_bal = post_rpc(json!({"jsonrpc":"2.0","method":"eqx_getBalance","params":[&bob_addr],"id":6}));
        assert_eq!(alice_bal["result"]["balance_eqi"], "199990000");
        assert_eq!(alice_bal["result"]["atomic_unit"], "teqi");
        assert_eq!(bob_bal["result"]["balance_eqi"], "300000000");
        assert_eq!(bob_bal["result"]["atomic_unit"], "teqi");

        // 5. Adversarial Double-Spend & Malformed/Smuggled HTTP+RPC Attacks against live server
        let double_spend_tx = SignedTransaction::sign_transfer(
            &alice_seed,
            9333,
            vec![OutPoint { txid: utxo_txid, vout: utxo_vout }],
            vec![TxOutput::p2pkh(400_000_000, bob_h160)],
        )
        .unwrap();
        let ds_hex = to_hex(&double_spend_tx.encode_bytes());
        let ds_resp = post_rpc(json!({
            "jsonrpc": "2.0",
            "method": "eqx_sendRawTransaction",
            "params": [&ds_hex],
            "id": 7
        }));
        assert!(
            ds_resp["error"].is_object(),
            "Double-spend of confirmed UTXO must be rejected: {:?}",
            ds_resp
        );

        let bad_hex_resp = post_rpc(json!({
            "jsonrpc": "2.0",
            "method": "eqx_sendRawTransaction",
            "params": ["deadbeefcafebabe"],
            "id": 8
        }));
        assert!(bad_hex_resp["error"].is_object());

        let (bad_json_status, bad_json_body) = http_call("POST / HTTP/1.1", b"{not-valid-json");
        assert!(bad_json_status.contains("200") || bad_json_status.contains("400"));
        let bad_json_val: Value = serde_json::from_str(&bad_json_body).unwrap();
        assert!(bad_json_val["error"].is_object());

        // HTTP Request Smuggling probe: duplicate conflicting Content-Length headers -> 400 Bad Request
        {
            let mut stream = TcpStream::connect(rpc_addr).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let smuggle_req = format!(
                "POST / HTTP/1.1\r\nHost: {}\r\nContent-Length: 2\r\nContent-Length: 4\r\nConnection: close\r\n\r\n{{}}",
                rpc_addr
            );
            stream.write_all(smuggle_req.as_bytes()).unwrap();
            let mut resp = String::new();
            stream.read_to_string(&mut resp).unwrap();
            assert!(resp.starts_with("HTTP/1.1 400"), "Smuggled request must get 400: {}", resp);
        }

        // Oversized Content-Length probe -> 413 Payload Too Large
        {
            let mut stream = TcpStream::connect(rpc_addr).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
            let big_req = format!(
                "POST / HTTP/1.1\r\nHost: {}\r\nContent-Length: 99999999\r\nConnection: close\r\n\r\n",
                rpc_addr
            );
            stream.write_all(big_req.as_bytes()).unwrap();
            let mut resp = String::new();
            stream.read_to_string(&mut resp).unwrap();
            assert!(resp.starts_with("HTTP/1.1 413"), "Oversized payload must get 413: {}", resp);
        }

        // 6. Clean shutdown + Restart from temp data dir -> verify balances and UTXOs match 100%
        shutdown.store(true, Ordering::Relaxed);
        thread::sleep(Duration::from_millis(80));
        drop(node);

        let restarted = NodeState::bootstrap(NetworkMode::Testnet, &wal, None)
            .expect("restart node from persisted WAL/blocks");
        assert_eq!(restarted.storage.tip_height(), 1);
        assert_eq!(restarted.balance_for_hash160(&alice_h160), 199_990_000);
        assert_eq!(restarted.balance_for_hash160(&bob_h160), 300_000_000);
        assert!(!restarted.utxos_for_hash160(&alice_h160).is_empty());
        assert!(!restarted.utxos_for_hash160(&bob_h160).is_empty());
        drop(restarted);

        // 7. Cleanup temporary data directory
        cleanup(&wal);
        assert!(!std::path::Path::new(&wal).exists());
    }

    #[test]
    fn test_issue_19_non_loopback_http_bind_origin_allowlist_and_bearer_auth() {
        use equinox_crypto::address::{encode_address_for_network, AddressNetwork};
        use equinox_crypto::signer::SecretSeed;

        let (node, bc, wal) = test_node("issue19_http_hardening");
        let shutdown = Arc::new(AtomicBool::new(false));

        // 1. Bind policy: non-loopback without Bearer token MUST fail; loopback allowed
        assert!(validate_bind_policy("127.0.0.1:18545", false).is_ok());
        assert!(validate_bind_policy("[::1]:18545", false).is_ok());
        assert!(validate_bind_policy("0.0.0.0:18545", false).is_err());
        assert!(validate_bind_policy("0.0.0.0:18545", true).is_ok());
        assert!(
            spawn_rpc_server("0.0.0.0:0", Arc::clone(&node), Arc::clone(&bc), Arc::clone(&shutdown))
                .is_err(),
            "Non-loopback RPC server without bearer token must refuse to start"
        );

        // 2. Origin allowlist checks
        assert!(is_origin_allowlisted("http://localhost:3000"));
        assert!(is_origin_allowlisted("http://127.0.0.1:8080"));
        assert!(is_origin_allowlisted("https://[::1]:8443"));
        assert!(is_origin_allowlisted("tauri://localhost"));
        assert!(!is_origin_allowlisted("null"));
        assert!(!is_origin_allowlisted("https://evil.example"));
        assert!(!is_origin_allowlisted("http://localhost.evil.com"));

        // 3. Configure non-loopback mode + Bearer token on node
        {
            let mut st = node.lock().unwrap();
            st.required_api_bearer_token = Some("issue19-secret-bearer".to_string());
            st.rpc_non_loopback_bound = true;
        }

        let seed = SecretSeed::generate();
        let addr = encode_address_for_network(&seed.public_key_bytes(), AddressNetwork::Testnet);
        {
            let mut st = node.lock().unwrap();
            st.credit_dex_token_balance("EQX", &addr, 1_000 * ATOMIC_UNITS_PER_EQX).unwrap();
            st.credit_dex_token_balance("USDT", &addr, 1_000 * ATOMIC_UNITS_PER_EQX).unwrap();
        }
        let expiry = crate::runtime::now_secs() + 600;
        let payload = crate::dex_hooks::TestnetDexEngine::defi_add_liquidity_payload(
            9333,
            "EQX_USDT",
            &addr,
            100 * ATOMIC_UNITS_PER_EQX,
            50 * ATOMIC_UNITS_PER_EQX,
            None,
            1,
            expiry,
        );
        let sig = seed.sign_domain(crate::dex_hooks::DOMAIN_DEFI_AUTH_V1, &payload);
        let body = json!({
            "jsonrpc": "2.0",
            "id": 77,
            "method": "eqx_addLiquidity",
            "params": {
                "pool_id": "EQX_USDT",
                "provider": addr,
                "amount_a_atomic": (100 * ATOMIC_UNITS_PER_EQX).to_string(),
                "amount_b_atomic": (50 * ATOMIC_UNITS_PER_EQX).to_string(),
                "nonce": 1,
                "expiry": expiry,
                "owner_pubkey": to_hex(&seed.public_key_bytes()),
                "owner_signature": to_hex(&sig)
            }
        })
        .to_string();

        // 4. Unauthorized non-loopback HTTP call (missing Authorization header) -> 401 Unauthorized
        let no_auth_head = format!(
            "POST / HTTP/1.1\r\nHost: 0.0.0.0:18545\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let (status_no_auth, _, _, resp_no_auth, _) =
            route_http_request_with_headers(&no_auth_head, body.as_bytes(), &node, &bc);
        assert_eq!(status_no_auth, "401 Unauthorized");
        assert!(resp_no_auth.contains("Unauthorized"));

        // 5. Wrong Bearer token -> 401 Unauthorized
        let bad_auth_head = format!(
            "POST / HTTP/1.1\r\nHost: 0.0.0.0:18545\r\nContent-Type: application/json\r\nAuthorization: Bearer wrong-token\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let (status_bad_auth, _, _, _, _) =
            route_http_request_with_headers(&bad_auth_head, body.as_bytes(), &node, &bc);
        assert_eq!(status_bad_auth, "401 Unauthorized");

        // 6. Disallowed cross-site Origin -> 403 Forbidden (even with valid Bearer token)
        let evil_origin_head = format!(
            "POST / HTTP/1.1\r\nHost: 0.0.0.0:18545\r\nOrigin: https://evil.example\r\nContent-Type: application/json\r\nAuthorization: Bearer issue19-secret-bearer\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let (status_evil, _, hdrs_evil, _, _) =
            route_http_request_with_headers(&evil_origin_head, body.as_bytes(), &node, &bc);
        assert_eq!(status_evil, "403 Forbidden");
        assert!(hdrs_evil.is_empty());

        // 7. text/plain CSRF bypass attempt -> 415 Unsupported Media Type
        let plain_head = format!(
            "POST / HTTP/1.1\r\nHost: 0.0.0.0:18545\r\nOrigin: http://localhost:3000\r\nContent-Type: text/plain\r\nAuthorization: Bearer issue19-secret-bearer\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let (status_plain, _, _, _, _) =
            route_http_request_with_headers(&plain_head, body.as_bytes(), &node, &bc);
        assert_eq!(status_plain, "415 Unsupported Media Type");

        // Ensure none of the rejected HTTP calls mutated LP shares
        assert!(
            node.lock().unwrap().dex.pools.get("EQX_USDT").unwrap().lp_balances.get(&addr).is_none(),
            "Rejected HTTP calls must not mutate DEX pool"
        );

        // 8. Valid non-loopback call with Bearer token + allowlisted Origin + application/json + signed DeFi payload -> 200 OK
        let valid_head = format!(
            "POST / HTTP/1.1\r\nHost: 0.0.0.0:18545\r\nOrigin: http://localhost:3000\r\nContent-Type: application/json\r\nAuthorization: Bearer issue19-secret-bearer\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let (status_ok, _, hdrs_ok, resp_ok, _) =
            route_http_request_with_headers(&valid_head, body.as_bytes(), &node, &bc);
        assert_eq!(status_ok, "200 OK");
        assert!(hdrs_ok.iter().any(|(k, v)| k == "Access-Control-Allow-Origin" && v == "http://localhost:3000"));
        let parsed_ok: Value = serde_json::from_str(&resp_ok).unwrap();
        assert_eq!(parsed_ok["result"]["ok"], true);

        cleanup(&wal);
    }

    #[test]
    fn test_read_only_utxo_root_and_consensus_params_exposed_in_health_and_blockheader() {
        let (node, bc, wal) = test_node("ro_consensus_params");
        let shutdown = std::sync::atomic::AtomicBool::new(false);
        let sealed = crate::miner::seal_one_testnet_block(&node, &shutdown)
            .unwrap()
            .unwrap();
        let expected_utxo_root = to_hex(&sealed.1.utxo_root);
        let expected_hash = sealed.0.hash_hex;

        // 1. /health exposes utxo_root, min_utxo_dust_eqi, script_versions
        let (st_h, _, _, body_h, _) = route_http_request_with_headers(
            "GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n",
            b"",
            &node,
            &bc,
        );
        assert_eq!(st_h, "200 OK");
        let h_json: Value = serde_json::from_str(&body_h).unwrap();
        assert_eq!(h_json["utxo_root"], expected_utxo_root);
        assert_eq!(
            h_json["min_utxo_dust_eqi"],
            equinox_consensus::MIN_UTXO_DUST_EQI as u64
        );
        assert_eq!(h_json["script_versions"], json!([1, 2]));

        // 2. getblockheader (by height & by hash) & eqx_getBlockByHeight & eqx_getChainInfo expose utxo_root + consensus params
        for req in [
            json!({"jsonrpc":"2.0","method":"getblockheader","params":[1],"id":1}),
            json!({"jsonrpc":"2.0","method":"eqx_getBlockHeader","params":[expected_hash],"id":2}),
            json!({"jsonrpc":"2.0","method":"eqx_getBlockByHeight","params":[1],"id":3}),
            json!({"jsonrpc":"2.0","method":"eqx_getChainInfo","params":[],"id":4}),
        ] {
            let body = req.to_string();
            let (_, resp_str, _) = route_http_request(
                "POST / HTTP/1.1\r\nHost: localhost\r\nContent-Type: application/json\r\n\r\n",
                body.as_bytes(),
                &node,
                &bc,
            );
            let resp: Value = serde_json::from_str(&resp_str).unwrap();
            assert_eq!(resp["result"]["utxo_root"], expected_utxo_root);
            assert_eq!(
                resp["result"]["min_utxo_dust_eqi"],
                equinox_consensus::MIN_UTXO_DUST_EQI as u64
            );
            assert_eq!(resp["result"]["script_versions"], json!([1, 2]));
        }

        cleanup(&wal);
    }
}
