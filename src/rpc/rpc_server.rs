// File: src/rpc/rpc_server.rs
#![forbid(unsafe_code)]

use crate::config::{
    atomic_unit_symbol, Network, NetworkConfig, COIN, EQI_PER_EQX, MAX_SUPPLY, MAX_SUPPLY_EQI,
    MIN_RELAY_TX_FEE, MIN_UTXO_DUST_EQI, SYMBOL, TOKEN_DECIMALS, TOKEN_NAME,
};
use crate::consensus::tokenomics::TokenomicsEngine;
use crate::consensus::validator::BlockUndoData;
use crate::crypto::hash::{constant_time_eq, sha256d, sha256d_tagged, Hash256};
use crate::crypto::keys::{verify_signature, PublicKeyBytes, SignatureBytes};
use crate::crypto::pq_shield::{verify_x402_agent_payment, SessionKeyGrant, SessionSpendTracker};
use crate::dex::LiquidityPool;
use crate::evm_engine::EquinoxEvmEngine;
use crate::mempool::fee_estimator::FeeEstimator;
use crate::mempool::pool::Mempool;
use crate::primitives::block::Block;
use crate::primitives::transaction::{HybridTransactionV3, ScriptVersion, Transaction, TxOutput};
use crate::state::outpoint::OutPoint;
use crate::state::utxo_set::UtxoSet;
use crate::storage::flatfile::FlatFileStorage;
use crate::token_registry::NativeTokenRegistry;
use crate::wallet::address::{
    hash160_to_address_for_network, is_valid_address_for_network,
    verify_address_ownership_for_network,
};
use bincode::Options;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const MAX_RPC_BODY_BYTES: usize = 256 * 1024;
pub const MAX_RPC_REQUESTS_PER_MINUTE: u32 = 120;

fn deserialize_bincode_bounded<T: DeserializeOwned>(bytes: &[u8], max_bytes: usize) -> Result<T, String> {
    if bytes.len() > max_bytes {
        return Err(format!(
            "Bincode payload exceeds {} byte limit",
            max_bytes
        ));
    }
    bincode::DefaultOptions::new()
        .with_fixint_encoding()
        .reject_trailing_bytes()
        .with_limit(max_bytes as u64)
        .deserialize(bytes)
        .map_err(|e| format!("Bincode decode failed: {}", e))
}
pub const MAX_CONCURRENT_RPC_CONNECTIONS: usize = 64;
pub const MAX_TRACKED_RATE_LIMIT_IPS: usize = 4_096;
pub const RPC_SOCKET_TIMEOUT_SECS: u64 = 5;

#[derive(Clone, Debug)]
pub struct HttpResponseSpec {
    pub status_code: u16,
    pub content_type: &'static str,
    pub extra_headers: Vec<(String, String)>,
    pub body: String,
}

struct ActiveConnectionGuard {
    counter: Arc<AtomicUsize>,
}

impl Drop for ActiveConnectionGuard {
    fn drop(&mut self) {
        self.counter.fetch_sub(1, Ordering::SeqCst);
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct JsonRpcRequest {
    pub jsonrpc: Option<String>,
    pub method: String,
    #[serde(default)]
    pub params: Value,
    pub id: Option<Value>,
}

#[derive(Clone, Debug, Serialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcErrorObj>,
    pub id: Value,
}

#[derive(Clone, Debug, Serialize)]
pub struct JsonRpcErrorObj {
    pub code: i32,
    pub message: String,
}

impl JsonRpcResponse {
    pub fn success(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0",
            result: Some(result),
            error: None,
            id,
        }
    }

    pub fn error(id: Value, code: i32, message: impl Into<String>) -> Self {
        Self {
            jsonrpc: "2.0",
            result: None,
            error: Some(JsonRpcErrorObj {
                code,
                message: message.into(),
            }),
            id,
        }
    }
}

pub struct RpcSharedState {
    pub network_config: NetworkConfig,
    pub dex_state_path: PathBuf,
    pub token_state_path: PathBuf,
    pub utxo_set: UtxoSet,
    pub mempool: Mempool,
    pub fee_estimator: FeeEstimator,
    pub dex_pool: LiquidityPool,
    pub evm_engine: EquinoxEvmEngine,
    pub token_registry: NativeTokenRegistry,
    pub storage: Option<FlatFileStorage>,
    pub best_height: u64,
    pub finalized_height: u64,
    pub peer_count: usize,
    pub pending_p2p_relays: VecDeque<Transaction>,
    pub required_api_bearer_token: Option<String>,
    pub tx_height_index: HashMap<[u8; 32], u64>,
    pub block_undo_data: HashMap<Hash256, BlockUndoData>,
    pub known_blocks_by_hash: HashMap<Hash256, Block>,
    pub faucet_nonce: u64,
    pub dex_token_balances: HashMap<(String, String), u128>,
    pub dex_used_nonces: HashSet<([u8; 32], u64)>,
    pub dex_nonce_order: VecDeque<([u8; 32], u64)>,
    pub dex_utxo_nonce: u64,
    pub session_tracker: SessionSpendTracker,
    pub x402_session_tracker: SessionSpendTracker,
    pub x402_spent_nonces: HashSet<Hash256>,
}

impl RpcSharedState {
    pub fn new(
        utxo_set: UtxoSet,
        mempool: Mempool,
        storage: Option<FlatFileStorage>,
        best_height: u64,
        finalized_height: u64,
        peer_count: usize,
    ) -> Self {
        let default_cfg = NetworkConfig::testnet();
        let default_dir = PathBuf::from(&default_cfg.data_dir);
        Self::new_with_network(
            utxo_set,
            mempool,
            storage,
            best_height,
            finalized_height,
            peer_count,
            default_cfg,
            default_dir,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_with_network(
        utxo_set: UtxoSet,
        mempool: Mempool,
        storage: Option<FlatFileStorage>,
        best_height: u64,
        finalized_height: u64,
        peer_count: usize,
        network_config: NetworkConfig,
        data_dir: PathBuf,
    ) -> Self {
        let dex_state_path = data_dir.join("dex_state.dat");
        let token_state_path = data_dir.join("token_registry.json");

        let default_dex = if let Ok(saved_pool) = LiquidityPool::load_from_file(&dex_state_path) {
            saved_pool
        } else {
            let mut pool = LiquidityPool::new(SYMBOL.to_string(), "USDT".to_string());
            let _ = pool.add_initial_liquidity(
                "GENESIS_PROTOCOL_RESERVE",
                100_000 * (COIN as u128),
                500_000 * (COIN as u128),
            );
            pool
        };

        let token_registry =
            NativeTokenRegistry::load_from_disk(&token_state_path).unwrap_or_default();
        let evm_engine = EquinoxEvmEngine::new(network_config.chain_id);

        let mut initial_tx_index = HashMap::new();
        if let Some(ref disk) = storage {
            for h in 0..=best_height {
                if let Ok(blk) = disk.read_block_by_height(h) {
                    for tx in &blk.transactions {
                        initial_tx_index.insert(tx.txid(), h);
                    }
                }
            }
        }

        Self {
            network_config,
            dex_state_path,
            token_state_path,
            utxo_set,
            mempool,
            fee_estimator: FeeEstimator::new(),
            dex_pool: default_dex,
            evm_engine,
            token_registry,
            storage,
            best_height,
            finalized_height,
            peer_count,
            pending_p2p_relays: VecDeque::new(),
            required_api_bearer_token: RpcServer::bearer_token_from_env(),
            tx_height_index: initial_tx_index,
            block_undo_data: HashMap::new(),
            known_blocks_by_hash: HashMap::new(),
            faucet_nonce: 0,
            dex_token_balances: HashMap::new(),
            dex_used_nonces: HashSet::new(),
            dex_nonce_order: VecDeque::new(),
            dex_utxo_nonce: 0,
            session_tracker: SessionSpendTracker::default(),
            x402_session_tracker: SessionSpendTracker::default(),
            x402_spent_nonces: HashSet::new(),
        }
    }
}

#[derive(Default)]
struct IpRateLimiter {
    window_start_sec: u64,
    counts: HashMap<String, u32>,
}

impl IpRateLimiter {
    fn check_and_increment(&mut self, ip: &str, now_sec: u64) -> bool {
        if now_sec.saturating_sub(self.window_start_sec) >= 60 {
            self.window_start_sec = now_sec;
            self.counts.clear();
        }
        if self.counts.len() >= MAX_TRACKED_RATE_LIMIT_IPS && !self.counts.contains_key(ip) {
            // Anti-DoS state exhaustion: evict an existing entry instead of rejecting all new IPs
            if let Some(first_key) = self.counts.keys().next().cloned() {
                self.counts.remove(&first_key);
            }
        }
        let counter = self.counts.entry(ip.to_string()).or_insert(0);
        if *counter >= MAX_RPC_REQUESTS_PER_MINUTE {
            return false;
        }
        *counter += 1;
        true
    }
}

pub struct RpcServer;

impl RpcServer {
    pub fn bearer_token_from_env() -> Option<String> {
        std::env::var("EQX_RPC_BEARER_TOKEN")
            .ok()
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
    }

    pub fn resolve_bearer_token_from_cli_or_env(args: &[String]) -> Option<String> {
        let mut iter = args.iter();
        while let Some(arg) = iter.next() {
            if let Some(val) = arg.strip_prefix("--rpc-bearer-token=") {
                let clean = val.trim();
                if !clean.is_empty() {
                    return Some(clean.to_string());
                }
            } else if arg == "--rpc-bearer-token" {
                if let Some(next_val) = iter.next() {
                    let clean = next_val.trim();
                    if !clean.is_empty() {
                        return Some(clean.to_string());
                    }
                }
            }
        }
        Self::bearer_token_from_env()
    }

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

    pub fn is_origin_allowlisted(origin: &str) -> bool {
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
            return Self::is_valid_optional_port(rest);
        }
        if let Some(rest) = host_port.strip_prefix("127.0.0.1") {
            return Self::is_valid_optional_port(rest);
        }
        if let Some(rest) = host_port.strip_prefix("[::1]") {
            return Self::is_valid_optional_port(rest);
        }
        if let Some(rest) = host_port.strip_prefix("tauri.localhost") {
            return Self::is_valid_optional_port(rest);
        }
        false
    }

    fn is_loopback_host_header(host: &str) -> bool {
        let clean = host.trim().to_ascii_lowercase();
        if clean.is_empty() {
            return false;
        }
        for prefix in ["localhost", "127.0.0.1", "[::1]", "tauri.localhost"] {
            if let Some(rest) = clean.strip_prefix(prefix) {
                return Self::is_valid_optional_port(rest);
            }
        }
        false
    }

    fn is_json_content_type(content_type: Option<&str>) -> bool {
        let Some(raw) = content_type else {
            return false;
        };
        let media_type = raw.split(';').next().unwrap_or("").trim();
        media_type.eq_ignore_ascii_case("application/json")
    }

    fn write_http_response(stream: &mut TcpStream, resp: &HttpResponseSpec) -> Result<(), String> {
        let status_text = match resp.status_code {
            200 => "200 OK",
            204 => "204 No Content",
            401 => "401 Unauthorized",
            403 => "403 Forbidden",
            408 => "408 Request Timeout",
            413 => "413 Payload Too Large",
            415 => "415 Unsupported Media Type",
            429 => "429 Too Many Requests",
            503 => "503 Service Unavailable",
            _ => "400 Bad Request",
        };
        let mut raw = format!(
            "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\n",
            status_text,
            resp.content_type,
            resp.body.len()
        );
        for (name, val) in &resp.extra_headers {
            raw.push_str(&format!("{}: {}\r\n", name, val));
        }
        raw.push_str("Connection: close\r\n\r\n");
        raw.push_str(&resp.body);
        stream
            .write_all(raw.as_bytes())
            .map_err(|e| format!("HTTP write error: {}", e))?;
        let _ = stream.flush();
        Ok(())
    }

    /// Evaluates a raw HTTP request with strict Origin CSRF allowlist, OPTIONS preflight,
    /// `Content-Type: application/json` check on POST, and Bearer token verification before dispatch.
    pub fn evaluate_raw_http_request(
        raw_req: &str,
        shared_state: &Arc<Mutex<RpcSharedState>>,
    ) -> HttpResponseSpec {
        let (raw_headers, body_str) = raw_req
            .split_once("\r\n\r\n")
            .map(|(h, b)| (h, b.trim()))
            .or_else(|| raw_req.split_once("\n\n").map(|(h, b)| (h, b.trim())))
            .unwrap_or_else(|| (raw_req, ""));

        let req_line = raw_headers.trim_start().lines().next().unwrap_or("");
        let has_bearer_configured = shared_state
            .lock()
            .map(|s| s.required_api_bearer_token.is_some())
            .unwrap_or(false);
        if !has_bearer_configured {
            if let Some(host_val) = Self::extract_header_value(raw_headers, "Host") {
                if !Self::is_loopback_host_header(host_val) {
                    let forbidden = JsonRpcResponse::error(
                        Value::Null,
                        -32003,
                        "Forbidden: non-loopback Host header rejected (DNS rebinding guard)",
                    );
                    return HttpResponseSpec {
                        status_code: 403,
                        content_type: "application/json; charset=utf-8",
                        extra_headers: Vec::new(),
                        body: serde_json::to_string(&forbidden)
                            .unwrap_or_else(|_| "{}".to_string()),
                    };
                }
            }
        }
        let origin_header = Self::extract_header_value(raw_headers, "Origin");
        if let Some(origin) = origin_header {
            if !Self::is_origin_allowlisted(origin) {
                let forbidden = JsonRpcResponse::error(
                    Value::Null,
                    -32003,
                    "Forbidden: cross-site Origin is not allowlisted",
                );
                return HttpResponseSpec {
                    status_code: 403,
                    content_type: "application/json; charset=utf-8",
                    extra_headers: Vec::new(),
                    body: serde_json::to_string(&forbidden).unwrap_or_else(|_| "{}".to_string()),
                };
            }
        }

        let mut cors_headers = Vec::new();
        if let Some(origin) = origin_header {
            cors_headers.push(("Access-Control-Allow-Origin".to_string(), origin.to_string()));
            cors_headers.push(("Vary".to_string(), "Origin".to_string()));
        }

        let trimmed_req = raw_req.trim_start();
        if trimmed_req.starts_with("OPTIONS ")
            || trimmed_req.starts_with("OPTIONS\r")
            || trimmed_req.starts_with("OPTIONS\n")
            || trimmed_req == "OPTIONS"
        {
            cors_headers.push((
                "Access-Control-Allow-Methods".to_string(),
                "POST, GET, OPTIONS".to_string(),
            ));
            cors_headers.push((
                "Access-Control-Allow-Headers".to_string(),
                "Content-Type, Authorization".to_string(),
            ));
            cors_headers.push(("Access-Control-Max-Age".to_string(), "600".to_string()));
            return HttpResponseSpec {
                status_code: 204,
                content_type: "text/plain; charset=utf-8",
                extra_headers: cors_headers,
                body: String::new(),
            };
        }

        if req_line.starts_with("GET ") {
            let path = req_line.split_whitespace().nth(1).unwrap_or("/");
            if let Some((body, content_type)) = Self::handle_rest_get_query(path, shared_state) {
                return HttpResponseSpec {
                    status_code: 200,
                    content_type,
                    extra_headers: cors_headers,
                    body,
                };
            }
        }

        if req_line.starts_with("POST ") {
            let content_type = Self::extract_header_value(raw_headers, "Content-Type");
            if !Self::is_json_content_type(content_type) {
                let unsupported = JsonRpcResponse::error(
                    Value::Null,
                    -32600,
                    "Unsupported Media Type: Content-Type must be application/json",
                );
                return HttpResponseSpec {
                    status_code: 415,
                    content_type: "application/json; charset=utf-8",
                    extra_headers: cors_headers,
                    body: serde_json::to_string(&unsupported).unwrap_or_else(|_| "{}".to_string()),
                };
            }
        }

        let auth_header = Self::extract_header_value(raw_headers, "Authorization");
        let (status_code, response) =
            Self::process_authenticated_json_rpc_payload(body_str, auth_header, shared_state);
        HttpResponseSpec {
            status_code,
            content_type: "application/json; charset=utf-8",
            extra_headers: cors_headers,
            body: serde_json::to_string(&response).unwrap_or_else(|_| "{}".to_string()),
        }
    }

    pub fn process_authenticated_json_rpc_payload(
        json_body: &str,
        authorization_header: Option<&str>,
        shared_state: &Arc<Mutex<RpcSharedState>>,
    ) -> (u16, JsonRpcResponse) {
        if let Ok(state_guard) = shared_state.lock() {
            if let Some(expected_token) = &state_guard.required_api_bearer_token {
                let expected_header = format!("Bearer {}", expected_token);
                let authorized = authorization_header
                    .map(|val| constant_time_eq(val.trim().as_bytes(), expected_header.as_bytes()))
                    .unwrap_or(false);
                if !authorized {
                    return (
                        401,
                        JsonRpcResponse::error(
                            Value::Null,
                            -32001,
                            "Unauthorized: valid Authorization Bearer token required",
                        ),
                    );
                }
            }
        }
        (200, Self::process_json_rpc_payload(json_body, shared_state))
    }

    fn validate_bind_policy(bind_addr: &str, has_bearer_token: bool) -> Result<(), String> {
        let address: SocketAddr = bind_addr
            .parse()
            .map_err(|e| format!("Invalid RPC bind address ({}): {}", bind_addr, e))?;
        if !address.ip().is_loopback() && !has_bearer_token {
            return Err(
                "Non-loopback RPC binds require a non-empty bearer token".to_string(),
            );
        }
        Ok(())
    }

    pub fn start_background(
        bind_addr: Option<&str>,
        shared_state: Arc<Mutex<RpcSharedState>>,
    ) -> Result<String, String> {
        let (default_rpc_port, has_bearer_token) = {
            let guard = shared_state
                .lock()
                .map_err(|_| "RPC state lock poisoned while checking bind policy".to_string())?;
            let has_token = guard
                .required_api_bearer_token
                .as_ref()
                .map(|token| !token.is_empty())
                .unwrap_or(false);
            (guard.network_config.rpc_port, has_token)
        };
        let addr_str = bind_addr
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("127.0.0.1:{}", default_rpc_port));
        Self::validate_bind_policy(&addr_str, has_bearer_token)?;

        let listener = TcpListener::bind(&addr_str)
            .map_err(|e| format!("Failed to bind RPC port ({}): {}", addr_str, e))?;

        let bound_addr = listener
            .local_addr()
            .map(|a| a.to_string())
            .unwrap_or_else(|_| addr_str.clone());

        let rate_limiter = Arc::new(Mutex::new(IpRateLimiter::default()));
        let active_conns = Arc::new(AtomicUsize::new(0));

        thread::spawn(move || {
            for stream_res in listener.incoming() {
                if let Ok(mut stream) = stream_res {
                    let current_active = active_conns.fetch_add(1, Ordering::SeqCst);
                    if current_active >= MAX_CONCURRENT_RPC_CONNECTIONS {
                        active_conns.fetch_sub(1, Ordering::SeqCst);
                        let busy = JsonRpcResponse::error(
                            Value::Null,
                            -32005,
                            "Server busy: max concurrent RPC connections reached",
                        );
                        let _ = Self::write_http_json(&mut stream, 503, &busy);
                        continue;
                    }

                    let guard = ActiveConnectionGuard {
                        counter: Arc::clone(&active_conns),
                    };
                    let state_clone = Arc::clone(&shared_state);
                    let limiter_clone = Arc::clone(&rate_limiter);

                    thread::spawn(move || {
                        let _active_guard = guard;
                        let _ = Self::handle_http_connection(stream, state_clone, limiter_clone);
                    });
                }
            }
        });

        Ok(bound_addr)
    }

