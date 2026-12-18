#![forbid(unsafe_code)]

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{ConnectInfo, DefaultBodyLimit, Path, Query, State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use tower_http::cors::CorsLayer;

use crate::bridge::{
    AttestBridgeIntentRequest, BridgeHub, BridgeQuoteRequest, CreateBridgeIntentRequest,
};
use crate::chains::ChainId;
use crate::config::GatewayConfig;
use crate::quorum::{QuorumMode, QuorumRpcEngine, RpcTransport};
use crate::ratelimit::{GatewaySecurityGuard, MAX_RPC_BATCH_SIZE};
use crate::ws_engine::{handle_ws_socket, parse_initial_topics, TickTracker, WsPushHub, WsTopic};

pub struct GatewayState {
    pub config: GatewayConfig,
    pub quorum: Arc<QuorumRpcEngine>,
    pub bridge: Arc<BridgeHub>,
    pub ws_hub: Arc<WsPushHub>,
    pub guard: Arc<GatewaySecurityGuard>,
    pub total_rpc_calls: AtomicU64,
    pub total_rpc_errors: AtomicU64,
}

impl GatewayState {
    pub fn build(config: GatewayConfig) -> Result<Arc<Self>, String> {
        let quorum = Arc::new(QuorumRpcEngine::from_config(&config)?);
        Ok(Self::from_quorum(config, quorum))
    }

    pub fn with_transport(config: GatewayConfig, transport: Arc<dyn RpcTransport>) -> Arc<Self> {
        let quorum = Arc::new(QuorumRpcEngine::with_transport(&config, transport));
        Self::from_quorum(config, quorum)
    }

    fn from_quorum(config: GatewayConfig, quorum: Arc<QuorumRpcEngine>) -> Arc<Self> {
        let ws_hub = Arc::new(WsPushHub::new(
            config.max_ws_queue_len.max(128) * 8,
            config.max_ws_subscribers,
        ));
        let bridge = Arc::new(BridgeHub::new(config.bridge.clone(), Arc::clone(&ws_hub)));
        let guard = Arc::new(GatewaySecurityGuard::new(
            config.rate_limit_per_min,
            config.api_keys.clone(),
        ));

        Arc::new(Self {
            config,
            quorum,
            bridge,
            ws_hub,
            guard,
            total_rpc_calls: AtomicU64::new(0),
            total_rpc_errors: AtomicU64::new(0),
        })
    }
}

pub fn build_router(state: Arc<GatewayState>) -> Router {
    let max_body = state.config.max_body_bytes.max(1024);
    Router::new()
        .route("/health", get(handle_health))
        .route("/ready", get(handle_ready))
        .route("/metrics", get(handle_metrics))
        .route("/api/v1/status", get(handle_health))
        .route("/api/v1/quorum/status", get(handle_quorum_status))
        .route("/api/v1/quorum/probe", post(handle_quorum_probe))
        // Master Bridge Hub endpoints
        .route("/bridge/routes", get(handle_bridge_routes))
        .route("/bridge/quote", post(handle_bridge_quote))
        .route("/bridge/intent", post(handle_bridge_intent))
        .route("/bridge/attest", post(handle_bridge_attest))
        .route("/bridge/status/{intent_id}", get(handle_bridge_status))
        // Compatibility aliases under /api/v1/bridge/*
        .route("/api/v1/bridge/routes", get(handle_bridge_routes))
        .route("/api/v1/bridge/quote", post(handle_bridge_quote))
        .route("/api/v1/bridge/intent", post(handle_bridge_intent))
        .route("/api/v1/bridge/attest", post(handle_bridge_attest))
        .route("/api/v1/bridge/status/{intent_id}", get(handle_bridge_status))
        // JSON-RPC 2.0 & WebSocket
        .route("/rpc", post(handle_rpc_root))
        .route("/rpc/{chain}", post(handle_rpc_chain))
        .route("/ws", get(handle_ws_upgrade))
        // Allow slightly larger raw bytes at Axum layer so our handler returns JSON-RPC -32004 / 413 cleanly.
        .layer(DefaultBodyLimit::max(max_body.saturating_add(4096)))
        .layer(CorsLayer::permissive())
        .with_state(state)
}

/// Spawns the 3-second Quorum/Anti-Fork Probe loop and the 1-second WebSocket Delta & Push loop.
pub async fn spawn_background_engines(state: Arc<GatewayState>) {
    // 1. 3-second upstream Quorum + Anti-Fork Shield probe loop
    let probe_state = Arc::clone(&state);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_millis(
            probe_state.config.probe_interval_ms.max(250),
        ));
        let mut tracker = TickTracker::new();
        loop {
            interval.tick().await;
            let snapshots = probe_state.quorum.probe_all_chains().await;
            tracker.emit_changes(&probe_state.ws_hub, &snapshots);
        }
    });

    // 2. 1-second WebSocket Push & Subscribed-Address Delta Checker
    let ws_state = Arc::clone(&state);
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(std::time::Duration::from_millis(
            ws_state.config.ws_push_interval_ms.max(100),
        ));
        loop {
            interval.tick().await;
            ws_state.ws_hub.check_address_deltas(&ws_state.quorum).await;

            let snapshots = ws_state.quorum.snapshot_all().await;
            let bridge_sec = ws_state.bridge.security_status().await;
            let mut chains_map = serde_json::Map::new();
            for snap in &snapshots {
                chains_map.insert(
                    snap.chain.as_str().to_string(),
                    json!({
                        "symbol": snap.symbol,
                        "tip_height": snap.consensus_tip_height,
                        "tip_hash": snap.consensus_tip_hash,
                        "finalized_height": snap.finalized_height,
                        "healthy_nodes": snap.healthy_nodes,
                        "quarantined_nodes": snap.quarantined_nodes,
                        "total_nodes": snap.total_nodes,
                        "quorum_available": snap.quorum_available
                    }),
                );
            }

            ws_state.ws_hub.publish(
                WsTopic::Tick1s,
                json!({
                    "event": "tick_1s",
                    "uptime_secs": ws_state.ws_hub.uptime_secs(),
                    "ws_clients": ws_state.ws_hub.active_clients(),
                    "rpc_calls_total": ws_state.total_rpc_calls.load(Ordering::Relaxed),
                    "chains": chains_map,
                    "bridge": bridge_sec
                }),
            );
        }
    });
}

