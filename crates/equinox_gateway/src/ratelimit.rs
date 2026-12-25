#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

pub const DEFAULT_MAX_BODY_BYTES: usize = 2 * 1024 * 1024; // 2 MiB
pub const MAX_RPC_BATCH_SIZE: usize = 20;

#[derive(Debug, Clone)]
struct IpWindow {
    tokens_milli: u64,
    last_ms: u64,
}

/// Per-IP rate limiter (`RATE_LIMIT_PER_MIN`) + constant-time `GATEWAY_API_KEYS` verifier.
pub struct GatewaySecurityGuard {
    rate_limit_per_min: u64,
    max_tracked_ips: usize,
    windows: Mutex<HashMap<IpAddr, IpWindow>>,
    api_keys: Vec<String>,
}

impl GatewaySecurityGuard {
    pub fn new(rate_limit_per_min: u64, api_keys: Vec<String>) -> Self {
        Self {
            rate_limit_per_min: rate_limit_per_min.max(1),
            max_tracked_ips: 20_000,
            windows: Mutex::new(HashMap::new()),
            api_keys: api_keys
                .into_iter()
                .map(|k| k.trim().to_string())
                .filter(|k| !k.is_empty())
                .collect(),
        }
    }

    pub fn now_ms() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(0)
    }

    pub fn allow_request(&self, ip: IpAddr, now_ms: u64) -> bool {
        let capacity_milli = self.rate_limit_per_min.saturating_mul(1_000);
        let mut windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());

        if !windows.contains_key(&ip) && windows.len() >= self.max_tracked_ips {
            if let Some(oldest_ip) = windows
                .iter()
                .min_by_key(|(_, w)| w.last_ms)
                .map(|(k, _)| *k)
            {
                windows.remove(&oldest_ip);
            }
        }

        let win = windows.entry(ip).or_insert(IpWindow {
            tokens_milli: capacity_milli,
            last_ms: now_ms,
        });

        if now_ms > win.last_ms {
            let elapsed_ms = now_ms - win.last_ms;
            // Refill = (rate_limit_per_min * 1000 / 60_000) * elapsed_ms = rate_limit_per_min * elapsed_ms / 60
            let added = ((elapsed_ms as u128) * (self.rate_limit_per_min as u128) / 60) as u64;
            if added > 0 {
                win.tokens_milli = win
                    .tokens_milli
                    .saturating_add(added)
                    .min(capacity_milli);
                win.last_ms = now_ms;
            }
        }

        if win.tokens_milli < 1_000 {
            return false;
        }
        win.tokens_milli -= 1_000;
        true
    }

    /// If `GATEWAY_API_KEYS` is empty, public requests are permitted; otherwise a valid key is required.
    pub fn check_api_key(&self, provided: Option<&str>) -> bool {
        if self.api_keys.is_empty() {
            return true;
        }
        let Some(raw) = provided else {
            return false;
        };
        let clean = raw
            .trim()
            .strip_prefix("Bearer ")
            .or_else(|| raw.trim().strip_prefix("bearer "))
            .unwrap_or(raw.trim());

        let provided_digest: [u8; 32] = Sha256::digest(clean.as_bytes()).into();
        let mut matched = false;
        for key in &self.api_keys {
            let expected_digest: [u8; 32] = Sha256::digest(key.as_bytes()).into();
            if bool::from(expected_digest.ct_eq(&provided_digest)) {
                matched = true;
            }
        }
        matched
    }

    pub fn has_api_keys(&self) -> bool {
        !self.api_keys.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    #[test]
    fn test_rate_limit_per_min_and_api_keys() {
        let guard = GatewaySecurityGuard::new(3, vec!["key-alpha".to_string(), "key-beta".to_string()]);
        let ip = IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1));

        assert!(guard.allow_request(ip, 1_000));
        assert!(guard.allow_request(ip, 1_000));
        assert!(guard.allow_request(ip, 1_000));
        assert!(!guard.allow_request(ip, 1_000));
        // After 60 seconds, tokens refill
        assert!(guard.allow_request(ip, 61_000));

        assert!(!guard.check_api_key(None));
        assert!(!guard.check_api_key(Some("wrong")));
        assert!(guard.check_api_key(Some("key-alpha")));
        assert!(guard.check_api_key(Some("Bearer key-beta")));
    }
}
