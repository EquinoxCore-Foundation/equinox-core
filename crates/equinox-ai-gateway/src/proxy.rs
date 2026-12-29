use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::{to_bytes, Body};
use axum::extract::{ConnectInfo, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use bytes::Bytes;
use futures_util::StreamExt;
use serde::Deserialize;
use serde_json::{json, Value};
use tower_http::cors::{Any, CorsLayer};
use tracing::{error, info, warn};
use uuid::Uuid;

use crate::accounting::{
    calculate_token_cost_eqi, estimate_completion_tokens_from_bytes, estimate_prompt_tokens,
    validate_equinox_address, MAX_APP_FEE_BPS,
};
use crate::config::GatewayConfig;
use crate::db::{AccountRecord, Database, DbError, FinalizeUsageParams, ProviderRecord};
use crate::router::{resolve_and_validate_url, select_candidate_providers};
use crate::settlement::ChainClient;
use crate::x402::{
    build_x402_challenge_response, parse_payment_header, verify_and_credit_payment,
    VerifyPaymentRequest, X402Error,
};

#[derive(Clone)]
pub struct AppState {
    pub config: GatewayConfig,
    pub db: Database,
    pub chain: Arc<dyn ChainClient>,
    pub http: reqwest::Client,
    pub rate_limiter: Arc<IpRateLimiter>,
}

struct RateBucket {
    window_start: Instant,
    count: u32,
}

pub struct IpRateLimiter {
    max_rpm: u32,
    buckets: Mutex<HashMap<IpAddr, RateBucket>>,
}

impl IpRateLimiter {
    pub fn new(max_rpm: u32) -> Self {
        Self {
            max_rpm,
            buckets: Mutex::new(HashMap::new()),
        }
    }

    pub fn check(&self, ip: IpAddr) -> Result<(), u64> {
        let now = Instant::now();
        let window = Duration::from_secs(60);
        let mut guard = match self.buckets.lock() {
            Ok(g) => g,
            Err(_) => return Ok(()),
        };

        if guard.len() > 10_000 {
            guard.retain(|_, b| now.duration_since(b.window_start) < window);
        }

        let entry = guard.entry(ip).or_insert(RateBucket {
            window_start: now,
            count: 0,
        });

        let elapsed = now.duration_since(entry.window_start);
        if elapsed >= window {
            entry.window_start = now;
            entry.count = 1;
            return Ok(());
        }

        if entry.count >= self.max_rpm {
            let retry_after = window.saturating_sub(elapsed).as_secs().max(1);
            return Err(retry_after);
        }

        entry.count += 1;
        Ok(())
    }
}

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
    pub err_type: &'static str,
    pub code: &'static str,
}

impl ApiError {
    pub fn new(
        status: StatusCode,
        message: impl Into<String>,
        err_type: &'static str,
        code: &'static str,
    ) -> Self {
        Self {
            status,
            message: message.into(),
            err_type,
            code,
        }
    }

    pub fn bad_request(msg: impl Into<String>, code: &'static str) -> Self {
        Self::new(StatusCode::BAD_REQUEST, msg, "invalid_request_error", code)
    }

    pub fn unauthorized(msg: impl Into<String>) -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            msg,
            "authentication_error",
            "invalid_api_key",
        )
    }

    pub fn internal(msg: impl Into<String>) -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            msg,
            "server_error",
            "internal_error",
        )
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let body = json!({
            "error": {
                "message": self.message,
                "type": self.err_type,
                "code": self.code,
            }
        });
        (self.status, Json(body)).into_response()
    }
}

pub fn build_router(state: AppState) -> Router {
    let cors = build_cors_layer(&state.config);

    Router::new()
        .route("/health", get(health_handler))
        .route("/v1/models", get(list_models_handler))
        .route("/v1/chat/completions", post(chat_completions_handler))
        .route("/v1/payments/verify", post(verify_payment_handler))
        .route("/v1/account/balance", get(account_balance_handler))
        .route("/v1/payouts/pending", get(pending_payouts_handler))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            body_limit_middleware,
        ))
        .layer(middleware::from_fn_with_state(
            state.clone(),
            rate_limit_middleware,
        ))
        .layer(cors)
        .with_state(state)
}