fn client_ip_from_headers_or_conn(headers: &HeaderMap, addr: Option<SocketAddr>) -> IpAddr {
    if let Some(fwd) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
        if let Some(first) = fwd.split(',').next().map(str::trim) {
            if let Ok(ip) = first.parse::<IpAddr>() {
                return ip;
            }
        }
    }
    addr.map(|a| a.ip())
        .unwrap_or(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)))
}

fn extract_api_key(headers: &HeaderMap) -> Option<&str> {
    headers
        .get("x-api-key")
        .or_else(|| headers.get("authorization"))
        .and_then(|v| v.to_str().ok())
}

async fn handle_health(State(state): State<Arc<GatewayState>>) -> Json<Value> {
    let snapshots = state.quorum.snapshot_all().await;
    let bridge = state.bridge.security_status().await;
    let quorum_ok_chains = snapshots.iter().filter(|s| s.quorum_available).count();
    let (cache_hits, cache_misses) = state.quorum.cache().stats();

    Json(json!({
        "status": if bridge.paused { "degraded_bridge_paused" } else { "ok" },
        "service": "equinox_gateway",
        "version": env!("CARGO_PKG_VERSION"),
        "demo_mode": state.config.demo_mode,
        "uptime_secs": state.ws_hub.uptime_secs(),
        "ws_clients": state.ws_hub.active_clients(),
        "ws_push_interval_ms": state.config.ws_push_interval_ms,
        "probe_interval_ms": state.config.probe_interval_ms,
        "cache": {
            "hits": cache_hits,
            "misses": cache_misses
        },
        "bridge": {
            "paused": bridge.paused,
            "pause_reason": bridge.pause_reason,
            "settled_intents": bridge.settled_intents,
            "active_intents": bridge.active_intents
        },
        "chains_quorum_ok": quorum_ok_chains,
        "chains_configured": snapshots.len(),
        "quorum": snapshots
    }))
}

