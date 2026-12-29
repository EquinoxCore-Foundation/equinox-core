use std::net::SocketAddr;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::State;
use axum::http::{Request, StatusCode};
use axum::response::IntoResponse;
use axum::routing::post;
use axum::{Json, Router};
use bytes::Bytes;
use futures_util::stream;
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::task::JoinSet;
use tower::ServiceExt;

use equinox_ai_gateway::accounting::{
    calculate_token_cost_eqi, compute_revenue_split, AccountingError, MAX_APP_FEE_BPS,
    MAX_PROTOCOL_FEE_BPS,
};
use equinox_ai_gateway::config::{GatewayConfig, MIN_UTXO_DUST_EQI};
use equinox_ai_gateway::db::{Database, ProviderRecord};
use equinox_ai_gateway::proxy::{build_router, AppState, IpRateLimiter};
use equinox_ai_gateway::router::validate_provider_url;
use equinox_ai_gateway::settlement::{run_settlement_cycle, ChainClient, JsonRpcChainClient};
use equinox_ai_gateway::x402::X402_HEADER_NAME;

const TEST_VAULT: &str = "eqx1qvault00000000000000000000000000000001";
const TEST_TREASURY: &str = "eqx1qtreasury00000000000000000000000000001";
const TEST_PROVIDER_ADDR: &str = "eqx1qprovider00000000000000000000000000001";
const TEST_APP_ADDR: &str = "eqx1qappdev0000000000000000000000000000001";
const TEST_TXID: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn test_config(rpc_url: String) -> GatewayConfig {
    GatewayConfig {
        bind_addr: "127.0.0.1:0".to_string(),
        equinox_rpc_url: rpc_url,
        equinox_rpc_bearer_token: None,
        equinox_chain_id: 9333,
        ai_vault_address: TEST_VAULT.to_string(),
        ai_treasury_address: TEST_TREASURY.to_string(),
        protocol_fee_bps: 250,
        min_deposit_eqi: 10_000_000,
        min_payout_eqi: 1_000_000,
        database_path: ":memory:".to_string(),
        provider_config_path: "./nonexistent.json".to_string(),
        max_body_bytes: 1_048_576,
        rate_limit_rpm: 1_000,
        allowed_origins: vec![],
        allow_local_providers: true,
        allowed_local_hosts: vec!["127.0.0.1".to_string()],
        health_check_interval_secs: 60,
        settlement_interval_secs: 60,
        settlement_dry_run: false,
        default_max_tokens: 100,
        upstream_timeout_secs: 10,
    }
}

async fn spawn_mock_rpc_server() -> (SocketAddr, Arc<AtomicUsize>) {
    let submitted_batches = Arc::new(AtomicUsize::new(0));
    let counter = submitted_batches.clone();

    let app = Router::new().route(
        "/",
        post(move |Json(req): Json<Value>| {
            let counter = counter.clone();
            async move {
                let method = req.get("method").and_then(|m| m.as_str()).unwrap_or("");
                let params = req.get("params").cloned().unwrap_or(json!({}));
                match method {
                    "eqx_verifyOutput" => {
                        let txid = params
                            .get("txid")
                            .and_then(|v| v.as_str())
                            .unwrap_or(TEST_TXID);
                        let vout = params.get("vout").and_then(|v| v.as_u64()).unwrap_or(0);
                        let amount_eqi = if vout == 99 { 500 } else { 20_000_000 };
                        let recipient = if vout == 88 {
                            "eqx1qwrongvault000000000000000000000000001"
                        } else {
                            TEST_VAULT
                        };
                        let confirmed_height = if vout == 77 { 0 } else { 420 };
                        Json(json!({
                            "jsonrpc": "2.0",
                            "id": 1,
                            "result": {
                                "chain_id": 9333,
                                "txid": txid,
                                "vout": vout,
                                "recipient": recipient,
                                "amount_eqi": amount_eqi,
                                "confirmed_height": confirmed_height,
                                "confirmations": if confirmed_height > 0 { 6 } else { 0 }
                            }
                        }))
                    }
                    "eqx_submitPayoutBatch" => {
                        let n = counter.fetch_add(1, Ordering::SeqCst) + 1;
                        Json(json!({
                            "jsonrpc": "2.0",
                            "id": 1,
                            "result": {
                                "txid": format!("{:0>64}", format!("batchtx{n}"))
                            }
                        }))
                    }
                    _ => Json(json!({
                        "jsonrpc": "2.0",
                        "id": 1,
                        "error": { "code": -32601, "message": "method not found" }
                    })),
                }
            }
        }),
    );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (addr, submitted_batches)
}