fn build_cors_layer(cfg: &GatewayConfig) -> CorsLayer {
    let allow_headers = [
        header::AUTHORIZATION,
        header::CONTENT_TYPE,
        HeaderName::from_static("x-equinox-app-address"),
        HeaderName::from_static("x-equinox-app-fee-bps"),
        HeaderName::from_static("x-equinox-payment"),
        HeaderName::from_static("x-api-key"),
    ];
    let expose_headers = [
        HeaderName::from_static("x-equinox-x402"),
        HeaderName::from_static("x-equinox-request-id"),
        HeaderName::from_static("x-equinox-cost-eqi"),
        HeaderName::from_static("x-equinox-api-key"),
        HeaderName::from_static("x-equinox-account-balance-eqi"),
    ];

    let base = CorsLayer::new()
        .allow_methods([Method::GET, Method::POST, Method::OPTIONS])
        .allow_headers(allow_headers)
        .expose_headers(expose_headers);

    if cfg.allowed_origins.is_empty() {
        base.allow_origin(Any)
    } else {
        let origins: Vec<HeaderValue> = cfg
            .allowed_origins
            .iter()
            .filter_map(|o| HeaderValue::from_str(o).ok())
            .collect();
        if origins.is_empty() {
            base.allow_origin(Any)
        } else {
            base.allow_origin(origins)
        }
    }
}

fn extract_client_ip(req: &Request) -> IpAddr {
    if let Some(real_ip) = req
        .headers()
        .get("x-real-ip")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<IpAddr>().ok())
    {
        return real_ip;
    }
    if let Some(ConnectInfo(addr)) = req.extensions().get::<ConnectInfo<SocketAddr>>() {
        return addr.ip();
    }
    IpAddr::from([127, 0, 0, 1])
}

async fn rate_limit_middleware(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let ip = extract_client_ip(&req);
    if let Err(retry_after) = state.rate_limiter.check(ip) {
        let mut resp = ApiError::new(
            StatusCode::TOO_MANY_REQUESTS,
            "Rate limit exceeded. Please retry later.",
            "rate_limit_error",
            "rate_limit_exceeded",
        )
        .into_response();
        if let Ok(val) = HeaderValue::from_str(&retry_after.to_string()) {
            resp.headers_mut().insert(header::RETRY_AFTER, val);
        }
        return resp;
    }
    next.run(req).await
}

async fn body_limit_middleware(
    State(state): State<AppState>,
    req: Request,
    next: Next,
) -> Response {
    let max_bytes = state.config.max_body_bytes;
    if let Some(len) = req
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<usize>().ok())
    {
        if len > max_bytes {
            return ApiError::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                format!("Request body exceeds maximum size of {max_bytes} bytes"),
                "invalid_request_error",
                "payload_too_large",
            )
            .into_response();
        }
    }

    let (parts, body) = req.into_parts();
    match to_bytes(body, max_bytes).await {
        Ok(bytes) => {
            let rebuilt = Request::from_parts(parts, Body::from(bytes));
            next.run(rebuilt).await
        }
        Err(_) => ApiError::new(
            StatusCode::PAYLOAD_TOO_LARGE,
            format!("Request body exceeds maximum size of {max_bytes} bytes"),
            "invalid_request_error",
            "payload_too_large",
        )
        .into_response(),
    }
}

async fn health_handler(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let active = state
        .db
        .list_providers(true)
        .map_err(|e| ApiError::internal(format!("database error: {e}")))?;
    let summary = state
        .db
        .get_pending_settlement_summary()
        .map_err(|e| ApiError::internal(format!("database error: {e}")))?;

    Ok(Json(json!({
        "status": "ok",
        "service": "equinox-ai-gateway",
        "chain_id": state.config.equinox_chain_id,
        "asset": state.config.asset_symbol(),
        "active_providers": active.len(),
        "pending_settlement": summary,
    })))
}

async fn list_models_handler(State(state): State<AppState>) -> Result<Json<Value>, ApiError> {
    let providers = state
        .db
        .list_providers(true)
        .map_err(|e| ApiError::internal(format!("database error: {e}")))?;

    let mut data = Vec::new();
    for p in providers {
        for model_id in p.models() {
            data.push(json!({
                "id": model_id,
                "object": "model",
                "owned_by": p.name,
                "equinox_pricing": {
                    "provider_id": p.provider_id,
                    "price_input_eqi_per_1m": p.price_input_eqi_per_1m,
                    "price_output_eqi_per_1m": p.price_output_eqi_per_1m,
                    "latency_ms": p.latency_ms,
                }
            }));
        }
    }

    Ok(Json(json!({
        "object": "list",
        "data": data,
    })))
}

#[derive(Debug, Deserialize)]
struct PendingPayoutsQuery {
    address: Option<String>,
}