async fn handle_ready(State(state): State<Arc<GatewayState>>) -> Response {
    let snapshots = state.quorum.snapshot_all().await;
    let any_healthy = state.config.demo_mode || snapshots.iter().any(|s| s.healthy_nodes > 0);
    if any_healthy {
        (StatusCode::OK, Json(json!({ "ready": true }))).into_response()
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "ready": false, "reason": "no_healthy_upstream_nodes" })),
        )
            .into_response()
    }
}

async fn handle_metrics(State(state): State<Arc<GatewayState>>) -> Response {
    let snapshots = state.quorum.snapshot_all().await;
    let bridge = state.bridge.security_status().await;
    let (cache_hits, cache_misses) = state.quorum.cache().stats();

    let mut out = String::new();
    out.push_str(&format!(
        "# TYPE equinox_gateway_uptime_seconds gauge\nequinox_gateway_uptime_seconds {}\n",
        state.ws_hub.uptime_secs()
    ));
    out.push_str(&format!(
        "# TYPE equinox_gateway_ws_clients gauge\nequinox_gateway_ws_clients {}\n",
        state.ws_hub.active_clients()
    ));
    out.push_str(&format!(
        "# TYPE equinox_gateway_ws_events_total counter\nequinox_gateway_ws_events_total {}\n",
        state.ws_hub.total_events_published()
    ));
    out.push_str(&format!(
        "# TYPE equinox_gateway_rpc_calls_total counter\nequinox_gateway_rpc_calls_total {}\n",
        state.total_rpc_calls.load(Ordering::Relaxed)
    ));
    out.push_str(&format!(
        "# TYPE equinox_gateway_rpc_errors_total counter\nequinox_gateway_rpc_errors_total {}\n",
        state.total_rpc_errors.load(Ordering::Relaxed)
    ));
    out.push_str(&format!(
        "# TYPE equinox_gateway_cache_hits_total counter\nequinox_gateway_cache_hits_total {}\n",
        cache_hits
    ));
    out.push_str(&format!(
        "# TYPE equinox_gateway_cache_misses_total counter\nequinox_gateway_cache_misses_total {}\n",
        cache_misses
    ));
    out.push_str(&format!(
        "# TYPE equinox_gateway_write_fanouts_total counter\nequinox_gateway_write_fanouts_total {}\n",
        state.quorum.async_fanout_count()
    ));
    out.push_str(&format!(
        "# TYPE equinox_gateway_bridge_paused gauge\nequinox_gateway_bridge_paused {}\n",
        if bridge.paused { 1 } else { 0 }
    ));
    out.push_str(&format!(
        "# TYPE equinox_gateway_bridge_settled_total counter\nequinox_gateway_bridge_settled_total {}\n",
        bridge.settled_intents
    ));

    for s in snapshots {
        out.push_str(&format!(
            "equinox_gateway_chain_tip_height{{chain=\"{}\"}} {}\n",
            s.chain.as_str(),
            s.consensus_tip_height
        ));
        out.push_str(&format!(
            "equinox_gateway_chain_healthy_nodes{{chain=\"{}\"}} {}\n",
            s.chain.as_str(),
            s.healthy_nodes
        ));
        out.push_str(&format!(
            "equinox_gateway_chain_quarantined_nodes{{chain=\"{}\"}} {}\n",
            s.chain.as_str(),
            s.quarantined_nodes
        ));
    }

    (
        StatusCode::OK,
        [("content-type", "text/plain; version=0.0.4; charset=utf-8")],
        out,
    )
        .into_response()
}

async fn handle_quorum_status(State(state): State<Arc<GatewayState>>) -> Json<Value> {
    let chains = state.quorum.snapshot_all().await;
    Json(json!({ "chains": chains }))
}

async fn handle_quorum_probe(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
) -> Response {
    if state.guard.has_api_keys() && !state.guard.check_api_key(extract_api_key(&headers)) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({ "error": "Invalid or missing GATEWAY_API_KEYS credential" })),
        )
            .into_response();
    }
    let chains = state.quorum.probe_all_chains().await;
    (StatusCode::OK, Json(json!({ "chains": chains }))).into_response()
}

async fn handle_bridge_routes(State(state): State<Arc<GatewayState>>) -> Json<Value> {
    Json(json!({ "routes": state.bridge.routes() }))
}

