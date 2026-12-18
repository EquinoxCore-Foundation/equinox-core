#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashMap, HashSet};
use std::str::FromStr;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Instant;

use axum::extract::ws::{Message, WebSocket};
use futures::{SinkExt, StreamExt};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::{broadcast, RwLock};

use crate::chains::ChainId;
use crate::quorum::{ChainHealthSnapshot, QuorumMode, QuorumRpcEngine};
use crate::ratelimit::GatewaySecurityGuard;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WsTopic {
    Tick1s,
    NewBlocks,
    Chain(ChainId),
    BridgeEvents,
    BridgeOrder(String),
    QuorumAlerts,
    AddressActivity(String),
}

impl WsTopic {
    pub fn parse(raw: &str, arg: Option<&str>) -> Result<Self, String> {
        let s = raw.trim();
        if s.eq_ignore_ascii_case("tick_1s") || s.eq_ignore_ascii_case("tick1s") {
            return Ok(WsTopic::Tick1s);
        }
        if s.eq_ignore_ascii_case("newHeads")
            || s.eq_ignore_ascii_case("new_heads")
            || s.eq_ignore_ascii_case("new_block")
            || s.eq_ignore_ascii_case("blocks")
        {
            return Ok(WsTopic::NewBlocks);
        }
        if s.eq_ignore_ascii_case("bridgeEvents") || s.eq_ignore_ascii_case("bridge_events") {
            return Ok(WsTopic::BridgeEvents);
        }
        if s.eq_ignore_ascii_case("quorumAlerts") || s.eq_ignore_ascii_case("quorum_alerts") {
            return Ok(WsTopic::QuorumAlerts);
        }
        if let Some(chain_part) = s.strip_prefix("chain:") {
            let chain = ChainId::from_str(chain_part)?;
            return Ok(WsTopic::Chain(chain));
        }
        if let Some(order_id) = s.strip_prefix("bridge:") {
            let id = order_id.trim();
            if id.is_empty() {
                return Err("Empty bridge order id".to_string());
            }
            return Ok(WsTopic::BridgeOrder(id.to_string()));
        }
        if s.eq_ignore_ascii_case("addressActivity") || s.eq_ignore_ascii_case("address_activity") {
            let addr = arg
                .map(str::trim)
                .filter(|a| !a.is_empty())
                .ok_or_else(|| "addressActivity requires an address argument".to_string())?;
            return Ok(WsTopic::AddressActivity(addr.to_string()));
        }
        if let Some(addr) = s.strip_prefix("addressActivity:") {
            let clean = addr.trim();
            if clean.is_empty() {
                return Err("Empty address in topic".to_string());
            }
            return Ok(WsTopic::AddressActivity(clean.to_string()));
        }
        Err(format!("Unknown WebSocket subscription topic: '{s}'"))
    }