async fn pending_payouts_handler(
    State(state): State<AppState>,
    Query(query): Query<PendingPayoutsQuery>,
) -> Result<Json<Value>, ApiError> {
    let payouts = state
        .db
        .list_payout_balances(query.address.as_deref())
        .map_err(|e| ApiError::internal(format!("database error: {e}")))?;
    let batches = state
        .db
        .list_settlement_batches(20)
        .map_err(|e| ApiError::internal(format!("database error: {e}")))?;

    Ok(Json(json!({
        "chain_id": state.config.equinox_chain_id,
        "asset": state.config.asset_symbol(),
        "min_payout_eqi": state.config.min_payout_eqi,
        "payouts": payouts,
        "recent_batches": batches,
    })))
}

async fn account_balance_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    let token = extract_bearer_token(&headers)
        .ok_or_else(|| ApiError::unauthorized("Missing Authorization: Bearer <api_key>"))?;

    let account = state
        .db
        .get_account_by_api_key(token)
        .map_err(|e| ApiError::internal(format!("database error: {e}")))?
        .ok_or_else(|| ApiError::unauthorized("Invalid API key"))?;

    Ok(Json(json!({
        "account_id": account.account_id,
        "owner_address": account.owner_address,
        "balance_eqi": account.balance_eqi,
        "reserved_eqi": account.reserved_eqi,
        "asset": state.config.asset_symbol(),
        "chain_id": state.config.equinox_chain_id,
    })))
}

async fn verify_payment_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(req): Json<VerifyPaymentRequest>,
) -> Result<Response, ApiError> {
    let existing_account_id = if let Some(token) = extract_bearer_token(&headers) {
        let acct = state
            .db
            .get_account_by_api_key(token)
            .map_err(|e| ApiError::internal(format!("database error: {e}")))?
            .ok_or_else(|| ApiError::unauthorized("Invalid API key"))?;
        Some(acct.account_id)
    } else {
        None
    };

    match verify_and_credit_payment(&state.db, &state.config, state.chain.as_ref(), req, existing_account_id)
        .await
    {
        Ok(res) => Ok((StatusCode::OK, Json(res)).into_response()),
        Err(err) => Err(map_x402_error(err)),
    }
}

fn map_x402_error(err: X402Error) -> ApiError {
    match err {
        X402Error::DuplicateDeposit => ApiError::new(
            StatusCode::CONFLICT,
            "Deposit (chain_id, txid, vout) has already been credited",
            "payment_error",
            "duplicate_deposit",
        ),
        X402Error::InvalidTxid | X402Error::InvalidOwnerAddress => {
            ApiError::bad_request(err.to_string(), "invalid_payment_proof")
        }
        X402Error::ChainIdMismatch { .. }
        | X402Error::VaultAddressMismatch
        | X402Error::UnconfirmedOutput
        | X402Error::BelowMinimumDeposit { .. } => ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            err.to_string(),
            "payment_error",
            "payment_verification_failed",
        ),
        X402Error::Chain(e) => ApiError::new(
            StatusCode::BAD_GATEWAY,
            format!("Upstream Equinox node RPC error: {e}"),
            "upstream_error",
            "rpc_verification_failed",
        ),
        X402Error::Db(e) => ApiError::internal(format!("database error: {e}")),
    }
}

#[derive(Debug)]
struct ResellerHeaders {
    app_address: Option<String>,
    app_fee_bps: u16,
}

fn parse_reseller_headers(headers: &HeaderMap) -> Result<ResellerHeaders, ApiError> {
    let app_address = match headers.get("x-equinox-app-address") {
        Some(raw) => {
            let val = raw
                .to_str()
                .map_err(|_| {
                    ApiError::bad_request("Invalid X-Equinox-App-Address header", "invalid_header")
                })?
                .trim();
            if val.is_empty() {
                None
            } else {
                if !validate_equinox_address(val) {
                    return Err(ApiError::bad_request(
                        "Invalid X-Equinox-App-Address format",
                        "invalid_app_address",
                    ));
                }
                Some(val.to_string())
            }
        }
        None => None,
    };

    let app_fee_bps = match headers.get("x-equinox-app-fee-bps") {
        Some(raw) => {
            let s = raw
                .to_str()
                .map_err(|_| {
                    ApiError::bad_request("Invalid X-Equinox-App-Fee-Bps header", "invalid_header")
                })?
                .trim();
            let parsed = s.parse::<u16>().map_err(|_| {
                ApiError::bad_request(
                    "X-Equinox-App-Fee-Bps must be an integer between 0 and 1000",
                    "invalid_app_fee_bps",
                )
            })?;
            if parsed > MAX_APP_FEE_BPS {
                return Err(ApiError::bad_request(
                    format!("X-Equinox-App-Fee-Bps exceeds maximum cap of {MAX_APP_FEE_BPS} bps"),
                    "app_fee_exceeds_cap",
                ));
            }
            parsed
        }
        None => 0,
    };

    if app_fee_bps > 0 && app_address.is_none() {
        return Err(ApiError::bad_request(
            "X-Equinox-App-Address is required when X-Equinox-App-Fee-Bps > 0",
            "missing_app_address",
        ));
    }

    Ok(ResellerHeaders {
        app_address,
        app_fee_bps,
    })
}