#[derive(Clone)]
struct MockProviderBehavior {
    fail_with_500: bool,
    omit_stream_usage: bool,
    prompt_tokens: u64,
    completion_tokens: u64,
}

async fn spawn_mock_ai_provider(behavior: MockProviderBehavior) -> SocketAddr {
    let app = Router::new()
        .route(
            "/v1/models",
            axum::routing::get(|| async {
                Json(json!({
                    "object": "list",
                    "data": [{"id": "llama3.2:3b", "object": "model"}]
                }))
            }),
        )
        .route(
            "/v1/chat/completions",
            post(move |State(b): State<MockProviderBehavior>, Json(req): Json<Value>| async move {
                if b.fail_with_500 {
                    return (
                        StatusCode::INTERNAL_SERVER_ERROR,
                        Json(json!({"error": "upstream overloaded"})),
                    )
                        .into_response();
                }

                let stream = req.get("stream").and_then(|v| v.as_bool()).unwrap_or(false);
                if !stream {
                    return (
                        StatusCode::OK,
                        Json(json!({
                            "id": "chatcmpl-mock-1",
                            "object": "chat.completion",
                            "model": req.get("model").cloned().unwrap_or(json!("llama3.2:3b")),
                            "choices": [{
                                "index": 0,
                                "message": {
                                    "role": "assistant",
                                    "content": "Equinox AI response"
                                },
                                "finish_reason": "stop"
                            }],
                            "usage": {
                                "prompt_tokens": b.prompt_tokens,
                                "completion_tokens": b.completion_tokens,
                                "total_tokens": b.prompt_tokens + b.completion_tokens
                            }
                        })),
                    )
                        .into_response();
                }

                let mut events = vec![
                    format!(
                        "data: {}\n\n",
                        json!({
                            "id": "chatcmpl-stream-1",
                            "object": "chat.completion.chunk",
                            "choices": [{"index": 0, "delta": {"role": "assistant", "content": "Hello "}, "finish_reason": null}]
                        })
                    ),
                    format!(
                        "data: {}\n\n",
                        json!({
                            "id": "chatcmpl-stream-1",
                            "object": "chat.completion.chunk",
                            "choices": [{"index": 0, "delta": {"content": "Equinox!"}, "finish_reason": "stop"}]
                        })
                    ),
                ];

                if !b.omit_stream_usage {
                    events.push(format!(
                        "data: {}\n\n",
                        json!({
                            "id": "chatcmpl-stream-1",
                            "object": "chat.completion.chunk",
                            "choices": [],
                            "usage": {
                                "prompt_tokens": b.prompt_tokens,
                                "completion_tokens": b.completion_tokens,
                                "total_tokens": b.prompt_tokens + b.completion_tokens
                            }
                        })
                    ));
                }
                events.push("data: [DONE]\n\n".to_string());

                let byte_stream = stream::iter(
                    events
                        .into_iter()
                        .map(|s| Ok::<Bytes, std::io::Error>(Bytes::from(s))),
                );

                axum::response::Response::builder()
                    .status(StatusCode::OK)
                    .header("content-type", "text/event-stream")
                    .body(Body::from_stream(byte_stream))
                    .unwrap()
            }),
        )
        .with_state(behavior);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    addr
}

fn build_test_app(
    cfg: GatewayConfig,
    db: Database,
) -> (Router, Arc<dyn ChainClient>) {
    let chain: Arc<dyn ChainClient> = Arc::new(
        JsonRpcChainClient::new(&cfg.equinox_rpc_url, None, Duration::from_secs(5)).unwrap(),
    );
    let http = reqwest::Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .unwrap();
    let state = AppState {
        rate_limiter: Arc::new(IpRateLimiter::new(cfg.rate_limit_rpm)),
        config: cfg,
        db,
        chain: chain.clone(),
        http,
    };
    (build_router(state), chain)
}