async fn handle_bridge_quote(
    State(state): State<Arc<GatewayState>>,
    Json(req): Json<BridgeQuoteRequest>,
) -> Response {
    let Ok(amount) = req.amount_atomic.trim().parse::<u128>() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Invalid amount_atomic integer" })),
        )
            .into_response();
    };
    match state.bridge.quote(req.source_chain, req.dest_chain, amount) {
        Ok(q) => (StatusCode::OK, Json(q)).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

async fn handle_bridge_intent(
    State(state): State<Arc<GatewayState>>,
    Json(req): Json<CreateBridgeIntentRequest>,
) -> Response {
    match state.bridge.create_intent(req).await {
        Ok(intent) => (StatusCode::CREATED, Json(intent)).into_response(),
        Err(e) => {
            let status = if e.starts_with("BRIDGE_PAUSED") {
                StatusCode::SERVICE_UNAVAILABLE
            } else {
                StatusCode::BAD_REQUEST
            };
            (status, Json(json!({ "error": e }))).into_response()
        }
    }
}

async fn handle_bridge_attest(
    State(state): State<Arc<GatewayState>>,
    Json(req): Json<AttestBridgeIntentRequest>,
) -> Response {
    match state.bridge.attest_and_settle(req).await {
        Ok(intent) => (StatusCode::OK, Json(intent)).into_response(),
        Err(e) => {
            let status = if e.contains("BRIDGE_CIRCUIT_BREAKER_PAUSED") || e.starts_with("BRIDGE_PAUSED") {
                StatusCode::SERVICE_UNAVAILABLE
            } else {
                StatusCode::BAD_REQUEST
            };
            (status, Json(json!({ "error": e }))).into_response()
        }
    }
}

async fn handle_bridge_status(
    State(state): State<Arc<GatewayState>>,
    Path(intent_id): Path<String>,
) -> Response {
    let security = state.bridge.security_status().await;
    match state.bridge.get_intent(&intent_id).await {
        Some(intent) => (
            StatusCode::OK,
            Json(json!({
                "intent": intent,
                "bridge_security": security
            })),
        )
            .into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Bridge intent not found", "bridge_security": security })),
        )
            .into_response(),
    }
}

#[derive(Deserialize)]
struct WsQuery {
    topics: Option<String>,
}

async fn handle_ws_upgrade(
    ws: WebSocketUpgrade,
    State(state): State<Arc<GatewayState>>,
    Query(q): Query<WsQuery>,
) -> Response {
    let topics = parse_initial_topics(q.topics.as_deref());
    let hub = Arc::clone(&state.ws_hub);
    ws.on_upgrade(move |socket| handle_ws_socket(socket, hub, topics))
}

async fn handle_rpc_root(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    body: Bytes,
) -> Response {
    let ip = client_ip_from_headers_or_conn(&headers, Some(addr));
    process_rpc_bytes(&state, ip, &headers, None, &body).await
}

async fn handle_rpc_chain(
    State(state): State<Arc<GatewayState>>,
    Path(chain_str): Path<String>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    body: Bytes,
) -> Response {
    let ip = client_ip_from_headers_or_conn(&headers, Some(addr));
    let chain = match ChainId::from_str(&chain_str) {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "jsonrpc": "2.0",
                    "error": { "code": -32602, "message": e },
                    "id": null
                })),
            )
                .into_response();
        }
    };
    process_rpc_bytes(&state, ip, &headers, Some(chain), &body).await
}