fn extract_bearer_token(headers: &HeaderMap) -> Option<&str> {
    let raw = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    let token = raw
        .strip_prefix("Bearer ")
        .or_else(|| raw.strip_prefix("bearer "))?
        .trim();
    if token.is_empty() {
        None
    } else {
        Some(token)
    }
}

async fn chat_completions_handler(
    State(state): State<AppState>,
    headers: HeaderMap,
    body_bytes: Bytes,
) -> Response {
    match chat_completions_inner(&state, &headers, body_bytes).await {
        Ok(resp) => resp,
        Err(err) => err.into_response(),
    }
}

async fn chat_completions_inner(
    state: &AppState,
    headers: &HeaderMap,
    body_bytes: Bytes,
) -> Result<Response, ApiError> {
    let reseller = parse_reseller_headers(headers)?;

    // Resolve authenticated account (do NOT log bearer token).
    let mut account: Option<AccountRecord> = match extract_bearer_token(headers) {
        Some(token) => state
            .db
            .get_account_by_api_key(token)
            .map_err(|e| ApiError::internal(format!("database error: {e}")))?,
        None => None,
    };

    let mut newly_issued_key: Option<String> = None;

    // Optional inline x402 payment verification via X-Equinox-Payment header
    if let Some(payment_req) = parse_payment_header(headers) {
        let target_id = account.as_ref().map(|a| a.account_id.clone());
        let verified = verify_and_credit_payment(
            &state.db,
            &state.config,
            state.chain.as_ref(),
            payment_req,
            target_id,
        )
        .await
        .map_err(map_x402_error)?;

        if verified.api_key.is_some() {
            newly_issued_key = verified.api_key.clone();
        }
        account = state
            .db
            .get_account_by_id(&verified.account_id)
            .map_err(|e| ApiError::internal(format!("database error: {e}")))?;
    }

    let account = match account {
        Some(a) => a,
        None => {
            return Ok(build_x402_challenge_response(
                &state.config,
                "Missing or invalid API key. Deposit EQX to obtain an API key.",
                None,
            ));
        }
    };

    let mut payload: Value = serde_json::from_slice(&body_bytes)
        .map_err(|e| ApiError::bad_request(format!("Invalid JSON body: {e}"), "invalid_json"))?;

    let model = payload
        .get("model")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| ApiError::bad_request("Missing 'model' field", "missing_model"))?;

    let messages = payload
        .get("messages")
        .and_then(|v| v.as_array())
        .ok_or_else(|| ApiError::bad_request("Missing 'messages' array", "missing_messages"))?;

    let mut prompt_bytes: u64 = 0;
    for msg in messages {
        if let Some(content) = msg.get("content") {
            match content {
                Value::String(s) => prompt_bytes = prompt_bytes.saturating_add(s.len() as u64),
                other => {
                    prompt_bytes =
                        prompt_bytes.saturating_add(other.to_string().len() as u64);
                }
            }
        }
    }
    let estimated_prompt_tokens = estimate_prompt_tokens(prompt_bytes, messages.len() as u64);

    let max_tokens = payload
        .get("max_tokens")
        .or_else(|| payload.get("max_completion_tokens"))
        .and_then(|v| v.as_u64())
        .unwrap_or(state.config.default_max_tokens)
        .max(1);

    let stream = payload
        .get("stream")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    let candidates = select_candidate_providers(&state.db, &model)
        .map_err(|e| ApiError::internal(format!("router error: {e}")))?;

    if candidates.is_empty() {
        return Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("No active provider currently serves model '{model}'"),
            "service_unavailable",
            "no_active_provider",
        ));
    }

    // Reserve enough for the worst-case candidate price so failover never under-reserves.
    let max_input_price = candidates
        .iter()
        .map(|p| p.price_input_eqi_per_1m)
        .max()
        .unwrap_or(0);
    let max_output_price = candidates
        .iter()
        .map(|p| p.price_output_eqi_per_1m)
        .max()
        .unwrap_or(0);

    let reserved_eqi = calculate_token_cost_eqi(
        estimated_prompt_tokens,
        max_tokens,
        max_input_price,
        max_output_price,
    )
    .map_err(|e| ApiError::bad_request(format!("Cost estimation overflow: {e}"), "cost_overflow"))?;

    match state.db.reserve_funds(&account.account_id, reserved_eqi) {
        Ok(()) => {}
        Err(DbError::InsufficientBalance) => {
            return Ok(build_x402_challenge_response(
                &state.config,
                "Insufficient EQI balance for estimated inference cost",
                Some(reserved_eqi),
            ));
        }
        Err(e) => return Err(ApiError::internal(format!("database error: {e}"))),
    }

    let request_id = format!("req_{}", Uuid::new_v4().simple());

    if stream {
        // Ensure upstream emits usage in the final SSE chunk when supported.
        if let Some(obj) = payload.as_object_mut() {
            match obj.get_mut("stream_options") {
                Some(Value::Object(so)) => {
                    so.entry("include_usage".to_string())
                        .or_insert(Value::Bool(true));
                }
                _ => {
                    obj.insert(
                        "stream_options".to_string(),
                        json!({ "include_usage": true }),
                    );
                }
            }
        }

        handle_streaming_proxy(
            state,
            &account,
            &candidates,
            &payload,
            &model,
            estimated_prompt_tokens,
            reserved_eqi,
            &request_id,
            &reseller,
            newly_issued_key,
        )
        .await
    } else {
        handle_non_streaming_proxy(
            state,
            &account,
            &candidates,
            &payload,
            &model,
            estimated_prompt_tokens,
            reserved_eqi,
            &request_id,
            &reseller,
            newly_issued_key,
        )
        .await
    }
}

