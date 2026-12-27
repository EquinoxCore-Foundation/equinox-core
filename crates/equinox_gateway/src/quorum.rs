#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures::future::join_all;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::RwLock;

use crate::cache::{CachePolicy, SmartRpcCache};
use crate::chains::ChainId;
use crate::config::{ChainPoolConfig, GatewayConfig, UpstreamNodeConfig};
use crate::ratelimit::GatewaySecurityGuard;

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait RpcTransport: Send + Sync {
    fn call<'a>(
        &'a self,
        node: &'a UpstreamNodeConfig,
        chain: ChainId,
        method: &'a str,
        params: &'a Value,
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Value, String>>;
}

pub struct ReqwestRpcTransport {
    client: reqwest::Client,
}

impl ReqwestRpcTransport {
    pub fn new() -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .pool_max_idle_per_host(16)
            .tcp_keepalive(Duration::from_secs(30))
            .user_agent("equinox-gateway/1.0")
            .build()
            .map_err(|e| format!("Failed to initialize rustls HTTP client: {e}"))?;
        Ok(Self { client })
    }
}

impl RpcTransport for ReqwestRpcTransport {
    fn call<'a>(
        &'a self,
        node: &'a UpstreamNodeConfig,
        _chain: ChainId,
        method: &'a str,
        params: &'a Value,
        timeout: Duration,
    ) -> BoxFuture<'a, Result<Value, String>> {
        Box::pin(async move {
            let payload = json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": method,
                "params": params
            });

            let mut req = self.client.post(&node.url).timeout(timeout).json(&payload);
            if let Some(token) = &node.auth_bearer {
                req = req.bearer_auth(token);
            }

            let resp = req
                .send()
                .await
                .map_err(|e| format!("upstream '{}' transport error: {e}", node.id))?;

            let status = resp.status();
            if !status.is_success() {
                return Err(format!("upstream '{}' HTTP status {}", node.id, status));
            }

            let body: Value = resp
                .json()
                .await
                .map_err(|e| format!("upstream '{}' invalid JSON: {e}", node.id))?;

            if let Some(err) = body.get("error").filter(|v| !v.is_null()) {
                return Err(format!("upstream '{}' RPC error: {}", node.id, err));
            }

            body.get("result")
                .cloned()
                .ok_or_else(|| format!("upstream '{}' missing JSON-RPC result field", node.id))
        })
    }
}

/// Deterministic zero-external-network simulator for `--demo-mode`.
pub struct DemoRpcTransport {
    start_instant: Instant,
}

impl DemoRpcTransport {
    pub fn new() -> Self {
        Self {
            start_instant: Instant::now(),
        }
    }

    fn simulated_height(&self, chain: ChainId) -> u64 {
        let elapsed_secs = self.start_instant.elapsed().as_secs();
        match chain {
            ChainId::Equinox => 1_480 + (elapsed_secs / 15),
            ChainId::Bitcoin => 875_210 + (elapsed_secs / 600),
            ChainId::Ethereum => 21_420_000 + (elapsed_secs / 12),
            ChainId::Solana => 305_110_000 + (elapsed_secs * 2),
            ChainId::Arbitrum => 284_900_000 + (elapsed_secs * 4),
        }
    }
}