async fn process_rpc_bytes(
    state: &Arc<GatewayState>,
    ip: IpAddr,
    headers: &HeaderMap,
    forced_chain: Option<ChainId>,
    body: &[u8],
) -> Response {
    if !state.guard.check_api_key(extract_api_key(headers)) {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({
                "jsonrpc": "2.0",
                "error": { "code": -32001, "message": "Invalid or missing GATEWAY_API_KEYS credential" },
                "id": null
            })),
        )
            .into_response();
    }

    if body.len() > state.config.max_body_bytes {
        return (
            StatusCode::PAYLOAD_TOO_LARGE,
            Json(json!({
                "jsonrpc": "2.0",
                "error": { "code": -32004, "message": "Payload exceeds MAX_BODY_BYTES limit" },
                "id": null
            })),
        )
            .into_response();
    }

    let now_ms = GatewaySecurityGuard::now_ms();
    let parsed: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(_) => {
            if !state.guard.allow_request(ip, now_ms) {
                return rate_limited_response();
            }
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "jsonrpc": "2.0",
                    "error": { "code": -32700, "message": "Parse error: invalid JSON" },
                    "id": null
                })),
            )
                .into_response();
        }
    };

    if let Value::Array(items) = parsed {
        if items.is_empty() {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "jsonrpc": "2.0",
                    "error": { "code": -32600, "message": "Empty JSON-RPC batch" },
                    "id": null
                })),
            )
                .into_response();
        }
        if items.len() > MAX_RPC_BATCH_SIZE {
            return (
                StatusCode::BAD_REQUEST,
                Json(json!({
                    "jsonrpc": "2.0",
                    "error": { "code": -32005, "message": "Batch exceeds 20-call anti-DoS limit" },
                    "id": null
                })),
            )
                .into_response();
        }
        for _ in 0..items.len() {
            if !state.guard.allow_request(ip, now_ms) {
                return rate_limited_response();
            }
        }
        let mut results = Vec::with_capacity(items.len());
        for item in items {
            results.push(dispatch_single_rpc(state, forced_chain, item).await);
        }
        return (StatusCode::OK, Json(Value::Array(results))).into_response();
    }

    if !state.guard.allow_request(ip, now_ms) {
        return rate_limited_response();
    }
    let resp = dispatch_single_rpc(state, forced_chain, parsed).await;
    (StatusCode::OK, Json(resp)).into_response()
}

fn rate_limited_response() -> Response {
    (
        StatusCode::TOO_MANY_REQUESTS,
        Json(json!({
            "jsonrpc": "2.0",
            "error": { "code": -32005, "message": "RPC rate limit exceeded" },
            "id": null
        })),
    )
        .into_response()
}

async fn dispatch_single_rpc(
    state: &Arc<GatewayState>,
    forced_chain: Option<ChainId>,
    val: Value,
) -> Value {
    state.total_rpc_calls.fetch_add(1, Ordering::Relaxed);
    let id = val.get("id").cloned().unwrap_or(Value::Null);
    let jsonrpc = val.get("jsonrpc").and_then(|v| v.as_str()).unwrap_or("");
    let method = val.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let params = val.get("params").cloned().unwrap_or_else(|| json!([]));

    if jsonrpc != "2.0" || method.is_empty() {
        state.total_rpc_errors.fetch_add(1, Ordering::Relaxed);
        return rpc_err(id, -32600, "Malformed JSON-RPC 2.0 request");
    }

    match method {
        "gw_quorumStatus" | "gw_status" => {
            let chains = state.quorum.snapshot_all().await;
            let bridge = state.bridge.security_status().await;
            return json!({
                "jsonrpc": "2.0",
                "result": { "chains": chains, "bridge": bridge },
                "id": id
            });
        }
        "gw_bridgeRoutes" => {
            return json!({ "jsonrpc": "2.0", "result": state.bridge.routes(), "id": id });
        }
        _ => {}
    }

    let target_chain = forced_chain.unwrap_or_else(|| infer_chain_from_method(method));

    if is_write_rpc_method(method) {
        return match state
            .quorum
            .execute_write_rpc(target_chain, method, &params)
            .await
        {
            Ok(outcome) => {
                // Immediately notify subscribed WebSocket clients of mempool_tx if applicable!
                if is_tx_broadcast_method(method) {
                    emit_mempool_events_from_broadcast(
                        &state.ws_hub,
                        target_chain,
                        &params,
                        &outcome.result,
                    )
                    .await;
                }
                json!({
                    "jsonrpc": "2.0",
                    "result": outcome.result,
                    "relay": {
                        "primary_node": outcome.primary_node_id,
                        "fanout_targets": outcome.fanout_targets,
                        "latency_ms": outcome.latency_ms
                    },
                    "id": id
                })
            }
            Err(e) => {
                state.total_rpc_errors.fetch_add(1, Ordering::Relaxed);
                rpc_err(id, -32010, e)
            }
        };
    }

    let mode = if is_strict_quorum_method(method) {
        QuorumMode::StrictRead
    } else {
        QuorumMode::BestEffortRead
    };

    match state
        .quorum
        .execute_quorum_rpc(target_chain, method, &params, mode)
        .await
    {
        Ok(outcome) => json!({
            "jsonrpc": "2.0",
            "result": outcome.result,
            "quorum": outcome.attestation,
            "id": id
        }),
        Err(e) => {
            state.total_rpc_errors.fetch_add(1, Ordering::Relaxed);
            rpc_err(id, -32010, e)
        }
    }
}