#[allow(clippy::too_many_arguments)]
async fn handle_non_streaming_proxy(
    state: &AppState,
    account: &AccountRecord,
    candidates: &[ProviderRecord],
    payload: &Value,
    model: &str,
    estimated_prompt_tokens: u64,
    reserved_eqi: u64,
    request_id: &str,
    reseller: &ResellerHeaders,
    newly_issued_key: Option<String>,
) -> Result<Response, ApiError> {
    let mut last_error_msg = String::new();

    for provider in candidates {
        if let Err(err) = resolve_and_validate_url(
            &provider.base_url,
            state.config.allow_local_providers,
            &state.config.allowed_local_hosts,
        )
        .await
        {
            warn!(provider_id = %provider.provider_id, error = %err, "SSRF blocked provider");
            last_error_msg = err.to_string();
            continue;
        }

        let target_url = format!("{}/v1/chat/completions", provider.base_url.trim_end_matches('/'));
        let resp = state
            .http
            .post(&target_url)
            .timeout(Duration::from_secs(state.config.upstream_timeout_secs))
            .json(payload)
            .send()
            .await;

        let upstream = match resp {
            Ok(r) => r,
            Err(err) => {
                warn!(provider_id = %provider.provider_id, error = %err, "upstream request error; failing over");
                last_error_msg = err.to_string();
                continue;
            }
        };

        let status = upstream.status();
        if status.is_server_error() {
            warn!(
                provider_id = %provider.provider_id,
                status = status.as_u16(),
                "upstream returned 5xx; failing over"
            );
            last_error_msg = format!("upstream returned HTTP {}", status.as_u16());
            continue;
        }

        if !status.is_success() {
            let _ = state.db.release_reservation(&account.account_id, reserved_eqi);
            let err_text = upstream.text().await.unwrap_or_default();
            return Err(ApiError::new(
                StatusCode::from_u16(status.as_u16()).unwrap_or(StatusCode::BAD_GATEWAY),
                format!("Upstream provider error: {err_text}"),
                "upstream_error",
                "provider_rejected_request",
            ));
        }

        let resp_json: Value = match upstream.json().await {
            Ok(v) => v,
            Err(err) => {
                warn!(provider_id = %provider.provider_id, error = %err, "invalid upstream JSON; failing over");
                last_error_msg = err.to_string();
                continue;
            }
        };

        let (prompt_tokens, completion_tokens) =
            extract_usage_from_json(&resp_json, estimated_prompt_tokens);

        let total_cost_eqi = calculate_token_cost_eqi(
            prompt_tokens,
            completion_tokens,
            provider.price_input_eqi_per_1m,
            provider.price_output_eqi_per_1m,
        )
        .map_err(|e| {
            let _ = state.db.release_reservation(&account.account_id, reserved_eqi);
            ApiError::internal(format!("cost calculation failed: {e}"))
        })?;

        let finalized = state
            .db
            .finalize_usage(FinalizeUsageParams {
                request_id: request_id.to_string(),
                account_id: account.account_id.clone(),
                provider_id: provider.provider_id.clone(),
                provider_payout_address: provider.payout_address.clone(),
                model: model.to_string(),
                prompt_tokens,
                completion_tokens,
                reserved_amount_eqi: reserved_eqi,
                total_cost_eqi,
                protocol_fee_bps: state.config.protocol_fee_bps,
                app_address: reseller.app_address.clone(),
                app_fee_bps: reseller.app_fee_bps,
                treasury_address: state.config.ai_treasury_address.clone(),
            })
            .map_err(|e| ApiError::internal(format!("failed to finalize usage: {e}")))?;

        info!(
            request_id = %request_id,
            provider_id = %provider.provider_id,
            model = %model,
            prompt_tokens,
            completion_tokens,
            charged_eqi = finalized.charged_eqi,
            "completed non-streaming chat completion"
        );

        let mut response = (StatusCode::OK, Json(resp_json)).into_response();
        attach_equinox_response_headers(
            response.headers_mut(),
            request_id,
            finalized.charged_eqi,
            finalized.balance_eqi,
            newly_issued_key.as_deref(),
        );
        return Ok(response);
    }

    if let Err(err) = state.db.release_reservation(&account.account_id, reserved_eqi) {
        error!(account_id = %account.account_id, error = %err, "failed to refund reservation");
    }

    Err(ApiError::new(
        StatusCode::BAD_GATEWAY,
        format!("All active providers failed: {last_error_msg}"),
        "upstream_error",
        "all_providers_failed",
    ))
}