impl Default for DemoRpcTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl RpcTransport for DemoRpcTransport {
    fn call<'a>(
        &'a self,
        _node: &'a UpstreamNodeConfig,
        chain: ChainId,
        method: &'a str,
        params: &'a Value,
        _timeout: Duration,
    ) -> BoxFuture<'a, Result<Value, String>> {
        Box::pin(async move {
            let h = self.simulated_height(chain);
            let tip_hash = format!(
                "0x{}",
                blake3::hash(format!("{}:{}", chain.as_str(), h).as_bytes()).to_hex()
            );
            let spec = chain.spec();
            let res = match (chain, method) {
                (ChainId::Equinox, "eqx_getChainInfo" | "eqx_getMetrics") => {
                    let demo_utxo_root = equinox_consensus::compute_utxo_root(
                        core::iter::empty::<([u8; 32], u32, &[u8])>(),
                    );
                    json!({
                        "network": "equinox-mainnet",
                        "chain_id": equinox_consensus::CHAIN_ID_MAINNET,
                        "symbol": "EQX",
                        "height": h,
                        "tip_height": h,
                        "tip_hash": tip_hash,
                        "utxo_root": hex::encode(demo_utxo_root),
                        "min_utxo_dust_eqi": equinox_consensus::MIN_UTXO_DUST_EQI as u64,
                        "script_versions": [
                            equinox_consensus::ScriptVersion::V1Ed25519.as_u8(),
                            equinox_consensus::ScriptVersion::V2HybridPq.as_u8()
                        ],
                        "finalized_height": h.saturating_sub(spec.required_confirmations),
                        "peers": 12,
                        "mode": "demo"
                    })
                }
                (ChainId::Equinox, "getblockheader" | "eqx_getBlockHeader" | "eqx_getBlockByHeight") => {
                    let target_h = params
                        .get(0)
                        .and_then(|v| v.as_u64())
                        .or_else(|| params.get("height").and_then(|v| v.as_u64()))
                        .unwrap_or(h);
                    let demo_utxo_root = equinox_consensus::compute_utxo_root(
                        core::iter::empty::<([u8; 32], u32, &[u8])>(),
                    );
                    let blk_hash = format!(
                        "0x{}",
                        blake3::hash(format!("equinox:{}", target_h).as_bytes()).to_hex()
                    );
                    json!({
                        "height": target_h,
                        "hash": blk_hash,
                        "utxo_root": hex::encode(demo_utxo_root),
                        "min_utxo_dust_eqi": equinox_consensus::MIN_UTXO_DUST_EQI as u64,
                        "script_versions": [
                            equinox_consensus::ScriptVersion::V1Ed25519.as_u8(),
                            equinox_consensus::ScriptVersion::V2HybridPq.as_u8()
                        ],
                        "tx_count": 1,
                        "demo": true
                    })
                }
                (ChainId::Equinox, "getblockcount" | "eqx_blockNumber" | "eth_blockNumber") => {
                    if method == "getblockcount" {
                        json!(h)
                    } else {
                        json!(format!("0x{:x}", h))
                    }
                }
                (ChainId::Equinox, "getblockhash") => json!(tip_hash),
                (ChainId::Equinox, "eqx_chainId" | "eth_chainId") => {
                    json!(format!("0x{:x}", equinox_consensus::CHAIN_ID_MAINNET))
                }
                (ChainId::Equinox, "eqx_getBalance") => {
                    let addr = params.get(0).and_then(|v| v.as_str()).unwrap_or("");
                    let unit = if addr.trim().starts_with("teqx") {
                        "teqi"
                    } else {
                        "eqi"
                    };
                    json!({
                        "address": addr,
                        "atomic_unit": unit,
                        "balance_atomic": "250000000000",
                        "balance_eqi": "250000000000",
                        "unconfirmed_incoming": "0",
                        "demo": true
                    })
                }
                (ChainId::Equinox, "eqx_getVaultStats") => {
                    json!({
                        "chain_id": equinox_consensus::CHAIN_ID_MAINNET,
                        "network": "equinox-mainnet",
                        "asset_symbol": "EQX",
                        "tvl_atomic": "10000000000000",
                        "total_shares_atomic": "10000000000000000000",
                        "nav_fp8": "100000000",
                        "rolling_24h_volume_atomic": "0",
                        "protocol_share_bps": 100,
                        "lp_share_bps": 9900,
                        "paused": false,
                        "demo": true
                    })
                }
                (ChainId::Equinox, "eqx_quoteVaultSwap") => {
                    let input_asset = params
                        .get("input_asset")
                        .and_then(|v| v.as_str())
                        .unwrap_or("EQX")
                        .to_ascii_uppercase();
                    let amount_in = params
                        .get("amount_in_atomic")
                        .and_then(|v| v.as_str())
                        .and_then(|s| s.parse::<u128>().ok())
                        .unwrap_or(100_000_000);
                    let fee = amount_in.saturating_mul(30) / 10_000;
                    let net_out = if input_asset == "EQX" {
                        amount_in.saturating_sub(fee) / 2
                    } else {
                        amount_in.saturating_sub(fee).saturating_mul(2)
                    };
                    json!({
                        "input_asset": input_asset,
                        "output_asset": if input_asset == "EQX" { "USDT" } else { "EQX" },
                        "amount_in_atomic": amount_in.to_string(),
                        "net_amount_out": net_out.to_string(),
                        "net_amount_out_atomic": net_out.to_string(),
                        "price_impact_bps": 10,
                        "total_swap_fee": fee.to_string(),
                        "total_swap_fee_atomic": fee.to_string(),
                        "fee_eqi": fee.to_string(),
                        "atomic_unit": "eqi",
                        "protocol_share_bps": 100,
                        "lp_share_bps": 9900,
                        "demo": true
                    })
                }
                (ChainId::Bitcoin, "getblockcount") => json!(h),
                (ChainId::Bitcoin, "getblockhash") => json!(tip_hash),
                (ChainId::Bitcoin, "getblockchaininfo") => json!({
                    "chain": "main",
                    "blocks": h,
                    "headers": h,
                    "bestblockhash": tip_hash
                }),
                (ChainId::Ethereum | ChainId::Arbitrum, "eth_blockNumber") => {
                    json!(format!("0x{:x}", h))
                }
                (ChainId::Ethereum | ChainId::Arbitrum, "eth_getBlockByNumber") => json!({
                    "number": format!("0x{:x}", h),
                    "hash": tip_hash
                }),
                (ChainId::Ethereum, "eth_chainId") => json!("0x1"),
                (ChainId::Arbitrum, "eth_chainId") => json!("0xa4b1"),
                (ChainId::Ethereum | ChainId::Arbitrum, "eth_getBalance") => {
                    json!("0x1bc16d674ec80000")
                }
                (ChainId::Solana, "getSlot" | "getBlockHeight") => json!(h),
                (ChainId::Solana, "getLatestBlockhash") => {
                    json!({ "context": { "slot": h }, "value": { "blockhash": tip_hash } })
                }
                (ChainId::Solana, "getBalance") => {
                    json!({ "context": { "slot": h }, "value": 5_000_000_000u64 })
                }
                (
                    _,
                    "sendrawtransaction"
                    | "eth_sendRawTransaction"
                    | "eqx_sendRawTransaction"
                    | "sendTransaction",
                ) => {
                    let raw = params.get(0).and_then(|v| v.as_str()).unwrap_or("0x");
                    let digest = blake3::hash(raw.as_bytes()).to_hex().to_string();
                    json!(format!("0x{digest}"))
                }
                _ => json!({
                    "chain": chain.as_str(),
                    "method": method,
                    "height": h,
                    "tip_hash": tip_hash,
                    "demo": true
                }),
            };
            Ok(res)
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CircuitState {
    Closed,
    Open,
    HalfOpen,
}

#[derive(Debug, Clone, Serialize)]
pub struct NodeHealthSnapshot {
    pub id: String,
    pub url: String,
    pub weight: u32,
    pub circuit_state: CircuitState,
    pub quarantined: bool,
    pub quarantine_reason: Option<String>,
    pub healthy: bool,
    pub ewma_latency_ms: u64,
    pub last_tip_height: u64,
    pub last_tip_hash: Option<String>,
    pub consecutive_failures: u32,
    pub total_requests: u64,
    pub total_errors: u64,
    pub divergence_count: u64,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChainHealthSnapshot {
    pub chain: ChainId,
    pub display_name: &'static str,
    pub symbol: &'static str,
    pub quorum_threshold: usize,
    pub consensus_tip_height: u64,
    pub consensus_tip_hash: Option<String>,
    pub consensus_utxo_root: Option<String>,
    pub finalized_height: u64,
    pub healthy_nodes: usize,
    pub quarantined_nodes: usize,
    pub total_nodes: usize,
    pub quorum_available: bool,
    pub nodes: Vec<NodeHealthSnapshot>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuorumMode {
    StrictRead,
    BestEffortRead,
}

#[derive(Debug, Clone, Serialize)]
pub struct QuorumAttestation {
    pub chain: ChainId,
    pub quorum_met: bool,
    pub degraded: bool,
    pub cache_hit: bool,
    pub agreed_nodes: usize,
    pub agreed_weight: u32,
    pub required_quorum: usize,
    pub total_queried: usize,
    pub consensus_digest: String,
    pub divergent_nodes: Vec<String>,
    pub failed_nodes: Vec<String>,
    pub latency_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct QuorumRpcOutcome {
    pub result: Value,
    pub attestation: QuorumAttestation,
}

#[derive(Debug, Clone, Serialize)]
pub struct WriteRelayOutcome {
    pub primary_node_id: String,
    pub primary_url: String,
    pub result: Value,
    pub fanout_targets: usize,
    pub latency_ms: u64,
}

#[derive(Debug, Clone)]
struct NodeRuntime {
    config: UpstreamNodeConfig,
    circuit_state: CircuitState,
    open_until_ms: u64,
    quarantined_until_ms: u64,
    quarantine_reason: Option<String>,
    consecutive_failures: u32,
    total_requests: u64,
    total_errors: u64,
    divergence_count: u64,
    ewma_latency_ms: u64,
    last_tip_height: u64,
    last_tip_hash: Option<String>,
    last_error: Option<String>,
}

impl NodeRuntime {
    fn new(config: UpstreamNodeConfig) -> Self {
        Self {
            config,
            circuit_state: CircuitState::Closed,
            open_until_ms: 0,
            quarantined_until_ms: 0,
            quarantine_reason: None,
            consecutive_failures: 0,
            total_requests: 0,
            total_errors: 0,
            divergence_count: 0,
            ewma_latency_ms: 0,
            last_tip_height: 0,
            last_tip_hash: None,
            last_error: None,
        }
    }

    fn is_circuit_callable(&mut self, now_ms: u64) -> bool {
        match self.circuit_state {
            CircuitState::Closed | CircuitState::HalfOpen => true,
            CircuitState::Open => {
                if now_ms >= self.open_until_ms {
                    self.circuit_state = CircuitState::HalfOpen;
                    true
                } else {
                    false
                }
            }
        }
    }

    fn is_quarantined(&mut self, now_ms: u64) -> bool {
        if self.quarantined_until_ms == 0 {
            return false;
        }
        if now_ms >= self.quarantined_until_ms {
            self.quarantined_until_ms = 0;
            self.quarantine_reason = None;
            false
        } else {
            true
        }
    }

    fn is_routable(&mut self, now_ms: u64) -> bool {
        self.is_circuit_callable(now_ms) && !self.is_quarantined(now_ms)
    }

    fn record_success(&mut self, latency_ms: u64) {
        self.total_requests = self.total_requests.saturating_add(1);
        self.consecutive_failures = 0;
        self.circuit_state = CircuitState::Closed;
        self.last_error = None;
        self.ewma_latency_ms = if self.ewma_latency_ms == 0 {
            latency_ms.max(1)
        } else {
            (self.ewma_latency_ms * 3 + latency_ms.max(1)) / 4
        };
    }

    fn record_failure(&mut self, err: String, pool: &ChainPoolConfig, now_ms: u64) {
        self.total_requests = self.total_requests.saturating_add(1);
        self.total_errors = self.total_errors.saturating_add(1);
        self.consecutive_failures = self.consecutive_failures.saturating_add(1);
        self.last_error = Some(err);

        if self.consecutive_failures >= pool.circuit_breaker_failures.max(1)
            || self.circuit_state == CircuitState::HalfOpen
        {
            self.circuit_state = CircuitState::Open;
            self.open_until_ms = now_ms.saturating_add(pool.circuit_cooldown_ms);
        }
    }

    fn quarantine(&mut self, reason: String, cooldown_ms: u64, now_ms: u64) {
        self.quarantined_until_ms = now_ms.saturating_add(cooldown_ms);
        self.quarantine_reason = Some(reason);
        self.divergence_count = self.divergence_count.saturating_add(1);
    }

    fn clear_quarantine(&mut self) {
        self.quarantined_until_ms = 0;
        self.quarantine_reason = None;
    }

    fn snapshot(&self, now_ms: u64) -> NodeHealthSnapshot {
        let quarantined = self.quarantined_until_ms > now_ms;
        NodeHealthSnapshot {
            id: self.config.id.clone(),
            url: self.config.url.clone(),
            weight: self.config.weight,
            circuit_state: self.circuit_state,
            quarantined,
            quarantine_reason: if quarantined {
                self.quarantine_reason.clone()
            } else {
                None
            },
            healthy: self.circuit_state != CircuitState::Open && !quarantined,
            ewma_latency_ms: self.ewma_latency_ms,
            last_tip_height: self.last_tip_height,
            last_tip_hash: self.last_tip_hash.clone(),
            consecutive_failures: self.consecutive_failures,
            total_requests: self.total_requests,
            total_errors: self.total_errors,
            divergence_count: self.divergence_count,
            last_error: self.last_error.clone(),
        }
    }
}

struct ChainPoolRuntime {
    config: ChainPoolConfig,
    nodes: Vec<NodeRuntime>,
    consensus_tip_height: u64,
    consensus_tip_hash: Option<String>,
    consensus_utxo_root: Option<String>,
}

pub struct QuorumRpcEngine {
    transport: Arc<dyn RpcTransport>,
    pools: RwLock<BTreeMap<ChainId, ChainPoolRuntime>>,
    cache: Arc<SmartRpcCache>,
    primary_sealer_url: Option<String>,
    async_fanout_count: AtomicU64,
}

impl QuorumRpcEngine {
    pub fn from_config(config: &GatewayConfig) -> Result<Self, String> {
        let transport: Arc<dyn RpcTransport> = if config.demo_mode {
            Arc::new(DemoRpcTransport::new())
        } else {
            Arc::new(ReqwestRpcTransport::new()?)
        };
        Ok(Self::with_transport(config, transport))
    }

    pub fn with_transport(config: &GatewayConfig, transport: Arc<dyn RpcTransport>) -> Self {
        let mut pools = BTreeMap::new();
        for (&chain, pool_cfg) in &config.chains {
            let nodes = pool_cfg
                .nodes
                .iter()
                .cloned()
                .map(NodeRuntime::new)
                .collect();
            pools.insert(
                chain,
                ChainPoolRuntime {
                    config: pool_cfg.clone(),
                    nodes,
                    consensus_tip_height: 0,
                    consensus_tip_hash: None,
                    consensus_utxo_root: None,
                },
            );
        }
        Self {
            transport,
            pools: RwLock::new(pools),
            cache: Arc::new(SmartRpcCache::new(
                config.max_cache_entries,
                config.balance_cache_ttl_ms,
                config.block_tx_cache_ttl_ms,
            )),
            primary_sealer_url: config.primary_sealer_url.clone(),
            async_fanout_count: AtomicU64::new(0),
        }
    }

    pub fn cache(&self) -> &SmartRpcCache {
        &self.cache
    }

    pub fn async_fanout_count(&self) -> u64 {
        self.async_fanout_count.load(Ordering::Relaxed)
    }

    /// Executes a Read RPC with Smart TTL Cache + Multi-Node Quorum Verification (excluding quarantined/broken nodes).
    pub async fn execute_quorum_rpc(
        &self,
        chain: ChainId,
        method: &str,
        params: &Value,
        mode: QuorumMode,
    ) -> Result<QuorumRpcOutcome, String> {
        let started = Instant::now();
        let policy = SmartRpcCache::classify_method(method);
        let cache_key = SmartRpcCache::make_key(chain, method, params);

        if policy != CachePolicy::NoCache {
            if let Some(cached) = self.cache.get(&cache_key).await {
                let digest = canonical_json_blake3(&cached);
                return Ok(QuorumRpcOutcome {
                    result: cached,
                    attestation: QuorumAttestation {
                        chain,
                        quorum_met: true,
                        degraded: false,
                        cache_hit: true,
                        agreed_nodes: 0,
                        agreed_weight: 0,
                        required_quorum: 0,
                        total_queried: 0,
                        consensus_digest: digest,
                        divergent_nodes: Vec::new(),
                        failed_nodes: Vec::new(),
                        latency_ms: started.elapsed().as_millis() as u64,
                    },
                });
            }
        }

        let now_ms = GatewaySecurityGuard::now_ms();
        let (pool_cfg, candidate_nodes) = {
            let mut guard = self.pools.write().await;
            let pool = guard
                .get_mut(&chain)
                .ok_or_else(|| format!("Chain '{}' is not configured", chain.as_str()))?;

            let mut candidates: Vec<(usize, UpstreamNodeConfig)> = pool
                .nodes
                .iter_mut()
                .enumerate()
                .filter_map(|(idx, n)| {
                    if n.is_routable(now_ms) {
                        Some((idx, n.config.clone()))
                    } else {
                        None
                    }
                })
                .collect();

            // Fallback: if all nodes are quarantined/open, try non-open nodes first, then node 0.
            if candidates.is_empty() {
                candidates = pool
                    .nodes
                    .iter_mut()
                    .enumerate()
                    .filter_map(|(idx, n)| {
                        if n.is_circuit_callable(now_ms) {
                            Some((idx, n.config.clone()))
                        } else {
                            None
                        }
                    })
                    .collect();
            }
            if candidates.is_empty() && !pool.nodes.is_empty() {
                candidates.push((0, pool.nodes[0].config.clone()));
            }
            (pool.config.clone(), candidates)
        };

        if candidate_nodes.is_empty() {
            return Err(format!(
                "No upstream RPC nodes configured for chain '{}'",
                chain.as_str()
            ));
        }

        let timeout = Duration::from_millis(pool_cfg.request_timeout_ms.max(250));
        let transport = Arc::clone(&self.transport);

        let futures = candidate_nodes.iter().map(|(idx, node_cfg)| {
            let transport = Arc::clone(&transport);
            let node_clone = node_cfg.clone();
            async move {
                let t0 = Instant::now();
                let res = transport
                    .call(&node_clone, chain, method, params, timeout)
                    .await;
                let elapsed = t0.elapsed().as_millis() as u64;
                (*idx, node_clone, elapsed, res)
            }
        });

        let outcomes = join_all(futures).await;
        let total_queried = outcomes.len();

        let mut failed_nodes = Vec::new();
        let mut successes: Vec<(usize, String, u32, String, Value)> = Vec::new();

        {
            let mut guard = self.pools.write().await;
            let pool = guard.get_mut(&chain).unwrap();
            let finish_ms = GatewaySecurityGuard::now_ms();

            for (idx, node_cfg, elapsed_ms, res) in outcomes {
                match res {
                    Ok(val) => {
                        if let Some(n) = pool.nodes.get_mut(idx) {
                            n.record_success(elapsed_ms);
                        }
                        let digest = canonical_json_blake3(&val);
                        successes.push((idx, node_cfg.id, node_cfg.weight, digest, val));
                    }
                    Err(e) => {
                        if let Some(n) = pool.nodes.get_mut(idx) {
                            n.record_failure(e.clone(), &pool_cfg, finish_ms);
                        }
                        failed_nodes.push(format!("{}: {}", node_cfg.id, e));
                    }
                }
            }
        }

        if successes.is_empty() {
            return Err(format!(
                "All {} upstream nodes failed for '{}' ({}): {}",
                total_queried,
                chain.as_str(),
                method,
                failed_nodes.join("; ")
            ));
        }

        struct DigestBucket {
            count: usize,
            weight: u32,
            node_indices: Vec<usize>,
            node_ids: Vec<String>,
            sample: Value,
        }

        let mut buckets: HashMap<String, DigestBucket> = HashMap::new();
        for (idx, node_id, weight, digest, val) in successes {
            let entry = buckets.entry(digest).or_insert_with(|| DigestBucket {
                count: 0,
                weight: 0,
                node_indices: Vec::new(),
                node_ids: Vec::new(),
                sample: val,
            });
            entry.count += 1;
            entry.weight = entry.weight.saturating_add(weight);
            entry.node_indices.push(idx);
            entry.node_ids.push(node_id);
        }

        let (winning_digest, winner) = buckets
            .iter()
            .max_by(|(d_a, a), (d_b, b)| {
                a.count
                    .cmp(&b.count)
                    .then_with(|| a.weight.cmp(&b.weight))
                    .then_with(|| d_a.cmp(d_b))
            })
            .map(|(d, b)| (d.clone(), b))
            .unwrap();

        let mut divergent_nodes = Vec::new();
        let mut divergent_indices = Vec::new();
        for (d, bucket) in &buckets {
            if d != &winning_digest {
                divergent_nodes.extend(bucket.node_ids.iter().cloned());
                divergent_indices.extend(bucket.node_indices.iter().copied());
            }
        }

        if !divergent_indices.is_empty() {
            let mut guard = self.pools.write().await;
            if let Some(pool) = guard.get_mut(&chain) {
                for idx in divergent_indices {
                    if let Some(n) = pool.nodes.get_mut(idx) {
                        n.divergence_count = n.divergence_count.saturating_add(1);
                    }
                }
            }
        }

        let required_quorum = pool_cfg.quorum_threshold.max(1).min(total_queried);
        let quorum_met = winner.count >= required_quorum;

        if mode == QuorumMode::StrictRead && !quorum_met {
            return Err(format!(
                "Quorum not reached for '{}' ({}): agreed={}/{}, divergent={:?}, failed={:?}",
                chain.as_str(),
                method,
                winner.count,
                required_quorum,
                divergent_nodes,
                failed_nodes
            ));
        }

        let result_val = winner.sample.clone();
        if policy != CachePolicy::NoCache && (quorum_met || mode == QuorumMode::BestEffortRead) {
            self.cache.insert(cache_key, policy, result_val.clone()).await;
        }

        Ok(QuorumRpcOutcome {
            result: result_val,
            attestation: QuorumAttestation {
                chain,
                quorum_met,
                degraded: !quorum_met || !divergent_nodes.is_empty() || !failed_nodes.is_empty(),
                cache_hit: false,
                agreed_nodes: winner.count,
                agreed_weight: winner.weight,
                required_quorum,
                total_queried,
                consensus_digest: winning_digest,
                divergent_nodes,
                failed_nodes,
                latency_ms: started.elapsed().as_millis() as u64,
            },
        })
    }

    /// Write RPC handler: routes synchronously to `PRIMARY_SEALER_URL` (or primary healthy node)
    /// and asynchronously fans out the relay to all remaining healthy non-quarantined nodes.
    pub async fn execute_write_rpc(
        &self,
        chain: ChainId,
        method: &str,
        params: &Value,
    ) -> Result<WriteRelayOutcome, String> {
        let started = Instant::now();
        let now_ms = GatewaySecurityGuard::now_ms();

        let (pool_cfg, ordered_nodes) = {
            let mut guard = self.pools.write().await;
            let pool = guard
                .get_mut(&chain)
                .ok_or_else(|| format!("Chain '{}' is not configured", chain.as_str()))?;

            let mut routable: Vec<(usize, UpstreamNodeConfig)> = pool
                .nodes
                .iter_mut()
                .enumerate()
                .filter_map(|(idx, n)| {
                    if n.is_routable(now_ms) {
                        Some((idx, n.config.clone()))
                    } else {
                        None
                    }
                })
                .collect();

            if routable.is_empty() {
                routable = pool
                    .nodes
                    .iter_mut()
                    .enumerate()
                    .filter_map(|(idx, n)| {
                        if n.is_circuit_callable(now_ms) {
                            Some((idx, n.config.clone()))
                        } else {
                            None
                        }
                    })
                    .collect();
            }

            if routable.is_empty() && !pool.nodes.is_empty() {
                routable.push((0, pool.nodes[0].config.clone()));
            }

            // Put PRIMARY_SEALER_URL first if configured and matching (or inject synthetic primary node).
            if let Some(sealer_url) = &self.primary_sealer_url {
                if chain == ChainId::Equinox {
                    if let Some(pos) = routable
                        .iter()
                        .position(|(_, n)| n.url.trim_end_matches('/') == sealer_url.trim_end_matches('/'))
                    {
                        let primary = routable.remove(pos);
                        routable.insert(0, primary);
                    } else {
                        routable.insert(
                            0,
                            (
                                usize::MAX,
                                UpstreamNodeConfig {
                                    id: "primary-sealer".to_string(),
                                    url: sealer_url.clone(),
                                    weight: 10,
                                    auth_bearer: None,
                                },
                            ),
                        );
                    }
                }
            }

            (pool.config.clone(), routable)
        };

        if ordered_nodes.is_empty() {
            return Err(format!("No nodes available for write on '{}'", chain.as_str()));
        }

        let timeout = Duration::from_millis(pool_cfg.request_timeout_ms.max(250));
        let mut iter = ordered_nodes.into_iter();
        let mut primary_res: Option<(UpstreamNodeConfig, Result<Value, String>)> = None;
        let mut remaining = Vec::new();

        // Try primary node first; auto-failover to next healthy node if primary fails!
        while let Some((idx, node)) = iter.next() {
            let t0 = Instant::now();
            let res = self
                .transport
                .call(&node, chain, method, params, timeout)
                .await;
            let elapsed = t0.elapsed().as_millis() as u64;
            let finish_ms = GatewaySecurityGuard::now_ms();

            if idx != usize::MAX {
                let mut guard = self.pools.write().await;
                if let Some(pool) = guard.get_mut(&chain) {
                    if let Some(n) = pool.nodes.get_mut(idx) {
                        match &res {
                            Ok(_) => n.record_success(elapsed),
                            Err(e) => n.record_failure(e.clone(), &pool_cfg, finish_ms),
                        }
                    }
                }
            }

            if res.is_ok() {
                primary_res = Some((node, res));
                remaining.extend(iter);
                break;
            } else {
                primary_res = Some((node, res));
            }
        }

        let (primary_node, res) = primary_res.unwrap();
        let result_val = res?;

        // Invalidate short-lived balance/tip cache for this chain immediately.
        self.cache
            .invalidate_prefix(&format!("{}:", chain.as_str()))
            .await;

        let fanout_targets = remaining.len();
        if fanout_targets > 0 {
            let transport = Arc::clone(&self.transport);
            let method_owned = method.to_string();
            let params_owned = params.clone();
            self.async_fanout_count
                .fetch_add(fanout_targets as u64, Ordering::Relaxed);

            tokio::spawn(async move {
                let futs = remaining.into_iter().map(|(_, node)| {
                    let transport = Arc::clone(&transport);
                    let m = method_owned.clone();
                    let p = params_owned.clone();
                    async move {
                        let _ = transport.call(&node, chain, &m, &p, timeout).await;
                    }
                });
                join_all(futs).await;
            });
        }

        Ok(WriteRelayOutcome {
            primary_node_id: primary_node.id,
            primary_url: primary_node.url,
            result: result_val,
            fanout_targets,
            latency_ms: started.elapsed().as_millis() as u64,
        })
    }

    /// Probes every upstream node for height (`getblockcount`), tip hash, and latency,
    /// then runs the Anti-Fork Shield to quarantine lagging or forked nodes.
    pub async fn probe_all_chains(&self) -> Vec<ChainHealthSnapshot> {
        let chains: Vec<ChainId> = {
            let guard = self.pools.read().await;
            guard.keys().copied().collect()
        };

        let probe_futures = chains.into_iter().map(|chain| async move {
            self.probe_chain(chain).await;
        });
        join_all(probe_futures).await;

        self.snapshot_all().await
    }

    async fn probe_chain(&self, chain: ChainId) {
        let (pool_cfg, nodes_to_probe) = {
            let mut guard = self.pools.write().await;
            let Some(pool) = guard.get_mut(&chain) else {
                return;
            };
            let now_ms = GatewaySecurityGuard::now_ms();
            let list: Vec<(usize, UpstreamNodeConfig)> = pool
                .nodes
                .iter_mut()
                .enumerate()
                .filter_map(|(idx, n)| {
                    if n.is_circuit_callable(now_ms) {
                        Some((idx, n.config.clone()))
                    } else {
                        None
                    }
                })
                .collect();
            (pool.config.clone(), list)
        };

        if nodes_to_probe.is_empty() {
            return;
        }

        let timeout = Duration::from_millis(pool_cfg.request_timeout_ms.max(250));
        let transport = Arc::clone(&self.transport);

        let futures = nodes_to_probe.into_iter().map(|(idx, node_cfg)| {
            let transport = Arc::clone(&transport);
            async move {
                let t0 = Instant::now();
                let res = probe_node_height_hash_and_utxo_root(
                    &*transport,
                    &node_cfg,
                    chain,
                    timeout,
                )
                .await;
                let elapsed = t0.elapsed().as_millis() as u64;
                (idx, elapsed, res)
            }
        });

        let results = join_all(futures).await;
        let finish_ms = GatewaySecurityGuard::now_ms();

        let mut guard = self.pools.write().await;
        let Some(pool) = guard.get_mut(&chain) else {
            return;
        };

        let mut live_tips: Vec<(usize, u64, Option<String>, Option<String>)> = Vec::new();
        for (idx, elapsed_ms, res) in results {
            match res {
                Ok((h, maybe_hash, maybe_utxo_root)) => {
                    if let Some(n) = pool.nodes.get_mut(idx) {
                        n.record_success(elapsed_ms);
                        n.last_tip_height = h;
                        n.last_tip_hash = maybe_hash.clone();
                    }
                    live_tips.push((idx, h, maybe_hash, maybe_utxo_root));
                }
                Err(e) => {
                    if let Some(n) = pool.nodes.get_mut(idx) {
                        n.record_failure(e, &pool_cfg, finish_ms);
                    }
                }
            }
        }

        if live_tips.is_empty() {
            return;
        }

        // Determine highest valid chain with Quorum agreement, or highest tip if ties.
        let mut height_counts: HashMap<u64, usize> = HashMap::new();
        for (_, h, _, _) in &live_tips {
            *height_counts.entry(*h).or_insert(0) += 1;
        }

        // Prefer highest height that has >= quorum_threshold nodes, else highest majority/max height.
        let required = pool_cfg.quorum_threshold.max(1).min(live_tips.len());
        let consensus_height = height_counts
            .iter()
            .filter(|(_, &cnt)| cnt >= required)
            .map(|(&h, _)| h)
            .max()
            .unwrap_or_else(|| {
                live_tips
                    .iter()
                    .max_by_key(|(_, h, _, _)| (height_counts.get(h).copied().unwrap_or(0), *h))
                    .map(|(_, h, _, _)| *h)
                    .unwrap_or(0)
            });

        // Majority tip hash among nodes at consensus_height.
        let mut hash_counts: HashMap<String, usize> = HashMap::new();
        let mut utxo_root_counts: HashMap<String, usize> = HashMap::new();
        for (_, h, maybe_hash, maybe_utxo_root) in &live_tips {
            if *h == consensus_height {
                if let Some(hh) = maybe_hash {
                    *hash_counts.entry(hh.clone()).or_insert(0) += 1;
                }
                if let Some(ur) = maybe_utxo_root {
                    *utxo_root_counts.entry(ur.clone()).or_insert(0) += 1;
                }
            }
        }
        let consensus_hash = hash_counts
            .into_iter()
            .max_by(|(h1, c1), (h2, c2)| c1.cmp(c2).then_with(|| h1.cmp(h2)))
            .map(|(h, _)| h);
        let consensus_utxo_root = utxo_root_counts
            .into_iter()
            .max_by(|(u1, c1), (u2, c2)| c1.cmp(c2).then_with(|| u1.cmp(u2)))
            .map(|(u, _)| u);

        pool.consensus_tip_height = consensus_height;
        pool.consensus_tip_hash = consensus_hash.clone();
        pool.consensus_utxo_root = consensus_utxo_root;

        // Anti-Fork Shield: Quarantine lagging or forked nodes!
        for (idx, h, maybe_hash, _) in live_tips {
            let Some(n) = pool.nodes.get_mut(idx) else {
                continue;
            };
            if h < consensus_height {
                n.quarantine(
                    format!(
                        "lagging_chain: height {} < consensus {}",
                        h, consensus_height
                    ),
                    pool_cfg.quarantine_cooldown_ms,
                    finish_ms,
                );
            } else if let (Some(expected_hash), Some(node_hash)) = (&consensus_hash, &maybe_hash) {
                if node_hash != expected_hash {
                    n.quarantine(
                        format!(
                            "fork_detected: tip_hash {} != quorum {}",
                            node_hash, expected_hash
                        ),
                        pool_cfg.quarantine_cooldown_ms,
                        finish_ms,
                    );
                } else {
                    n.clear_quarantine();
                }
            } else {
                n.clear_quarantine();
            }
        }
    }

    pub async fn snapshot_all(&self) -> Vec<ChainHealthSnapshot> {
        let now_ms = GatewaySecurityGuard::now_ms();
        let guard = self.pools.read().await;
        guard
            .iter()
            .map(|(&chain, pool)| {
                let spec = chain.spec();
                let nodes: Vec<NodeHealthSnapshot> =
                    pool.nodes.iter().map(|n| n.snapshot(now_ms)).collect();
                let healthy_nodes = nodes.iter().filter(|n| n.healthy).count();
                let quarantined_nodes = nodes.iter().filter(|n| n.quarantined).count();
                let total_nodes = nodes.len();
                let required = pool.config.quorum_threshold.min(total_nodes.max(1));
                ChainHealthSnapshot {
                    chain,
                    display_name: spec.display_name,
                    symbol: spec.symbol,
                    quorum_threshold: pool.config.quorum_threshold,
                    consensus_tip_height: pool.consensus_tip_height,
                    consensus_tip_hash: pool.consensus_tip_hash.clone(),
                    consensus_utxo_root: pool.consensus_utxo_root.clone(),
                    finalized_height: pool
                        .consensus_tip_height
                        .saturating_sub(spec.required_confirmations),
                    healthy_nodes,
                    quarantined_nodes,
                    total_nodes,
                    quorum_available: healthy_nodes >= required && total_nodes > 0,
                    nodes,
                }
            })
            .collect()
    }
}

async fn probe_node_height_hash_and_utxo_root(
    transport: &dyn RpcTransport,
    node: &UpstreamNodeConfig,
    chain: ChainId,
    timeout: Duration,
) -> Result<(u64, Option<String>, Option<String>), String> {
    match chain {
        ChainId::Equinox => {
            // Try eqx_getChainInfo first (contains height, tip_hash, and utxo_root); fallback to getblockcount.
            if let Ok(info) = transport
                .call(node, chain, "eqx_getChainInfo", &json!([]), timeout)
                .await
            {
                if let Some(h) = parse_chain_height(chain, &info) {
                    let hash = info
                        .get("tip_hash")
                        .and_then(|v| v.as_str())
                        .map(String::from);
                    let utxo_root = info
                        .get("utxo_root")
                        .and_then(|v| v.as_str())
                        .map(String::from);
                    return Ok((h, hash, utxo_root));
                }
            }
            let cnt_val = transport
                .call(node, chain, "getblockcount", &json!([]), timeout)
                .await?;
            let h = parse_chain_height(chain, &cnt_val)
                .ok_or_else(|| "Unparseable Equinox block height".to_string())?;
            let hash = transport
                .call(node, chain, "getblockhash", &json!([h]), timeout)
                .await
                .ok()
                .and_then(|v| v.as_str().map(String::from));
            Ok((h, hash, None))
        }
        ChainId::Bitcoin => {
            let cnt_val = transport
                .call(node, chain, "getblockcount", &json!([]), timeout)
                .await?;
            let h = parse_chain_height(chain, &cnt_val)
                .ok_or_else(|| "Unparseable Bitcoin block count".to_string())?;
            let hash = transport
                .call(node, chain, "getblockhash", &json!([h]), timeout)
                .await
                .ok()
                .and_then(|v| v.as_str().map(String::from));
            Ok((h, hash, None))
        }
        ChainId::Ethereum | ChainId::Arbitrum => {
            let bn = transport
                .call(node, chain, "eth_blockNumber", &json!([]), timeout)
                .await?;
            let h = parse_chain_height(chain, &bn)
                .ok_or_else(|| "Unparseable EVM blockNumber".to_string())?;
            let hash = transport
                .call(
                    node,
                    chain,
                    "eth_getBlockByNumber",
                    &json!([format!("0x{:x}", h), false]),
                    timeout,
                )
                .await
                .ok()
                .and_then(|v| v.get("hash").and_then(|x| x.as_str()).map(String::from));
            Ok((h, hash, None))
        }
        ChainId::Solana => {
            let slot_val = transport
                .call(node, chain, "getSlot", &json!([]), timeout)
                .await?;
            let h = parse_chain_height(chain, &slot_val)
                .ok_or_else(|| "Unparseable Solana slot".to_string())?;
            let hash = transport
                .call(node, chain, "getLatestBlockhash", &json!([]), timeout)
                .await
                .ok()
                .and_then(|v| {
                    v.get("value")
                        .and_then(|x| x.get("blockhash"))
                        .and_then(|x| x.as_str())
                        .map(String::from)
                });
            Ok((h, hash, None))
        }
    }
}

pub fn parse_chain_height(chain: ChainId, val: &Value) -> Option<u64> {
    match chain {
        ChainId::Equinox => {
            if let Some(obj) = val.as_object() {
                obj.get("tip_height")
                    .or_else(|| obj.get("height"))
                    .or_else(|| obj.get("block_height"))
                    .and_then(|v| v.as_u64())
            } else if let Some(s) = val.as_str() {
                parse_hex_or_dec_u64(s)
            } else {
                val.as_u64()
            }
        }
        ChainId::Bitcoin | ChainId::Solana => val.as_u64().or_else(|| {
            val.as_object()
                .and_then(|m| m.get("blocks").or_else(|| m.get("slot")))
                .and_then(|v| v.as_u64())
        }),
        ChainId::Ethereum | ChainId::Arbitrum => val
            .as_str()
            .and_then(parse_hex_or_dec_u64)
            .or_else(|| val.as_u64()),
    }
}

fn parse_hex_or_dec_u64(s: &str) -> Option<u64> {
    let trimmed = s.trim();
    if let Some(hex_part) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        u64::from_str_radix(hex_part, 16).ok()
    } else {
        trimmed.parse::<u64>().ok()
    }
}

fn canonicalize_value(v: &Value) -> Value {
    match v {
        Value::Object(map) => {
            let mut sorted: BTreeMap<String, Value> = BTreeMap::new();
            for (k, val) in map {
                sorted.insert(k.clone(), canonicalize_value(val));
            }
            let mut out = serde_json::Map::new();
            for (k, val) in sorted {
                out.insert(k, val);
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(canonicalize_value).collect()),
        other => other.clone(),
    }
}

pub fn canonical_json_blake3(val: &Value) -> String {
    let canonical = canonicalize_value(val);
    let bytes = serde_json::to_vec(&canonical).unwrap_or_default();
    blake3::hash(&bytes).to_hex().to_string()
}
