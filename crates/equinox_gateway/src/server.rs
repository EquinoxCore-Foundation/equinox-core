#![forbid(unsafe_code)]

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::{ConnectInfo, DefaultBodyLimit, Path, Query, Request, State, WebSocketUpgrade};
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

use crate::aggregator::{
    CommunityVaultAdapter, ExternalDexAggregatorAdapter, HttpExternalDexAggregator,
    PrivateRfqAdapter, QuorumCommunityVaultAdapter, RegisteredRfqRegistry, SmartOrderRouter,
    SwapQuoteRequest,
};
use crate::bridge::{
    AttestBridgeIntentRequest, BridgeHub, BridgeQuoteRequest, CreateBridgeIntentRequest,
};
use crate::chains::ChainId;
use crate::config::GatewayConfig;
use crate::labels::{etag_matches, LabelNetwork, PublicLabelsStore, LABELS_CACHE_CONTROL};
use crate::quorum::{QuorumMode, QuorumRpcEngine, RpcTransport};
use crate::ratelimit::{GatewaySecurityGuard, MAX_RPC_BATCH_SIZE};
use crate::solver_auction::{
    DutchAuctionIntentEngine, RegisterSwapIntentRequest, SolveSwapIntentRequest,
};
use crate::ws_engine::{handle_ws_socket, parse_initial_topics, TickTracker, WsPushHub, WsTopic};

pub struct GatewayState {
    pub config: GatewayConfig,
    pub quorum: Arc<QuorumRpcEngine>,
    pub bridge: Arc<BridgeHub>,
    pub aggregator: Arc<SmartOrderRouter>,
    pub auction_solver: Arc<DutchAuctionIntentEngine>,
    pub rfq_registry: Arc<RegisteredRfqRegistry>,
    pub ws_hub: Arc<WsPushHub>,
    pub guard: Arc<GatewaySecurityGuard>,
    pub labels: Arc<PublicLabelsStore>,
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
        let vault_adapter: Arc<dyn CommunityVaultAdapter> =
            Arc::new(QuorumCommunityVaultAdapter::new(Arc::clone(&quorum)));
        let ext_adapter: Arc<dyn ExternalDexAggregatorAdapter> = Arc::new(
            HttpExternalDexAggregator::with_default_pools(
                config.swap_router.external_aggregator_urls.clone(),
            )
            .expect("external aggregator HTTP client"),
        );
        let rfq_registry = Arc::new(RegisteredRfqRegistry::new(Vec::new()));
        let rfq_adapter: Arc<dyn PrivateRfqAdapter> = Arc::clone(&rfq_registry) as Arc<dyn PrivateRfqAdapter>;
        let aggregator = Arc::new(SmartOrderRouter::new(
            vault_adapter,
            ext_adapter,
            rfq_adapter,
            config.swap_router.effective_wallet_routing_fee_bps(),
        ));
        let auction_solver = Arc::new(DutchAuctionIntentEngine::new(
            Arc::clone(&aggregator),
            Arc::clone(&ws_hub),
            config.swap_router.min_solver_bond_atomic,
            config.swap_router.slash_penalty_bps,
            config.swap_router.require_intent_signature,
        ));
        let guard = Arc::new(GatewaySecurityGuard::new(
            config.rate_limit_per_min,
            config.api_keys.clone(),
        ));
        let labels = Arc::new(PublicLabelsStore::load_default());

