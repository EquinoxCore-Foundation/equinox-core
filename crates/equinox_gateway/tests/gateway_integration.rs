use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use axum::extract::State;
use axum::routing::post;
use axum::{Json, Router};
use ed25519_dalek::SigningKey;
use futures::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::net::TcpListener;
use tokio::sync::RwLock;
use tokio_tungstenite::tungstenite::Message as WsMsg;

use equinox_gateway::bridge::{
    chain_bridge_profile, sign_attestation_ed25519, sign_intent_ed25519,
};
use equinox_gateway::chains::ChainId;
use equinox_gateway::config::{ChainPoolConfig, GatewayConfig, UpstreamNodeConfig};
use equinox_gateway::server::{build_router, spawn_background_engines, GatewayState};

#[derive(Clone)]
struct MockNodeState {
    height: Arc<AtomicU64>,
    tip_hash: Arc<RwLock<String>>,
    balances: Arc<RwLock<HashMap<String, (String, String)>>>,
    write_calls: Arc<AtomicUsize>,
    read_calls: Arc<AtomicUsize>,
}

impl MockNodeState {
    fn new(height: u64, tip_hash: &str) -> Self {
        Self {
            height: Arc::new(AtomicU64::new(height)),
            tip_hash: Arc::new(RwLock::new(tip_hash.to_string())),
            balances: Arc::new(RwLock::new(HashMap::new())),
            write_calls: Arc::new(AtomicUsize::new(0)),
            read_calls: Arc::new(AtomicUsize::new(0)),
        }
    }
}

async fn spawn_mock_node(state: MockNodeState) -> String {
    let app = Router::new()
        .route("/", post(handle_mock_rpc))
        .with_state(state);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{}", addr)
}

async fn handle_mock_rpc(
    State(st): State<MockNodeState>,
    Json(req): Json<Value>,
) -> Json<Value> {
    let id = req.get("id").cloned().unwrap_or(json!(1));
    let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or_else(|| json!([]));
    let h = st.height.load(Ordering::Relaxed);
    let tip_hash = st.tip_hash.read().await.clone();

    match method {
        "eqx_getChainInfo" => {
            st.read_calls.fetch_add(1, Ordering::Relaxed);
            Json(json!({
                "jsonrpc": "2.0",
                "result": {
                    "height": h,
                    "tip_height": h,
                    "tip_hash": tip_hash,
                    "chain_id": 9333
                },
                "id": id
            }))
        }
        "getblockcount" => {
            st.read_calls.fetch_add(1, Ordering::Relaxed);
            Json(json!({ "jsonrpc": "2.0", "result": h, "id": id }))
        }
        "getblockhash" => {
            st.read_calls.fetch_add(1, Ordering::Relaxed);
            Json(json!({ "jsonrpc": "2.0", "result": tip_hash, "id": id }))
        }
        "eqx_getBalance" => {
            st.read_calls.fetch_add(1, Ordering::Relaxed);
            let addr = params.get(0).and_then(|v| v.as_str()).unwrap_or("");
            let map = st.balances.read().await;
            let (conf, unconf) = map
                .get(addr)
                .cloned()
                .unwrap_or_else(|| ("0".to_string(), "0".to_string()));
            Json(json!({
                "jsonrpc": "2.0",
                "result": {
                    "address": addr,
                    "balance_atomic": conf,
                    "unconfirmed_incoming": unconf
                },
                "id": id
            }))
        }
        "eqx_sendRawTransaction" | "sendrawtransaction" | "eqx_executeSwap" | "eqx_faucet" => {
            st.write_calls.fetch_add(1, Ordering::Relaxed);
            let raw = params.to_string();
            let txid = format!("0x{}", blake3::hash(raw.as_bytes()).to_hex());
            Json(json!({ "jsonrpc": "2.0", "result": txid, "id": id }))
        }
        _ => Json(json!({ "jsonrpc": "2.0", "result": { "ok": true }, "id": id })),
    }
}

async fn spawn_gateway(mut cfg: GatewayConfig) -> (SocketAddr, Arc<GatewayState>) {
    cfg.host = "127.0.0.1".to_string();
    cfg.port = 0;
    let state = GatewayState::build(cfg).unwrap();
    spawn_background_engines(Arc::clone(&state)).await;
    let app = build_router(Arc::clone(&state));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    (addr, state)
}

