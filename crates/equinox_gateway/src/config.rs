#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::chains::ChainId;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpstreamNodeConfig {
    pub id: String,
    pub url: String,
    #[serde(default = "default_weight")]
    pub weight: u32,
    #[serde(default)]
    pub auth_bearer: Option<String>,
}

fn default_weight() -> u32 {
    1
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChainPoolConfig {
    pub quorum_threshold: usize,
    #[serde(default = "default_request_timeout_ms")]
    pub request_timeout_ms: u64,
    #[serde(default = "default_circuit_breaker_failures")]
    pub circuit_breaker_failures: u32,
    #[serde(default = "default_circuit_cooldown_ms")]
    pub circuit_cooldown_ms: u64,
    #[serde(default = "default_quarantine_cooldown_ms")]
    pub quarantine_cooldown_ms: u64,
    pub nodes: Vec<UpstreamNodeConfig>,
}

fn default_request_timeout_ms() -> u64 {
    4_000
}
fn default_circuit_breaker_failures() -> u32 {
    3
}
fn default_circuit_cooldown_ms() -> u64 {
    15_000
}
fn default_quarantine_cooldown_ms() -> u64 {
    12_000
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeConfig {
    pub required_validator_quorum: usize,
    /// Hex-encoded 32-byte Ed25519 verifying public keys of bridge guardian validators.
    pub validator_pubkeys_hex: Vec<String>,
    pub default_fee_bps: u64,
    pub gas_abstraction_fee_bps: u64,
    pub hourly_outflow_limit_atomic: u128,
    pub order_ttl_secs: u64,
    pub max_tracked_intents: usize,
    pub require_user_signature: bool,
}

impl Default for BridgeConfig {
    fn default() -> Self {
        Self {
            required_validator_quorum: 2,
            validator_pubkeys_hex: Vec::new(),
            default_fee_bps: 15,         // 0.15%
            gas_abstraction_fee_bps: 10, // 0.10%
            hourly_outflow_limit_atomic: 1_000_000_000_000, // 10,000 EQX (8 decimals) / hour default
            order_ttl_secs: 3_600,
            max_tracked_intents: 10_000,
            require_user_signature: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwapRouterConfig {
    /// Wallet routing fee applied only on Phase-1 External/RFQ routes (default: 25 bps, hard cap: 50 bps).
    pub wallet_routing_fee_bps: u64,
    /// Minimum bond required for Dutch-auction solvers (in atomic units).
    pub min_solver_bond_atomic: u128,
    /// Percentage of solver bond slashed when a claimed intent misses its settlement deadline.
    pub slash_penalty_bps: u64,
    /// Optional HTTP endpoints for external DEX aggregators (1inch/Jupiter/Across style).
    pub external_aggregator_urls: Vec<String>,
    /// Whether Ed25519 signatures are strictly required on `POST /swap/intent`.
    pub require_intent_signature: bool,
}

impl Default for SwapRouterConfig {
    fn default() -> Self {
        Self {
            wallet_routing_fee_bps: 25,
            min_solver_bond_atomic: 1_000 * equinox_consensus::ATOMIC_UNITS_PER_EQX,
            slash_penalty_bps: 2_000, // 20% bond slash
            external_aggregator_urls: Vec::new(),
            require_intent_signature: true,
        }
    }
}

impl SwapRouterConfig {
    pub const MAX_WALLET_ROUTING_FEE_BPS: u64 = 50;

    pub fn effective_wallet_routing_fee_bps(&self) -> u64 {
        self.wallet_routing_fee_bps
            .min(Self::MAX_WALLET_ROUTING_FEE_BPS)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GatewayConfig {
    pub host: String,
    pub port: u16,
    pub primary_sealer_url: Option<String>,
    pub api_keys: Vec<String>,
    #[serde(default)]
    pub allowed_origins: Vec<String>,
    pub max_body_bytes: usize,
    pub rate_limit_per_min: u64,
    pub probe_interval_ms: u64,
    pub ws_push_interval_ms: u64,
    pub max_ws_subscribers: usize,
    pub max_ws_queue_len: usize,
    pub balance_cache_ttl_ms: u64,
    pub block_tx_cache_ttl_ms: u64,
    pub max_cache_entries: usize,
    pub demo_mode: bool,
    pub chains: BTreeMap<ChainId, ChainPoolConfig>,
    pub bridge: BridgeConfig,
    #[serde(default)]
    pub swap_router: SwapRouterConfig,
}

impl Default for GatewayConfig {
    fn default() -> Self {
        let mut chains = BTreeMap::new();

        chains.insert(
            ChainId::Equinox,
            ChainPoolConfig {
                quorum_threshold: 2,
                request_timeout_ms: 3_000,
                circuit_breaker_failures: 3,
                circuit_cooldown_ms: 15_000,
                quarantine_cooldown_ms: 12_000,
                nodes: vec![
                    UpstreamNodeConfig {
                        id: "eqx-local-1".to_string(),
                        url: "http://127.0.0.1:18545".to_string(),
                        weight: 2,
                        auth_bearer: None,
                    },
                    UpstreamNodeConfig {
                        id: "eqx-seed-2".to_string(),
                        url: "https://equinox-testnet-rpc.onrender.com".to_string(),
                        weight: 1,
                        auth_bearer: None,
                    },
                ],
            },
        );

        chains.insert(
            ChainId::Bitcoin,
            ChainPoolConfig {
                quorum_threshold: 2,
                request_timeout_ms: 4_000,
                circuit_breaker_failures: 3,
                circuit_cooldown_ms: 15_000,
                quarantine_cooldown_ms: 12_000,
                nodes: vec![
                    UpstreamNodeConfig {
                        id: "btc-publicnode-1".to_string(),
                        url: "https://bitcoin-rpc.publicnode.com".to_string(),
                        weight: 1,
                        auth_bearer: None,
                    },
                    UpstreamNodeConfig {
                        id: "btc-drpc-2".to_string(),
                        url: "https://bitcoin.drpc.org".to_string(),
                        weight: 1,
                        auth_bearer: None,
                    },
                ],
            },
        );

        chains.insert(
            ChainId::Ethereum,
            ChainPoolConfig {
                quorum_threshold: 2,
                request_timeout_ms: 4_000,
                circuit_breaker_failures: 3,
                circuit_cooldown_ms: 15_000,
                quarantine_cooldown_ms: 12_000,
                nodes: vec![
                    UpstreamNodeConfig {
                        id: "eth-llamarpc-1".to_string(),
                        url: "https://eth.llamarpc.com".to_string(),
                        weight: 1,
                        auth_bearer: None,
                    },
                    UpstreamNodeConfig {
                        id: "eth-publicnode-2".to_string(),
                        url: "https://ethereum-rpc.publicnode.com".to_string(),
                        weight: 1,
                        auth_bearer: None,
                    },
                ],
            },
        );

        chains.insert(
            ChainId::Solana,
            ChainPoolConfig {
                quorum_threshold: 2,
                request_timeout_ms: 4_000,
                circuit_breaker_failures: 3,
                circuit_cooldown_ms: 15_000,
                quarantine_cooldown_ms: 12_000,
                nodes: vec![
                    UpstreamNodeConfig {
                        id: "sol-mainnet-1".to_string(),
                        url: "https://api.mainnet-beta.solana.com".to_string(),
                        weight: 1,
                        auth_bearer: None,
                    },
                    UpstreamNodeConfig {
                        id: "sol-publicnode-2".to_string(),
                        url: "https://solana-rpc.publicnode.com".to_string(),
                        weight: 1,
                        auth_bearer: None,
                    },
                ],
            },
        );

        chains.insert(
            ChainId::Arbitrum,
            ChainPoolConfig {
                quorum_threshold: 2,
                request_timeout_ms: 4_000,
                circuit_breaker_failures: 3,
                circuit_cooldown_ms: 15_000,
                quarantine_cooldown_ms: 12_000,
                nodes: vec![
                    UpstreamNodeConfig {
                        id: "arb-official-1".to_string(),
                        url: "https://arb1.arbitrum.io/rpc".to_string(),
                        weight: 1,
                        auth_bearer: None,
                    },
                    UpstreamNodeConfig {
                        id: "arb-publicnode-2".to_string(),
                        url: "https://arbitrum-one-rpc.publicnode.com".to_string(),
                        weight: 1,
                        auth_bearer: None,
                    },
                ],
            },
        );

        Self {
            host: "0.0.0.0".to_string(),
            port: 8080,
            primary_sealer_url: Some("http://127.0.0.1:18545".to_string()),
            api_keys: Vec::new(),
            allowed_origins: Vec::new(),
            max_body_bytes: 2 * 1024 * 1024, // 2 MB
            rate_limit_per_min: 600,
            probe_interval_ms: 3_000,   // 3 seconds
            ws_push_interval_ms: 1_000, // 1 second
            max_ws_subscribers: 2_048,
            max_ws_queue_len: 128,
            balance_cache_ttl_ms: 1_000,    // 1 second TTL for balances
            block_tx_cache_ttl_ms: 300_000, // 5 minute TTL for blocks/TXs
            max_cache_entries: 10_000,
            demo_mode: false,
            chains,
            bridge: BridgeConfig::default(),
            swap_router: SwapRouterConfig::default(),
        }
    }
}

impl GatewayConfig {
    pub fn validate_bind_policy(&self) -> Result<(), String> {
        let addr: std::net::SocketAddr = format!("{}:{}", self.host, self.port)
            .parse()
            .map_err(|e| format!("Invalid bind address '{}:{}': {e}", self.host, self.port))?;
        if !addr.ip().is_loopback() && self.api_keys.is_empty() {
            return Err(format!(
                "Refusing unauthenticated non-loopback gateway bind on {}. Configure GATEWAY_API_KEYS or bind to 127.0.0.1.",
                addr
            ));
        }
        Ok(())
    }

    pub fn from_json_file(path: &Path) -> Result<Self, String> {
        let content = std::fs::read_to_string(path)
            .map_err(|e| format!("Failed to read config '{}': {e}", path.display()))?;
        serde_json::from_str(&content)
            .map_err(|e| format!("Failed to parse JSON config '{}': {e}", path.display()))
    }

    pub fn apply_env_overrides(&mut self) {
        if let Ok(host) = std::env::var("GATEWAY_HOST") {
            let trimmed = host.trim();
            if !trimmed.is_empty() {
                self.host = trimmed.to_string();
            }
        }
        if let Ok(port_str) = std::env::var("PORT").or_else(|_| std::env::var("GATEWAY_PORT")) {
            if let Ok(port) = port_str.trim().parse::<u16>() {
                self.port = port;
            }
        }
        if let Ok(primary) = std::env::var("PRIMARY_SEALER_URL") {
            let trimmed = primary.trim();
            if !trimmed.is_empty() {
                self.primary_sealer_url = Some(trimmed.to_string());
            }
        }
        if let Ok(keys_csv) = std::env::var("GATEWAY_API_KEYS") {
            let keys: Vec<String> = keys_csv
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect();
            if !keys.is_empty() {
                self.api_keys = keys;
            }
        }
        if let Ok(origins_csv) = std::env::var("GATEWAY_ALLOWED_ORIGINS") {
            let origins: Vec<String> = origins_csv
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect();
            if !origins.is_empty() {
                self.allowed_origins = origins;
            }
        }
        if let Ok(max_body) = std::env::var("MAX_BODY_BYTES") {
            if let Ok(bytes) = max_body.trim().parse::<usize>() {
                self.max_body_bytes = bytes.max(1024);
            }
        }
        if let Ok(rl) = std::env::var("RATE_LIMIT_PER_MIN") {
            if let Ok(rpm) = rl.trim().parse::<u64>() {
                self.rate_limit_per_min = rpm.max(1);
            }
        }
        if let Ok(probe) = std::env::var("GATEWAY_PROBE_INTERVAL_MS") {
            if let Ok(ms) = probe.trim().parse::<u64>() {
                self.probe_interval_ms = ms.max(500);
            }
        }
        if let Ok(ws_ms) = std::env::var("GATEWAY_WS_INTERVAL_MS") {
            if let Ok(ms) = ws_ms.trim().parse::<u64>() {
                self.ws_push_interval_ms = ms.max(100);
            }
        }
        if let Ok(q) = std::env::var("GATEWAY_QUORUM_THRESHOLD") {
            if let Ok(threshold) = q.trim().parse::<usize>() {
                let threshold = threshold.max(1);
                for pool in self.chains.values_mut() {
                    pool.quorum_threshold = threshold;
                }
            }
        }
        if let Ok(demo) = std::env::var("GATEWAY_DEMO_MODE") {
            let v = demo.trim().to_ascii_lowercase();
            self.demo_mode = matches!(v.as_str(), "1" | "true" | "yes" | "on");
        }
        if let Ok(pubkeys_csv) = std::env::var("GATEWAY_BRIDGE_VALIDATOR_PUBKEYS") {
            let parsed: Vec<String> = pubkeys_csv
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect();
            if !parsed.is_empty() {
                self.bridge.validator_pubkeys_hex = parsed;
            }
        }
        if let Ok(outflow_s) = std::env::var("GATEWAY_BRIDGE_HOURLY_OUTFLOW_LIMIT") {
            if let Ok(limit) = outflow_s.trim().parse::<u128>() {
                self.bridge.hourly_outflow_limit_atomic = limit;
            }
        }
        if let Ok(fee_s) = std::env::var("GATEWAY_WALLET_ROUTING_FEE_BPS") {
            if let Ok(fee_bps) = fee_s.trim().parse::<u64>() {
                self.swap_router.wallet_routing_fee_bps =
                    fee_bps.min(SwapRouterConfig::MAX_WALLET_ROUTING_FEE_BPS);
            }
        }
        if let Ok(urls_csv) = std::env::var("GATEWAY_EXTERNAL_AGGREGATOR_URLS") {
            let urls: Vec<String> = urls_csv
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect();
            if !urls.is_empty() {
                self.swap_router.external_aggregator_urls = urls;
            }
        }

        // UPSTREAM_NODES overrides Equinox L1 primary upstream pool
        self.override_chain_urls_from_env(ChainId::Equinox, "UPSTREAM_NODES");
        self.override_chain_urls_from_env(ChainId::Equinox, "GATEWAY_UPSTREAMS_EQX");
        self.override_chain_urls_from_env(ChainId::Bitcoin, "GATEWAY_UPSTREAMS_BTC");
        self.override_chain_urls_from_env(ChainId::Ethereum, "GATEWAY_UPSTREAMS_ETH");
        self.override_chain_urls_from_env(ChainId::Solana, "GATEWAY_UPSTREAMS_SOL");
        self.override_chain_urls_from_env(ChainId::Arbitrum, "GATEWAY_UPSTREAMS_ARB");
    }

    fn override_chain_urls_from_env(&mut self, chain: ChainId, env_name: &str) {
        if let Ok(csv) = std::env::var(env_name) {
            let urls: Vec<String> = csv
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect();
            if urls.is_empty() {
                return;
            }
            let pool = self.chains.entry(chain).or_insert_with(|| ChainPoolConfig {
                quorum_threshold: 2,
                request_timeout_ms: 4_000,
                circuit_breaker_failures: 3,
                circuit_cooldown_ms: 15_000,
                quarantine_cooldown_ms: 12_000,
                nodes: Vec::new(),
            });
            pool.nodes = urls
                .into_iter()
                .enumerate()
                .map(|(i, url)| UpstreamNodeConfig {
                    id: format!("{}-node-{}", chain.as_str(), i + 1),
                    url,
                    weight: 1,
                    auth_bearer: None,
                })
                .collect();
        }
    }
}