#[allow(clippy::too_many_arguments)]
async fn handle_streaming_proxy(
    state: &AppState,
    account: &AccountRecord,
    candidates: &[ProviderRecord],
    payload: &Value,
    model: &str,
    estimated_prompt_tokens: u64,
    reserved_eqi: u64,
    request_id: &str,
    reseller: &ResellerHeaders,
    newly_issued_key: Option<String>,
) -> Result<Response, ApiError> {
    let mut last_error_msg = String::new();

    for provider in candidates {
        if let Err(err) = resolve_and_validate_url(
            &provider.base_url,
            state.config.allow_local_providers,
            &state.config.allowed_local_hosts,
        )
        .await
        {
            warn!(provider_id = %provider.provider_id, error = %err, "SSRF blocked provider");
            last_error_msg = err.to_string();
            continue;
        }

        let target_url = format!("{}/v1/chat/completions", provider.base_url.trim_end_matches('/'));
        let resp = state
            .http
            .post(&target_url)
            .timeout(Duration::from_secs(state.config.upstream_timeout_secs))
            .json(payload)
            .send()
            .await;

        let upstream = match resp {
            Ok(r) => r,
            Err(err) => {
                warn!(provider_id = %provider.provider_id, error = %err, "upstream stream error; failing over");
                last_error_msg = err.to_string();
                continue;
            }
        };

        let status = upstream.status();
        if status.is_server_error() {
            warn!(
                provider_id = %provider.provider_id,
                status = status.as_u16(),
                "upstream stream returned 5xx; failing over"
            );
            last_error_msg = format!("upstream returned HTTP {}", status.as_u16());
            continue;
        }

        if !status.is_success() {
            let _ = state.db.release_reservation(&account.account_id, reserved_eqi);
            let err_text = upstream.text().await.unwrap_or_default();
            return Err(ApiError::new(
                StatusCode::from_u16(status.as_u16()).unwrap_or(StatusCode::BAD_GATEWAY),
                format!("Upstream provider error: {err_text}"),
                "upstream_error",
                "provider_rejected_request",
            ));
        }

        let guard = Arc::new(Mutex::new(StreamSettlementState {
            db: state.db.clone(),
            request_id: request_id.to_string(),
            account_id: account.account_id.clone(),
            provider_id: provider.provider_id.clone(),
            provider_payout_address: provider.payout_address.clone(),
            price_input_eqi_per_1m: provider.price_input_eqi_per_1m,
            price_output_eqi_per_1m: provider.price_output_eqi_per_1m,
            model: model.to_string(),
            estimated_prompt_tokens,
            reserved_eqi,
            protocol_fee_bps: state.config.protocol_fee_bps,
            app_address: reseller.app_address.clone(),
            app_fee_bps: reseller.app_fee_bps,
            treasury_address: state.config.ai_treasury_address.clone(),
            line_buffer: String::new(),
            completion_text_bytes: 0,
            reported_usage: None,
            settled: false,
        }));

        let guard_for_stream = guard.clone();
        let drop_guard = StreamDropGuard(guard.clone());

        let upstream_stream = upstream.bytes_stream().map(move |chunk_res| {
            let _keep_alive = &drop_guard;
            match chunk_res {
                Ok(bytes) => {
                    if let Ok(mut st) = guard_for_stream.lock() {
                        st.observe_chunk(&bytes);
                    }
                    Ok::<Bytes, std::io::Error>(bytes)
                }
                Err(err) => {
                    warn!(error = %err, "upstream SSE stream interrupted");
                    Err(std::io::Error::new(std::io::ErrorKind::BrokenPipe, err))
                }
            }
        });

        // Wrap stream to run deterministic finalization on clean EOF before returning None
        let finalized_stream = futures_util::stream::unfold(
            (Box::pin(upstream_stream), guard, false),
            |(mut inner, guard, done)| async move {
                if done {
                    return None;
                }
                match inner.next().await {
                    Some(Ok(bytes)) => Some((Ok::<Bytes, std::io::Error>(bytes), (inner, guard, false))),
                    Some(Err(err)) => {
                        if let Ok(mut st) = guard.lock() {
                            st.settle_or_refund();
                        }
                        Some((Err(err), (inner, guard, true)))
                    }
                    None => {
                        if let Ok(mut st) = guard.lock() {
                            st.settle_or_refund();
                        }
                        None
                    }
                }
            },
        );

        let mut response = Response::new(Body::from_stream(finalized_stream));
        *response.status_mut() = StatusCode::OK;
        let headers_mut = response.headers_mut();
        headers_mut.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/event-stream; charset=utf-8"),
        );
        headers_mut.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
        headers_mut.insert(
            HeaderName::from_static("x-accel-buffering"),
            HeaderValue::from_static("no"),
        );
        if let Ok(val) = HeaderValue::from_str(request_id) {
            headers_mut.insert(HeaderName::from_static("x-equinox-request-id"), val);
        }
        if let Some(ref key) = newly_issued_key {
            if let Ok(val) = HeaderValue::from_str(key) {
                headers_mut.insert(HeaderName::from_static("x-equinox-api-key"), val);
            }
        }

        return Ok(response);
    }

    if let Err(err) = state.db.release_reservation(&account.account_id, reserved_eqi) {
        error!(account_id = %account.account_id, error = %err, "failed to refund reservation");
    }

    Err(ApiError::new(
        StatusCode::BAD_GATEWAY,
        format!("All active providers failed: {last_error_msg}"),
        "upstream_error",
        "all_providers_failed",
    ))
}