async fn emit_mempool_events_from_broadcast(
    ws_hub: &WsPushHub,
    chain: ChainId,
    params: &Value,
    result: &Value,
) {
    let tx_hash = result
        .as_str()
        .map(String::from)
        .or_else(|| {
            result
                .get("txid")
                .or_else(|| result.get("tx_hash"))
                .and_then(|v| v.as_str())
                .map(String::from)
        })
        .unwrap_or_else(|| "0xpending".to_string());

    let watched = ws_hub.watched_address_list().await;
    if watched.is_empty() {
        return;
    }

    let params_str = params.to_string();
    let explicit_to = params
        .get("to")
        .or_else(|| params.get("address"))
        .or_else(|| params.get(1).and_then(|v| v.get("to")))
        .and_then(|v| v.as_str())
        .map(str::trim);
    let explicit_amt = params
        .get("amount")
        .or_else(|| params.get("amount_atomic"))
        .or_else(|| params.get(1).and_then(|v| v.get("amount")))
        .and_then(|v| {
            v.as_str()
                .map(String::from)
                .or_else(|| v.as_u64().map(|n| n.to_string()))
        })
        .unwrap_or_else(|| "pending".to_string());

    for addr in watched {
        if explicit_to == Some(addr.as_str()) || params_str.contains(&addr) {
            ws_hub.notify_mempool_tx(&addr, &tx_hash, &explicit_amt, chain);
        }
    }
}

fn rpc_err(id: Value, code: i32, msg: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "error": { "code": code, "message": msg.into() },
        "id": id
    })
}

fn infer_chain_from_method(method: &str) -> ChainId {
    if method.starts_with("eqx_") {
        ChainId::Equinox
    } else if matches!(
        method,
        "getblockcount"
            | "getblockchaininfo"
            | "getrawtransaction"
            | "sendrawtransaction"
            | "estimatesmartfee"
            | "getblockhash"
            | "getblock"
            | "getbalance"
            | "listunspent"
    ) {
        ChainId::Bitcoin
    } else if matches!(
        method,
        "getSlot"
            | "getBlockHeight"
            | "getBalance"
            | "getSignatureStatuses"
            | "sendTransaction"
            | "getLatestBlockhash"
            | "getTransaction"
    ) {
        ChainId::Solana
    } else if method.starts_with("eth_") || method.starts_with("arb_") || method == "net_version" {
        ChainId::Ethereum
    } else {
        ChainId::Equinox
    }
}

fn is_tx_broadcast_method(method: &str) -> bool {
    matches!(
        method,
        "sendrawtransaction" | "eth_sendRawTransaction" | "eqx_sendRawTransaction" | "sendTransaction"
    )
}

fn is_write_rpc_method(method: &str) -> bool {
    is_tx_broadcast_method(method)
        || matches!(
            method,
            "swap"
                | "eqx_executeSwap"
                | "eqx_executeRouterSwap"
                | "launchpad"
                | "eqx_createLaunch"
                | "eqx_createFairLaunch"
                | "eqx_buyLaunch"
                | "eqx_contributeLaunch"
                | "eqx_contributeFairLaunch"
                | "faucet"
                | "eqx_faucet"
                | "eqx_testMint"
                | "eqx_faucetMint"
        )
}

fn is_strict_quorum_method(method: &str) -> bool {
    matches!(
        method,
        "eth_getBalance"
            | "eqx_getBalance"
            | "getBalance"
            | "getbalance"
            | "eth_getTransactionReceipt"
            | "eth_getTransactionByHash"
            | "eqx_getTransactionByHash"
            | "getrawtransaction"
            | "getSignatureStatuses"
    )
}
