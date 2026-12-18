#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::RwLock;

use serde_json::Value;

use crate::chains::ChainId;
use crate::ratelimit::GatewaySecurityGuard;

#[derive(Debug, Clone)]
struct CacheEntry {
    value: Value,
    expires_at_ms: u64,
    inserted_at_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CachePolicy {
    NoCache,
    ShortBalanceTtl,
    LongBlockTxTtl,
}

/// Smart bounded in-memory TTL cache for Read RPCs:
/// - Long TTL for immutable blocks & confirmed transactions
/// - 1-second TTL for balances & chain head summaries
pub struct SmartRpcCache {
    max_entries: usize,
    balance_ttl_ms: u64,
    block_tx_ttl_ms: u64,
    entries: RwLock<HashMap<String, CacheEntry>>,
    hits: AtomicU64,
    misses: AtomicU64,
}

impl SmartRpcCache {
    pub fn new(max_entries: usize, balance_ttl_ms: u64, block_tx_ttl_ms: u64) -> Self {
        Self {
            max_entries: max_entries.max(64),
            balance_ttl_ms: balance_ttl_ms.max(100),
            block_tx_ttl_ms: block_tx_ttl_ms.max(1_000),
            entries: RwLock::new(HashMap::new()),
            hits: AtomicU64::new(0),
            misses: AtomicU64::new(0),
        }
    }

    pub fn classify_method(method: &str) -> CachePolicy {
        match method {
            // Balance & fast-changing tip queries -> 1-second TTL
            "eqx_getBalance"
            | "eth_getBalance"
            | "getbalance"
            | "getBalance"
            | "eqx_getAddressUtxos"
            | "listunspent"
            | "eqx_getChainInfo"
            | "eqx_getMetrics"
            | "eqx_blockNumber"
            | "eth_blockNumber"
            | "getblockcount"
            | "getSlot" => CachePolicy::ShortBalanceTtl,

            // Historical blocks & TXs -> Long TTL
            "eqx_getBlockByHeight"
            | "eqx_getTransactionByHash"
            | "getblock"
            | "getblockhash"
            | "getrawtransaction"
            | "gettransaction"
            | "eth_getBlockByNumber"
            | "eth_getBlockByHash"
            | "eth_getTransactionByHash"
            | "eth_getTransactionReceipt"
            | "getTransaction"
            | "eth_chainId"
            | "eqx_chainId"
            | "net_version" => CachePolicy::LongBlockTxTtl,

            _ => CachePolicy::NoCache,
        }
    }

    pub fn make_key(chain: ChainId, method: &str, params: &Value) -> String {
        let p_bytes = serde_json::to_vec(params).unwrap_or_default();
        let p_hash = blake3::hash(&p_bytes).to_hex();
        format!("{}:{}:{}", chain.as_str(), method, p_hash)
    }

    pub async fn get(&self, key: &str) -> Option<Value> {
        let now_ms = GatewaySecurityGuard::now_ms();
        let guard = self.entries.read().await;
        if let Some(entry) = guard.get(key) {
            if now_ms < entry.expires_at_ms {
                self.hits.fetch_add(1, Ordering::Relaxed);
                return Some(entry.value.clone());
            }
        }
        self.misses.fetch_add(1, Ordering::Relaxed);
        None
    }

    pub async fn insert(&self, key: String, policy: CachePolicy, value: Value) {
        let ttl_ms = match policy {
            CachePolicy::NoCache => return,
            CachePolicy::ShortBalanceTtl => self.balance_ttl_ms,
            CachePolicy::LongBlockTxTtl => self.block_tx_ttl_ms,
        };
        let now_ms = GatewaySecurityGuard::now_ms();
        let mut guard = self.entries.write().await;

        if !guard.contains_key(&key) && guard.len() >= self.max_entries {
            // Remove expired entries first, then oldest if still full.
            guard.retain(|_, v| v.expires_at_ms > now_ms);
            if guard.len() >= self.max_entries {
                if let Some(oldest) = guard
                    .iter()
                    .min_by_key(|(_, v)| v.inserted_at_ms)
                    .map(|(k, _)| k.clone())
                {
                    guard.remove(&oldest);
                }
            }
        }

        guard.insert(
            key,
            CacheEntry {
                value,
                expires_at_ms: now_ms.saturating_add(ttl_ms),
                inserted_at_ms: now_ms,
            },
        );
    }

    pub async fn invalidate_prefix(&self, prefix: &str) {
        let mut guard = self.entries.write().await;
        guard.retain(|k, _| !k.starts_with(prefix));
    }

    pub fn stats(&self) -> (u64, u64) {
        (
            self.hits.load(Ordering::Relaxed),
            self.misses.load(Ordering::Relaxed),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[tokio::test]
    async fn test_smart_ttl_cache_policies_and_expiry() {
        let cache = SmartRpcCache::new(100, 150, 5_000);
        assert_eq!(
            SmartRpcCache::classify_method("eqx_getBalance"),
            CachePolicy::ShortBalanceTtl
        );
        assert_eq!(
            SmartRpcCache::classify_method("eqx_getTransactionByHash"),
            CachePolicy::LongBlockTxTtl
        );

        let key = SmartRpcCache::make_key(ChainId::Equinox, "eqx_getBalance", &json!(["teqx123"]));
        cache
            .insert(key.clone(), CachePolicy::ShortBalanceTtl, json!({"bal": 10}))
            .await;
        assert_eq!(cache.get(&key).await.unwrap()["bal"], 10);

        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        assert!(cache.get(&key).await.is_none());
    }
}