struct StreamSettlementState {
    db: Database,
    request_id: String,
    account_id: String,
    provider_id: String,
    provider_payout_address: String,
    price_input_eqi_per_1m: u64,
    price_output_eqi_per_1m: u64,
    model: String,
    estimated_prompt_tokens: u64,
    reserved_eqi: u64,
    protocol_fee_bps: u16,
    app_address: Option<String>,
    app_fee_bps: u16,
    treasury_address: String,
    line_buffer: String,
    completion_text_bytes: u64,
    reported_usage: Option<(u64, u64)>,
    settled: bool,
}

impl StreamSettlementState {
    fn observe_chunk(&mut self, bytes: &[u8]) {
        let text = String::from_utf8_lossy(bytes);
        self.line_buffer.push_str(&text);

        while let Some(pos) = self.line_buffer.find('\n') {
            let line = self.line_buffer[..pos].trim().to_string();
            self.line_buffer.drain(..=pos);
            self.parse_sse_line(&line);
        }
    }

    fn parse_sse_line(&mut self, line: &str) {
        let Some(data) = line.strip_prefix("data:") else {
            return;
        };
        let payload = data.trim();
        if payload.is_empty() || payload == "[DONE]" {
            return;
        }
        let Ok(val) = serde_json::from_str::<Value>(payload) else {
            return;
        };

        if let Some(usage) = val.get("usage") {
            let prompt = usage.get("prompt_tokens").and_then(|v| v.as_u64());
            let completion = usage.get("completion_tokens").and_then(|v| v.as_u64());
            if let (Some(p), Some(c)) = (prompt, completion) {
                self.reported_usage = Some((p, c));
            }
        }

        if let Some(choices) = val.get("choices").and_then(|v| v.as_array()) {
            for choice in choices {
                if let Some(delta) = choice.get("delta") {
                    if let Some(c) = delta.get("content").and_then(|v| v.as_str()) {
                        self.completion_text_bytes =
                            self.completion_text_bytes.saturating_add(c.len() as u64);
                    }
                    if let Some(rc) = delta.get("reasoning_content").and_then(|v| v.as_str()) {
                        self.completion_text_bytes =
                            self.completion_text_bytes.saturating_add(rc.len() as u64);
                    }
                }
            }
        }
    }