#[test]
fn test_1_three_way_split_invariant_and_guards() {
    // Ceiling division prevents 1-token leakage
    let min_cost = calculate_token_cost_eqi(1, 0, 50_000, 150_000).unwrap();
    assert_eq!(min_cost, 1);

    let zero_cost = calculate_token_cost_eqi(0, 0, 50_000, 150_000).unwrap();
    assert_eq!(zero_cost, 0);

    // Overflow guard
    let overflow = calculate_token_cost_eqi(u64::MAX, u64::MAX, u64::MAX, u64::MAX);
    assert_eq!(overflow, Err(AccountingError::Overflow));

    // Reject protocol fee > 300 bps and app fee > 1000 bps
    assert_eq!(
        compute_revenue_split(10_000, MAX_PROTOCOL_FEE_BPS + 1, 0),
        Err(AccountingError::ProtocolFeeTooHigh(301))
    );
    assert_eq!(
        compute_revenue_split(10_000, 250, MAX_APP_FEE_BPS + 1),
        Err(AccountingError::AppFeeTooHigh(1001))
    );

    // Strict invariant: provider + app + protocol == total for odd & large values
    let amounts = [0, 1, 7, 13, 999, 10_001, 123_456_789, u64::MAX / 1000];
    for &total in &amounts {
        for &proto_bps in &[0, 200, 250, 300] {
            for &app_bps in &[0, 1, 333, 500, 1000] {
                let split = compute_revenue_split(total, proto_bps, app_bps).unwrap();
                assert_eq!(
                    split.provider_share_eqi + split.app_share_eqi + split.protocol_share_eqi,
                    split.total_eqi,
                    "invariant failed for total={total}, proto={proto_bps}, app={app_bps}"
                );
            }
        }
    }
}

#[tokio::test]
async fn test_2_x402_challenge_without_balance_or_key() {
    let (rpc_addr, _) = spawn_mock_rpc_server().await;
    let cfg = test_config(format!("http://{rpc_addr}"));
    let db = Database::open_in_memory().unwrap();
    let (app, _) = build_test_app(cfg.clone(), db);

    let req = Request::builder()
        .method("POST")
        .uri("/v1/chat/completions")
        .header("content-type", "application/json")
        .body(Body::from(
            json!({
                "model": "llama3.2:3b",
                "messages": [{"role": "user", "content": "hi"}]
            })
            .to_string(),
        ))
        .unwrap();

    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::PAYMENT_REQUIRED);
    assert_eq!(
        resp.headers()
            .get(X402_HEADER_NAME)
            .and_then(|v| v.to_str().ok()),
        Some("v1")
    );

    let body_bytes = axum::body::to_bytes(resp.into_body(), 65536).await.unwrap();
    let body: Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(body["protocol"], "equinox-x402-v1");
    assert_eq!(body["chain_id"], 9333);
    assert_eq!(body["asset"], "tEQX");
    assert_eq!(body["deposit_address"], TEST_VAULT);
    assert_eq!(body["min_deposit_eqi"], 10_000_000);
    assert_eq!(body["protocol_fee_bps"], 250);
    assert_eq!(body["verify_endpoint"], "/v1/payments/verify");
}