    fn current_unix_timestamp() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(1_729_468_800)
    }

    fn handle_http_connection(
        mut stream: TcpStream,
        shared_state: Arc<Mutex<RpcSharedState>>,
        rate_limiter: Arc<Mutex<IpRateLimiter>>,
    ) -> Result<(), String> {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(RPC_SOCKET_TIMEOUT_SECS)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(RPC_SOCKET_TIMEOUT_SECS)));

        let peer_ip = stream
            .peer_addr()
            .map(|a| a.ip().to_string())
            .unwrap_or_else(|_| "unknown".to_string());

        let now = Self::current_unix_timestamp();
        {
            let mut limiter = rate_limiter
                .lock()
                .map_err(|_| "Rate limiter lock poisoned".to_string())?;
            if !limiter.check_and_increment(&peer_ip, now) {
                let err_resp =
                    JsonRpcResponse::error(Value::Null, -32005, "Rate limit exceeded (120 req/min)");
                return Self::write_http_json(&mut stream, 429, &err_resp);
            }
        }

        let mut buf = Vec::with_capacity(8192);
        let mut temp = [0u8; 8192];
        let mut expected_total_len: Option<usize> = None;
        let read_deadline = std::time::Instant::now() + Duration::from_secs(10);

        loop {
            // Anti-Slowloris guard: enforce strict 10-second overall wall-clock deadline on complete HTTP payload read
            if std::time::Instant::now() > read_deadline {
                let err_resp =
                    JsonRpcResponse::error(Value::Null, -32000, "Request Timeout: Slowloris guard triggered");
                return Self::write_http_json(&mut stream, 408, &err_resp);
            }

            let to_read = match expected_total_len {
                Some(target_len) => {
                    let remaining = target_len.saturating_sub(buf.len());
                    if remaining == 0 {
                        break;
                    }
                    remaining.min(temp.len())
                }
                None => temp.len(),
            };

            match stream.read(&mut temp[..to_read]) {
                Ok(0) => break,
                Ok(n) => {
                    buf.extend_from_slice(&temp[..n]);
                    if buf.len() > MAX_RPC_BODY_BYTES {
                        let err_resp =
                            JsonRpcResponse::error(Value::Null, -32600, "Payload Too Large");
                        return Self::write_http_json(&mut stream, 413, &err_resp);
                    }
                    if expected_total_len.is_none() {
                        let pos_opt = buf.windows(4).position(|w| w == b"\r\n\r\n").map(|p| (p, 4))
                            .or_else(|| buf.windows(2).position(|w| w == b"\n\n").map(|p| (p, 2)));
                        if let Some((hdr_end, sep_len)) = pos_opt {
                            let hdr_str = String::from_utf8_lossy(&buf[..hdr_end]);
                            let mut content_len = None;
                            let mut transfer_encoding = false;
                            for line in hdr_str.lines().skip(1) {
                                if let Some((k, v)) = line.split_once(':') {
                                    if k.trim().eq_ignore_ascii_case("Content-Length") {
                                        if content_len.is_some() {
                                            let err_resp = JsonRpcResponse::error(
                                                Value::Null,
                                                -32600,
                                                "Duplicate Content-Length header",
                                            );
                                            return Self::write_http_json(&mut stream, 400, &err_resp);
                                        }
                                        let Ok(parsed_len) = v.trim().parse::<usize>() else {
                                            let err_resp = JsonRpcResponse::error(
                                                Value::Null,
                                                -32600,
                                                "Invalid Content-Length header",
                                            );
                                            return Self::write_http_json(&mut stream, 400, &err_resp);
                                        };
                                        content_len = Some(parsed_len);
                                    } else if k.trim().eq_ignore_ascii_case("Transfer-Encoding") {
                                        transfer_encoding = true;
                                    }
                                }
                            }
                            let is_post = hdr_str
                                .lines()
                                .next()
                                .map(|line| line.starts_with("POST "))
                                .unwrap_or(false);
                            if transfer_encoding || (is_post && content_len.is_none()) {
                                let err_resp = JsonRpcResponse::error(
                                    Value::Null,
                                    -32600,
                                    "Unsupported or missing HTTP request framing",
                                );
                                return Self::write_http_json(&mut stream, 400, &err_resp);
                            }
                            let content_len = content_len.unwrap_or(0);
                            if content_len > MAX_RPC_BODY_BYTES {
                                let err_resp =
                                    JsonRpcResponse::error(Value::Null, -32600, "Payload Too Large (Content-Length exceeds 256KB)");
                                return Self::write_http_json(&mut stream, 413, &err_resp);
                            }
                            expected_total_len = hdr_end
                                .checked_add(sep_len)
                                .and_then(|s| s.checked_add(content_len));
                            if expected_total_len.is_none() {
                                let err_resp =
                                    JsonRpcResponse::error(Value::Null, -32600, "Invalid Content-Length overflow");
                                return Self::write_http_json(&mut stream, 400, &err_resp);
                            }
                        }
                    }
                    if let Some(target_len) = expected_total_len {
                        if buf.len() >= target_len {
                            if buf.len() > target_len {
                                let err_resp = JsonRpcResponse::error(
                                    Value::Null,
                                    -32600,
                                    "Unexpected bytes after HTTP request body",
                                );
                                return Self::write_http_json(&mut stream, 400, &err_resp);
                            }
                            buf.truncate(target_len);
                            break;
                        }
                    }
                }
                Err(ref e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::TimedOut =>
                {
                    break
                }
                Err(e) => return Err(format!("Socket read error: {}", e)),
            }
        }

        if buf.is_empty() {
            return Ok(());
        }
        let raw_req = String::from_utf8_lossy(&buf);
        let resp = Self::evaluate_raw_http_request(&raw_req, &shared_state);
        Self::write_http_response(&mut stream, &resp)
    }

    fn handle_rest_get_query(
        path: &str,
        shared_state: &Arc<Mutex<RpcSharedState>>,
    ) -> Option<(String, &'static str)> {
        let state = shared_state.lock().ok()?;
        let rep = TokenomicsEngine::get_supply_report_at_height(state.best_height);

        match path {
            "/" | "/health" => Some((
                json!({
                    "status": "ok",
                    "network": state.network_config.network.as_str(),
                    "chain_id": state.network_config.chain_id,
                    "faucet_enabled": state.network_config.is_faucet_enabled(),
                    "height": state.best_height,
                    "utxo_root": hex::encode(state.utxo_set.compute_state_root()),
                    "min_utxo_dust_eqi": MIN_UTXO_DUST_EQI as u64,
                    "script_versions": [
                        ScriptVersion::V1Ed25519.as_u8(),
                        ScriptVersion::V2HybridPq.as_u8()
                    ]
                })
                .to_string(),
                "application/json; charset=utf-8",
            )),
            "/api/v1/supply" | "/api/v1/circulating_supply" => Some((
                Self::format_atomic_to_eqx(rep.circulating_supply),
                "text/plain; charset=utf-8",
            )),
            "/api/v1/total_supply" | "/api/v1/max_supply" => Some((
                Self::format_atomic_to_eqx(MAX_SUPPLY),
                "text/plain; charset=utf-8",
            )),
            "/api/v1/tickers" => {
                let eqx_raw = state.dex_pool.reserve_a as u128;
                let usdt_raw = state.dex_pool.reserve_b as u128;
                let price_micro = if eqx_raw > 0 {
                    let whole = (usdt_raw / eqx_raw).saturating_mul(1_000_000);
                    let rem = ((usdt_raw % eqx_raw).saturating_mul(1_000_000)) / eqx_raw;
                    whole.saturating_add(rem)
                } else {
                    0
                };
                let liquidity_cents = usdt_raw.saturating_mul(200) / (COIN as u128);
                let tickers = json!([{
                    "ticker_id": "EQX_USDT",
                    "base_currency": SYMBOL,
                    "target_currency": "USDT",
                    "last_price": format!("{}.{:06}", price_micro / 1_000_000, price_micro % 1_000_000),
                    "liquidity_in_usd": format!("{}.{:02}", liquidity_cents / 100, liquidity_cents % 100)
                }])
                .to_string();
                Some((tickers, "application/json; charset=utf-8"))
            }
            _ => None,
        }
    }

    fn write_http_json(
        stream: &mut TcpStream,
        status_code: u16,
        rpc_resp: &JsonRpcResponse,
    ) -> Result<(), String> {
        let body = serde_json::to_string(rpc_resp).unwrap_or_else(|_| "{}".to_string());
        let status_text = match status_code {
            200 => "200 OK",
            401 => "401 Unauthorized",
            408 => "408 Request Timeout",
            413 => "413 Payload Too Large",
            429 => "429 Too Many Requests",
            503 => "503 Service Unavailable",
            _ => "400 Bad Request",
        };

        let http_response = format!(
            "HTTP/1.1 {}\r\n\
Content-Type: application/json; charset=utf-8\r\n\
Content-Length: {}\r\n\
Connection: close\r\n\r\n{}",
            status_text,
            body.len(),
            body
        );

        stream
            .write_all(http_response.as_bytes())
            .map_err(|e| format!("HTTP write error: {}", e))?;
        let _ = stream.flush();
        Ok(())
    }

    pub fn process_json_rpc_payload(
        json_body: &str,
        shared_state: &Arc<Mutex<RpcSharedState>>,
    ) -> JsonRpcResponse {
        if json_body.len() > MAX_RPC_BODY_BYTES {
            return JsonRpcResponse::error(Value::Null, -32600, "Request body exceeds 256KB limit");
        }

        let req: JsonRpcRequest = match serde_json::from_str(json_body) {
            Ok(r) => r,
            Err(_) => {
                return JsonRpcResponse::error(Value::Null, -32700, "Parse error: invalid JSON");
            }
        };

        let req_id = req.id.clone().unwrap_or(Value::Number(1.into()));

        if req.jsonrpc.as_deref() != Some("2.0") {
            return JsonRpcResponse::error(req_id, -32600, "Invalid Request: jsonrpc must be '2.0'");
        }

        let normalized_method = match req.method.as_str() {
            "getblockcount" => "eqx_blockNumber",
            "getbalance" => "eqx_getBalance",
            "listunspent" => "eqx_getAddressUtxos",
            "gettransaction" => "eqx_getTransactionByHash",
            "sendrawtransaction" => "eqx_sendRawTransaction",
            "validateaddress" => "eqx_validateAddress",
            other => other,
        };

        if normalized_method == "eqx_getTransactionByHash" {
            return Self::handle_get_transaction_by_hash_unlocked(req_id, &req.params, shared_state);
        }
        if normalized_method == "eqx_getBlockByHeight" {
            return Self::handle_get_block_by_height_unlocked(req_id, &req.params, shared_state);
        }
        if matches!(normalized_method, "getblockheader" | "eqx_getBlockHeader") {
            return Self::handle_get_block_header_unlocked(req_id, &req.params, shared_state);
        }

        let Ok(mut state) = shared_state.lock() else {
            return JsonRpcResponse::error(req_id, -32603, "Internal node state lock error");
        };

        // Security Hardening: Strictly enforce NetworkConfig.faucet_enabled for all faucet/test-mint endpoints.
        let is_faucet_method = matches!(
            normalized_method,
            "eqx_evmFund" | "eqx_faucet" | "eqx_testMint" | "eqx_faucetMint"
        );
        if is_faucet_method && !state.network_config.is_faucet_enabled() {
            return JsonRpcResponse::error(
                req_id,
                -32601,
                format!(
                    "Faucet endpoint '{}' is strictly disabled on mainnet (faucet_enabled == false)",
                    normalized_method
                ),
            );
        }

        let token_params = serde_json::to_value(&req.params).unwrap_or(serde_json::Value::Null);
        let token_save_path = state.token_state_path.clone();
        let active_network_for_token = state.network_config.network;
        if let Some(token_res) = crate::token_rpc::handle_token_rpc_with_network(
            normalized_method,
            &token_params,
            &mut state.token_registry,
            Some(&token_save_path),
            active_network_for_token,
        ) {
            return match token_res {
                Ok(val) => JsonRpcResponse::success(req_id, val),
                Err((code, msg)) => JsonRpcResponse::error(req_id, code, msg),
            };
        }
        let net_cfg_snapshot = state.network_config.clone();
        if let Some(evm_res) = crate::evm_rpc::handle_evm_rpc_with_config(
            normalized_method,
            &token_params,
            &net_cfg_snapshot,
            &mut state.evm_engine,
        ) {
            return match evm_res {
                Ok(val) => JsonRpcResponse::success(req_id, val),
                Err((code, msg)) => JsonRpcResponse::error(req_id, code, msg),
            };
        }

        let active_chain_id = state.network_config.chain_id;
        let active_network = state.network_config.network;
        let atomic_unit = atomic_unit_symbol(active_network == Network::Testnet);

        match normalized_method {
            "eqx_faucet" | "eqx_testMint" | "eqx_faucetMint" => {
                let Some(addr_str) = Self::extract_first_string_param(&req.params) else {
                    return JsonRpcResponse::error(req_id, -32602, "Missing faucet recipient address");
                };
                let trimmed = addr_str.trim();
                if !is_valid_address_for_network(trimmed, active_network) {
                    return JsonRpcResponse::error(
                        req_id,
                        -32602,
                        format!(
                            "Invalid {} address for faucet: {}",
                            active_network.as_str(),
                            trimmed
                        ),
                    );
                }

                let amount_atomic = Self::extract_second_u64_param(&req.params)
                    .unwrap_or(10 * COIN)
                    .max(1);
                let current_supply = state.utxo_set.verify_supply_invariant().unwrap_or(0);
                let Some(new_supply) = current_supply.checked_add(amount_atomic) else {
                    return JsonRpcResponse::error(req_id, -32010, "Faucet amount overflow");
                };
                if new_supply > MAX_SUPPLY {
                    return JsonRpcResponse::error(
                        req_id,
                        -32010,
                        "Faucet mint would exceed 21M MAX_SUPPLY cap",
                    );
                }

                state.faucet_nonce = state.faucet_nonce.wrapping_add(1);
                let mut seed = Vec::with_capacity(64);
                seed.extend_from_slice(b"EQX_TESTNET_FAUCET_UTXO_V1");
                seed.extend_from_slice(&active_chain_id.to_le_bytes());
                seed.extend_from_slice(&state.faucet_nonce.to_le_bytes());
                seed.extend_from_slice(trimmed.as_bytes());
                let txid = sha256d(&seed);
                let outpoint = OutPoint::new(txid, 0);
                let output = TxOutput::new(amount_atomic, trimmed.to_string());
                if let Err(e) = state.utxo_set.add_utxo_checked(outpoint, output) {
                    return JsonRpcResponse::error(req_id, -32010, e);
                }

                JsonRpcResponse::success(
                    req_id,
                    json!({
                        "ok": true,
                        "network": active_network.as_str(),
                        "chain_id": active_chain_id,
                        "address": trimmed,
                        "atomic_unit": atomic_unit,
                        "amount_atomic": amount_atomic,
                        "amount_eqi": amount_atomic.to_string(),
                        "amount_eqx": Self::format_atomic_to_eqx(amount_atomic),
                        "txid": hex::encode(txid)
                    }),
                )
            }

            "eth_chainId" => {
                JsonRpcResponse::success(req_id, json!(format!("0x{:x}", active_chain_id)))
            }

            "net_version" => JsonRpcResponse::success(req_id, json!(active_chain_id.to_string())),

            "eth_blockNumber" | "eqx_blockNumber" => {
                JsonRpcResponse::success(req_id, json!(format!("0x{:x}", state.best_height)))
            }

            "eth_gasPrice" | "eqx_minFee" => {
                let est = state.fee_estimator.estimate_fees(state.mempool.len());
                JsonRpcResponse::success(req_id, json!(format!("0x{:x}", est.standard_fee_atomic)))
            }

                        "eqx_swiftPreValidate" => {
                let sender = req.params.as_array().and_then(|a| a.first()).and_then(|v| v.as_str()).unwrap_or("");
                let recipient = req.params.as_array().and_then(|a| a.get(1)).and_then(|v| v.as_str()).unwrap_or("");
                let amount_atomic = req.params.as_array().and_then(|a| a.get(2)).and_then(|v| v.as_u64()).unwrap_or(0);
                let asset = req.params.as_array().and_then(|a| a.get(3)).and_then(|v| v.as_str()).unwrap_or(SYMBOL);

                let sender_valid = is_valid_address_for_network(sender.trim(), active_network);
                let recipient_valid = is_valid_address_for_network(recipient.trim(), active_network)
                    || (recipient.starts_with("0x") && recipient.len() == 42)
                    || (recipient.starts_with("bc1") && recipient.len() >= 42)
                    || (recipient.starts_with("T") && recipient.len() == 34)
                    || (recipient.len() >= 32 && recipient.len() <= 48);

                let est_fee = state.fee_estimator.estimate_fees(state.mempool.len()).standard_fee_atomic;
                let state_root = hex::encode(state.utxo_set.compute_state_root());
                let now_ts = Self::current_unix_timestamp();

                // Deterministic UETR (ISO-20022 Unique End-to-End Transaction Reference)
                let uetr_seed = format!("{}:{}:{}:{}:{}", sender, recipient, amount_atomic, now_ts, state_root);
                let h = crate::crypto::hash::sha256d(uetr_seed.as_bytes());
                let uetr = format!(
                    "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-4{:01x}{:02x}-8{:01x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
                    h[0], h[1], h[2], h[3], h[4], h[5], h[6] & 0x0f, h[7], h[8] & 0x0f, h[9], h[10], h[11], h[12], h[13], h[14], h[15]
                );

                JsonRpcResponse::success(
                    req_id,
                    json!({
                        "protocol": "EQUINOX_SWIFT_ISO20022_NON_CUSTODIAL",
                        "uetr": uetr,
                        "bic_routing_code": "EQXINB2LXXX",
                        "chain_id": active_chain_id,
                        "asset": asset,
                        "sender_valid": sender_valid,
                        "recipient_valid": recipient_valid,
                        "amount_atomic": amount_atomic,
                        "amount_eqi": amount_atomic.to_string(),
                        "amount_formatted": Self::format_atomic_to_eqx(amount_atomic),
                        "atomic_unit": atomic_unit,
                        "network_fee_atomic": est_fee,
                        "fee_eqi": est_fee.to_string(),
                        "state_merkle_root": state_root,
                        "pre_validation_status": if recipient_valid && amount_atomic > 0 { "READY_FOR_CLIENT_SIGNATURE" } else { "REJECTED_INVALID_PARAMETERS" }
                    }),
                )
            }

            "eqx_validateAddress" => {
                let addr_str =
                    Self::extract_first_string_param(&req.params).unwrap_or_default();
                let valid = is_valid_address_for_network(addr_str.trim(), active_network);
                JsonRpcResponse::success(
                    req_id,
                    json!({
                        "isvalid": valid,
                        "address": addr_str.trim(),
                        "network": active_network.as_str(),
                        "chain_id": active_chain_id
                    }),
                )
            }

            "eqx_getFeeEstimate" => {
                let est = state.fee_estimator.estimate_fees(state.mempool.len());
                JsonRpcResponse::success(
                    req_id,
                    json!({
                        "atomic_unit": atomic_unit,
                        "fast_fee_atomic": est.fast_fee_atomic,
                        "standard_fee_atomic": est.standard_fee_atomic,
                        "economy_fee_atomic": est.economy_fee_atomic,
                        "fee_eqi": est.standard_fee_atomic.to_string(),
                        "standard_fee_eqi": est.standard_fee_atomic.to_string(),
                        "fast_fee_eqi": est.fast_fee_atomic.to_string(),
                        "economy_fee_eqi": est.economy_fee_atomic.to_string(),
                        "mempool_load_percent": est.mempool_load_percent,
                        "min_relay_fee_atomic": MIN_RELAY_TX_FEE,
                        "min_relay_fee_eqi": MIN_RELAY_TX_FEE.to_string()
                    }),
                )
            }

            "eqx_getBalance" | "eth_getBalance" => {
                let Some(addr_str) = Self::extract_first_string_param(&req.params) else {
                    return JsonRpcResponse::error(req_id, -32602, "Missing wallet address param");
                };
                let trimmed = addr_str.trim();
                if !is_valid_address_for_network(trimmed, active_network) {
                    return JsonRpcResponse::error(
                        req_id,
                        -32602,
                        format!("Invalid Equinox address: {}", trimmed),
                    );
                }

                let (spendable, locked, note_count) = state
                    .utxo_set
                    .get_balance_with_count(trimmed, state.best_height);
                let total_atomic = spendable.saturating_add(locked);

                if normalized_method == "eth_getBalance" {
                    JsonRpcResponse::success(req_id, json!(format!("0x{:x}", spendable)))
                } else {
                    JsonRpcResponse::success(
                        req_id,
                        json!({
                            "address": trimmed,
                            "atomic_unit": atomic_unit,
                            "balance_eqi": total_atomic.to_string(),
                            "spendable_atomic": spendable,
                            "locked_atomic": locked,
                            "total_atomic": total_atomic,
                            "spendable_eqi": spendable.to_string(),
                            "locked_eqi": locked.to_string(),
                            "spendable_eqx": Self::format_atomic_to_eqx(spendable),
                            "locked_eqx": Self::format_atomic_to_eqx(locked),
                            "utxo_count": note_count,
                            "block_height": state.best_height
                        }),
                    )
                }
            }

            "eqx_getAddressUtxos" => {
                let Some(addr_str) = Self::extract_first_string_param(&req.params) else {
                    return JsonRpcResponse::error(req_id, -32602, "Missing wallet address param");
                };
                let trimmed = addr_str.trim();
                if !is_valid_address_for_network(trimmed, active_network) {
                    return JsonRpcResponse::error(
                        req_id,
                        -32602,
                        format!("Invalid Equinox address: {}", trimmed),
                    );
                }

                let current_h = state.best_height;
                let mut notes = Vec::new();
                for (op, out) in &state.utxo_set.utxos {
                    if out.recipient_address == trimmed {
                        notes.push(json!({
                            "txid": hex::encode(op.txid),
                            "vout": op.vout,
                            "amount_atomic": out.amount,
                            "amount_eqx": Self::format_atomic_to_eqx(out.amount),
                            "unlock_height": out.unlock_height,
                            "spendable": out.is_spendable_at(current_h)
                        }));
                    }
                }

                JsonRpcResponse::success(
                    req_id,
                    json!({
                        "address": trimmed,
                        "block_height": current_h,
                        "utxos": notes
                    }),
                )
            }

            "eqx_getTransactionByHash" => {
                JsonRpcResponse::error(req_id, -32603, "Unreachable unlocked tx handler")
            }

            "eqx_getSupplyInfo" | "eqx_getSupplyReport" => {
                let target_height =
                    Self::extract_first_u64_param(&req.params).unwrap_or(state.best_height);
                let report = TokenomicsEngine::get_supply_report_at_height(target_height);
                let live_utxo_supply = state.utxo_set.verify_supply_invariant().unwrap_or(0);

                JsonRpcResponse::success(
                    req_id,
                    json!({
                        "token_name": TOKEN_NAME,
                        "symbol": SYMBOL,
                        "atomic_unit": atomic_unit,
                        "eqi_per_eqx": EQI_PER_EQX.to_string(),
                        "decimals": TOKEN_DECIMALS,
                        "block_height": report.block_height,
                        "total_minted_atomic": report.total_minted_supply,
                        "circulating_atomic": report.circulating_supply,
                        "locked_owner_atomic": report.locked_owner_supply,
                        "unlocked_owner_atomic": report.unlocked_owner_supply,
                        "current_block_reward_atomic": report.current_block_reward,
                        "remaining_mineable_atomic": report.remaining_mineable_supply,
                        "live_utxo_ledger_supply_atomic": live_utxo_supply,
                        "max_supply_eqi": MAX_SUPPLY_EQI.to_string(),
                        "state_merkle_root": hex::encode(state.utxo_set.compute_state_root())
                    }),
                )
            }

            "eqx_getDexPoolInfo" | "eqx_getLiquidityRouterDepth" => {
                let eqx_res = state.dex_pool.reserve_a;
                let usdt_res = state.dex_pool.reserve_b;
                let spot_price_fp8 = if eqx_res > 0 {
                    (usdt_res.saturating_mul(COIN as u128)) / eqx_res
                } else {
                    0
                };
                JsonRpcResponse::success(
                    req_id,
                    json!({
                        "router_mode": "NON_CUSTODIAL_AMM_V2",
                        "chain_id": active_chain_id,
                        "token_a": state.dex_pool.token_a,
                        "token_b": state.dex_pool.token_b,
                        "reserve_a_atomic": eqx_res.to_string(),
                        "reserve_b_atomic": usdt_res.to_string(),
                        "reserve_a_formatted": Self::format_atomic_to_eqx(eqx_res as u64),
                        "reserve_b_formatted": Self::format_atomic_to_eqx(usdt_res as u64),
                        "spot_price_usdt": Self::format_atomic_to_eqx(spot_price_fp8 as u64),
                        "total_lp_shares": state.dex_pool.total_lp_shares.to_string(),
                        "fee_bps": 30
                    }),
                )
            }

            "eqx_pushDexLiquidity" | "eqx_addLiquidity" => {
                let Some(provider_addr) = Self::extract_dex_str(&req.params, &["provider", "address"], 0) else {
                    return JsonRpcResponse::error(req_id, -32602, "Missing provider EQX address");
                };
                let trimmed_provider = provider_addr.trim();
                if !is_valid_address_for_network(trimmed_provider, active_network) {
                    return JsonRpcResponse::error(req_id, -32602, "Invalid Equinox provider address");
                }
                let amount_a = Self::extract_dex_u128(&req.params, &["amount_a_atomic", "amount_a"], 1).unwrap_or(0);
                let amount_b = Self::extract_dex_u128(&req.params, &["amount_b_atomic", "amount_b"], 2).unwrap_or(0);

                let (pubkey, sig, nonce, expiry) = match Self::extract_dex_auth(&req.params) {
                    Ok(v) => v,
                    Err((code, msg)) => return JsonRpcResponse::error(req_id, code, msg),
                };
                let msg = Self::build_dex_add_liquidity_message(
                    active_chain_id,
                    trimmed_provider,
                    amount_a,
                    amount_b,
                    nonce,
                    expiry,
                );
                if let Err((code, err_msg)) = Self::verify_dex_signed_auth(
                    &state,
                    trimmed_provider,
                    active_network,
                    &pubkey,
                    &sig,
                    &msg,
                    nonce,
                    expiry,
                ) {
                    return JsonRpcResponse::error(req_id, code, err_msg);
                }

                let token_a = state.dex_pool.token_a.clone();
                let token_b = state.dex_pool.token_b.clone();
                let mut staged_pool = state.dex_pool.clone();
                let minted_lp = match staged_pool.add_liquidity(trimmed_provider, amount_a, amount_b) {
                    Ok(m) => m,
                    Err(e) => return JsonRpcResponse::error(req_id, -32016, e),
                };

                if let Err(e) = Self::apply_root_dex_balances(
                    &mut state,
                    trimmed_provider,
                    &[(&token_a, amount_a), (&token_b, amount_b)],
                    &[],
                ) {
                    return JsonRpcResponse::error(req_id, -32016, e);
                }

                state.dex_pool = staged_pool;
                Self::record_root_dex_nonce(&mut state, pubkey, nonce);
                let dex_path = state.dex_state_path.clone();
                let _ = state.dex_pool.save_to_file(&dex_path);
                JsonRpcResponse::success(
                    req_id,
                    json!({
                        "ok": true,
                        "status": "LIQUIDITY_COMMITTED_ON_CHAIN",
                        "provider": trimmed_provider,
                        "deposited_eqx_atomic": amount_a.to_string(),
                        "deposited_usdt_atomic": amount_b.to_string(),
                        "minted_lp_shares": minted_lp.to_string(),
                        "new_reserve_eqx_atomic": state.dex_pool.reserve_a.to_string(),
                        "new_reserve_usdt_atomic": state.dex_pool.reserve_b.to_string()
                    }),
                )
            }

            "eqx_removeLiquidity" => {
                let Some(provider_addr) = Self::extract_dex_str(&req.params, &["provider", "address"], 0) else {
                    return JsonRpcResponse::error(req_id, -32602, "Missing provider EQX address");
                };
                let trimmed_provider = provider_addr.trim();
                if !is_valid_address_for_network(trimmed_provider, active_network) {
                    return JsonRpcResponse::error(req_id, -32602, "Invalid Equinox provider address");
                }
                let lp_shares = Self::extract_dex_u128(&req.params, &["lp_shares_atomic", "lp_shares"], 1).unwrap_or(0);

                let (pubkey, sig, nonce, expiry) = match Self::extract_dex_auth(&req.params) {
                    Ok(v) => v,
                    Err((code, msg)) => return JsonRpcResponse::error(req_id, code, msg),
                };
                let msg = Self::build_dex_remove_liquidity_message(
                    active_chain_id,
                    trimmed_provider,
                    lp_shares,
                    nonce,
                    expiry,
                );
                if let Err((code, err_msg)) = Self::verify_dex_signed_auth(
                    &state,
                    trimmed_provider,
                    active_network,
                    &pubkey,
                    &sig,
                    &msg,
                    nonce,
                    expiry,
                ) {
                    return JsonRpcResponse::error(req_id, code, err_msg);
                }

                let token_a = state.dex_pool.token_a.clone();
                let token_b = state.dex_pool.token_b.clone();
                let mut staged_pool = state.dex_pool.clone();
                let (out_a, out_b) = match staged_pool.remove_liquidity(trimmed_provider, lp_shares) {
                    Ok(outs) => outs,
                    Err(e) => return JsonRpcResponse::error(req_id, -32016, e),
                };

                if let Err(e) = Self::apply_root_dex_balances(
                    &mut state,
                    trimmed_provider,
                    &[],
                    &[(&token_a, out_a), (&token_b, out_b)],
                ) {
                    return JsonRpcResponse::error(req_id, -32016, e);
                }

                state.dex_pool = staged_pool;
                Self::record_root_dex_nonce(&mut state, pubkey, nonce);
                let dex_path = state.dex_state_path.clone();
                let _ = state.dex_pool.save_to_file(&dex_path);
                JsonRpcResponse::success(
                    req_id,
                    json!({
                        "ok": true,
                        "provider": trimmed_provider,
                        "withdrawn_a_atomic": out_a.to_string(),
                        "withdrawn_b_atomic": out_b.to_string(),
                        "reserve_a_atomic": state.dex_pool.reserve_a.to_string(),
                        "reserve_b_atomic": state.dex_pool.reserve_b.to_string()
                    }),
                )
            }

            "eqx_executeRouterSwap" | "eqx_executeSwap" => {
                let Some(token_in) = Self::extract_dex_str(&req.params, &["input_token", "token_in"], 0) else {
                    return JsonRpcResponse::error(req_id, -32602, "Missing input_token parameter");
                };
                let amount_in = Self::extract_dex_u128(&req.params, &["amount_in_atomic", "amount_in", "amount"], 1).unwrap_or(0);
                let min_out = Self::extract_dex_u128(&req.params, &["min_output_atomic", "min_out"], 2).unwrap_or(1);
                let Some(trader_addr) = Self::extract_dex_str(&req.params, &["trader", "address"], 3) else {
                    return JsonRpcResponse::error(req_id, -32001, "Unauthorized: missing required trader address");
                };
                let trimmed_trader = trader_addr.trim();
                if !is_valid_address_for_network(trimmed_trader, active_network) {
                    return JsonRpcResponse::error(req_id, -32602, "Invalid Equinox trader address");
                }

                let (pubkey, sig, nonce, expiry) = match Self::extract_dex_auth(&req.params) {
                    Ok(v) => v,
                    Err((code, msg)) => return JsonRpcResponse::error(req_id, code, msg),
                };
                let msg = Self::build_dex_execute_swap_message(
                    active_chain_id,
                    trimmed_trader,
                    token_in.trim(),
                    amount_in,
                    min_out,
                    nonce,
                    expiry,
                );
                if let Err((code, err_msg)) = Self::verify_dex_signed_auth(
                    &state,
                    trimmed_trader,
                    active_network,
                    &pubkey,
                    &sig,
                    &msg,
                    nonce,
                    expiry,
                ) {
                    return JsonRpcResponse::error(req_id, code, err_msg);
                }

                let token_in_norm = token_in.trim().to_ascii_uppercase();
                let token_out_sym = if token_in_norm == state.dex_pool.token_a {
                    state.dex_pool.token_b.clone()
                } else if token_in_norm == state.dex_pool.token_b {
                    state.dex_pool.token_a.clone()
                } else {
                    return JsonRpcResponse::error(
                        req_id,
                        -32017,
                        format!("Unsupported token '{}' for this pool", token_in.trim()),
                    );
                };

                let mut staged_pool = state.dex_pool.clone();
                let actual_out = match staged_pool.swap(&token_in_norm, amount_in, min_out) {
                    Ok(o) => o,
                    Err(e) => return JsonRpcResponse::error(req_id, -32017, e),
                };

                if let Err(e) = Self::apply_root_dex_balances(
                    &mut state,
                    trimmed_trader,
                    &[(&token_in_norm, amount_in)],
                    &[(&token_out_sym, actual_out)],
                ) {
                    return JsonRpcResponse::error(req_id, -32017, e);
                }

                state.dex_pool = staged_pool;
                Self::record_root_dex_nonce(&mut state, pubkey, nonce);
                let dex_path = state.dex_state_path.clone();
                let _ = state.dex_pool.save_to_file(&dex_path);
                JsonRpcResponse::success(
                    req_id,
                    json!({
                        "ok": true,
                        "status": "SWAP_EXECUTED_ON_CHAIN",
                        "trader": trimmed_trader,
                        "input_token": token_in_norm,
                        "amount_in_atomic": amount_in.to_string(),
                        "amount_out_atomic": actual_out.to_string(),
                        "amount_out_formatted": Self::format_atomic_to_eqx(actual_out as u64),
                        "new_reserve_eqx_atomic": state.dex_pool.reserve_a.to_string(),
                        "new_reserve_usdt_atomic": state.dex_pool.reserve_b.to_string()
                    }),
                )
            }

            "eqx_getDexQuote" => {
                let token_in = Self::extract_first_string_param(&req.params)
                    .unwrap_or_else(|| SYMBOL.to_string());
                let amount_in = Self::extract_second_u64_param(&req.params).unwrap_or(COIN);

                match state.dex_pool.get_swap_quote(&token_in, amount_in as u128) {
                    Ok(out) => JsonRpcResponse::success(
                        req_id,
                        json!({
                            "input_token": token_in,
                            "input_amount_atomic": amount_in,
                            "estimated_output_atomic": out as u64,
                            "estimated_output_formatted": Self::format_atomic_to_eqx(out as u64)
                        }),
                    ),
                    Err(e) => JsonRpcResponse::error(req_id, -32015, e),
                }
            }

            "eqx_getBlockByHeight" => {
                JsonRpcResponse::error(req_id, -32603, "Unreachable unlocked block handler")
            }

            "eqx_sendRawTransaction" | "eth_sendRawTransaction" => {
                let Some(raw_hex) = Self::extract_first_string_param(&req.params) else {
                    return JsonRpcResponse::error(req_id, -32602, "Hex raw_tx string required");
                };
                let clean_hex = raw_hex.trim().strip_prefix("0x").or_else(|| raw_hex.trim().strip_prefix("0X")).unwrap_or(raw_hex.trim());
                let Ok(tx_bytes) = hex::decode(clean_hex) else {
                    return JsonRpcResponse::error(req_id, -32602, "Invalid hex encoding");
                };
                let Ok(tx) = deserialize_bincode_bounded::<Transaction>(&tx_bytes, MAX_RPC_BODY_BYTES) else {
                    return JsonRpcResponse::error(req_id, -32602, "Bincode Transaction decode failed");
                };

                let current_height = state.best_height;
                let utxo_snapshot = state.utxo_set.clone();

                match state
                    .mempool
                    .add_transaction_verified(tx.clone(), &utxo_snapshot, current_height)
                {
                    Ok(txid) => {
                        state.tx_height_index.insert(txid, current_height);
                        if state.pending_p2p_relays.len() < 512 {
                            state.pending_p2p_relays.push_back(tx);
                        }
                        JsonRpcResponse::success(req_id, json!(hex::encode(txid)))
                    }
                    Err(e) => {
                        JsonRpcResponse::error(req_id, -32010, format!("Transaction rejected: {}", e))
                    }
                }
            }

            "eqx_getNodeStatus" | "eqx_getChainInfo" | "eqx_getMetrics" | "eqx_getExplorerStats" | "getblockchaininfo" => {
                let pending = state.mempool.len();
                let utxo_root_hex = hex::encode(state.utxo_set.compute_state_root());
                JsonRpcResponse::success(
                    req_id,
                    json!({
                        "network": active_network.as_str(),
                        "chain_id": active_chain_id,
                        "faucet_enabled": state.network_config.is_faucet_enabled(),
                        "token_name": TOKEN_NAME,
                        "symbol": SYMBOL,
                        "atomic_unit": atomic_unit,
                        "eqi_per_eqx": EQI_PER_EQX.to_string(),
                        "decimals": TOKEN_DECIMALS,
                        "max_supply_atomic": MAX_SUPPLY,
                        "max_supply_eqi": MAX_SUPPLY_EQI.to_string(),
                        "min_utxo_dust_eqi": MIN_UTXO_DUST_EQI as u64,
                        "script_versions": [
                            ScriptVersion::V1Ed25519.as_u8(),
                            ScriptVersion::V2HybridPq.as_u8()
                        ],
                        "tip_height": state.best_height,
                        "best_height": state.best_height,
                        "finalized_height": state.finalized_height,
                        "pending_txns": pending,
                        "mempool_tx_count": pending,
                        "utxo_count": state.utxo_set.len(),
                        "connected_peers": state.peer_count,
                        "active_peers": state.peer_count,
                        "utxo_root": utxo_root_hex,
                        "state_root": utxo_root_hex
                    }),
                )
            }

            "eqx_chainId" => JsonRpcResponse::success(req_id, json!(active_chain_id)),

            "eqx_createSessionGrant" => {
                let obj = match &req.params {
                    Value::Object(m) => Some(m),
                    Value::Array(arr) => arr.first().and_then(|v| v.as_object()),
                    _ => None,
                };
                let Some(map) = obj else {
                    return JsonRpcResponse::error(req_id, -32602, "Expected object params");
                };
                let decode_32 = |field: &str| -> Result<[u8; 32], String> {
                    let s = map.get(field).and_then(|v| v.as_str()).ok_or_else(|| format!("Missing {}", field))?;
                    let b = hex::decode(s.trim().trim_start_matches("0x")).map_err(|e| e.to_string())?;
                    b.try_into().map_err(|_| format!("{} must be 32 bytes", field))
                };
                let decode_u64 = |field: &str| -> Option<u64> {
                    map.get(field).and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
                };
                let owner_pubkey = match decode_32("owner_pubkey") {
                    Ok(k) => k,
                    Err(e) => return JsonRpcResponse::error(req_id, -32602, e),
                };
                let agent_pubkey = match decode_32("agent_pubkey") {
                    Ok(k) => k,
                    Err(e) => return JsonRpcResponse::error(req_id, -32602, e),
                };
                let owner_sig_hex = match map.get("owner_signature").and_then(|v| v.as_str()) {
                    Some(s) => s,
                    None => return JsonRpcResponse::error(req_id, -32602, "Missing owner_signature"),
                };
                let Ok(owner_signature) = hex::decode(owner_sig_hex.trim().trim_start_matches("0x")) else {
                    return JsonRpcResponse::error(req_id, -32602, "Invalid owner_signature hex");
                };
                let Some(max_spend_per_day) = decode_u64("max_spend_per_day") else {
                    return JsonRpcResponse::error(req_id, -32602, "Invalid max_spend_per_day");
                };
                let Some(total_spend_cap) = decode_u64("total_spend_cap") else {
                    return JsonRpcResponse::error(req_id, -32602, "Invalid total_spend_cap");
                };
                let Some(expires_at_height) = decode_u64("expires_at_height") else {
                    return JsonRpcResponse::error(req_id, -32602, "Invalid expires_at_height");
                };
                let grant = SessionKeyGrant {
                    owner_pubkey,
                    agent_pubkey,
                    max_spend_per_day,
                    total_spend_cap,
                    expires_at_height,
                    chain_id: decode_u64("chain_id").unwrap_or(active_chain_id),
                    owner_signature,
                };
                let best_height = state.best_height;
                match state.x402_session_tracker.register_grant(grant.clone(), best_height, active_chain_id) {
                    Ok(sid) => JsonRpcResponse::success(req_id, json!({
                        "session_id": hex::encode(sid),
                        "status": "active",
                        "chain_id": active_chain_id,
                        "max_spend_per_day": grant.max_spend_per_day.to_string(),
                        "total_spend_cap": grant.total_spend_cap.to_string(),
                        "expires_at_height": grant.expires_at_height,
                        "current_height": best_height
                    })),
                    Err(e) => JsonRpcResponse::error(req_id, -32010, e),
                }
            }

            "eqx_verifyX402Payment" => {
                let obj = match &req.params {
                    Value::Object(m) => Some(m),
                    Value::Array(arr) => arr.first().and_then(|v| v.as_object()),
                    _ => None,
                };
                let Some(map) = obj else {
                    return JsonRpcResponse::error(req_id, -32602, "Expected object params");
                };
                if let Some(raw_hex) = map.get("raw_tx").and_then(|v| v.as_str()) {
                    let Ok(bytes) = hex::decode(raw_hex.trim().trim_start_matches("0x")) else {
                        return JsonRpcResponse::error(req_id, -32602, "Invalid raw_tx hex");
                    };
                    let Ok(v3_tx) = deserialize_bincode_bounded::<HybridTransactionV3>(&bytes, MAX_RPC_BODY_BYTES) else {
                        return JsonRpcResponse::error(req_id, -32602, "Invalid HybridTransactionV3 payload");
                    };
                    if let Err(e) = v3_tx.verify_signatures_for_chain(active_chain_id) {
                        return JsonRpcResponse::error(req_id, -32010, e);
                    }
                    return JsonRpcResponse::success(req_id, json!({
                        "verified": true,
                        "protocol": "x402",
                        "tx_version": v3_tx.version,
                        "pq_hybrid_verified": true,
                        "txid": hex::encode(v3_tx.txid())
                    }));
                }

                let Some(sid_hex) = map.get("session_id").and_then(|v| v.as_str()) else {
                    return JsonRpcResponse::error(req_id, -32602, "Missing session_id or raw_tx");
                };
                let Ok(sid_vec) = hex::decode(sid_hex.trim().trim_start_matches("0x")) else {
                    return JsonRpcResponse::error(req_id, -32602, "Invalid session_id hex");
                };
                let Ok(sid) = <[u8; 32]>::try_from(sid_vec.as_slice()) else {
                    return JsonRpcResponse::error(req_id, -32602, "session_id must be 32 bytes");
                };
                let recipient = map.get("recipient").and_then(|v| v.as_str()).unwrap_or("");
                let amount_atomic = map.get("amount_atomic").and_then(|v| v.as_u64().or_else(|| v.as_str().and_then(|s| s.parse().ok()))).unwrap_or(0);
                if amount_atomic == 0 {
                    return JsonRpcResponse::error(req_id, -32602, "amount_atomic must be > 0");
                }
                let nonce = map.get("nonce").and_then(|v| v.as_str()).unwrap_or("").trim();
                if nonce.is_empty() {
                    return JsonRpcResponse::error(req_id, -32602, "x402 payment requires a non-empty replay protection nonce");
                }
                let resource = map.get("resource").and_then(|v| v.as_str()).unwrap_or("");
                let sig_hex = map.get("agent_signature").and_then(|v| v.as_str()).unwrap_or("");
                let Ok(sig_vec) = hex::decode(sig_hex.trim().trim_start_matches("0x")) else {
                    return JsonRpcResponse::error(req_id, -32602, "Invalid agent_signature hex");
                };
                let Ok(sig_arr) = <[u8; 64]>::try_from(sig_vec.as_slice()) else {
                    return JsonRpcResponse::error(req_id, -32602, "agent_signature must be 64 bytes");
                };
                let Some(rec) = state.x402_session_tracker.grants.get(&sid).cloned() else {
                    return JsonRpcResponse::error(req_id, -32004, "Unknown session_id");
                };
                if !verify_x402_agent_payment(&rec.grant.agent_pubkey, active_chain_id, &sid, recipient, amount_atomic, nonce, resource, &sig_arr) {
                    return JsonRpcResponse::error(req_id, -32010, "Invalid x402 agent signature");
                }
                let nkey = {
                    let mut nbuf = sid.to_vec();
                    nbuf.extend_from_slice(nonce.as_bytes());
                    sha256d_tagged(b"EQX_X402_NONCE_V1", &nbuf)
                };
                if state.x402_spent_nonces.contains(&nkey) {
                    return JsonRpcResponse::error(req_id, -32010, "x402 nonce already settled");
                }
                let best_height = state.best_height;
                match state.x402_session_tracker.record_spend_by_id(&sid, amount_atomic, best_height) {
                    Ok((rem_day, rem_total)) => {
                        if state.x402_spent_nonces.len() >= 10_000 {
                            state.x402_spent_nonces.clear();
                        }
                        state.x402_spent_nonces.insert(nkey);
                        JsonRpcResponse::success(req_id, json!({
                            "verified": true,
                            "settled": true,
                            "protocol": "x402",
                            "session_id": hex::encode(sid),
                            "remaining_today": rem_day.to_string(),
                            "remaining_total": rem_total.to_string()
                        }))
                    }
                    Err(e) => JsonRpcResponse::error(req_id, -32010, e),
                }
            }

            other => {
                JsonRpcResponse::error(req_id, -32601, format!("Method not found: '{}'", other))
            }
        }
    }

    fn handle_get_transaction_by_hash_unlocked(
        req_id: Value,
        params: &Value,
        shared_state: &Arc<Mutex<RpcSharedState>>,
    ) -> JsonRpcResponse {
        let Some(tx_hex) = Self::extract_first_string_param(params) else {
            return JsonRpcResponse::error(req_id, -32602, "Missing TxHash parameter");
        };
        let clean = tx_hex
            .trim()
            .strip_prefix("0x")
            .or_else(|| tx_hex.trim().strip_prefix("0X"))
            .unwrap_or(tx_hex.trim());
        let Ok(bytes) = hex::decode(clean) else {
            return JsonRpcResponse::error(req_id, -32602, "Invalid hex TxHash");
        };
        if bytes.len() != 32 {
            return JsonRpcResponse::error(req_id, -32602, "TxHash must be 32 bytes");
        }
        let mut target_txid = [0u8; 32];
        target_txid.copy_from_slice(&bytes);

        let disk_lookup = {
            let Ok(state) = shared_state.lock() else {
                return JsonRpcResponse::error(req_id, -32603, "Internal node state lock error");
            };

            if let Some(mem_tx) = state.mempool.get_transaction(&target_txid) {
                let out_sum = mem_tx.total_output_amount().unwrap_or(0);
                return JsonRpcResponse::success(
                    req_id,
                    json!({
                        "txid": hex::encode(target_txid),
                        "status": "PENDING_MEMPOOL",
                        "confirmations": 0,
                        "block_height": Value::Null,
                        "fee_atomic": mem_tx.fee,
                        "total_output_atomic": out_sum,
                        "timestamp": mem_tx.timestamp
                    }),
                );
            }

            state.tx_height_index.get(&target_txid).and_then(|&indexed_h| {
                let storage = state.storage.as_ref()?;
                let loc = storage.get_block_location_by_height(indexed_h)?;
                Some((
                    indexed_h,
                    state.best_height,
                    state.finalized_height,
                    loc,
                    storage.data_dir().to_path_buf(),
                    storage.magic_bytes(),
                ))
            })
        };

        if let Some((indexed_h, best_h, fin_h, loc, data_dir, magic_bytes)) = disk_lookup {
            if let Ok(blk) = FlatFileStorage::read_block_from_dir(&data_dir, magic_bytes, &loc) {
                for tx in &blk.transactions {
                    if tx.txid() == target_txid {
                        let confs = best_h.saturating_sub(indexed_h) + 1;
                        let out_sum = tx.total_output_amount().unwrap_or(0);
                        return JsonRpcResponse::success(
                            req_id,
                            json!({
                                "txid": hex::encode(target_txid),
                                "status": if indexed_h <= fin_h { "FINALIZED" } else { "CONFIRMED" },
                                "lookup_mode": "O1_HASH_INDEX_LOCK_FREE_DISK",
                                "confirmations": confs,
                                "block_height": indexed_h,
                                "block_hash": hex::encode(blk.hash()),
                                "fee_atomic": tx.fee,
                                "total_output_atomic": out_sum,
                                "timestamp": tx.timestamp
                            }),
                        );
                    }
                }
            }
        }

        JsonRpcResponse::error(req_id, -32004, "Transaction not found")
    }

    fn handle_get_block_by_height_unlocked(
        req_id: Value,
        params: &Value,
        shared_state: &Arc<Mutex<RpcSharedState>>,
    ) -> JsonRpcResponse {
        let lookup = {
            let Ok(state) = shared_state.lock() else {
                return JsonRpcResponse::error(req_id, -32603, "Internal node state lock error");
            };
            let height = Self::extract_first_u64_param(params).unwrap_or(state.best_height);
            let Some(storage) = &state.storage else {
                return JsonRpcResponse::error(req_id, -32001, "Block disk storage not attached");
            };
            (
                height,
                storage.get_block_location_by_height(height),
                storage.data_dir().to_path_buf(),
                storage.magic_bytes(),
            )
        };

        let (height, loc_opt, data_dir, magic_bytes) = lookup;
        let Some(loc) = loc_opt else {
            return JsonRpcResponse::error(
                req_id,
                -32004,
                format!("Block #{} not found: block index missing", height),
            );
        };

        match FlatFileStorage::read_block_from_dir(&data_dir, magic_bytes, &loc) {
            Ok(block) => JsonRpcResponse::success(
                req_id,
                json!({
                    "height": block.header.height,
                    "hash": hex::encode(block.hash()),
                    "prev_block_hash": hex::encode(block.header.prev_block_hash),
                    "merkle_root": hex::encode(block.header.merkle_root),
                    "utxo_root": hex::encode(block.header.utxo_root),
                    "timestamp": block.header.timestamp,
                    "difficulty_target": block.header.difficulty_target,
                    "nonce": block.header.nonce,
                    "tx_count": block.transactions.len(),
                    "min_utxo_dust_eqi": MIN_UTXO_DUST_EQI as u64,
                    "script_versions": [
                        ScriptVersion::V1Ed25519.as_u8(),
                        ScriptVersion::V2HybridPq.as_u8()
                    ]
                }),
            ),
            Err(e) => JsonRpcResponse::error(
                req_id,
                -32004,
                format!("Block #{} not found: {}", height, e),
            ),
        }
    }

    fn handle_get_block_header_unlocked(
        req_id: Value,
        params: &Value,
        shared_state: &Arc<Mutex<RpcSharedState>>,
    ) -> JsonRpcResponse {
        let lookup = {
            let Ok(state) = shared_state.lock() else {
                return JsonRpcResponse::error(req_id, -32603, "Internal node state lock error");
            };
            let Some(storage) = &state.storage else {
                return JsonRpcResponse::error(req_id, -32001, "Block disk storage not attached");
            };
            let loc_opt = if let Some(h) = Self::extract_first_u64_param(params) {
                storage.get_block_location_by_height(h)
            } else if let Some(hash_str) = Self::extract_first_string_param(params) {
                let clean = hash_str
                    .trim()
                    .strip_prefix("0x")
                    .or_else(|| hash_str.trim().strip_prefix("0X"))
                    .unwrap_or(hash_str.trim());
                let Ok(bytes) = hex::decode(clean) else {
                    return JsonRpcResponse::error(req_id, -32602, "Invalid block hash hex");
                };
                let Ok(hash_arr) = <[u8; 32]>::try_from(bytes.as_slice()) else {
                    return JsonRpcResponse::error(req_id, -32602, "Block hash must be 32 bytes");
                };
                storage.get_block_location_by_hash(&hash_arr)
            } else {
                storage.get_block_location_by_height(state.best_height)
            };
            (
                state.best_height,
                loc_opt,
                storage.data_dir().to_path_buf(),
                storage.magic_bytes(),
            )
        };

        let (best_height, loc_opt, data_dir, magic_bytes) = lookup;
        let Some(loc) = loc_opt else {
            return JsonRpcResponse::error(req_id, -32004, "Block header not found");
        };
        match FlatFileStorage::read_block_from_dir(&data_dir, magic_bytes, &loc) {
            Ok(block) => JsonRpcResponse::success(
                req_id,
                json!({
                    "version": block.header.version,
                    "height": block.header.height,
                    "hash": hex::encode(block.hash()),
                    "prev_block_hash": hex::encode(block.header.prev_block_hash),
                    "merkle_root": hex::encode(block.header.merkle_root),
                    "utxo_root": hex::encode(block.header.utxo_root),
                    "timestamp": block.header.timestamp,
                    "difficulty_target": block.header.difficulty_target,
                    "nonce": block.header.nonce,
                    "tx_count": block.transactions.len(),
                    "confirmations": best_height.saturating_sub(block.header.height).saturating_add(1),
                    "min_utxo_dust_eqi": MIN_UTXO_DUST_EQI as u64,
                    "script_versions": [
                        ScriptVersion::V1Ed25519.as_u8(),
                        ScriptVersion::V2HybridPq.as_u8()
                    ]
                }),
            ),
            Err(e) => JsonRpcResponse::error(req_id, -32004, format!("Block header error: {}", e)),
        }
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

    pub fn format_atomic_to_eqx(atomic: u64) -> String {
        let whole = atomic / COIN;
        let frac = atomic % COIN;
        format!("{}.{:08}", whole, frac)
    }

    fn extract_dex_str(params: &Value, keys: &[&str], pos: usize) -> Option<String> {
        let obj = match params {
            Value::Object(m) => Some(m),
            Value::Array(arr) => arr.first().and_then(|v| v.as_object()),
            _ => None,
        };
        if let Some(map) = obj {
            for &k in keys {
                if let Some(s) = map.get(k).and_then(|v| v.as_str()) {
                    return Some(s.to_string());
                }
            }
        }
        params
            .as_array()
            .and_then(|a| a.get(pos))
            .and_then(|v| v.as_str())
            .map(|s| s.to_string())
    }

    fn extract_dex_u128(params: &Value, keys: &[&str], pos: usize) -> Option<u128> {
        let parse_v = |v: &Value| -> Option<u128> {
            v.as_u64()
                .map(|n| n as u128)
                .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u128>().ok()))
        };
        let obj = match params {
            Value::Object(m) => Some(m),
            Value::Array(arr) => arr.first().and_then(|v| v.as_object()),
            _ => None,
        };
        if let Some(map) = obj {
            for &k in keys {
                if let Some(val) = map.get(k).and_then(parse_v) {
                    return Some(val);
                }
            }
        }
        params.as_array().and_then(|a| a.get(pos)).and_then(parse_v)
    }

    fn extract_dex_auth(
        params: &Value,
    ) -> Result<(PublicKeyBytes, SignatureBytes, u64, u64), (i32, String)> {
        let pk_hex = Self::extract_dex_str(params, &["owner_pubkey", "public_key", "pubkey"], 99)
            .ok_or_else(|| {
                (
                    -32001,
                    "Unauthorized: missing required 'owner_pubkey' / 'public_key'".to_string(),
                )
            })?;
        let sig_hex =
            Self::extract_dex_str(params, &["owner_signature", "signature", "sig"], 99)
                .ok_or_else(|| {
                    (
                        -32001,
                        "Unauthorized: missing required 'owner_signature' / 'signature'".to_string(),
                    )
                })?;
        let decode_fixed = |raw: &str, label: &str, expected: usize| -> Result<Vec<u8>, (i32, String)> {
            let clean = raw
                .trim()
                .strip_prefix("0x")
                .or_else(|| raw.trim().strip_prefix("0X"))
                .unwrap_or(raw.trim());
            let b = hex::decode(clean)
                .map_err(|_| (-32602, format!("Invalid hex for {}", label)))?;
            if b.len() != expected {
                return Err((-32602, format!("{} must be {} bytes", label, expected)));
            }
            Ok(b)
        };
        let pk_bytes = decode_fixed(&pk_hex, "owner_pubkey", 32)?;
        let sig_bytes = decode_fixed(&sig_hex, "owner_signature", 64)?;
        let pk: PublicKeyBytes = pk_bytes.try_into().unwrap();
        let sig: SignatureBytes = sig_bytes.try_into().unwrap();
        let nonce = Self::extract_dex_u128(params, &["nonce"], 99)
            .and_then(|v| u64::try_from(v).ok())
            .ok_or_else(|| {
                (
                    -32001,
                    "Unauthorized: missing required u64 'nonce'".to_string(),
                )
            })?;
        let expiry = Self::extract_dex_u128(params, &["expiry", "expiry_unix"], 99)
            .and_then(|v| u64::try_from(v).ok())
            .ok_or_else(|| {
                (
                    -32001,
                    "Unauthorized: missing required u64 'expiry'".to_string(),
                )
            })?;
        Ok((pk, sig, nonce, expiry))
    }

    pub fn build_dex_add_liquidity_message(
        chain_id: u64,
        provider: &str,
        amount_a: u128,
        amount_b: u128,
        nonce: u64,
        expiry: u64,
    ) -> Vec<u8> {
        let mut buf = Vec::with_capacity(128);
        buf.extend_from_slice(b"EQX_DEFI_AUTH_V1:ADD_LIQUIDITY:");
        buf.extend_from_slice(&chain_id.to_le_bytes());
        buf.extend_from_slice(&(provider.trim().len() as u32).to_le_bytes());
        buf.extend_from_slice(provider.trim().as_bytes());
        buf.extend_from_slice(&amount_a.to_le_bytes());
        buf.extend_from_slice(&amount_b.to_le_bytes());
        buf.extend_from_slice(&nonce.to_le_bytes());
        buf.extend_from_slice(&expiry.to_le_bytes());
        buf
    }

    pub fn build_dex_remove_liquidity_message(
        chain_id: u64,
        provider: &str,
        lp_shares: u128,
        nonce: u64,
        expiry: u64,
    ) -> Vec<u8> {
        let mut buf = Vec::with_capacity(128);
        buf.extend_from_slice(b"EQX_DEFI_AUTH_V1:REMOVE_LIQUIDITY:");
        buf.extend_from_slice(&chain_id.to_le_bytes());
        buf.extend_from_slice(&(provider.trim().len() as u32).to_le_bytes());
        buf.extend_from_slice(provider.trim().as_bytes());
        buf.extend_from_slice(&lp_shares.to_le_bytes());
        buf.extend_from_slice(&nonce.to_le_bytes());
        buf.extend_from_slice(&expiry.to_le_bytes());
        buf
    }

    pub fn build_dex_execute_swap_message(
        chain_id: u64,
        trader: &str,
        input_token: &str,
        amount_in: u128,
        min_out: u128,
        nonce: u64,
        expiry: u64,
    ) -> Vec<u8> {
        let norm_tok = input_token.trim().to_ascii_uppercase();
        let mut buf = Vec::with_capacity(128);
        buf.extend_from_slice(b"EQX_DEFI_AUTH_V1:EXECUTE_SWAP:");
        buf.extend_from_slice(&chain_id.to_le_bytes());
        buf.extend_from_slice(&(trader.trim().len() as u32).to_le_bytes());
        buf.extend_from_slice(trader.trim().as_bytes());
        buf.extend_from_slice(&(norm_tok.len() as u32).to_le_bytes());
        buf.extend_from_slice(norm_tok.as_bytes());
        buf.extend_from_slice(&amount_in.to_le_bytes());
        buf.extend_from_slice(&min_out.to_le_bytes());
        buf.extend_from_slice(&nonce.to_le_bytes());
        buf.extend_from_slice(&expiry.to_le_bytes());
        buf
    }

    #[allow(clippy::too_many_arguments)]
    fn verify_dex_signed_auth(
        state: &RpcSharedState,
        actor_addr: &str,
        network: Network,
        pubkey: &PublicKeyBytes,
        sig: &SignatureBytes,
        msg: &[u8],
        nonce: u64,
        expiry: u64,
    ) -> Result<(), (i32, String)> {
        if nonce == 0 {
            return Err((-32602, "Replay-resistant nonce must be greater than zero".to_string()));
        }
        let now = Self::current_unix_timestamp();
        if expiry == 0 || now > expiry {
            return Err((
                -32001,
                "Signed DeFi request has expired or missing valid expiry".to_string(),
            ));
        }
        let owns = verify_address_ownership_for_network(actor_addr, pubkey, network)
            .map_err(|e| (-32602, e))?;
        if !owns {
            return Err((
                -32001,
                "Unauthorized: public key does not derive the expected actor address".to_string(),
            ));
        }
        if state.dex_used_nonces.contains(&(*pubkey, nonce)) {
            return Err((
                -32001,
                format!("Replay detected: nonce {} already consumed", nonce),
            ));
        }
        if !verify_signature(pubkey, msg, sig) {
            return Err((-32001, "Unauthorized: invalid Ed25519 DeFi signature".to_string()));
        }
        Ok(())
    }

    fn record_root_dex_nonce(state: &mut RpcSharedState, pubkey: [u8; 32], nonce: u64) {
        const MAX_ROOT_DEX_NONCES: usize = 100_000;
        let key = (pubkey, nonce);
        if state.dex_used_nonces.contains(&key) {
            return;
        }
        while state.dex_used_nonces.len() >= MAX_ROOT_DEX_NONCES {
            if let Some(oldest) = state.dex_nonce_order.pop_front() {
                state.dex_used_nonces.remove(&oldest);
            } else {
                break;
            }
        }
        if state.dex_used_nonces.insert(key) {
            state.dex_nonce_order.push_back(key);
        }
    }

    fn apply_root_dex_balances(
        state: &mut RpcSharedState,
        actor_addr: &str,
        debits: &[(&str, u128)],
        credits: &[(&str, u128)],
    ) -> Result<(), String> {
        let is_eqx = |s: &str| matches!(s.trim().to_ascii_uppercase().as_str(), "EQX" | "TEQX");
        let escrow_h160 = {
            let d = sha256d_tagged(b"EQX_ROOT_DEX_ESCROW_V1", b"EQX_USDT");
            let mut out = [0u8; 20];
            out.copy_from_slice(&d[..20]);
            out
        };
        let escrow_addr = hash160_to_address_for_network(&escrow_h160, &state.network_config);

        let mut staged_utxo = state.utxo_set.clone();
        let mut staged_tokens = state.dex_token_balances.clone();

        for &(sym, amt) in debits {
            if amt == 0 {
                continue;
            }
            if is_eqx(sym) {
                let debit_u64 =
                    u64::try_from(amt).map_err(|_| "EQX debit exceeds u64 supply".to_string())?;
                let mut candidates: Vec<(OutPoint, TxOutput)> = staged_utxo
                    .utxos
                    .iter()
                    .filter(|(_, out)| {
                        out.recipient_address == actor_addr && out.is_spendable_at(state.best_height)
                    })
                    .map(|(op, out)| (op.clone(), out.clone()))
                    .collect();
                candidates.sort_by(|a, b| a.0.cmp(&b.0));
                let mut accum = 0u64;
                let mut spent = Vec::new();
                for (op, out) in candidates {
                    accum = accum
                        .checked_add(out.amount)
                        .ok_or_else(|| "UTXO balance sum overflow".to_string())?;
                    spent.push(op);
                    if accum >= debit_u64 {
                        break;
                    }
                }
                if accum < debit_u64 {
                    return Err(format!(
                        "Insufficient EQX balance: available {}, required {}",
                        accum, debit_u64
                    ));
                }
                for op in spent {
                    staged_utxo.remove_utxo(&op);
                }
                let change = accum - debit_u64;
                if (change as u128) >= crate::config::MIN_UTXO_DUST_EQI {
                    state.dex_utxo_nonce = state.dex_utxo_nonce.wrapping_add(1);
                    let txid = sha256d_tagged(
                        b"EQX_ROOT_DEX_CHG_V1",
                        &state.dex_utxo_nonce.to_le_bytes(),
                    );
                    staged_utxo.add_utxo_checked(
                        OutPoint::new(txid, 0),
                        TxOutput::new(change, actor_addr.to_string()),
                    )?;
                }
                state.dex_utxo_nonce = state.dex_utxo_nonce.wrapping_add(1);
                let esc_txid = sha256d_tagged(
                    b"EQX_ROOT_DEX_ESC_V1",
                    &state.dex_utxo_nonce.to_le_bytes(),
                );
                staged_utxo.add_utxo_checked(
                    OutPoint::new(esc_txid, 0),
                    TxOutput::new(debit_u64, escrow_addr.clone()),
                )?;
            } else {
                let key = (sym.trim().to_ascii_uppercase(), actor_addr.to_string());
                let cur = staged_tokens.get(&key).copied().unwrap_or(0);
                let next = cur.checked_sub(amt).ok_or_else(|| {
                    format!(
                        "Insufficient {} balance: available {}, required {}",
                        key.0, cur, amt
                    )
                })?;
                if next == 0 {
                    staged_tokens.remove(&key);
                } else {
                    staged_tokens.insert(key, next);
                }
            }
        }

        for &(sym, amt) in credits {
            if amt == 0 {
                continue;
            }
            if is_eqx(sym) {
                let credit_u64 =
                    u64::try_from(amt).map_err(|_| "EQX credit exceeds u64 supply".to_string())?;
                let mut esc_candidates: Vec<(OutPoint, TxOutput)> = staged_utxo
                    .utxos
                    .iter()
                    .filter(|(_, out)| out.recipient_address == escrow_addr)
                    .map(|(op, out)| (op.clone(), out.clone()))
                    .collect();
                esc_candidates.sort_by(|a, b| a.0.cmp(&b.0));
                let mut esc_accum = 0u64;
                let mut esc_spent = Vec::new();
                for (op, out) in esc_candidates {
                    esc_accum = esc_accum.saturating_add(out.amount);
                    esc_spent.push(op);
                    if esc_accum >= credit_u64 {
                        break;
                    }
                }
                for op in esc_spent {
                    staged_utxo.remove_utxo(&op);
                }
                let esc_remainder = esc_accum.saturating_sub(credit_u64);
                if (esc_remainder as u128) >= crate::config::MIN_UTXO_DUST_EQI {
                    state.dex_utxo_nonce = state.dex_utxo_nonce.wrapping_add(1);
                    let esc_txid = sha256d_tagged(
                        b"EQX_ROOT_DEX_ECHG_V1",
                        &state.dex_utxo_nonce.to_le_bytes(),
                    );
                    staged_utxo.add_utxo_checked(
                        OutPoint::new(esc_txid, 0),
                        TxOutput::new(esc_remainder, escrow_addr.clone()),
                    )?;
                } else if esc_accum < credit_u64 {
                    let shortfall = credit_u64 - esc_accum;
                    let cur_supply = staged_utxo.verify_supply_invariant().unwrap_or(0);
                    let next_supply = cur_supply
                        .checked_add(shortfall)
                        .ok_or_else(|| "Supply overflow on DEX payout".to_string())?;
                    if next_supply > MAX_SUPPLY {
                        return Err("DEX payout would exceed MAX_SUPPLY cap".to_string());
                    }
                }
                state.dex_utxo_nonce = state.dex_utxo_nonce.wrapping_add(1);
                let out_txid = sha256d_tagged(
                    b"EQX_ROOT_DEX_PAY_V1",
                    &state.dex_utxo_nonce.to_le_bytes(),
                );
                staged_utxo.add_utxo_checked(
                    OutPoint::new(out_txid, 0),
                    TxOutput::new(credit_u64, actor_addr.to_string()),
                )?;
            } else {
                let key = (sym.trim().to_ascii_uppercase(), actor_addr.to_string());
                let cur = staged_tokens.get(&key).copied().unwrap_or(0);
                let next = cur
                    .checked_add(amt)
                    .ok_or_else(|| format!("{} balance overflow", key.0))?;
                staged_tokens.insert(key, next);
            }
        }

        staged_utxo.verify_supply_invariant()?;
        state.utxo_set = staged_utxo;
        state.dex_token_balances = staged_tokens;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_public_rpc_bind_requires_bearer_token() {
        assert!(RpcServer::validate_bind_policy("127.0.0.1:8545", false).is_ok());
        assert!(RpcServer::validate_bind_policy("[::1]:8545", false).is_ok());
        assert!(RpcServer::validate_bind_policy("0.0.0.0:8545", false).is_err());
        assert!(RpcServer::validate_bind_policy("0.0.0.0:8545", true).is_ok());
    }

    #[test]
    fn test_rpc_cex_aliases_rate_limiter_and_supply_endpoints() {
        let shared = Arc::new(Mutex::new(RpcSharedState::new(
            UtxoSet::new(),
            Mempool::new(),
            None,
            100,
            90,
            8,
        )));

        let req_blk = r#"{"jsonrpc":"2.0","id":1,"method":"getblockcount","params":[]}"#;
        let resp_blk = RpcServer::process_json_rpc_payload(req_blk, &shared);
        assert_eq!(resp_blk.result, Some(json!("0x64")));

        let (supply_txt, _) =
            RpcServer::handle_rest_get_query("/api/v1/total_supply", &shared).unwrap();
        assert_eq!(supply_txt, "21000000.00000000");

        let mut limiter = IpRateLimiter::default();
        for _ in 0..MAX_RPC_REQUESTS_PER_MINUTE {
            assert!(limiter.check_and_increment("203.0.113.5", 1_000));
        }
        assert!(!limiter.check_and_increment("203.0.113.5", 1_000));
    }

    #[test]
    fn test_localhost_rate_limit_and_eviction() {
        let mut limiter = IpRateLimiter::default();
        for ip in ["127.0.0.1", "::1", "localhost"] {
            for _ in 0..MAX_RPC_REQUESTS_PER_MINUTE {
                assert!(limiter.check_and_increment(ip, 1_000));
            }
            assert!(!limiter.check_and_increment(ip, 1_000));
        }

        // Fill table up to MAX_TRACKED_RATE_LIMIT_IPS
        for i in 0..MAX_TRACKED_RATE_LIMIT_IPS {
            let ip = format!("10.0.{}.{}", (i / 256) % 256, i % 256);
            limiter.check_and_increment(&ip, 1_000);
        }

        // New IP must not be locked out due to state exhaustion
        assert!(limiter.check_and_increment("198.51.100.1", 1_000));
    }

    #[test]
    fn test_mainnet_faucet_lock() {
        let mainnet_cfg = NetworkConfig::mainnet();
        assert!(!mainnet_cfg.faucet_enabled);
        assert!(!mainnet_cfg.is_faucet_enabled());

        let mainnet_shared = Arc::new(Mutex::new(RpcSharedState::new_with_network(
            UtxoSet::new(),
            Mempool::with_network(&mainnet_cfg),
            None,
            100,
            90,
            8,
            mainnet_cfg.clone(),
            std::env::temp_dir().join("eqx_rpc_mainnet_faucet_test"),
        )));

        // Every faucet / test-mint endpoint must strictly return an error on Mainnet
        for method in ["eqx_evmFund", "eqx_faucet", "eqx_testMint", "eqx_faucetMint"] {
            let fund_req = format!(
                r#"{{"jsonrpc":"2.0","id":42,"method":"{}","params":{{"address":"0x1111111111111111111111111111111111111111"}}}}"#,
                method
            );
            let resp = RpcServer::process_json_rpc_payload(&fund_req, &mainnet_shared);
            assert!(
                resp.error.is_some(),
                "Mainnet must reject faucet method {}",
                method
            );
            assert!(resp.error.unwrap().message.contains("disabled on mainnet"));
        }

        // Testnet allows faucet calls and reports Public Testnet chain_id (9333 / 0x2475)
        let testnet_cfg = NetworkConfig::testnet();
        assert!(testnet_cfg.faucet_enabled);
        let testnet_shared = Arc::new(Mutex::new(RpcSharedState::new_with_network(
            UtxoSet::new(),
            Mempool::with_network(&testnet_cfg),
            None,
            10,
            0,
            1,
            testnet_cfg.clone(),
            std::env::temp_dir().join("eqx_rpc_testnet_faucet_test"),
        )));

        let evm_fund_req = r#"{"jsonrpc":"2.0","id":43,"method":"eqx_evmFund","params":{"address":"0x1111111111111111111111111111111111111111"}}"#;
        let testnet_resp = RpcServer::process_json_rpc_payload(evm_fund_req, &testnet_shared);
        assert!(testnet_resp.error.is_none());
        assert_eq!(testnet_resp.result.unwrap()["ok"], true);

        let chain_req = r#"{"jsonrpc":"2.0","id":44,"method":"eth_chainId","params":[]}"#;
        assert_eq!(
            RpcServer::process_json_rpc_payload(chain_req, &mainnet_shared).result,
            Some(json!("0x2475"))
        );
        assert_eq!(
            RpcServer::process_json_rpc_payload(chain_req, &testnet_shared).result,
            Some(json!("0x2475"))
        );

        // Testnet eqx_faucet / eqx_testMint accept both teqx... and standard E... wallet addresses
        {
            use crate::crypto::keys::KeyPair;
            use crate::wallet::address::{pubkey_to_address, pubkey_to_address_for_network};
            let kp = KeyPair::generate();
            let teqx_addr = pubkey_to_address_for_network(&kp.public_key(), &testnet_cfg);
            let e_addr = pubkey_to_address(&kp.public_key());
            let eqx_addr = pubkey_to_address_for_network(&kp.public_key(), &mainnet_cfg);

            let r1 = RpcServer::process_json_rpc_payload(
                &format!(r#"{{"jsonrpc":"2.0","id":45,"method":"eqx_faucet","params":["{}"]}}"#, teqx_addr),
                &testnet_shared,
            );
            assert!(r1.error.is_none());
            let r2 = RpcServer::process_json_rpc_payload(
                &format!(r#"{{"jsonrpc":"2.0","id":46,"method":"eqx_testMint","params":["{}"]}}"#, e_addr),
                &testnet_shared,
            );
            assert!(r2.error.is_none());
            let r_cross = RpcServer::process_json_rpc_payload(
                &format!(r#"{{"jsonrpc":"2.0","id":47,"method":"eqx_faucet","params":["{}"]}}"#, eqx_addr),
                &testnet_shared,
            );
            assert!(r_cross.error.is_some());
        }
    }

    #[test]
    fn test_case_insensitive_hex_prefix_handling() {
        let shared = Arc::new(Mutex::new(RpcSharedState::new(
            UtxoSet::new(),
            Mempool::new(),
            None,
            100,
            90,
            8,
        )));

        // Uppercase 0X prefix should not return "Invalid hex TxHash" error
        let req = r#"{"jsonrpc":"2.0","id":1,"method":"eqx_getTransactionByHash","params":["0X112233445566778899001122334455667788990011223344556677889900aabb"]}"#;
        let resp = RpcServer::process_json_rpc_payload(req, &shared);
        // It correctly parsed hex (returns -32004 Transaction not found, rather than -32602 Invalid hex)
        assert_eq!(resp.error.unwrap().code, -32004);
    }

    #[test]
    fn test_send_raw_transaction_accepts_super_wallet_bincode_tx() {
        use crate::crypto::keys::KeyPair;
        use crate::primitives::transaction::TxInput;
        use crate::wallet::address::pubkey_to_address;

        let mainnet_cfg = NetworkConfig::mainnet();
        let sender_kp = KeyPair::from_secret_bytes([0x24u8; 32]);
        let recipient_kp = KeyPair::from_secret_bytes([0x55u8; 32]);
        let sender_addr = pubkey_to_address(&sender_kp.public_key());
        let recipient_addr = pubkey_to_address(&recipient_kp.public_key());

        let op = OutPoint::new([0xABu8; 32], 0);
        let mut utxo_set = UtxoSet::new();
        utxo_set.add_utxo(op.clone(), TxOutput::new(50_0000_0000, sender_addr.clone()));

        let mut tx = Transaction::new_for_chain(
            vec![TxInput::new(op, sender_kp.public_key())],
            vec![
                TxOutput::new(12_5000_0000, recipient_addr),
                TxOutput::new(50_0000_0000 - 12_5000_0000 - 10_000, sender_addr),
            ],
            1_763_000_000,
            10_000,
            mainnet_cfg.chain_id,
        );
        tx.sign_input_for_chain(0, &sender_kp, mainnet_cfg.chain_id).unwrap();

        let raw_bytes = bincode::serialize(&tx).unwrap();
        let raw_hex = format!("0x{}", hex::encode(&raw_bytes));

        let shared = Arc::new(Mutex::new(RpcSharedState::new_with_network(
            utxo_set,
            Mempool::with_network(&mainnet_cfg),
            None,
            10,
            0,
            1,
            mainnet_cfg,
            std::env::temp_dir().join("eqx_rpc_super_wallet_compat"),
        )));

        let rpc_req = format!(
            r#"{{"jsonrpc":"2.0","id":1,"method":"eqx_sendRawTransaction","params":["{}"]}}"#,
            raw_hex
        );
        let resp = RpcServer::process_json_rpc_payload(&rpc_req, &shared);
        assert!(resp.error.is_none(), "eqx_sendRawTransaction error: {:?}", resp.error);
        assert_eq!(resp.result.unwrap(), json!(hex::encode(tx.txid())));
    }

    #[test]
    fn test_http_rpc_blocks_csrf_plain_text_and_unauthenticated_token_dispatch() {
        use crate::crypto::keys::KeyPair;
        use crate::token_auth::build_deploy_message_with_network;
        use crate::wallet::address::pubkey_to_address_for_network;

        let mainnet_cfg = NetworkConfig::mainnet();
        let test_dir = std::env::temp_dir().join("eqx_rpc_csrf_bearer_test");
        let _ = std::fs::remove_dir_all(&test_dir);
        let mut shared_inner = RpcSharedState::new_with_network(
            UtxoSet::new(),
            Mempool::with_network(&mainnet_cfg),
            None,
            10,
            0,
            1,
            mainnet_cfg.clone(),
            test_dir.clone(),
        );
        shared_inner.required_api_bearer_token = Some("super-secret-rpc-token".to_string());
        let shared = Arc::new(Mutex::new(shared_inner));

        let alice = KeyPair::from_secret_bytes([0x44u8; 32]);
        let alice_addr = pubkey_to_address_for_network(&alice.public_key(), &mainnet_cfg);
        let expiry = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
            + 300;
        let deploy_msg = build_deploy_message_with_network(
            Network::Mainnet,
            mainnet_cfg.chain_id,
            &alice_addr,
            "GuardCoin",
            "GRD",
            6,
            1_000_000,
            1,
            expiry,
        );
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 99,
            "method": "eqx_deployToken",
            "params": {
                "creator": alice_addr,
                "name": "GuardCoin",
                "ticker": "GRD",
                "decimals": 6,
                "total_supply": "1000000",
                "nonce": 1,
                "expiry": expiry,
                "public_key": hex::encode(alice.public_key()),
                "signature": hex::encode(alice.sign(&deploy_msg))
            }
        })
        .to_string();

        // 1. text/plain + cross-site Origin must be rejected (403 on evil Origin, 415 on text/plain)
        let evil_origin_req = format!(
            "POST / HTTP/1.1\r\nHost: 127.0.0.1:9333\r\nOrigin: https://evil.example\r\nContent-Type: text/plain\r\nAuthorization: Bearer super-secret-rpc-token\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let resp_evil = RpcServer::evaluate_raw_http_request(&evil_origin_req, &shared);
        assert_eq!(resp_evil.status_code, 403);

        let text_plain_req = format!(
            "POST / HTTP/1.1\r\nHost: 127.0.0.1:9333\r\nOrigin: http://localhost:3000\r\nContent-Type: text/plain\r\nAuthorization: Bearer super-secret-rpc-token\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let resp_plain = RpcServer::evaluate_raw_http_request(&text_plain_req, &shared);
        assert_eq!(resp_plain.status_code, 415);

        // 2. Missing or wrong Bearer token must return 401 BEFORE token handler dispatch
        let no_auth_req = format!(
            "POST / HTTP/1.1\r\nHost: 127.0.0.1:9333\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let resp_unauth = RpcServer::evaluate_raw_http_request(&no_auth_req, &shared);
        assert_eq!(resp_unauth.status_code, 401);
        assert!(shared.lock().unwrap().token_registry.assets.is_empty());

        // 3. OPTIONS preflight: rejects evil Origin with 403, allows loopback Origin safely without wildcard '*'
        let evil_opts = "OPTIONS / HTTP/1.1\r\nHost: 127.0.0.1:9333\r\nOrigin: https://evil.example\r\n\r\n";
        assert_eq!(RpcServer::evaluate_raw_http_request(evil_opts, &shared).status_code, 403);

        let local_opts = "OPTIONS / HTTP/1.1\r\nHost: 127.0.0.1:9333\r\nOrigin: http://127.0.0.1:8080\r\n\r\n";
        let ok_opts = RpcServer::evaluate_raw_http_request(local_opts, &shared);
        assert_eq!(ok_opts.status_code, 204);
        assert!(ok_opts
            .extra_headers
            .iter()
            .any(|(k, v)| k == "Access-Control-Allow-Origin" && v == "http://127.0.0.1:8080"));

        // 4. Valid application/json + Bearer token + valid Ed25519 signature succeeds
        let valid_req = format!(
            "POST / HTTP/1.1\r\nHost: 127.0.0.1:9333\r\nOrigin: http://127.0.0.1:8080\r\nContent-Type: application/json; charset=utf-8\r\nAuthorization: Bearer super-secret-rpc-token\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let resp_ok = RpcServer::evaluate_raw_http_request(&valid_req, &shared);
        assert_eq!(resp_ok.status_code, 200);
        let parsed: Value = serde_json::from_str(&resp_ok.body).unwrap();
        assert_eq!(parsed["result"]["ok"], true);
        let _ = std::fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn test_resolve_bearer_token_from_cli_or_env() {
        let args = vec![
            "equinox-core".to_string(),
            "--rpc-bearer-token".to_string(),
            "cli-secret-123".to_string(),
        ];
        assert_eq!(
            RpcServer::resolve_bearer_token_from_cli_or_env(&args).as_deref(),
            Some("cli-secret-123")
        );
        let args_eq = vec!["--rpc-bearer-token=eq-secret-456".to_string()];
        assert_eq!(
            RpcServer::resolve_bearer_token_from_cli_or_env(&args_eq).as_deref(),
            Some("eq-secret-456")
        );
    }

    #[test]
    fn test_x402_isolated_tracker_and_nonce_only_inserted_on_success() {
        use crate::crypto::keys::KeyPair;
        use crate::crypto::pq_shield::sign_x402_agent_payment;

        let test_dir = std::env::temp_dir().join("eqx_rpc_x402_isolation_test");
        let _ = std::fs::remove_dir_all(&test_dir);
        let cfg = NetworkConfig::testnet();
        let chain_id = cfg.chain_id;
        let shared = Arc::new(Mutex::new(RpcSharedState::new_with_network(
            UtxoSet::new(),
            Mempool::with_network(&cfg),
            None,
            1,
            0,
            0,
            cfg,
            test_dir.clone(),
        )));

        let owner = KeyPair::from_secret_bytes([0x11u8; 32]);
        let agent = KeyPair::from_secret_bytes([0x22u8; 32]);
        let grant = SessionKeyGrant::sign_grant(&owner, agent.public_key(), 1_000, 2_000, 100, chain_id).unwrap();
        let sid = grant.session_id();

        let create_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "eqx_createSessionGrant",
            "params": {
                "owner_pubkey": hex::encode(grant.owner_pubkey),
                "agent_pubkey": hex::encode(grant.agent_pubkey),
                "max_spend_per_day": grant.max_spend_per_day,
                "total_spend_cap": grant.total_spend_cap,
                "expires_at_height": grant.expires_at_height,
                "chain_id": grant.chain_id,
                "owner_signature": hex::encode(&grant.owner_signature),
            }
        })
        .to_string();
        let create_resp = RpcServer::process_json_rpc_payload(&create_req, &shared);
        assert_eq!(create_resp.result.as_ref().unwrap()["status"], "active");
        assert!(shared.lock().unwrap().session_tracker.grants.is_empty());
        assert!(shared.lock().unwrap().x402_session_tracker.grants.contains_key(&sid));

        // Failed spend (exceeds daily cap) must NOT burn nonce "n1"
        let over_cap_sig = sign_x402_agent_payment(&agent, chain_id, &sid, "teqx1recip", 1_500, "n1", "/api/x");
        let fail_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "eqx_verifyX402Payment",
            "params": {
                "session_id": hex::encode(sid),
                "recipient": "teqx1recip",
                "amount_atomic": 1_500,
                "nonce": "n1",
                "resource": "/api/x",
                "agent_signature": hex::encode(over_cap_sig),
            }
        })
        .to_string();
        let fail_resp = RpcServer::process_json_rpc_payload(&fail_req, &shared);
        assert!(fail_resp.error.is_some());
        assert!(shared.lock().unwrap().x402_spent_nonces.is_empty());

        // Valid spend reusing "n1" now succeeds and records "n1"
        let ok_sig = sign_x402_agent_payment(&agent, chain_id, &sid, "teqx1recip", 600, "n1", "/api/x");
        let ok_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "eqx_verifyX402Payment",
            "params": {
                "session_id": hex::encode(sid),
                "recipient": "teqx1recip",
                "amount_atomic": 600,
                "nonce": "n1",
                "resource": "/api/x",
                "agent_signature": hex::encode(ok_sig),
            }
        })
        .to_string();
        let ok_resp = RpcServer::process_json_rpc_payload(&ok_req, &shared);
        assert_eq!(ok_resp.result.as_ref().unwrap()["settled"], true);
        assert_eq!(shared.lock().unwrap().x402_spent_nonces.len(), 1);

        // Replaying "n1" must now fail
        let replay_resp = RpcServer::process_json_rpc_payload(&ok_req, &shared);
        assert!(replay_resp.error.is_some());

        // Security audit regression: crafted bincode payload claiming u64::MAX Vec length must be
        // rejected cleanly without OOM/panic on both eqx_sendRawTransaction and eqx_verifyX402Payment.
        let mut oom_bomb = vec![0x00u8; 4]; // version: u32 = 0
        oom_bomb.extend_from_slice(&u64::MAX.to_le_bytes()); // inputs vec len = u64::MAX
        let oom_hex = hex::encode(&oom_bomb);
        let raw_tx_bomb = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 99,
            "method": "eqx_sendRawTransaction",
            "params": [&oom_hex]
        })
        .to_string();
        let bomb_resp = RpcServer::process_json_rpc_payload(&raw_tx_bomb, &shared);
        assert!(bomb_resp.error.is_some(), "OOM bincode bomb must return JSON-RPC error");

        let x402_bomb = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 100,
            "method": "eqx_verifyX402Payment",
            "params": { "raw_tx": &oom_hex }
        })
        .to_string();
        let x402_resp = RpcServer::process_json_rpc_payload(&x402_bomb, &shared);
        assert!(x402_resp.error.is_some(), "OOM x402 bincode bomb must return JSON-RPC error");

        let _ = std::fs::remove_dir_all(&test_dir);
    }

    #[test]
    fn test_adversarial_tickers_fixed_point_determinism() {
        let dir = std::env::temp_dir().join("eqx_rpc_tickers_fp");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let cfg = NetworkConfig::testnet();
        let shared = Arc::new(Mutex::new(RpcSharedState::new_with_network(
            UtxoSet::new(),
            Mempool::with_network(&cfg),
            None,
            0,
            0,
            1,
            cfg,
            dir.clone(),
        )));
        let (body, ct) = RpcServer::handle_rest_get_query("/api/v1/tickers", &shared)
            .expect("/api/v1/tickers must respond");
        assert!(ct.contains("application/json"));
        let parsed: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(parsed[0]["last_price"], "5.000000");
        assert_eq!(parsed[0]["liquidity_in_usd"], "1000000.00");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_issue_19_root_rpc_signed_defi_and_atomic_balance_guard() {
        use crate::crypto::keys::KeyPair;
        use crate::wallet::address::pubkey_to_address_for_network;

        let dir = std::env::temp_dir().join("eqx_root_rpc_issue19");
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::create_dir_all(&dir);
        let cfg = NetworkConfig::testnet();
        let chain_id = cfg.chain_id;
        let victim = KeyPair::from_secret_bytes([0x61u8; 32]);
        let attacker = KeyPair::from_secret_bytes([0x62u8; 32]);
        let victim_addr = pubkey_to_address_for_network(&victim.public_key(), &cfg);
        let attacker_addr = pubkey_to_address_for_network(&attacker.public_key(), &cfg);

        let mut utxo_set = UtxoSet::new();
        utxo_set
            .add_utxo_checked(
                OutPoint::new([0xC1u8; 32], 0),
                TxOutput::new(1_000 * COIN, victim_addr.clone()),
            )
            .unwrap();
        utxo_set
            .add_utxo_checked(
                OutPoint::new([0xC2u8; 32], 0),
                TxOutput::new(1_000 * COIN, attacker_addr.clone()),
            )
            .unwrap();

        let shared = Arc::new(Mutex::new(RpcSharedState::new_with_network(
            utxo_set,
            Mempool::with_network(&cfg),
            None,
            0,
            0,
            1,
            cfg,
            dir.clone(),
        )));
        {
            let mut st = shared.lock().unwrap();
            st.dex_token_balances
                .insert(("USDT".to_string(), victim_addr.clone()), (5_000 * COIN) as u128);
        }

        let expiry = RpcServer::current_unix_timestamp() + 600;

        // 1. Unsigned eqx_pushDexLiquidity & eqx_addLiquidity rejected
        for method in ["eqx_pushDexLiquidity", "eqx_addLiquidity"] {
            let req = serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": method,
                "params": [attacker_addr, 10 * COIN, 50 * COIN]
            })
            .to_string();
            assert!(RpcServer::process_json_rpc_payload(&req, &shared).error.is_some());
        }

        // 2. Unsigned eqx_executeRouterSwap & eqx_executeSwap rejected
        for method in ["eqx_executeRouterSwap", "eqx_executeSwap"] {
            let req = serde_json::json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": method,
                "params": ["EQX", 10 * COIN, 1]
            })
            .to_string();
            assert!(RpcServer::process_json_rpc_payload(&req, &shared).error.is_some());
        }

        // 3. Victim signs eqx_addLiquidity -> succeeds and atomically debits EQX UTXO + USDT balance
        let add_msg = RpcServer::build_dex_add_liquidity_message(
            chain_id,
            &victim_addr,
            (200 * COIN) as u128,
            (1_000 * COIN) as u128,
            1,
            expiry,
        );
        let add_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 3,
            "method": "eqx_pushDexLiquidity",
            "params": {
                "provider": victim_addr,
                "amount_a_atomic": (200 * COIN).to_string(),
                "amount_b_atomic": (1_000 * COIN).to_string(),
                "nonce": 1,
                "expiry": expiry,
                "owner_pubkey": hex::encode(victim.public_key()),
                "owner_signature": hex::encode(victim.sign(&add_msg))
            }
        })
        .to_string();
        let add_resp = RpcServer::process_json_rpc_payload(&add_req, &shared);
        assert!(add_resp.error.is_none(), "{:?}", add_resp.error);
        let minted_lp: u128 = add_resp.result.unwrap()["minted_lp_shares"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(shared.lock().unwrap().utxo_set.get_balance(&victim_addr, 0).0, 800 * COIN);
        assert_eq!(
            shared
                .lock()
                .unwrap()
                .dex_token_balances
                .get(&("USDT".to_string(), victim_addr.clone()))
                .copied(),
            Some((4_000 * COIN) as u128)
        );

        // 4. Cross-user LP burn by attacker against victim rejected; unsigned remove rejected
        let rm_msg_forged = RpcServer::build_dex_remove_liquidity_message(
            chain_id,
            &victim_addr,
            minted_lp,
            1,
            expiry,
        );
        let rm_forged = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 4,
            "method": "eqx_removeLiquidity",
            "params": {
                "provider": victim_addr,
                "lp_shares_atomic": minted_lp.to_string(),
                "nonce": 1,
                "expiry": expiry,
                "owner_pubkey": hex::encode(attacker.public_key()),
                "owner_signature": hex::encode(attacker.sign(&rm_msg_forged))
            }
        })
        .to_string();
        assert!(RpcServer::process_json_rpc_payload(&rm_forged, &shared).error.is_some());

        // 5. Attacker with 0 USDT trying to add liquidity -> fails atomically (EQX untouched!)
        let fail_add_msg = RpcServer::build_dex_add_liquidity_message(
            chain_id,
            &attacker_addr,
            (10 * COIN) as u128,
            (50 * COIN) as u128,
            2,
            expiry,
        );
        let fail_add = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 5,
            "method": "eqx_addLiquidity",
            "params": {
                "provider": attacker_addr,
                "amount_a_atomic": (10 * COIN).to_string(),
                "amount_b_atomic": (50 * COIN).to_string(),
                "nonce": 2,
                "expiry": expiry,
                "owner_pubkey": hex::encode(attacker.public_key()),
                "owner_signature": hex::encode(attacker.sign(&fail_add_msg))
            }
        })
        .to_string();
        assert!(RpcServer::process_json_rpc_payload(&fail_add, &shared).error.is_some());
        assert_eq!(shared.lock().unwrap().utxo_set.get_balance(&attacker_addr, 0).0, 1_000 * COIN);

        // 6. Victim signed swap (100 EQX -> USDT) & signed remove_liquidity succeed atomically
        let swap_msg = RpcServer::build_dex_execute_swap_message(
            chain_id,
            &victim_addr,
            "EQX",
            (100 * COIN) as u128,
            1,
            2,
            expiry,
        );
        let swap_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 6,
            "method": "eqx_executeRouterSwap",
            "params": {
                "input_token": "EQX",
                "amount_in_atomic": (100 * COIN).to_string(),
                "min_output_atomic": "1",
                "trader": victim_addr,
                "nonce": 2,
                "expiry": expiry,
                "owner_pubkey": hex::encode(victim.public_key()),
                "owner_signature": hex::encode(victim.sign(&swap_msg))
            }
        })
        .to_string();
        let swap_resp = RpcServer::process_json_rpc_payload(&swap_req, &shared);
        assert!(swap_resp.error.is_none(), "{:?}", swap_resp.error);
        assert_eq!(shared.lock().unwrap().utxo_set.get_balance(&victim_addr, 0).0, 700 * COIN);

        let rm_msg = RpcServer::build_dex_remove_liquidity_message(
            chain_id,
            &victim_addr,
            minted_lp,
            3,
            expiry,
        );
        let rm_req = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 7,
            "method": "eqx_removeLiquidity",
            "params": {
                "provider": victim_addr,
                "lp_shares_atomic": minted_lp.to_string(),
                "nonce": 3,
                "expiry": expiry,
                "owner_pubkey": hex::encode(victim.public_key()),
                "owner_signature": hex::encode(victim.sign(&rm_msg))
            }
        })
        .to_string();
        let rm_resp = RpcServer::process_json_rpc_payload(&rm_req, &shared);
        assert!(rm_resp.error.is_none(), "{:?}", rm_resp.error);
        assert!(shared.lock().unwrap().utxo_set.get_balance(&victim_addr, 0).0 > 700 * COIN);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_adversarial_rpc_server_host_rebinding_and_json_depth() {
        let mainnet_cfg = NetworkConfig::mainnet();
        let dir = std::env::temp_dir().join("eqx_rpc_host_rebinding_test");
        let _ = std::fs::remove_dir_all(&dir);
        let shared = Arc::new(Mutex::new(RpcSharedState::new_with_network(
            UtxoSet::new(),
            Mempool::with_network(&mainnet_cfg),
            None,
            10,
            0,
            1,
            mainnet_cfg,
            dir.clone(),
        )));

        // Non-loopback Host header (DNS rebinding) rejected cleanly when unauthenticated
        let body = r#"{"jsonrpc":"2.0","method":"eqx_getChainInfo","params":[],"id":1}"#;
        let rebind_req = format!(
            "POST / HTTP/1.1\r\nHost: attacker.com:9333\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        let resp = RpcServer::evaluate_raw_http_request(&rebind_req, &shared);
        assert_eq!(resp.status_code, 403);

        // Deep nested JSON payload (200 levels) rejected cleanly by serde_json without stack overflow
        let deep_payload = format!("{}{}", "[".repeat(200), "]".repeat(200));
        let deep_resp = RpcServer::process_json_rpc_payload(&deep_payload, &shared);
        assert!(deep_resp.error.is_some());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_root_rpc_health_and_getblockheader_expose_utxo_root_and_consensus_params() {
        let cfg = NetworkConfig::testnet();
        let dir = std::env::temp_dir().join("eqx_root_rpc_consensus_params");
        let _ = std::fs::remove_dir_all(&dir);
        let genesis = cfg.build_genesis_block();
        let expected_utxo_root = hex::encode(genesis.header.utxo_root);

        let mut storage = FlatFileStorage::open_with_network(&dir, &cfg).unwrap();
        storage.append_block(&genesis).unwrap();

        let mut utxos = UtxoSet::new();
        for (vout, out) in genesis.transactions[0].outputs.iter().enumerate() {
            utxos
                .add_utxo_checked(OutPoint::new(genesis.transactions[0].txid(), vout as u32), out.clone())
                .unwrap();
        }
        let mut rpc_state = RpcSharedState::new_with_network(
            utxos,
            Mempool::with_network(&cfg),
            Some(storage),
            10,
            0,
            1,
            cfg,
            dir.clone(),
        );
        rpc_state.best_height = 0;
        let shared = Arc::new(Mutex::new(rpc_state));

        let health_resp = RpcServer::evaluate_raw_http_request(
            "GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n",
            &shared,
        );
        assert_eq!(health_resp.status_code, 200);
        let h_json: Value = serde_json::from_str(&health_resp.body).unwrap();
        assert_eq!(h_json["utxo_root"], expected_utxo_root);
        assert_eq!(h_json["min_utxo_dust_eqi"], MIN_UTXO_DUST_EQI as u64);
        assert_eq!(h_json["script_versions"], json!([1, 2]));

        for method in ["getblockheader", "eqx_getBlockHeader", "eqx_getBlockByHeight", "getblockchaininfo"] {
            let req = json!({"jsonrpc":"2.0","method":method,"params":[0],"id":1}).to_string();
            let resp = RpcServer::process_json_rpc_payload(&req, &shared);
            let res = resp.result.expect("expected result");
            assert_eq!(res["utxo_root"], expected_utxo_root);
            assert_eq!(res["min_utxo_dust_eqi"], MIN_UTXO_DUST_EQI as u64);
            assert_eq!(res["script_versions"], json!([1, 2]));
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}