    pub fn topic_name(&self) -> String {
        match self {
            WsTopic::Tick1s => "tick_1s".to_string(),
            WsTopic::NewBlocks => "new_block".to_string(),
            WsTopic::Chain(c) => format!("chain:{}", c.as_str()),
            WsTopic::BridgeEvents => "bridgeEvents".to_string(),
            WsTopic::BridgeOrder(id) => format!("bridge:{id}"),
            WsTopic::QuorumAlerts => "quorumAlerts".to_string(),
            WsTopic::AddressActivity(addr) => format!("addressActivity:{addr}"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WsEvent {
    pub seq: u64,
    pub topic: WsTopic,
    pub topic_name: String,
    pub timestamp_ms: u64,
    pub payload: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct AddressBalanceState {
    confirmed: String,
    unconfirmed_incoming: String,
}

pub struct WsPushHub {
    tx: broadcast::Sender<WsEvent>,
    seq: AtomicU64,
    active_clients: AtomicUsize,
    max_clients: usize,
    total_events_published: AtomicU64,
    started_at: Instant,
    /// Reference-counted actively subscribed addresses for 1-second delta polling.
    watched_addresses: RwLock<HashMap<String, usize>>,
    last_balances: RwLock<HashMap<String, AddressBalanceState>>,
}

impl WsPushHub {
    pub fn new(channel_capacity: usize, max_clients: usize) -> Self {
        let (tx, _rx) = broadcast::channel(channel_capacity.max(128));
        Self {
            tx,
            seq: AtomicU64::new(1),
            active_clients: AtomicUsize::new(0),
            max_clients: max_clients.max(1),
            total_events_published: AtomicU64::new(0),
            started_at: Instant::now(),
            watched_addresses: RwLock::new(HashMap::new()),
            last_balances: RwLock::new(HashMap::new()),
        }
    }

    pub fn publish(&self, topic: WsTopic, payload: Value) -> u64 {
        let seq = self.seq.fetch_add(1, Ordering::Relaxed);
        let topic_name = topic.topic_name();
        let ev = WsEvent {
            seq,
            topic,
            topic_name,
            timestamp_ms: GatewaySecurityGuard::now_ms(),
            payload,
        };
        self.total_events_published.fetch_add(1, Ordering::Relaxed);
        let _ = self.tx.send(ev);
        seq
    }

    /// Immediately emits a `mempool_tx` event to all clients subscribed to `address`.
    pub fn notify_mempool_tx(
        &self,
        address: &str,
        tx_hash: &str,
        unconfirmed_incoming: &str,
        chain: ChainId,
    ) {
        let payload = json!({
            "event": "mempool_tx",
            "chain": chain.as_str(),
            "address": address,
            "tx_hash": tx_hash,
            "unconfirmed_incoming": unconfirmed_incoming
        });
        self.publish(WsTopic::AddressActivity(address.to_string()), payload);
    }

    pub async fn register_watched_address(&self, address: &str) {
        let clean = address.trim().to_string();
        if clean.is_empty() {
            return;
        }
        let mut guard = self.watched_addresses.write().await;
        *guard.entry(clean).or_insert(0) += 1;
    }

    pub async fn unregister_watched_address(&self, address: &str) {
        let clean = address.trim();
        let mut guard = self.watched_addresses.write().await;
        if let Some(cnt) = guard.get_mut(clean) {
            if *cnt <= 1 {
                guard.remove(clean);
                drop(guard);
                let mut bal_guard = self.last_balances.write().await;
                bal_guard.remove(clean);
            } else {
                *cnt -= 1;
            }
        }
    }

    pub async fn watched_address_list(&self) -> Vec<String> {
        let guard = self.watched_addresses.read().await;
        guard.keys().cloned().collect()
    }

    /// 1-second background delta checker for all subscribed addresses.
    pub async fn check_address_deltas(&self, quorum: &QuorumRpcEngine) {
        let addresses = self.watched_address_list().await;
        if addresses.is_empty() {
            return;
        }

        for addr in addresses {
            let chain = infer_chain_for_address(&addr);
            let method = match chain {
                ChainId::Equinox => "eqx_getBalance",
                ChainId::Bitcoin => "getbalance",
                ChainId::Ethereum | ChainId::Arbitrum => "eth_getBalance",
                ChainId::Solana => "getBalance",
            };
            let params = json!([addr]);
            let Ok(outcome) = quorum
                .execute_quorum_rpc(chain, method, &params, QuorumMode::BestEffortRead)
                .await
            else {
                continue;
            };

            let new_state = extract_balance_state(&outcome.result);
            let changed = {
                let mut guard = self.last_balances.write().await;
                match guard.get(&addr) {
                    Some(prev) if prev == &new_state => false,
                    _ => {
                        guard.insert(addr.clone(), new_state.clone());
                        true
                    }
                }
            };

            if changed {
                self.publish(
                    WsTopic::AddressActivity(addr.clone()),
                    json!({
                        "event": "balance_updated",
                        "chain": chain.as_str(),
                        "address": addr,
                        "confirmed": new_state.confirmed,
                        "unconfirmed_incoming": new_state.unconfirmed_incoming
                    }),
                );
            }
        }
    }

    pub fn subscribe_receiver(&self) -> Option<broadcast::Receiver<WsEvent>> {
        let current = self.active_clients.load(Ordering::Acquire);
        if current >= self.max_clients {
            return None;
        }
        Some(self.tx.subscribe())
    }

    pub fn active_clients(&self) -> usize {
        self.active_clients.load(Ordering::Relaxed)
    }

    pub fn total_events_published(&self) -> u64 {
        self.total_events_published.load(Ordering::Relaxed)
    }

    pub fn uptime_secs(&self) -> u64 {
        self.started_at.elapsed().as_secs()
    }

    pub fn try_acquire_client_slot(&self) -> Option<ClientSlotGuard<'_>> {
        loop {
            let current = self.active_clients.load(Ordering::Acquire);
            if current >= self.max_clients {
                return None;
            }
            if self
                .active_clients
                .compare_exchange(current, current + 1, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                return Some(ClientSlotGuard { hub: self });
            }
        }
    }
}

pub struct ClientSlotGuard<'a> {
    hub: &'a WsPushHub,
}

impl Drop for ClientSlotGuard<'_> {
    fn drop(&mut self) {
        self.hub.active_clients.fetch_sub(1, Ordering::AcqRel);
    }
}

fn infer_chain_for_address(addr: &str) -> ChainId {
    let a = addr.trim();
    if a.starts_with("bc1") || a.starts_with("tb1") {
        ChainId::Bitcoin
    } else if a.starts_with("0x") && a.len() == 42 {
        ChainId::Ethereum
    } else {
        ChainId::Equinox
    }
}

fn extract_balance_state(val: &Value) -> AddressBalanceState {
    if let Some(obj) = val.as_object() {
        let confirmed = obj
            .get("balance_atomic")
            .or_else(|| obj.get("confirmed"))
            .or_else(|| obj.get("balance"))
            .or_else(|| obj.get("value"))
            .map(value_to_string)
            .unwrap_or_else(|| "0".to_string());
        let unconfirmed_incoming = obj
            .get("unconfirmed_incoming")
            .or_else(|| obj.get("pending_incoming"))
            .or_else(|| obj.get("unconfirmed"))
            .map(value_to_string)
            .unwrap_or_else(|| "0".to_string());
        AddressBalanceState {
            confirmed,
            unconfirmed_incoming,
        }
    } else {
        AddressBalanceState {
            confirmed: value_to_string(val),
            unconfirmed_incoming: "0".to_string(),
        }
    }
}

fn value_to_string(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        other => other.to_string(),
    }
}

pub fn parse_initial_topics(query_topics: Option<&str>) -> HashSet<WsTopic> {
    let mut set = HashSet::new();
    if let Some(csv) = query_topics {
        for raw in csv.split(',') {
            if let Ok(t) = WsTopic::parse(raw, None) {
                set.insert(t);
            }
        }
    }
    set
}

pub async fn handle_ws_socket(
    socket: WebSocket,
    hub: Arc<WsPushHub>,
    initial_topics: HashSet<WsTopic>,
) {
    let Some(_slot_guard) = hub.try_acquire_client_slot() else {
        return;
    };
    let mut rx = hub.tx.subscribe();
    let mut subscribed = initial_topics;
    let mut watched_by_this_client: HashSet<String> = HashSet::new();

    for t in &subscribed {
        if let WsTopic::AddressActivity(addr) = t {
            if watched_by_this_client.insert(addr.clone()) {
                hub.register_watched_address(addr).await;
            }
        }
    }

    let (mut ws_sender, mut ws_receiver) = socket.split();

    let welcome = json!({
        "event": "connected",
        "engine": "equinox-gateway-ws-1s",
        "subscribed": subscribed.iter().map(WsTopic::topic_name).collect::<Vec<_>>()
    });
    if ws_sender
        .send(Message::Text(welcome.to_string().into()))
        .await
        .is_err()
    {
        for addr in watched_by_this_client {
            hub.unregister_watched_address(&addr).await;
        }
        return;
    }

    loop {
        tokio::select! {
            recv_res = rx.recv() => {
                match recv_res {
                    Ok(ev) => {
                        if subscribed.contains(&ev.topic) {
                            let mut msg_obj = match ev.payload {
                                Value::Object(m) => m,
                                other => {
                                    let mut m = serde_json::Map::new();
                                    m.insert("data".to_string(), other);
                                    m
                                }
                            };
                            msg_obj.entry("event".to_string()).or_insert_with(|| json!(ev.topic_name));
                            msg_obj.insert("seq".to_string(), json!(ev.seq));
                            msg_obj.insert("timestamp_ms".to_string(), json!(ev.timestamp_ms));
                            let frame = Value::Object(msg_obj);
                            if ws_sender.send(Message::Text(frame.to_string().into())).await.is_err() {
                                break;
                            }
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        let warn_msg = json!({
                            "event": "warning",
                            "reason": "slow_consumer_lagged",
                            "dropped_events": skipped
                        });
                        if ws_sender.send(Message::Text(warn_msg.to_string().into())).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            inbound = ws_receiver.next() => {
                match inbound {
                    Some(Ok(Message::Text(txt))) => {
                        if let Some(reply) = handle_ws_client_command(
                            &txt,
                            &hub,
                            &mut subscribed,
                            &mut watched_by_this_client,
                        ).await {
                            if ws_sender.send(Message::Text(reply.to_string().into())).await.is_err() {
                                break;
                            }
                        }
                    }
                    Some(Ok(Message::Ping(bytes))) => {
                        if ws_sender.send(Message::Pong(bytes)).await.is_err() {
                            break;
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(_)) => break,
                    _ => {}
                }
            }
        }
    }

    for addr in watched_by_this_client {
        hub.unregister_watched_address(&addr).await;
    }
}

async fn handle_ws_client_command(
    raw: &str,
    hub: &WsPushHub,
    subscribed: &mut HashSet<WsTopic>,
    watched_by_client: &mut HashSet<String>,
) -> Option<Value> {
    if raw.len() > 16_384 {
        return Some(json!({ "error": "WebSocket command exceeds 16 KiB limit" }));
    }

    let val: Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(_) => return Some(json!({ "error": "Invalid JSON" })),
    };

    // Support both `{"op":"subscribe_address","address":"..."}` and JSON-RPC `{"method":"gw_subscribe",...}`
    if let Some(op) = val.get("op").and_then(|v| v.as_str()) {
        return match op {
            "ping" => Some(json!({
                "op": "pong",
                "timestamp_ms": GatewaySecurityGuard::now_ms()
            })),
            "subscribe_address" => {
                let addr = val
                    .get("address")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .unwrap_or("");
                if addr.is_empty() {
                    return Some(json!({ "op": "error", "message": "Missing address" }));
                }
                subscribed.insert(WsTopic::AddressActivity(addr.to_string()));
                if watched_by_client.insert(addr.to_string()) {
                    hub.register_watched_address(addr).await;
                }
                Some(json!({ "op": "subscribed", "address": addr }))
            }
            "unsubscribe_address" => {
                let addr = val
                    .get("address")
                    .and_then(|v| v.as_str())
                    .map(str::trim)
                    .unwrap_or("");
                subscribed.remove(&WsTopic::AddressActivity(addr.to_string()));
                if watched_by_client.remove(addr) {
                    hub.unregister_watched_address(addr).await;
                }
                Some(json!({ "op": "unsubscribed", "address": addr }))
            }
            "subscribe_blocks" => {
                subscribed.insert(WsTopic::NewBlocks);
                Some(json!({ "op": "subscribed_blocks" }))
            }
            "subscribe_tick" => {
                subscribed.insert(WsTopic::Tick1s);
                Some(json!({ "op": "subscribed_tick" }))
            }
            other => Some(json!({ "op": "error", "message": format!("Unknown op '{other}'") })),
        };
    }

    let id = val.get("id").cloned().unwrap_or(Value::Null);
    let method = val.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let params = val.get("params").cloned().unwrap_or(Value::Null);

    match method {
        "gw_ping" | "ping" => Some(json!({
            "jsonrpc": "2.0",
            "result": { "pong": true, "timestamp_ms": GatewaySecurityGuard::now_ms() },
            "id": id
        })),
        "gw_subscribe" | "eqx_subscribe" | "eth_subscribe" => {
            let topic_str = params
                .get(0)
                .and_then(|v| v.as_str())
                .or_else(|| params.as_str())
                .unwrap_or("");
            let arg_str = params.get(1).and_then(|v| v.as_str());
            match WsTopic::parse(topic_str, arg_str) {
                Ok(topic) => {
                    if let WsTopic::AddressActivity(ref addr) = topic {
                        if watched_by_client.insert(addr.clone()) {
                            hub.register_watched_address(addr).await;
                        }
                    }
                    let name = topic.topic_name();
                    subscribed.insert(topic);
                    Some(json!({
                        "jsonrpc": "2.0",
                        "result": { "subscribed": name },
                        "id": id
                    }))
                }
                Err(e) => Some(json!({
                    "jsonrpc": "2.0",
                    "error": { "code": -32602, "message": e },
                    "id": id
                })),
            }
        }
        "gw_unsubscribe" | "eqx_unsubscribe" | "eth_unsubscribe" => {
            let topic_str = params
                .get(0)
                .and_then(|v| v.as_str())
                .or_else(|| params.as_str())
                .unwrap_or("");
            let arg_str = params.get(1).and_then(|v| v.as_str());
            match WsTopic::parse(topic_str, arg_str) {
                Ok(topic) => {
                    if let WsTopic::AddressActivity(ref addr) = topic {
                        if watched_by_client.remove(addr) {
                            hub.unregister_watched_address(addr).await;
                        }
                    }
                    let removed = subscribed.remove(&topic);
                    Some(json!({
                        "jsonrpc": "2.0",
                        "result": { "unsubscribed": topic.topic_name(), "removed": removed },
                        "id": id
                    }))
                }
                Err(e) => Some(json!({
                    "jsonrpc": "2.0",
                    "error": { "code": -32602, "message": e },
                    "id": id
                })),
            }
        }
        _ => Some(json!({
            "jsonrpc": "2.0",
            "error": { "code": -32601, "message": "Unknown WebSocket RPC method" },
            "id": id
        })),
    }
}

pub struct TickTracker {
    prev_heights: BTreeMap<ChainId, u64>,
    prev_quorum_ok: BTreeMap<ChainId, bool>,
}

impl Default for TickTracker {
    fn default() -> Self {
        Self::new()
    }
}

impl TickTracker {
    pub fn new() -> Self {
        Self {
            prev_heights: BTreeMap::new(),
            prev_quorum_ok: BTreeMap::new(),
        }
    }

    pub fn emit_changes(&mut self, hub: &WsPushHub, snapshots: &[ChainHealthSnapshot]) {
        for snap in snapshots {
            let prev_h = self.prev_heights.get(&snap.chain).copied().unwrap_or(0);
            if snap.consensus_tip_height > prev_h {
                self.prev_heights
                    .insert(snap.chain, snap.consensus_tip_height);
                let head_payload = json!({
                    "event": "new_block",
                    "chain": snap.chain,
                    "symbol": snap.symbol,
                    "height": snap.consensus_tip_height,
                    "tip_hash": snap.consensus_tip_hash,
                    "finalized_height": snap.finalized_height,
                    "healthy_nodes": snap.healthy_nodes,
                    "total_nodes": snap.total_nodes
                });
                hub.publish(WsTopic::NewBlocks, head_payload.clone());
                hub.publish(WsTopic::Chain(snap.chain), head_payload);
            }

            let prev_q = self.prev_quorum_ok.get(&snap.chain).copied().unwrap_or(true);
            if prev_q != snap.quorum_available {
                self.prev_quorum_ok
                    .insert(snap.chain, snap.quorum_available);
                hub.publish(
                    WsTopic::QuorumAlerts,
                    json!({
                        "event": "quorum_alert",
                        "chain": snap.chain,
                        "quorum_available": snap.quorum_available,
                        "healthy_nodes": snap.healthy_nodes,
                        "required_quorum": snap.quorum_threshold,
                        "total_nodes": snap.total_nodes
                    }),
                );
            }
        }
    }
}
