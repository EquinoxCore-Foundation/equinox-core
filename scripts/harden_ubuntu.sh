#!/usr/bin/env bash
# Equinox Core Testnet v0.4 - Ubuntu 24.04 Defense-in-Depth Host Hardening Script
# Configures: 4 GB Swap, /opt/equinox/data, UFW firewall, fail2ban, unattended-upgrades.
# Run as root: sudo bash scripts/harden_ubuntu.sh

set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
    echo "ERROR: This script must be run as root (sudo bash scripts/harden_ubuntu.sh)" >&2
    exit 1
fi

export DEBIAN_FRONTEND=noninteractive

echo "=== [1/5] Updating package index and installing security packages ==="
apt-get update -y
apt-get install -y --no-install-recommends \
    ufw \
    fail2ban \
    unattended-upgrades \
    apt-listchanges \
    ca-certificates \
    curl

echo "=== [2/5] Configuring 4 GB Swapfile for 2 GB RAM server ==="
SWAP_FILE="/swapfile"
if swapon --show=NAME --noheadings | grep -q .; then
    echo "Swap is already active:"
    swapon --show
else
    if [[ ! -f "${SWAP_FILE}" ]]; then
        fallocate -l 4G "${SWAP_FILE}" || dd if=/dev/zero of="${SWAP_FILE}" bs=1M count=4096 status=progress
    fi
    chmod 600 "${SWAP_FILE}"
    mkswap "${SWAP_FILE}"
    swapon "${SWAP_FILE}"
fi

if ! grep -qF "${SWAP_FILE} " /etc/fstab; then
    echo "${SWAP_FILE} none swap sw 0 0" >> /etc/fstab
fi

cat <<'EOF' > /etc/sysctl.d/99-equinox-swap.conf
vm.swappiness=10
vm.vfs_cache_pressure=50
EOF
sysctl --system >/dev/null

echo "=== [3/5] Preparing persistent data directory /opt/equinox/data ==="
mkdir -p /opt/equinox/data
# UID/GID 10001 matches non-root 'equinox' user inside deploy/Dockerfile.node
chown -R 10001:10001 /opt/equinox/data
chmod 750 /opt/equinox/data

echo "=== [4/5] Configuring UFW Firewall (Allow 22, 80, 443, 19333; Block 18545) ==="
ufw --force reset
ufw default deny incoming
ufw default allow outgoing
ufw limit 22/tcp comment 'SSH rate-limited'
ufw allow 80/tcp comment 'Caddy ACME HTTP'
ufw allow 443/tcp comment 'Caddy HTTPS/WSS'
ufw allow 19333/tcp comment 'Equinox P2P Noise_XX'
ufw deny 18545/tcp comment 'Block direct external access to internal Node RPC'
ufw deny 8080/tcp comment 'Block direct external access to internal Gateway'
ufw --force enable
ufw status verbose

echo "=== [5/5] Configuring fail2ban (sshd) & automatic security updates ==="
cat <<'EOF' > /etc/fail2ban/jail.d/equinox-sshd.local
[DEFAULT]
bantime = 1h
findtime = 10m
maxretry = 5
banaction = ufw

[sshd]
enabled = true
port = ssh
backend = systemd
EOF

systemctl enable fail2ban
systemctl restart fail2ban

cat <<'EOF' > /etc/apt/apt.conf.d/20auto-upgrades
APT::Periodic::Update-Package-Lists "1";
APT::Periodic::Unattended-Upgrade "1";
APT::Periodic::AutocleanInterval "7";
EOF

dpkg-reconfigure -f noninteractive unattended-upgrades

echo "=== Hardening Complete ==="
echo "Next steps:"
echo "  1. Copy .env.example to .env (chmod 600 .env) and fill EQUINOX_DOMAIN, tokens, and ALERT_WEBHOOK_URL."
echo "  2. Deploy stack: docker compose -f docker-compose.gateway.yml up -d --build"
echo "  3. Install 5-minute health monitor cron:"
echo "     (crontab -l 2>/dev/null; echo '*/5 * * * * $(pwd)/scripts/health_alert.sh >> /var/log/equinox_health.log 2>&1') | crontab -"