#[tokio::test]
async fn test_3_deposit_verification_and_anti_replay() {
    let (rpc_addr, _) = spawn_mock_rpc_server().await;
    let cfg = test_config(format!("http://{rpc_addr}"));
    let db = Database::open_in_memory().unwrap();
    let (app, _) = build_test_app(cfg, db.clone());

    let verify_payload = json!({
        "txid": TEST_TXID,
        "vout": 0,
        "owner_address": TEST_APP_ADDR
    })
    .to_string();

    // First verification succeeds and issues eqx_test_ API key
    let req1 = Request::builder()
        .method("POST")
        .uri("/v1/payments/verify")
        .header("content-type", "application/json")
        .body(Body::from(verify_payload.clone()))
        .unwrap();
    let resp1 = app.clone().oneshot(req1).await.unwrap();
    assert_eq!(resp1.status(), StatusCode::OK);
    let body1: Value = serde_json::from_slice(
        &axum::body::to_bytes(resp1.into_body(), 65536).await.unwrap(),
    )
    .unwrap();
    assert_eq!(body1["verified"], true);
    assert_eq!(body1["credited_eqi"], 20_000_000);
    assert_eq!(body1["balance_eqi"], 20_000_000);
    let api_key = body1["api_key"].as_str().unwrap().to_string();
    assert!(api_key.starts_with("eqx_test_"));

    // Verify account lookup works via hashed key
    let acct = db.get_account_by_api_key(&api_key).unwrap().unwrap();
    assert_eq!(acct.balance_eqi, 20_000_000);

    // Replay of identical (chain_id, txid, vout) MUST be rejected with 409 Conflict
    let req2 = Request::builder()
        .method("POST")
        .uri("/v1/payments/verify")
        .header("content-type", "application/json")
        .body(Body::from(verify_payload))
        .unwrap();
    let resp2 = app.clone().oneshot(req2).await.unwrap();
    assert_eq!(resp2.status(), StatusCode::CONFLICT);

    // Balance remains unchanged (no double-credit)
    let acct_after = db.get_account_by_id(&acct.account_id).unwrap().unwrap();
    assert_eq!(acct_after.balance_eqi, 20_000_000);

    // Below min_deposit_eqi (vout 99 -> 500 eqi) rejected with 422
    let req_small = Request::builder()
        .method("POST")
        .uri("/v1/payments/verify")
        .header("content-type", "application/json")
        .body(Body::from(json!({"txid": TEST_TXID, "vout": 99}).to_string()))
        .unwrap();
    let resp_small = app.clone().oneshot(req_small).await.unwrap();
    assert_eq!(resp_small.status(), StatusCode::UNPROCESSABLE_ENTITY);

    // Wrong vault address (vout 88) rejected with 422
    let req_wrong_vault = Request::builder()
        .method("POST")
        .uri("/v1/payments/verify")
        .header("content-type", "application/json")
        .body(Body::from(json!({"txid": TEST_TXID, "vout": 88}).to_string()))
        .unwrap();
    let resp_wrong_vault = app.oneshot(req_wrong_vault).await.unwrap();
    assert_eq!(resp_wrong_vault.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn test_4_concurrent_preauth_and_upstream_error_refund() {
    let (rpc_addr, _) = spawn_mock_rpc_server().await;
    let provider_addr = spawn_mock_ai_provider(MockProviderBehavior {
        fail_with_500: false,
        omit_stream_usage: false,
        prompt_tokens: 100,
        completion_tokens: 50,
    })
    .await;

    let mut cfg = test_config(format!("http://{rpc_addr}"));
    cfg.default_max_tokens = 100;
    let db = Database::open_in_memory().unwrap();

    // Price: 1_000_000 eqi per 1M input & output => 1 eqi per token
    db.upsert_provider(&ProviderRecord {
        provider_id: "p1".to_string(),
        name: "Mock Provider".to_string(),
        base_url: format!("http://{provider_addr}"),
        payout_address: TEST_PROVIDER_ADDR.to_string(),
        bond_txid: TEST_TXID.to_string(),
        bond_eqi: 1_000_000_000,
        models_json: json!(["llama3.2:3b"]).to_string(),
        price_input_eqi_per_1m: 1_000_000,
        price_output_eqi_per_1m: 1_000_000,
        status: "active".to_string(),
        latency_ms: 5,
        last_checked_at: 0,
    })
    .unwrap();

    // Estimated reserve per call with max_tokens=100 + prompt(~25) is ~125 eqi.
    // Give account 300 eqi => at most 2 concurrent calls can reserve simultaneously!
    let api_key = "eqx_test_concurrent_key_0000000001";
    db.create_account(
        "acct_conc",
        &Database::hash_api_key(api_key),
        TEST_APP_ADDR,
        300,
    )
    .unwrap();

    let (app, _) = build_test_app(cfg.clone(), db.clone());
    let mut set = JoinSet::new();

    for _ in 0..10 {
        let app_clone = app.clone();
        set.spawn(async move {
            let req = Request::builder()
                .method("POST")
                .uri("/v1/chat/completions")
                .header("content-type", "application/json")
                .header("authorization", format!("Bearer {api_key}"))
                .body(Body::from(
                    json!({
                        "model": "llama3.2:3b",
                        "max_tokens": 100,
                        "messages": [{"role": "user", "content": "hi"}]
                    })
                    .to_string(),
                ))
                .unwrap();
            app_clone.oneshot(req).await.unwrap().status()
        });
    }

    let mut ok_count = 0usize;
    let mut pay_req_count = 0usize;
    while let Some(res) = set.join_next().await {
        match res.unwrap() {
            StatusCode::OK => ok_count += 1,
            StatusCode::PAYMENT_REQUIRED => pay_req_count += 1,
            other => panic!("unexpected status: {other}"),
        }
    }

    assert!(ok_count >= 1 && ok_count <= 2, "ok_count={ok_count}");
    assert_eq!(ok_count + pay_req_count, 10);

    let acct = db.get_account_by_id("acct_conc").unwrap().unwrap();
    assert_eq!(acct.reserved_eqi, 0);
    assert_eq!(acct.balance_eqi, 300 - (ok_count as u64 * 150));

    // Now test full refund on upstream 500 error
    let bad_provider_addr = spawn_mock_ai_provider(MockProviderBehavior {
        fail_with_500: true,
        omit_stream_usage: false,
        prompt_tokens: 0,
        completion_tokens: 0,
    })
    .await;

    let db_err = Database::open_in_memory().unwrap();
    db_err
        .upsert_provider(&ProviderRecord {
            provider_id: "p_bad".to_string(),
            name: "Failing Provider".to_string(),
            base_url: format!("http://{bad_provider_addr}"),
            payout_address: TEST_PROVIDER_ADDR.to_string(),
            bond_txid: TEST_TXID.to_string(),
            bond_eqi: 1_000_000_000,
            models_json: json!(["llama3.2:3b"]).to_string(),
            price_input_eqi_per_1m: 1_000_000,
            price_output_eqi_per_1m: 1_000_000,
            status: "active".to_string(),
            latency_ms: 5,
            last_checked_at: 0,
        })
        .unwrap();

    db_err
        .create_account(
            "acct_refund",
            &Database::hash_api_key("eqx_test_refund_key_000000000001"),
            TEST_APP_ADDR,
            5_000,
        )
        .unwrap();

    let (app_err, _) = build_test_app(cfg, db_err.clone());
    let req_fail = Request::builder()
        .method("POST")
        .uri("/v1/chat/completions")
        .header("content-type", "application/json")
        .header(
            "authorization",
            "Bearer eqx_test_refund_key_000000000001",
        )
        .body(Body::from(
            json!({
                "model": "llama3.2:3b",
                "max_tokens": 100,
                "messages": [{"role": "user", "content": "hi"}]
            })
            .to_string(),
        ))
        .unwrap();

    let resp_fail = app_err.oneshot(req_fail).await.unwrap();
    assert_eq!(resp_fail.status(), StatusCode::BAD_GATEWAY);

    let acct_refund = db_err.get_account_by_id("acct_refund").unwrap().unwrap();
    assert_eq!(acct_refund.reserved_eqi, 0);
    assert_eq!(acct_refund.balance_eqi, 5_000);
}

#[tokio::test]
async fn test_5_e2e_non_streaming_and_sse_streaming_with_reseller_split() {
    let (rpc_addr, _) = spawn_mock_rpc_server().await;
    let provider_addr = spawn_mock_ai_provider(MockProviderBehavior {
        fail_with_500: false,
        omit_stream_usage: false,
        prompt_tokens: 1_000,
        completion_tokens: 2_000,
    })
    .await;

    let cfg = test_config(format!("http://{rpc_addr}"));
    let db = Database::open_in_memory().unwrap();

    // 1_000_000 eqi per 1M tokens -> 1000 input + 2000 output = 3000 eqi per call
    db.upsert_provider(&ProviderRecord {
        provider_id: "p_e2e".to_string(),
        name: "E2E Provider".to_string(),
        base_url: format!("http://{provider_addr}"),
        payout_address: TEST_PROVIDER_ADDR.to_string(),
        bond_txid: TEST_TXID.to_string(),
        bond_eqi: 1_000_000_000,
        models_json: json!(["llama3.2:3b"]).to_string(),
        price_input_eqi_per_1m: 1_000_000,
        price_output_eqi_per_1m: 1_000_000,
        status: "active".to_string(),
        latency_ms: 10,
        last_checked_at: 0,
    })
    .unwrap();

    let api_key = "eqx_test_e2e_key_000000000000001";
    db.create_account(
        "acct_e2e",
        &Database::hash_api_key(api_key),
        TEST_APP_ADDR,
        50_000,
    )
    .unwrap();

    let (app, _) = build_test_app(cfg, db.clone());

    // Reject app_fee_bps > 1000
    let bad_fee_req = Request::builder()
        .method("POST")
        .uri("/v1/chat/completions")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {api_key}"))
        .header("x-equinox-app-address", TEST_APP_ADDR)
        .header("x-equinox-app-fee-bps", "1001")
        .body(Body::from(
            json!({
                "model": "llama3.2:3b",
                "messages": [{"role": "user", "content": "hi"}]
            })
            .to_string(),
        ))
        .unwrap();
    assert_eq!(
        app.clone().oneshot(bad_fee_req).await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );

    // 1) Non-streaming call with 5% reseller fee (500 bps) + 2.5% protocol fee (250 bps)
    let req_non_stream = Request::builder()
        .method("POST")
        .uri("/v1/chat/completions")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {api_key}"))
        .header("x-equinox-app-address", TEST_APP_ADDR)
        .header("x-equinox-app-fee-bps", "500")
        .body(Body::from(
            json!({
                "model": "llama3.2:3b",
                "max_tokens": 2500,
                "stream": false,
                "messages": [{"role": "user", "content": "Hello Equinox"}]
            })
            .to_string(),
        ))
        .unwrap();

    let resp1 = app.clone().oneshot(req_non_stream).await.unwrap();
    assert_eq!(resp1.status(), StatusCode::OK);
    let body1: Value = serde_json::from_slice(
        &axum::body::to_bytes(resp1.into_body(), 65536).await.unwrap(),
    )
    .unwrap();
    assert_eq!(body1["choices"][0]["message"]["content"], "Equinox AI response");

    // 2) SSE streaming call with same reseller headers
    let req_stream = Request::builder()
        .method("POST")
        .uri("/v1/chat/completions")
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {api_key}"))
        .header("x-equinox-app-address", TEST_APP_ADDR)
        .header("x-equinox-app-fee-bps", "500")
        .body(Body::from(
            json!({
                "model": "llama3.2:3b",
                "max_tokens": 2500,
                "stream": true,
                "messages": [{"role": "user", "content": "Stream test"}]
            })
            .to_string(),
        ))
        .unwrap();

    let resp2 = app.clone().oneshot(req_stream).await.unwrap();
    assert_eq!(resp2.status(), StatusCode::OK);
    assert!(resp2
        .headers()
        .get("content-type")
        .unwrap()
        .to_str()
        .unwrap()
        .starts_with("text/event-stream"));
    let sse_bytes = axum::body::to_bytes(resp2.into_body(), 65536).await.unwrap();
    let sse_text = String::from_utf8(sse_bytes.to_vec()).unwrap();
    assert!(sse_text.contains("Hello "));
    assert!(sse_text.contains("Equinox!"));
    assert!(sse_text.contains("[DONE]"));

    // Verify ledger entries & 3-way split (each call = 3000 eqi: proto=75, app=150, provider=2775)
    let ledger = db.list_usage_by_account("acct_e2e").unwrap();
    assert_eq!(ledger.len(), 2);
    for entry in &ledger {
        assert_eq!(entry.total_cost_eqi, 3_000);
        assert_eq!(entry.protocol_share_eqi, 75);
        assert_eq!(entry.app_share_eqi, 150);
        assert_eq!(entry.provider_share_eqi, 2_775);
        assert_eq!(
            entry.provider_share_eqi + entry.app_share_eqi + entry.protocol_share_eqi,
            entry.total_cost_eqi
        );
    }

    // Verify pending payout balances (2 calls)
    let payouts = db.list_payout_balances(None).unwrap();
    let prov = payouts
        .iter()
        .find(|p| p.payout_address == TEST_PROVIDER_ADDR)
        .unwrap();
    let app_p = payouts
        .iter()
        .find(|p| p.payout_address == TEST_APP_ADDR)
        .unwrap();
    let treas = payouts
        .iter()
        .find(|p| p.payout_address == TEST_TREASURY)
        .unwrap();
    assert_eq!(prov.pending_eqi, 5_550);
    assert_eq!(app_p.pending_eqi, 300);
    assert_eq!(treas.pending_eqi, 150);

    // Verify balance endpoint
    let bal_req = Request::builder()
        .method("GET")
        .uri("/v1/account/balance")
        .header("authorization", format!("Bearer {api_key}"))
        .body(Body::empty())
        .unwrap();
    let bal_resp = app.clone().oneshot(bal_req).await.unwrap();
    assert_eq!(bal_resp.status(), StatusCode::OK);
    let bal_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(bal_resp.into_body(), 65536).await.unwrap(),
    )
    .unwrap();
    assert_eq!(bal_json["balance_eqi"], 50_000 - 6_000);
    assert_eq!(bal_json["reserved_eqi"], 0);

    // Verify /v1/models and /health
    let models_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/v1/models")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(models_resp.status(), StatusCode::OK);
    let models_json: Value = serde_json::from_slice(
        &axum::body::to_bytes(models_resp.into_body(), 65536)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(models_json["data"][0]["id"], "llama3.2:3b");

    let health_resp = app
        .oneshot(
            Request::builder()
                .uri("/health")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(health_resp.status(), StatusCode::OK);
}

#[tokio::test]
async fn test_6_dust_limit_guard_and_batch_settlement() {
    let (rpc_addr, submitted_batches) = spawn_mock_rpc_server().await;
    let mut cfg = test_config(format!("http://{rpc_addr}"));
    cfg.min_payout_eqi = 1_000_000;
    cfg.settlement_dry_run = false;

    // Validate config dust guard: min_payout_eqi <= MIN_UTXO_DUST_EQI must fail
    let mut bad_cfg = cfg.clone();
    bad_cfg.min_payout_eqi = MIN_UTXO_DUST_EQI;
    assert!(bad_cfg.validate().is_err());

    let db = Database::open_in_memory().unwrap();
    let chain = JsonRpcChainClient::new(&cfg.equinox_rpc_url, None, Duration::from_secs(5)).unwrap();

    // Below MIN_PAYOUT_EQI (500_000 < 1_000_000) -> MUST NOT trigger settlement batch
    db.add_pending_payout_for_test(TEST_PROVIDER_ADDR, "provider", 500_000)
        .unwrap();
    let res1 = run_settlement_cycle(&db, &cfg, &chain).await.unwrap();
    assert!(res1.is_none());
    assert_eq!(submitted_batches.load(Ordering::SeqCst), 0);

    // Push above MIN_PAYOUT_EQI (500_000 + 750_000 = 1_250_000 >= 1_000_000)
    db.add_pending_payout_for_test(TEST_PROVIDER_ADDR, "provider", 750_000)
        .unwrap();
    // Keep another address below MIN_PAYOUT_EQI (200_000) to confirm selective batching
    db.add_pending_payout_for_test(TEST_APP_ADDR, "app", 200_000)
        .unwrap();

    let res2 = run_settlement_cycle(&db, &cfg, &chain)
        .await
        .unwrap()
        .expect("expected settlement batch");
    assert_eq!(res2.status, "submitted");
    assert_eq!(res2.total_eqi, 1_250_000);
    assert_eq!(res2.recipient_count, 1);
    assert!(res2.txid.is_some());
    assert_eq!(submitted_batches.load(Ordering::SeqCst), 1);

    let payouts = db.list_payout_balances(None).unwrap();
    let prov = payouts
        .iter()
        .find(|p| p.payout_address == TEST_PROVIDER_ADDR)
        .unwrap();
    let app_p = payouts
        .iter()
        .find(|p| p.payout_address == TEST_APP_ADDR)
        .unwrap();
    assert_eq!(prov.pending_eqi, 0);
    assert_eq!(prov.total_settled_eqi, 1_250_000);
    assert_eq!(app_p.pending_eqi, 200_000);
    assert_eq!(app_p.total_settled_eqi, 0);
}

#[tokio::test]
async fn test_7_ssrf_guard_body_limit_and_rate_limit() {
    // SSRF checks
    let hosts: Vec<String> = vec![];
    assert!(validate_provider_url("http://169.254.169.254/latest/meta-data", false, &hosts).is_err());
    assert!(validate_provider_url("http://169.254.169.254/latest/meta-data", true, &hosts).is_err());
    assert!(validate_provider_url("http://metadata.google.internal/computeMetadata", true, &hosts).is_err());
    assert!(validate_provider_url("http://10.0.0.5:11434", false, &hosts).is_err());
    assert!(validate_provider_url("http://192.168.1.10:8000", false, &hosts).is_err());
    assert!(validate_provider_url("http://127.0.0.1:11434", false, &hosts).is_err());
    assert!(validate_provider_url("http://127.0.0.1:11434", true, &hosts).is_ok());
    assert!(validate_provider_url("https://inference.equinox.example/v1", false, &hosts).is_ok());

    let (rpc_addr, _) = spawn_mock_rpc_server().await;
    let mut cfg = test_config(format!("http://{rpc_addr}"));
    cfg.max_body_bytes = 128;
    cfg.rate_limit_rpm = 2;

    let db = Database::open_in_memory().unwrap();
    let (app, _) = build_test_app(cfg, db);

    // Oversized body -> 413 Payload Too Large
    let big_body = "x".repeat(512);
    let req_big = Request::builder()
        .method("POST")
        .uri("/v1/payments/verify")
        .header("content-type", "application/json")
        .body(Body::from(big_body))
        .unwrap();
    let resp_big = app.clone().oneshot(req_big).await.unwrap();
    assert_eq!(resp_big.status(), StatusCode::PAYLOAD_TOO_LARGE);

    // Rate limit (rpm=2): 2nd passes, 3rd -> 429
    let req_ok = Request::builder()
        .method("GET")
        .uri("/health")
        .body(Body::empty())
        .unwrap();
    assert_eq!(app.clone().oneshot(req_ok).await.unwrap().status(), StatusCode::OK);

    let req_429 = Request::builder()
        .method("GET")
        .uri("/health")
        .body(Body::empty())
        .unwrap();
    assert_eq!(
        app.oneshot(req_429).await.unwrap().status(),
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn test_8_streaming_usage_fallback_failover_and_inline_x402_payment() {
    let (rpc_addr, _) = spawn_mock_rpc_server().await;
    let failing_provider_addr = spawn_mock_ai_provider(MockProviderBehavior {
        fail_with_500: true,
        omit_stream_usage: true,
        prompt_tokens: 0,
        completion_tokens: 0,
    })
    .await;
    let fallback_provider_addr = spawn_mock_ai_provider(MockProviderBehavior {
        fail_with_500: false,
        omit_stream_usage: true,
        prompt_tokens: 0,
        completion_tokens: 0,
    })
    .await;

    let cfg = test_config(format!("http://{rpc_addr}"));
    let db = Database::open_in_memory().unwrap();

    // Cheaper provider fails with 500; second provider succeeds and omits usage in SSE
    db.upsert_provider(&ProviderRecord {
        provider_id: "p_fail".to_string(),
        name: "Failing Cheap Provider".to_string(),
        base_url: format!("http://{failing_provider_addr}"),
        payout_address: TEST_PROVIDER_ADDR.to_string(),
        bond_txid: TEST_TXID.to_string(),
        bond_eqi: 1_000_000_000,
        models_json: json!(["llama3.2:3b"]).to_string(),
        price_input_eqi_per_1m: 100_000,
        price_output_eqi_per_1m: 100_000,
        status: "active".to_string(),
        latency_ms: 1,
        last_checked_at: 0,
    })
    .unwrap();

    db.upsert_provider(&ProviderRecord {
        provider_id: "p_good".to_string(),
        name: "Healthy Fallback Provider".to_string(),
        base_url: format!("http://{fallback_provider_addr}"),
        payout_address: TEST_PROVIDER_ADDR.to_string(),
        bond_txid: TEST_TXID.to_string(),
        bond_eqi: 1_000_000_000,
        models_json: json!(["llama3.2:3b"]).to_string(),
        price_input_eqi_per_1m: 500_000,
        price_output_eqi_per_1m: 500_000,
        status: "active".to_string(),
        latency_ms: 10,
        last_checked_at: 0,
    })
    .unwrap();

    let (app, _) = build_test_app(cfg, db.clone());

    // Call /v1/chat/completions with NO Authorization header, paying inline via X-Equinox-Payment
    let req = Request::builder()
        .method("POST")
        .uri("/v1/chat/completions")
        .header("content-type", "application/json")
        .header(
            "x-equinox-payment",
            json!({"txid": TEST_TXID, "vout": 5, "owner_address": TEST_APP_ADDR}).to_string(),
        )
        .body(Body::from(
            json!({
                "model": "llama3.2:3b",
                "stream": true,
                "max_tokens": 50,
                "messages": [{"role": "user", "content": "Hello failover stream"}]
            })
            .to_string(),
        ))
        .unwrap();

    let resp = app.oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let issued_key = resp
        .headers()
        .get("x-equinox-api-key")
        .and_then(|v| v.to_str().ok())
        .expect("expected issued api key header")
        .to_string();
    assert!(issued_key.starts_with("eqx_test_"));

    let sse_bytes = axum::body::to_bytes(resp.into_body(), 65536).await.unwrap();
    let sse_text = String::from_utf8(sse_bytes.to_vec()).unwrap();
    assert!(sse_text.contains("Equinox!"));

    // Verify fallback token estimation charged > 0 on p_good and released reserved_eqi
    let acct = db.get_account_by_api_key(&issued_key).unwrap().unwrap();
    assert_eq!(acct.reserved_eqi, 0);
    assert!(acct.balance_eqi < 20_000_000);
    let ledger = db.list_usage_by_account(&acct.account_id).unwrap();
    assert_eq!(ledger.len(), 1);
    assert_eq!(ledger[0].provider_id, "p_good");
    assert!(ledger[0].total_cost_eqi > 0);
}