        Arc::new(Self {
            config,
            quorum,
            bridge,
            aggregator,
            auction_solver,
            rfq_registry,
            ws_hub,
            guard,
            labels,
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
        .route("/api/v1/labels", get(handle_get_labels))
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
        // Hybrid Smart Order Router (SOR) & Gasless Dutch-Auction Intent Solver
        .route("/swap/quote", post(handle_swap_quote))
        .route("/swap/intent", post(handle_swap_intent))
        .route("/swap/solve", post(handle_swap_solve))
        .route("/swap/intent/{id}", get(handle_swap_intent_status))
        .route("/api/v1/swap/quote", post(handle_swap_quote))
        .route("/api/v1/swap/intent", post(handle_swap_intent))
        .route("/api/v1/swap/solve", post(handle_swap_solve))
        .route("/api/v1/swap/intent/{id}", get(handle_swap_intent_status))
        // JSON-RPC 2.0 & WebSocket
        .route("/rpc", post(handle_rpc_root))
        .route("/rpc/{chain}", post(handle_rpc_chain))
        .route("/ws", get(handle_ws_upgrade))
        // Allow slightly larger raw bytes at Axum layer so our handler returns JSON-RPC -32004 / 413 cleanly.
        .layer(DefaultBodyLimit::max(max_body.saturating_add(4096)))
        .layer(middleware::from_fn_with_state(
            Arc::clone(&state),
            origin_cors_middleware,
        ))
        .with_state(state)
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

pub fn is_origin_allowlisted(origin: &str, configured: &[String]) -> bool {
    let clean = origin.trim();
    if clean.is_empty() || clean.eq_ignore_ascii_case("null") {
        return false;
    }
    if configured
        .iter()
        .any(|allowed| allowed.trim().eq_ignore_ascii_case(clean))
    {
        return true;
    }
    if let Ok(extra) = std::env::var("GATEWAY_ALLOWED_ORIGINS") {
        if extra
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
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
    for host in ["localhost", "127.0.0.1", "[::1]", "tauri.localhost"] {
        if let Some(rest) = host_port.strip_prefix(host) {
            return is_valid_optional_port(rest);
        }
    }
    false
}

async fn origin_cors_middleware(
    State(state): State<Arc<GatewayState>>,
    req: Request,
    next: Next,
) -> Response {
    let origin_opt = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());

    if let Some(ref origin) = origin_opt {
        if !is_origin_allowlisted(origin, &state.config.allowed_origins) {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({
                    "error": "Forbidden: cross-site Origin is not allowlisted"
                })),
            )
                .into_response();
        }
    }

    if req.method() == Method::OPTIONS {
        let mut builder = Response::builder().status(StatusCode::NO_CONTENT);
        if let Some(ref origin) = origin_opt {
            if let Ok(hv) = HeaderValue::from_str(origin) {
                builder = builder
                    .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, hv)
                    .header(header::VARY, "Origin")
                    .header(header::ACCESS_CONTROL_ALLOW_METHODS, "GET, POST, OPTIONS")
                    .header(
                        header::ACCESS_CONTROL_ALLOW_HEADERS,
                        "content-type, authorization, x-api-key",
                    );
            }
        }
        return builder
            .body(axum::body::Body::empty())
            .unwrap_or_else(|_| StatusCode::NO_CONTENT.into_response());
    }

    let mut resp = next.run(req).await;
    if let Some(ref origin) = origin_opt {
        if let Ok(hv) = HeaderValue::from_str(origin) {
            resp.headers_mut()
                .insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, hv);
            resp.headers_mut()
                .insert(header::VARY, HeaderValue::from_static("Origin"));
        }
    }
    resp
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

fn trust_proxy_headers_enabled() -> bool {
    std::env::var("EQUINOX_TRUST_PROXY_HEADERS")
        .map(|v| matches!(v.trim(), "1" | "true" | "TRUE"))
        .unwrap_or(false)
}