    fn settle_or_refund(&mut self) {
        if self.settled {
            return;
        }
        self.settled = true;

        if !self.line_buffer.trim().is_empty() {
            let trailing = std::mem::take(&mut self.line_buffer);
            for line in trailing.lines() {
                self.parse_sse_line(line.trim());
            }
        }

        let (prompt_tokens, completion_tokens) = match self.reported_usage {
            Some((p, c)) => (p, c),
            None => {
                if self.completion_text_bytes == 0 {
                    // Nothing generated before failure: refund 100%
                    if let Err(err) = self.db.release_reservation(&self.account_id, self.reserved_eqi) {
                        error!(
                            request_id = %self.request_id,
                            error = %err,
                            "failed to refund unused streaming reservation"
                        );
                    }
                    return;
                }
                (
                    self.estimated_prompt_tokens,
                    estimate_completion_tokens_from_bytes(self.completion_text_bytes),
                )
            }
        };

        let total_cost_eqi = match calculate_token_cost_eqi(
            prompt_tokens,
            completion_tokens,
            self.price_input_eqi_per_1m,
            self.price_output_eqi_per_1m,
        ) {
            Ok(c) => c,
            Err(err) => {
                error!(request_id = %self.request_id, error = %err, "streaming cost overflow");
                let _ = self.db.release_reservation(&self.account_id, self.reserved_eqi);
                return;
            }
        };

        if let Err(err) = self.db.finalize_usage(FinalizeUsageParams {
            request_id: self.request_id.clone(),
            account_id: self.account_id.clone(),
            provider_id: self.provider_id.clone(),
            provider_payout_address: self.provider_payout_address.clone(),
            model: self.model.clone(),
            prompt_tokens,
            completion_tokens,
            reserved_amount_eqi: self.reserved_eqi,
            total_cost_eqi,
            protocol_fee_bps: self.protocol_fee_bps,
            app_address: self.app_address.clone(),
            app_fee_bps: self.app_fee_bps,
            treasury_address: self.treasury_address.clone(),
        }) {
            error!(
                request_id = %self.request_id,
                error = %err,
                "failed to finalize streaming usage"
            );
        }
    }
}

struct StreamDropGuard(Arc<Mutex<StreamSettlementState>>);

impl Drop for StreamDropGuard {
    fn drop(&mut self) {
        if let Ok(mut st) = self.0.lock() {
            st.settle_or_refund();
        }
    }
}

fn extract_usage_from_json(resp: &Value, estimated_prompt_tokens: u64) -> (u64, u64) {
    if let Some(usage) = resp.get("usage") {
        let prompt = usage.get("prompt_tokens").and_then(|v| v.as_u64());
        let completion = usage.get("completion_tokens").and_then(|v| v.as_u64());
        if let (Some(p), Some(c)) = (prompt, completion) {
            return (p, c);
        }
    }

    let mut completion_bytes: u64 = 0;
    if let Some(choices) = resp.get("choices").and_then(|v| v.as_array()) {
        for choice in choices {
            if let Some(content) = choice
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(|v| v.as_str())
            {
                completion_bytes = completion_bytes.saturating_add(content.len() as u64);
            }
        }
    }

    (
        estimated_prompt_tokens,
        estimate_completion_tokens_from_bytes(completion_bytes),
    )
}

fn attach_equinox_response_headers(
    headers: &mut HeaderMap,
    request_id: &str,
    charged_eqi: u64,
    balance_eqi: u64,
    newly_issued_key: Option<&str>,
) {
    if let Ok(val) = HeaderValue::from_str(request_id) {
        headers.insert(HeaderName::from_static("x-equinox-request-id"), val);
    }
    if let Ok(val) = HeaderValue::from_str(&charged_eqi.to_string()) {
        headers.insert(HeaderName::from_static("x-equinox-cost-eqi"), val);
    }
    if let Ok(val) = HeaderValue::from_str(&balance_eqi.to_string()) {
        headers.insert(HeaderName::from_static("x-equinox-account-balance-eqi"), val);
    }
    if let Some(key) = newly_issued_key {
        if let Ok(val) = HeaderValue::from_str(key) {
            headers.insert(HeaderName::from_static("x-equinox-api-key"), val);
        }
    }
}