fn eqx_pool(nodes: Vec<UpstreamNodeConfig>, quorum: usize) -> ChainPoolConfig {
    ChainPoolConfig {
        quorum_threshold: quorum,
        request_timeout_ms: 1_500,
        circuit_breaker_failures: 3,
        circuit_cooldown_ms: 15_000,
        quarantine_cooldown_ms: 15_000,
        nodes,
    }
}

// (ক) নোড ডাউনে অটো-ফেইলওভার + Circuit Breaker
#[tokio::test]
async fn test_a_node_down_auto_failover_and_circuit_breaker() {
    let n2 = MockNodeState::new(1500, "0xhash1500");
    n2.balances.write().await.insert(
        "Ebt19oYiFwJM8DeP1H5eGNNVskFpYs7Fmx".to_string(),
        ("500000000".to_string(), "0".to_string()),
    );
    let n3 = MockNodeState::new(1500, "0xhash1500");
    n3.balances.write().await.insert(
        "Ebt19oYiFwJM8DeP1H5eGNNVskFpYs7Fmx".to_string(),
        ("500000000".to_string(), "0".to_string()),
    );

    let url2 = spawn_mock_node(n2).await;
    let url3 = spawn_mock_node(n3).await;

    // Bind & immediately drop a listener to guarantee a closed dead port for node 1
    let dead_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead_url = format!("http://{}", dead_listener.local_addr().unwrap());
    drop(dead_listener);

    let mut cfg = GatewayConfig::default();
    cfg.probe_interval_ms = 60_000;
    cfg.chains.insert(
        ChainId::Equinox,
        eqx_pool(
            vec![
                UpstreamNodeConfig { id: "dead-1".into(), url: dead_url, weight: 1, auth_bearer: None },
                UpstreamNodeConfig { id: "live-2".into(), url: url2, weight: 1, auth_bearer: None },
                UpstreamNodeConfig { id: "live-3".into(), url: url3, weight: 1, auth_bearer: None },
            ],
            2,
        ),
    );

    let (addr, _state) = spawn_gateway(cfg).await;
    let client = reqwest::Client::new();

    // 3 calls so dead-1 accumulates 3 consecutive failures -> Circuit Breaker Open, while 2-of-3 live quorum succeeds!
    for i in 0..3 {
        let resp: Value = client
            .post(format!("http://{addr}/rpc"))
            .json(&json!({
                "jsonrpc": "2.0",
                "method": "eqx_getBalance",
                "params": ["Ebt19oYiFwJM8DeP1H5eGNNVskFpYs7Fmx"],
                "id": i + 1
            }))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(resp["result"]["balance_atomic"], "500000000");
        // First request hits upstream; subsequent requests hit 1s cache unless expired.
        tokio::time::sleep(Duration::from_millis(1050)).await;
    }

    let health: Value = client
        .get(format!("http://{addr}/health"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let eqx = health["quorum"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["chain"] == "equinox")
        .unwrap();
    let dead_node = eqx["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "dead-1")
        .unwrap();
    assert_eq!(dead_node["circuit_state"], "open");
}

// (খ) ফর্কড/ল্যাগিং নোড Quorum Quarantine
#[tokio::test]
async fn test_b_forked_and_lagging_node_quorum_quarantine() {
    let honest1 = MockNodeState::new(2000, "0xcanonical_tip_2000");
    honest1.balances.write().await.insert(
        "Ebt19oYiFwJM8DeP1H5eGNNVskFpYs7Fmx".to_string(),
        ("1000".to_string(), "0".to_string()),
    );
    let honest2 = MockNodeState::new(2000, "0xcanonical_tip_2000");
    honest2.balances.write().await.insert(
        "Ebt19oYiFwJM8DeP1H5eGNNVskFpYs7Fmx".to_string(),
        ("1000".to_string(), "0".to_string()),
    );
    // Forked node has same height but wrong tip hash + poisoned balance!
    let forked = MockNodeState::new(2000, "0xforked_evil_tip");
    forked.balances.write().await.insert(
        "Ebt19oYiFwJM8DeP1H5eGNNVskFpYs7Fmx".to_string(),
        ("999999999".to_string(), "0".to_string()),
    );
    let forked_reads = Arc::clone(&forked.read_calls);

    let u1 = spawn_mock_node(honest1).await;
    let u2 = spawn_mock_node(honest2).await;
    let u3 = spawn_mock_node(forked).await;

    let mut cfg = GatewayConfig::default();
    cfg.probe_interval_ms = 60_000;
    cfg.chains.insert(
        ChainId::Equinox,
        eqx_pool(
            vec![
                UpstreamNodeConfig { id: "honest-1".into(), url: u1, weight: 1, auth_bearer: None },
                UpstreamNodeConfig { id: "honest-2".into(), url: u2, weight: 1, auth_bearer: None },
                UpstreamNodeConfig { id: "forked-3".into(), url: u3, weight: 1, auth_bearer: None },
            ],
            2,
        ),
    );

    let (addr, state) = spawn_gateway(cfg).await;
    let _ = state.quorum.probe_all_chains().await;
    let reads_before = forked_reads.load(Ordering::Relaxed);

    let client = reqwest::Client::new();
    let resp: Value = client
        .post(format!("http://{addr}/rpc"))
        .json(&json!({
            "jsonrpc": "2.0",
            "method": "eqx_getBalance",
            "params": ["Ebt19oYiFwJM8DeP1H5eGNNVskFpYs7Fmx"],
            "id": 1
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    assert_eq!(resp["result"]["balance_atomic"], "1000");
    assert_eq!(resp["quorum"]["quorum_met"], true);
    // Quarantined forked-3 must NOT be queried on subsequent read!
    assert_eq!(forked_reads.load(Ordering::Relaxed), reads_before);

    let health: Value = client
        .get(format!("http://{addr}/health"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let eqx = health["quorum"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["chain"] == "equinox")
        .unwrap();
    assert_eq!(eqx["quarantined_nodes"], 1);
    let forked_snap = eqx["nodes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["id"] == "forked-3")
        .unwrap();
    assert_eq!(forked_snap["quarantined"], true);
}

// (গ) Write ফ্যান-আউট
#[tokio::test]
async fn test_c_write_rpc_primary_sealer_and_async_fanout() {
    let primary = MockNodeState::new(100, "0x100");
    let replica1 = MockNodeState::new(100, "0x100");
    let replica2 = MockNodeState::new(100, "0x100");

    let p_writes = Arc::clone(&primary.write_calls);
    let r1_writes = Arc::clone(&replica1.write_calls);
    let r2_writes = Arc::clone(&replica2.write_calls);

    let u_p = spawn_mock_node(primary).await;
    let u_r1 = spawn_mock_node(replica1).await;
    let u_r2 = spawn_mock_node(replica2).await;

    let mut cfg = GatewayConfig::default();
    cfg.primary_sealer_url = Some(u_p.clone());
    cfg.probe_interval_ms = 60_000;
    cfg.chains.insert(
        ChainId::Equinox,
        eqx_pool(
            vec![
                UpstreamNodeConfig { id: "replica-1".into(), url: u_r1, weight: 1, auth_bearer: None },
                UpstreamNodeConfig { id: "sealer-primary".into(), url: u_p, weight: 2, auth_bearer: None },
                UpstreamNodeConfig { id: "replica-2".into(), url: u_r2, weight: 1, auth_bearer: None },
            ],
            2,
        ),
    );

    let (addr, _state) = spawn_gateway(cfg).await;
    let client = reqwest::Client::new();
    let resp: Value = client
        .post(format!("http://{addr}/rpc"))
        .json(&json!({
            "jsonrpc": "2.0",
            "method": "eqx_sendRawTransaction",
            "params": ["0xdeadbeef01020304"],
            "id": 99
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    assert_eq!(resp["relay"]["primary_node"], "sealer-primary");
    assert_eq!(resp["relay"]["fanout_targets"], 2);
    assert_eq!(p_writes.load(Ordering::Relaxed), 1);

    // Give background async fan-out a moment to complete
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(r1_writes.load(Ordering::Relaxed), 1);
    assert_eq!(r2_writes.load(Ordering::Relaxed), 1);
}

// (ঘ) WebSocket subscribe_address-এ তাৎক্ষণিক mempool_tx ও balance_updated পুশ পাওয়া
#[tokio::test]
async fn test_d_ws_subscribe_address_mempool_tx_and_balance_updated_push() {
    let node1 = MockNodeState::new(3000, "0x3000");
    let node2 = MockNodeState::new(3000, "0x3000");
    let bal1 = Arc::clone(&node1.balances);
    let bal2 = Arc::clone(&node2.balances);

    let target_addr = "teqx111111111111111111111111111111";
    bal1.write()
        .await
        .insert(target_addr.to_string(), ("100".to_string(), "0".to_string()));
    bal2.write()
        .await
        .insert(target_addr.to_string(), ("100".to_string(), "0".to_string()));

    let u1 = spawn_mock_node(node1).await;
    let u2 = spawn_mock_node(node2).await;

    let mut cfg = GatewayConfig::default();
    cfg.primary_sealer_url = Some(u1.clone());
    cfg.ws_push_interval_ms = 150;
    cfg.balance_cache_ttl_ms = 100;
    cfg.probe_interval_ms = 60_000;
    cfg.chains.insert(
        ChainId::Equinox,
        eqx_pool(
            vec![
                UpstreamNodeConfig { id: "ws-n1".into(), url: u1, weight: 1, auth_bearer: None },
                UpstreamNodeConfig { id: "ws-n2".into(), url: u2, weight: 1, auth_bearer: None },
            ],
            2,
        ),
    );

    let (addr, _state) = spawn_gateway(cfg).await;

    let (mut ws_stream, _) = tokio_tungstenite::connect_async(format!("ws://{addr}/ws"))
        .await
        .expect("WS should connect");

    // Read welcome frame
    let welcome_txt = ws_stream.next().await.unwrap().unwrap().into_text().unwrap();
    assert!(welcome_txt.contains("connected"));

    // Subscribe to address + test ping
    ws_stream
        .send(WsMsg::Text(
            json!({"op": "subscribe_address", "address": target_addr})
                .to_string()
                .into(),
        ))
        .await
        .unwrap();
    let sub_ack = ws_stream.next().await.unwrap().unwrap().into_text().unwrap();
    assert!(sub_ack.contains("subscribed"));

    ws_stream
        .send(WsMsg::Text(json!({"op": "ping"}).to_string().into()))
        .await
        .unwrap();
    let pong_msg = ws_stream.next().await.unwrap().unwrap().into_text().unwrap();
    assert!(pong_msg.contains("pong"));

    // Broadcast a tx via HTTP RPC -> instant `mempool_tx` push!
    let client = reqwest::Client::new();
    let _ = client
        .post(format!("http://{addr}/rpc"))
        .json(&json!({
            "jsonrpc": "2.0",
            "method": "eqx_sendRawTransaction",
            "params": { "raw_tx": "0xaa", "to": target_addr, "amount": "250" },
            "id": 1
        }))
        .send()
        .await
        .unwrap();

    // Update upstream balances -> 1s delta checker pushes `balance_updated`!
    bal1.write()
        .await
        .insert(target_addr.to_string(), ("350".to_string(), "0".to_string()));
    bal2.write()
        .await
        .insert(target_addr.to_string(), ("350".to_string(), "0".to_string()));

    let mut saw_mempool = false;
    let mut saw_balance = false;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(4);
    while tokio::time::Instant::now() < deadline && !(saw_mempool && saw_balance) {
        if let Ok(Some(Ok(WsMsg::Text(txt)))) =
            tokio::time::timeout(Duration::from_millis(800), ws_stream.next()).await
        {
            let v: Value = serde_json::from_str(&txt).unwrap_or_default();
            if v["event"] == "mempool_tx" && v["address"] == target_addr {
                saw_mempool = true;
            }
            if v["event"] == "balance_updated"
                && v["address"] == target_addr
                && v["confirmed"] == "350"
            {
                saw_balance = true;
            }
        }
    }

    assert!(saw_mempool, "expected instant mempool_tx WebSocket push");
    assert!(saw_balance, "expected 1s delta balance_updated WebSocket push");
}

// (ঙ) Bridge Quorum ভেরিফিকেশন, রিপ্লে ব্লক ও Outflow Circuit Breaker PAUSE
#[tokio::test]
async fn test_e_bridge_ed25519_quorum_replay_and_circuit_breaker_pause() {
    let v1 = SigningKey::from_bytes(&[1u8; 32]);
    let v2 = SigningKey::from_bytes(&[2u8; 32]);
    let v3 = SigningKey::from_bytes(&[3u8; 32]);
    let user_sk = SigningKey::from_bytes(&[9u8; 32]);

    let mut cfg = GatewayConfig::default();
    cfg.demo_mode = true;
    cfg.probe_interval_ms = 60_000;
    cfg.bridge.required_validator_quorum = 2;
    cfg.bridge.require_user_signature = true;
    cfg.bridge.validator_pubkeys_hex = vec![
        hex::encode(v1.verifying_key().to_bytes()),
        hex::encode(v2.verifying_key().to_bytes()),
        hex::encode(v3.verifying_key().to_bytes()),
    ];
    cfg.bridge.hourly_outflow_limit_atomic = 5_000_000_000; // 50 EQX hourly cap

    let (addr, _state) = spawn_gateway(cfg).await;
    let client = reqwest::Client::new();

    // 1. Quote
    let quote: Value = client
        .post(format!("http://{addr}/bridge/quote"))
        .json(&json!({
            "source_chain": "equinox",
            "dest_chain": "arbitrum",
            "amount_atomic": "1000000000"
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(quote["source_adapter"], "L1 UTXO");
    assert_eq!(quote["dest_adapter"], "L2 Rollup/Intent Fast-Exit");

    // 2. Signed Bridge Intent
    let src_id = chain_bridge_profile(ChainId::Equinox).chain_numeric_id;
    let dst_id = chain_bridge_profile(ChainId::Arbitrum).chain_numeric_id;
    let expiry = (std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs())
        + 600;
    let src_addr = "Ebt19oYiFwJM8DeP1H5eGNNVskFpYs7Fmx";
    let dst_addr = "0x3f5CE5FBFe3E9af3971dD833D26bA9b5C936f0bE";
    let user_sig = sign_intent_ed25519(&user_sk, src_id, dst_id, 42, expiry, src_addr, dst_addr, 1_000_000_000);

    let intent_resp = client
        .post(format!("http://{addr}/bridge/intent"))
        .json(&json!({
            "source_chain": "equinox",
            "dest_chain": "arbitrum",
            "source_address": src_addr,
            "dest_address": dst_addr,
            "amount_atomic": "1000000000",
            "nonce": 42,
            "expiry_secs": expiry,
            "user_pubkey_hex": hex::encode(user_sk.verifying_key().to_bytes()),
            "user_signature_hex": user_sig
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(intent_resp.status(), reqwest::StatusCode::CREATED);
    let intent: Value = intent_resp.json().await.unwrap();
    let intent_id = intent["intent_id"].as_str().unwrap().to_string();
    let commitment = intent["commitment_digest"].as_str().unwrap().to_string();
    assert_eq!(intent["user_signature_verified"], true);

    // 3. Cross-Chain Replay Check on same (source_chain_id, dest_chain_id, nonce=42)
    let replay_resp = client
        .post(format!("http://{addr}/bridge/intent"))
        .json(&json!({
            "source_chain": "equinox",
            "dest_chain": "arbitrum",
            "source_address": src_addr,
            "dest_address": dst_addr,
            "amount_atomic": "1000000000",
            "nonce": 42,
            "expiry_secs": expiry,
            "user_pubkey_hex": hex::encode(user_sk.verifying_key().to_bytes()),
            "user_signature_hex": user_sig
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(replay_resp.status(), reqwest::StatusCode::BAD_REQUEST);

    // 4. 2-of-3 Ed25519 Quorum Attestation & Settlement
    let tx_hash = format!("0x{}", "cd".repeat(32));
    let s1 = sign_attestation_ed25519(&v1, &intent_id, &commitment, &tx_hash, 10);
    let s2 = sign_attestation_ed25519(&v2, &intent_id, &commitment, &tx_hash, 10);

    let attest_resp = client
        .post(format!("http://{addr}/bridge/attest"))
        .json(&json!({
            "intent_id": intent_id,
            "source_tx_hash": tx_hash,
            "confirmations": 10,
            "attestations": [
                { "validator_pubkey_hex": hex::encode(v1.verifying_key().to_bytes()), "signature_hex": s1 },
                { "validator_pubkey_hex": hex::encode(v2.verifying_key().to_bytes()), "signature_hex": s2 }
            ]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(attest_resp.status(), reqwest::StatusCode::OK);
    let settled: Value = attest_resp.json().await.unwrap();
    assert_eq!(settled["status"], "SETTLED");

    // 5. Status check
    let status_val: Value = client
        .get(format!("http://{addr}/bridge/status/{intent_id}"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(status_val["intent"]["status"], "SETTLED");
    assert_eq!(status_val["bridge_security"]["paused"], false);

    // 6. Accounting Invariant mismatch / Outflow breach triggers automatic Circuit Breaker PAUSE!
    let sig_evil = sign_intent_ed25519(&user_sk, src_id, dst_id, 43, expiry, src_addr, dst_addr, 1_000_000_000);
    let intent2: Value = client
        .post(format!("http://{addr}/bridge/intent"))
        .json(&json!({
            "source_chain": "equinox",
            "dest_chain": "arbitrum",
            "source_address": src_addr,
            "dest_address": dst_addr,
            "amount_atomic": "1000000000",
            "nonce": 43,
            "expiry_secs": expiry,
            "user_pubkey_hex": hex::encode(user_sk.verifying_key().to_bytes()),
            "user_signature_hex": sig_evil
        }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let id2 = intent2["intent_id"].as_str().unwrap().to_string();
    let com2 = intent2["commitment_digest"].as_str().unwrap().to_string();
    let tx2 = format!("0x{}", "ef".repeat(32));
    let a1 = sign_attestation_ed25519(&v1, &id2, &com2, &tx2, 10);
    let a3 = sign_attestation_ed25519(&v3, &id2, &com2, &tx2, 10);

    let breach_resp = client
        .post(format!("http://{addr}/bridge/attest"))
        .json(&json!({
            "intent_id": id2,
            "source_tx_hash": tx2,
            "confirmations": 10,
            "verified_inflow_atomic": "1000000000",
            "requested_outflow_source_eq_atomic": "2000000000",
            "attestations": [
                { "validator_pubkey_hex": hex::encode(v1.verifying_key().to_bytes()), "signature_hex": a1 },
                { "validator_pubkey_hex": hex::encode(v3.verifying_key().to_bytes()), "signature_hex": a3 }
            ]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(breach_resp.status(), reqwest::StatusCode::SERVICE_UNAVAILABLE);

    // Confirm /health reports bridge.paused == true
    let health: Value = client
        .get(format!("http://{addr}/health"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(health["bridge"]["paused"], true);
}

// (চ) Rate limit ও /health ভেরিফিকেশন
#[tokio::test]
async fn test_f_rate_limit_api_key_body_limit_and_health_metrics() {
    let mut cfg = GatewayConfig::default();
    cfg.demo_mode = true;
    cfg.rate_limit_per_min = 3;
    cfg.max_body_bytes = 1024;
    cfg.api_keys = vec!["eqx-gw-secret-key".to_string()];
    cfg.probe_interval_ms = 60_000;

    let (addr, _state) = spawn_gateway(cfg).await;
    let client = reqwest::Client::new();

    // Missing API key -> 401
    let unauth = client
        .post(format!("http://{addr}/rpc"))
        .json(&json!({"jsonrpc":"2.0","method":"eqx_chainId","params":[],"id":1}))
        .send()
        .await
        .unwrap();
    assert_eq!(unauth.status(), reqwest::StatusCode::UNAUTHORIZED);

    // Oversized body -> 413
    let big_payload = format!(
        r#"{{"jsonrpc":"2.0","method":"eqx_chainId","params":["{}"],"id":1}}"#,
        "a".repeat(1500)
    );
    let too_big = client
        .post(format!("http://{addr}/rpc"))
        .header("x-api-key", "eqx-gw-secret-key")
        .header("content-type", "application/json")
        .body(big_payload)
        .send()
        .await
        .unwrap();
    assert_eq!(too_big.status(), reqwest::StatusCode::PAYLOAD_TOO_LARGE);

    // Exhaust 3 req/min limit -> 4th gets 429
    let mut saw_429 = false;
    for i in 0..5 {
        let r = client
            .post(format!("http://{addr}/rpc"))
            .header("x-api-key", "eqx-gw-secret-key")
            .json(&json!({"jsonrpc":"2.0","method":"eqx_chainId","params":[],"id":i}))
            .send()
            .await
            .unwrap();
        if r.status() == reqwest::StatusCode::TOO_MANY_REQUESTS {
            saw_429 = true;
            break;
        }
    }
    assert!(saw_429, "expected 429 Too Many Requests when rate limit exceeded");

    // Verify /health + CORS + /metrics
    let health_resp = client
        .get(format!("http://{addr}/health"))
        .send()
        .await
        .unwrap();
    assert_eq!(health_resp.status(), reqwest::StatusCode::OK);
    assert_eq!(
        health_resp
            .headers()
            .get("access-control-allow-origin")
            .unwrap(),
        "*"
    );
    let health_json: Value = health_resp.json().await.unwrap();
    assert_eq!(health_json["status"], "ok");
    assert_eq!(health_json["bridge"]["paused"], false);
    assert!(health_json["ws_clients"].is_number());
    assert!(health_json["quorum"].is_array());

    let metrics_txt = client
        .get(format!("http://{addr}/metrics"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(metrics_txt.contains("equinox_gateway_bridge_paused 0"));
    assert!(metrics_txt.contains("equinox_gateway_ws_clients"));
}