fn client_ip_from_headers_or_conn(headers: &HeaderMap, addr: Option<SocketAddr>) -> IpAddr {
    let peer_is_loopback = addr.map(|a| a.ip().is_loopback()).unwrap_or(false);
    if peer_is_loopback && trust_proxy_headers_enabled() {
        if let Some(fwd) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()) {
            if let Some(first) = fwd.split(',').next().map(str::trim) {
                if let Ok(ip) = first.parse::<IpAddr>() {
                    return ip;
                }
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
    let agg_metrics = state.aggregator.metrics_snapshot().await;
    let solver_metrics = state.auction_solver.metrics_snapshot().await;
    let quorum_ok_chains = snapshots.iter().filter(|s| s.quorum_available).count();
    let (cache_hits, cache_misses) = state.quorum.cache().stats();
    let eqx_utxo_root = snapshots
        .iter()
        .find(|s| s.chain == ChainId::Equinox)
        .and_then(|s| s.consensus_utxo_root.clone());

    Json(json!({
        "status": if bridge.paused { "degraded_bridge_paused" } else { "ok" },
        "service": "equinox_gateway",
        "version": env!("CARGO_PKG_VERSION"),
        "demo_mode": state.config.demo_mode,
        "utxo_root": eqx_utxo_root,
        "min_utxo_dust_eqi": equinox_consensus::MIN_UTXO_DUST_EQI as u64,
        "script_versions": [
            equinox_consensus::ScriptVersion::V1Ed25519.as_u8(),
            equinox_consensus::ScriptVersion::V2HybridPq.as_u8()
        ],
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
        "swap_router": {
            "wallet_routing_fee_bps": state.aggregator.wallet_routing_fee_bps(),
            "routed_volume_external_atomic": agg_metrics.routed_volume_external_atomic.to_string(),
            "routed_volume_community_vault_atomic": agg_metrics.routed_volume_community_vault_atomic.to_string(),
            "routed_volume_split_hybrid_atomic": agg_metrics.routed_volume_split_hybrid_atomic.to_string(),
            "algorithmic_protocol_share_bps": agg_metrics.last_algorithmic_protocol_share_bps,
            "active_solvers": solver_metrics.active_solvers,
            "slash_count": solver_metrics.total_slash_count,
            "open_intents": solver_metrics.open_intents,
            "total_intents": solver_metrics.total_intents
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
    let agg_metrics = state.aggregator.metrics_snapshot().await;
    let solver_metrics = state.auction_solver.metrics_snapshot().await;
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
    out.push_str(&format!(
        "# TYPE equinox_gateway_routed_volume_external_atomic counter\nequinox_gateway_routed_volume_external_atomic {}\n",
        agg_metrics.routed_volume_external_atomic
    ));
    out.push_str(&format!(
        "# TYPE equinox_gateway_routed_volume_community_vault_atomic counter\nequinox_gateway_routed_volume_community_vault_atomic {}\n",
        agg_metrics.routed_volume_community_vault_atomic
    ));
    out.push_str(&format!(
        "# TYPE equinox_gateway_routed_volume_split_hybrid_atomic counter\nequinox_gateway_routed_volume_split_hybrid_atomic {}\n",
        agg_metrics.routed_volume_split_hybrid_atomic
    ));
    out.push_str(&format!(
        "# TYPE equinox_gateway_active_solvers gauge\nequinox_gateway_active_solvers {}\n",
        solver_metrics.active_solvers
    ));
    out.push_str(&format!(
        "# TYPE equinox_gateway_solver_slash_total counter\nequinox_gateway_solver_slash_total {}\n",
        solver_metrics.total_slash_count
    ));
    out.push_str(&format!(
        "# TYPE equinox_gateway_algorithmic_protocol_share_bps gauge\nequinox_gateway_algorithmic_protocol_share_bps {}\n",
        agg_metrics.last_algorithmic_protocol_share_bps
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

#[derive(Deserialize)]
struct LabelsQuery {
    network: Option<String>,
}

async fn handle_get_labels(
    State(state): State<Arc<GatewayState>>,
    Query(query): Query<LabelsQuery>,
    headers: HeaderMap,
) -> Response {
    let network_filter = match query.network.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(raw) => match LabelNetwork::from_query(raw) {
            Ok(net) => Some(net),
            Err(err) => {
                return (
                    StatusCode::BAD_REQUEST,
                    [(header::CACHE_CONTROL, "no-store")],
                    Json(json!({ "error": err })),
                )
                    .into_response();
            }
        },
    };

    let payload = state.labels.get_payload(network_filter);
    let mut resp_headers = HeaderMap::new();
    resp_headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    resp_headers.insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static(LABELS_CACHE_CONTROL),
    );
    if let Ok(etag_val) = HeaderValue::from_str(&payload.etag) {
        resp_headers.insert(header::ETAG, etag_val);
    }

    if let Some(inm) = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
    {
        if etag_matches(inm, &payload.etag) {
            return (StatusCode::NOT_MODIFIED, resp_headers).into_response();
        }
    }

    (StatusCode::OK, resp_headers, payload.body.clone()).into_response()
}

fn enforce_gateway_guard(
    state: &GatewayState,
    headers: &HeaderMap,
    addr: Option<SocketAddr>,
    rate_msg: &str,
) -> Option<Response> {
    if !state.guard.check_api_key(extract_api_key(headers)) {
        return Some(
            (
                StatusCode::UNAUTHORIZED,
                Json(json!({ "error": "Invalid or missing GATEWAY_API_KEYS credential" })),
            )
                .into_response(),
        );
    }
    let ip = client_ip_from_headers_or_conn(headers, addr);
    if !state.guard.allow_request(ip, GatewaySecurityGuard::now_ms()) {
        return Some(
            (
                StatusCode::TOO_MANY_REQUESTS,
                Json(json!({ "error": rate_msg })),
            )
                .into_response(),
        );
    }
    None
}

async fn handle_quorum_status(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
) -> Response {
    if let Some(err) = enforce_gateway_guard(&state, &headers, Some(addr), "Quorum rate limit exceeded") {
        return err;
    }
    let chains = state.quorum.snapshot_all().await;
    (StatusCode::OK, Json(json!({ "chains": chains }))).into_response()
}

async fn handle_quorum_probe(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
) -> Response {
    if let Some(err) = enforce_gateway_guard(&state, &headers, Some(addr), "Quorum probe rate limit exceeded") {
        return err;
    }
    let chains = state.quorum.probe_all_chains().await;
    (StatusCode::OK, Json(json!({ "chains": chains }))).into_response()
}

async fn handle_bridge_routes(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
) -> Response {
    if let Some(err) = enforce_gateway_guard(&state, &headers, Some(addr), "Bridge rate limit exceeded") {
        return err;
    }
    (StatusCode::OK, Json(json!({ "routes": state.bridge.routes() }))).into_response()
}

async fn handle_bridge_quote(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(req): Json<BridgeQuoteRequest>,
) -> Response {
    if let Some(err) = enforce_gateway_guard(&state, &headers, Some(addr), "Bridge rate limit exceeded") {
        return err;
    }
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
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(req): Json<CreateBridgeIntentRequest>,
) -> Response {
    if let Some(err) = enforce_gateway_guard(&state, &headers, Some(addr), "Bridge rate limit exceeded") {
        return err;
    }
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
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(req): Json<AttestBridgeIntentRequest>,
) -> Response {
    if let Some(err) = enforce_gateway_guard(&state, &headers, Some(addr), "Bridge rate limit exceeded") {
        return err;
    }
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
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Path(intent_id): Path<String>,
) -> Response {
    if let Some(err) = enforce_gateway_guard(&state, &headers, Some(addr), "Bridge rate limit exceeded") {
        return err;
    }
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

fn enforce_swap_guard(
    state: &GatewayState,
    headers: &HeaderMap,
    addr: Option<SocketAddr>,
) -> Option<Response> {
    enforce_gateway_guard(state, headers, addr, "Swap router rate limit exceeded")
}

async fn handle_swap_quote(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(req): Json<SwapQuoteRequest>,
) -> Response {
    if let Some(err) = enforce_swap_guard(&state, &headers, Some(addr)) {
        return err;
    }
    let Ok(amount_in) = req.amount_in_atomic.trim().parse::<u128>() else {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "Invalid amount_in_atomic integer" })),
        )
            .into_response();
    };
    match state
        .aggregator
        .quote_swap(&req.input_asset, &req.output_asset, amount_in, req.max_slippage_bps)
        .await
    {
        Ok(plan) => (StatusCode::OK, Json(plan)).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

async fn handle_swap_intent(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(req): Json<RegisterSwapIntentRequest>,
) -> Response {
    if let Some(err) = enforce_swap_guard(&state, &headers, Some(addr)) {
        return err;
    }
    match state.auction_solver.register_intent(req).await {
        Ok(intent) => (StatusCode::CREATED, Json(intent)).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

async fn handle_swap_solve(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Json(req): Json<SolveSwapIntentRequest>,
) -> Response {
    if let Some(err) = enforce_swap_guard(&state, &headers, Some(addr)) {
        return err;
    }
    match state.auction_solver.solve_intent(req).await {
        Ok(intent) => (StatusCode::OK, Json(intent)).into_response(),
        Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
    }
}

async fn handle_swap_intent_status(
    State(state): State<Arc<GatewayState>>,
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Path(id): Path<String>,
) -> Response {
    if let Some(err) = enforce_swap_guard(&state, &headers, Some(addr)) {
        return err;
    }
    match state.auction_solver.get_intent_view(&id, None).await {
        Some(view) => (StatusCode::OK, Json(view)).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({ "error": "Swap intent not found" })),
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
    headers: HeaderMap,
    ConnectInfo(addr): ConnectInfo<SocketAddr>,
    Query(q): Query<WsQuery>,
) -> Response {
    if let Some(err) = enforce_gateway_guard(&state, &headers, Some(addr), "WebSocket rate limit exceeded") {
        return err;
    }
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
        Ok(outcome) => {
            let mut result = outcome.result;
            if target_chain == ChainId::Equinox {
                enrich_equinox_atomic_fields(&mut result, &params);
            }
            json!({
                "jsonrpc": "2.0",
                "result": result,
                "quorum": outcome.attestation,
                "id": id
            })
        }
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

fn enrich_equinox_atomic_fields(result: &mut Value, params: &Value) {
    let Some(obj) = result.as_object_mut() else {
        return;
    };

    let param_is_testnet = params
        .as_array()
        .and_then(|arr| arr.first())
        .and_then(|v| v.as_str())
        .map(|s| s.trim().starts_with("teqx"))
        .unwrap_or(false);
    let result_is_testnet = obj
        .get("network")
        .and_then(|v| v.as_str())
        .map(|s| s.to_ascii_lowercase().contains("testnet"))
        .unwrap_or(false)
        || obj
            .get("address")
            .and_then(|v| v.as_str())
            .map(|s| s.trim().starts_with("teqx"))
            .unwrap_or(false);
    let unit = equinox_consensus::atomic_unit_symbol(param_is_testnet || result_is_testnet);

    if !obj.contains_key("atomic_unit") {
        obj.insert("atomic_unit".to_string(), json!(unit));
    }

    if !obj.contains_key("balance_eqi") {
        if let Some(bal) = obj
            .get("balance_atomic")
            .or_else(|| obj.get("spendable_atomic"))
            .or_else(|| obj.get("total_atomic"))
            .and_then(crate::aggregator::parse_u128_value)
        {
            obj.insert("balance_eqi".to_string(), json!(bal.to_string()));
        }
    }

    if !obj.contains_key("fee_eqi") {
        if let Some(fee) = obj
            .get("fee_atomic")
            .or_else(|| obj.get("standard_fee_atomic"))
            .or_else(|| obj.get("network_fee_atomic"))
            .or_else(|| obj.get("total_swap_fee_atomic"))
            .and_then(crate::aggregator::parse_u128_value)
        {
            obj.insert("fee_eqi".to_string(), json!(fee.to_string()));
        }
    }

    if !obj.contains_key("min_utxo_dust_eqi") {
        obj.insert(
            "min_utxo_dust_eqi".to_string(),
            json!(equinox_consensus::MIN_UTXO_DUST_EQI as u64),
        );
    }
    if !obj.contains_key("script_versions") {
        obj.insert(
            "script_versions".to_string(),
            json!([
                equinox_consensus::ScriptVersion::V1Ed25519.as_u8(),
                equinox_consensus::ScriptVersion::V2HybridPq.as_u8()
            ]),
        );
    }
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
                | "eqx_addLiquidity"
                | "eqx_pushDexLiquidity"
                | "eqx_removeLiquidity"
                | "eqx_createPool"
                | "eqx_setPoolFeeTier"
                | "eqx_registerSwapHook"
                | "eqx_setSwapHookEnabled"
                | "eqx_removeSwapHook"
                | "launchpad"
                | "eqx_createLaunch"
                | "eqx_createFairLaunch"
                | "eqx_buyLaunch"
                | "eqx_contributeLaunch"
                | "eqx_contributeFairLaunch"
                | "eqx_finalizeLaunch"
                | "eqx_finalizeFairLaunch"
                | "eqx_claimLaunchTokens"
                | "eqx_claimLaunchpadTokens"
                | "eqx_refundLaunchpad"
                | "eqx_cancelFairLaunch"
                | "eqx_deployToken"
                | "eqx_transferToken"
                | "eqx_evmDeploy"
                | "eqx_evmFund"
                | "eqx_createSessionGrant"
                | "eqx_verifyX402Payment"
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::future::poll_fn;

    use axum::body::to_bytes;
    use axum::http::{Method, Request};
    use ed25519_dalek::SigningKey;
    use tower::Service;

    use crate::aggregator::ATOMIC_UNITS_PER_EQX;
    use crate::quorum::DemoRpcTransport;
    use crate::solver_auction::sign_swap_intent_ed25519;

    async fn call_router(
        app: &mut Router,
        method: Method,
        uri: &str,
        body_json: Option<Value>,
    ) -> (StatusCode, HeaderMap, Value) {
        let mut builder = Request::builder()
            .method(method)
            .uri(uri)
            .extension(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 44444))));
        let body = match body_json {
            Some(v) => {
                builder = builder.header("content-type", "application/json");
                axum::body::Body::from(v.to_string())
            }
            None => axum::body::Body::empty(),
        };
        let req = builder.body(body).unwrap();
        poll_fn(|cx| Service::<Request<axum::body::Body>>::poll_ready(app, cx))
            .await
            .unwrap();
        let resp = Service::call(app, req).await.unwrap();
        let status = resp.status();
        let headers = resp.headers().clone();
        let bytes = to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
        let parsed = serde_json::from_slice::<Value>(&bytes)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).to_string()));
        (status, headers, parsed)
    }

    #[tokio::test]
    async fn test_f_swap_endpoints_rate_limit_cors_health_and_metrics() {
        let mut cfg = GatewayConfig::default();
        cfg.demo_mode = true;
        cfg.rate_limit_per_min = 30;
        let state = GatewayState::with_transport(cfg, Arc::new(DemoRpcTransport::new()));
        state
            .auction_solver
            .register_solver("bonded-solver-1", 5_000 * ATOMIC_UNITS_PER_EQX)
            .await
            .unwrap();
        let mut app = build_router(Arc::clone(&state));

        // 1. POST /swap/intent -> CORS origin allowlist + quote breakdown
        let (st_q, hdr_q, q_json) = call_router(
            &mut app,
            Method::POST,
            "/swap/quote",
            Some(json!({
                "input_asset": "EQX",
                "output_asset": "USDT",
                "amount_in_atomic": (1_000 * ATOMIC_UNITS_PER_EQX).to_string()
            })),
        )
        .await;
        assert_eq!(st_q, StatusCode::OK);
        assert!(hdr_q.get("access-control-allow-origin").is_none());
        // Disallowed cross-site Origin must be rejected (403), allowlisted loopback Origin echoed
        let evil_req = Request::builder()
            .method(Method::POST)
            .uri("/swap/quote")
            .header("content-type", "application/json")
            .header("origin", "https://evil.example")
            .extension(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 44444))))
            .body(axum::body::Body::from(
                json!({"input_asset":"EQX","output_asset":"USDT","amount_in_atomic":(1_000 * ATOMIC_UNITS_PER_EQX).to_string()}).to_string(),
            ))
            .unwrap();
        poll_fn(|cx| Service::<Request<axum::body::Body>>::poll_ready(&mut app, cx))
            .await
            .unwrap();
        let evil_resp = Service::call(&mut app, evil_req).await.unwrap();
        assert_eq!(evil_resp.status(), StatusCode::FORBIDDEN);
        assert!(evil_resp.headers().get("access-control-allow-origin").is_none());

        let local_req = Request::builder()
            .method(Method::POST)
            .uri("/swap/quote")
            .header("content-type", "application/json")
            .header("origin", "http://127.0.0.1:5173")
            .extension(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 44444))))
            .body(axum::body::Body::from(
                json!({"input_asset":"EQX","output_asset":"USDT","amount_in_atomic":(1_000 * ATOMIC_UNITS_PER_EQX).to_string()}).to_string(),
            ))
            .unwrap();
        poll_fn(|cx| Service::<Request<axum::body::Body>>::poll_ready(&mut app, cx))
            .await
            .unwrap();
        let local_resp = Service::call(&mut app, local_req).await.unwrap();
        assert_eq!(local_resp.status(), StatusCode::OK);
        assert_eq!(
            local_resp.headers().get("access-control-allow-origin").unwrap(),
            "http://127.0.0.1:5173"
        );
        assert_eq!(q_json["atomic_unit"], "eqi");
        assert!(q_json["fee_breakdown"]["fee_eqi"].as_str().is_some());
        assert!(q_json["net_amount_out"].as_str().is_some());
        assert!(q_json["legs"].is_array());
        assert!(q_json["fee_breakdown"].is_object());

        // 1b. POST /rpc eqx_getBalance returns atomic_unit ("teqi"/"eqi") and balance_eqi
        let (st_bal, _, bal_json) = call_router(
            &mut app,
            Method::POST,
            "/rpc",
            Some(json!({
                "jsonrpc": "2.0",
                "method": "eqx_getBalance",
                "params": ["teqx1demo"],
                "id": 99
            })),
        )
        .await;
        assert_eq!(st_bal, StatusCode::OK);
        assert_eq!(bal_json["result"]["atomic_unit"], "teqi");
        assert_eq!(bal_json["result"]["balance_eqi"], "250000000000");

        // 2. POST /swap/intent -> POST /swap/solve -> GET /swap/intent/{id}
        let sk = SigningKey::from_bytes(&[12u8; 32]);
        let amt = 1_000 * ATOMIC_UNITS_PER_EQX;
        let start_out = 510 * ATOMIC_UNITS_PER_EQX;
        let min_out = 450 * ATOMIC_UNITS_PER_EQX;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let deadline = now + 120;
        let (pk_hex, sig_hex) = sign_swap_intent_ed25519(
            &sk,
            9333,
            "teqx1httptest",
            "EQX",
            "USDT",
            amt,
            start_out,
            min_out,
            deadline,
            1,
        );
        let (st_i, _, i_json) = call_router(
            &mut app,
            Method::POST,
            "/swap/intent",
            Some(json!({
                "trader": "teqx1httptest",
                "input_asset": "EQX",
                "output_asset": "USDT",
                "amount_in": amt.to_string(),
                "start_amount_out": start_out.to_string(),
                "min_amount_out": min_out.to_string(),
                "deadline": deadline,
                "nonce": 1,
                "chain_id": 9333,
                "user_pubkey_hex": pk_hex,
                "user_signature_hex": sig_hex,
                "created_at_secs": now
            })),
        )
        .await;
        assert_eq!(st_i, StatusCode::CREATED);
        let intent_id = i_json["intent_id"].as_str().unwrap().to_string();

        let (st_s, _, s_json) = call_router(
            &mut app,
            Method::POST,
            "/swap/solve",
            Some(json!({
                "intent_id": intent_id,
                "solver_id": "bonded-solver-1",
                "bid_amount_out": start_out.to_string(),
                "action": "settle",
                "eval_timestamp_secs": now
            })),
        )
        .await;
        assert_eq!(st_s, StatusCode::OK);
        assert_eq!(s_json["status"], "FILLED");

        let (st_g, _, g_json) = call_router(
            &mut app,
            Method::GET,
            &format!("/swap/intent/{intent_id}"),
            None,
        )
        .await;
        assert_eq!(st_g, StatusCode::OK);
        assert_eq!(g_json["intent"]["winner_solver_id"], "bonded-solver-1");

        // 3. GET /health & GET /metrics reflect routed volume, active solvers, slash count, protocol share
        let (st_h, _, h_json) = call_router(&mut app, Method::GET, "/health", None).await;
        assert_eq!(st_h, StatusCode::OK);
        assert_eq!(h_json["swap_router"]["active_solvers"], 1);
        assert_eq!(h_json["swap_router"]["slash_count"], 0);
        assert!(
            h_json["swap_router"]["routed_volume_external_atomic"]
                .as_str()
                .unwrap()
                .parse::<u128>()
                .unwrap()
                >= amt
        );

        let (st_m, _, m_val) = call_router(&mut app, Method::GET, "/metrics", None).await;
        assert_eq!(st_m, StatusCode::OK);
        let metrics_txt = m_val.as_str().unwrap();
        assert!(metrics_txt.contains("equinox_gateway_routed_volume_external_atomic"));
        assert!(metrics_txt.contains("equinox_gateway_routed_volume_community_vault_atomic"));
        assert!(metrics_txt.contains("equinox_gateway_routed_volume_split_hybrid_atomic"));
        assert!(metrics_txt.contains("equinox_gateway_active_solvers 1"));
        assert!(metrics_txt.contains("equinox_gateway_solver_slash_total 0"));
        assert!(metrics_txt.contains("equinox_gateway_algorithmic_protocol_share_bps"));

        // 4. Rate limit enforcement on /swap/quote
        let mut hit_429 = false;
        for _ in 0..40 {
            let (st_rl, _, _) = call_router(
                &mut app,
                Method::POST,
                "/swap/quote",
                Some(json!({
                    "input_asset": "EQX",
                    "output_asset": "USDT",
                    "amount_in_atomic": (10 * ATOMIC_UNITS_PER_EQX).to_string()
                })),
            )
            .await;
            if st_rl == StatusCode::TOO_MANY_REQUESTS {
                hit_429 = true;
                break;
            }
        }
        assert!(hit_429, "expected rate limit 429 on /swap/quote");
    }

    #[tokio::test]
    async fn test_read_only_labels_endpoint_caching_filtering_and_no_write_routes() {
        let mut cfg = GatewayConfig::default();
        cfg.demo_mode = true;
        let state = GatewayState::with_transport(cfg, Arc::new(DemoRpcTransport::new()));
        let mut app = build_router(Arc::clone(&state));

        // 1. GET /api/v1/labels returns all labels with Cache-Control and ETag
        let (st_all, hdr_all, json_all) =
            call_router(&mut app, Method::GET, "/api/v1/labels", None).await;
        assert_eq!(st_all, StatusCode::OK);
        assert_eq!(
            hdr_all.get(header::CACHE_CONTROL).unwrap(),
            LABELS_CACHE_CONTROL
        );
        let etag_all = hdr_all
            .get(header::ETAG)
            .expect("ETag header must be present")
            .to_str()
            .unwrap()
            .to_string();
        assert!(etag_all.starts_with('"') && etag_all.ends_with('"'));
        assert_eq!(json_all["schema_version"], 1);
        assert!(json_all["labels"].as_array().unwrap().len() >= 3);

        // 2. Conditional GET with If-None-Match returns 304 Not Modified
        let req_304 = Request::builder()
            .method(Method::GET)
            .uri("/api/v1/labels")
            .header(header::IF_NONE_MATCH, etag_all.as_str())
            .extension(ConnectInfo(SocketAddr::from(([127, 0, 0, 1], 44444))))
            .body(axum::body::Body::empty())
            .unwrap();
        poll_fn(|cx| Service::<Request<axum::body::Body>>::poll_ready(&mut app, cx))
            .await
            .unwrap();
        let resp_304 = Service::call(&mut app, req_304).await.unwrap();
        assert_eq!(resp_304.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(resp_304.headers().get(header::ETAG).unwrap(), &etag_all);

        // 3. ?network=testnet and ?network=mainnet filter accurately
        let (st_test, hdr_test, json_test) =
            call_router(&mut app, Method::GET, "/api/v1/labels?network=testnet", None).await;
        assert_eq!(st_test, StatusCode::OK);
        let test_labels = json_test["labels"].as_array().unwrap();
        assert!(!test_labels.is_empty());
        assert!(test_labels.iter().all(|e| e["network"] == "testnet"));
        assert_ne!(
            hdr_test.get(header::ETAG).unwrap().to_str().unwrap(),
            etag_all
        );

        let (st_main, _, json_main) =
            call_router(&mut app, Method::GET, "/api/v1/labels?network=mainnet", None).await;
        assert_eq!(st_main, StatusCode::OK);
        let main_labels = json_main["labels"].as_array().unwrap();
        assert!(!main_labels.is_empty());
        assert!(main_labels.iter().all(|e| e["network"] == "mainnet"));

        // 4. Invalid ?network= returns 400 Bad Request
        let (st_bad, _, _) =
            call_router(&mut app, Method::GET, "/api/v1/labels?network=devnet", None).await;
        assert_eq!(st_bad, StatusCode::BAD_REQUEST);

        // 5. Strict Read-Only enforcement: POST / PUT / PATCH / DELETE must all be rejected (405)
        for write_method in [Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
            let (st_w, _, _) = call_router(
                &mut app,
                write_method.clone(),
                "/api/v1/labels",
                Some(json!({ "address": "teqx_hack", "label": "Fake" })),
            )
            .await;
            assert_eq!(
                st_w,
                StatusCode::METHOD_NOT_ALLOWED,
                "method {write_method} must not be allowed on /api/v1/labels"
            );
        }
    }

    #[tokio::test]
    async fn test_adversarial_gateway_security_boundaries() {
        // 1. Bind policy rejects unauthenticated non-loopback 0.0.0.0 and allows loopback / API-key-protected
        let default_cfg = GatewayConfig::default();
        assert!(default_cfg.validate_bind_policy().is_err());
        let mut keyed_cfg = GatewayConfig::default();
        keyed_cfg.api_keys = vec!["strong-gateway-secret".to_string()];
        assert!(keyed_cfg.validate_bind_policy().is_ok());
        assert!(GatewayConfig::default().bridge.require_user_signature);

        // 2. Unsigned /bridge/intent is rejected by default without manually toggling flags
        let mut cfg = GatewayConfig::default();
        cfg.demo_mode = true;
        let state = GatewayState::with_transport(cfg, Arc::new(DemoRpcTransport::new()));
        let mut app = build_router(Arc::clone(&state));
        let (st_bridge, _, _) = call_router(
            &mut app,
            Method::POST,
            "/bridge/intent",
            Some(json!({
                "source_chain": "equinox",
                "dest_chain": "arbitrum",
                "source_address": "Ebt19oYiFwJM8DeP1H5eGNNVskFpYs7Fmx",
                "dest_address": "0x3f5CE5FBFe3E9af3971dD833D26bA9b5C936f0bE",
                "amount_atomic": "1000000000",
                "nonce": 1,
                "expiry_secs": (GatewaySecurityGuard::now_ms() / 1000) + 300
            })),
        )
        .await;
        assert_eq!(st_bridge, StatusCode::BAD_REQUEST);

        // 3. X-Forwarded-For spoofing ignored for non-loopback peer
        let mut spoof_hdrs = HeaderMap::new();
        spoof_hdrs.insert("x-forwarded-for", HeaderValue::from_static("9.9.9.9"));
        let remote_peer = Some(SocketAddr::from(([203, 0, 113, 5], 12345)));
        assert_eq!(
            client_ip_from_headers_or_conn(&spoof_hdrs, remote_peer),
            IpAddr::V4(Ipv4Addr::new(203, 0, 113, 5))
        );

        // 4. All DeFi/Launchpad/Token/EVM write RPC methods are recognized as mutating
        for m in [
            "eqx_addLiquidity",
            "eqx_removeLiquidity",
            "eqx_setPoolFeeTier",
            "eqx_registerSwapHook",
            "eqx_claimLaunchTokens",
            "eqx_refundLaunchpad",
            "eqx_cancelFairLaunch",
            "eqx_deployToken",
            "eqx_transferToken",
            "eqx_evmDeploy",
        ] {
            assert!(is_write_rpc_method(m), "expected {m} to be classified as write");
        }
    }

    #[tokio::test]
    async fn test_gateway_health_and_equinox_rpc_expose_utxo_root_and_consensus_params() {
        let mut cfg = GatewayConfig::default();
        cfg.demo_mode = true;
        let state = GatewayState::with_transport(cfg, Arc::new(DemoRpcTransport::new()));
        state.quorum.probe_all_chains().await;
        let mut app = build_router(Arc::clone(&state));

        let (st_h, _, h_json) = call_router(&mut app, Method::GET, "/health", None).await;
        assert_eq!(st_h, StatusCode::OK);
        assert!(h_json["utxo_root"].as_str().is_some());
        assert_eq!(
            h_json["min_utxo_dust_eqi"],
            equinox_consensus::MIN_UTXO_DUST_EQI as u64
        );
        assert_eq!(h_json["script_versions"], json!([1, 2]));

        for method in ["eqx_getChainInfo", "eqx_getBlockHeader"] {
            let (st_r, _, r_json) = call_router(
                &mut app,
                Method::POST,
                "/rpc/equinox",
                Some(json!({
                    "jsonrpc": "2.0",
                    "method": method,
                    "params": [],
                    "id": 1
                })),
            )
            .await;
            assert_eq!(st_r, StatusCode::OK);
            assert!(r_json["result"]["utxo_root"].as_str().is_some());
            assert_eq!(
                r_json["result"]["min_utxo_dust_eqi"],
                equinox_consensus::MIN_UTXO_DUST_EQI as u64
            );
            assert_eq!(r_json["result"]["script_versions"], json!([1, 2]));
        }
    }
}
