#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;

use equinox_consensus::{ScriptVersion, MIN_UTXO_DUST_EQI};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::errors::{
    RpcError, ERR_BATCH_LIMIT, ERR_INVALID_PARAMS, ERR_INVALID_REQUEST, ERR_METHOD_NOT_FOUND,
    ERR_PARSE, ERR_PAYLOAD_TOO_LARGE, ERR_RATE_LIMITED, ERR_UNAUTHORIZED,
};
use crate::metrics::ExplorerMetrics;
use crate::ratelimit::{RpcSecurityGuard, MAX_RPC_BATCH_SIZE, MAX_RPC_BODY_BYTES};
use crate::subscriptions::{SubscriptionHub, SubscriptionTopic};

#[derive(Debug, Deserialize)]
struct JsonRpcRequest {
    jsonrpc: String,
    method: String,
    #[serde(default)]
    params: Value,
    #[serde(default)]
    id: Value,
}

#[derive(Debug, Serialize, Deserialize, PartialEq)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
    pub id: Value,
}

impl JsonRpcResponse {
    fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            result: Some(result),
            error: None,
            id,
        }
    }

    fn err(id: Value, code: i32, msg: impl Into<String>) -> Self {
        Self {
            jsonrpc: "2.0".to_string(),
            result: None,
            error: Some(RpcError::new(code, msg)),
            id,
        }
    }
}

fn is_valid_eqx_addr_format(addr: &str) -> bool {
    let trimmed = addr.trim();
    if let Some(body) = trimmed.strip_prefix("teqx") {
        return (26..=35).contains(&body.len());
    }
    if let Some(body) = trimmed.strip_prefix("eqx") {
        return (26..=35).contains(&body.len());
    }
    trimmed.starts_with('E') && trimmed.len() == 34
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockHeaderInfo {
    pub height: u64,
    pub hash: String,
    pub prev_block_hash: String,
    pub merkle_root: String,
    pub utxo_root: String,
    pub timestamp: u64,
    pub nonce: u64,
    pub tx_count: u32,
}

pub struct RpcRouter {
    pub guard: RpcSecurityGuard,
    pub metrics: ExplorerMetrics,
    pub subscriptions: SubscriptionHub,
    pub balances: HashMap<String, u128>,
    pub headers_by_height: BTreeMap<u64, BlockHeaderInfo>,
    pub mining_enabled: bool,
}

impl RpcRouter {
    pub fn new(admin_token: Option<String>) -> Self {
        Self {
            guard: RpcSecurityGuard::new(60, 20, admin_token),
            metrics: ExplorerMetrics::default(),
            subscriptions: SubscriptionHub::new(512, 64),
            balances: HashMap::new(),
            headers_by_height: BTreeMap::new(),
            mining_enabled: false,
        }
    }

    /// Read-only `/health` payload exposing tip `utxo_root` and consensus parameters for explorers & wallets.
    pub fn health_json(&self) -> Value {
        json!({
            "status": "ok",
            "chain_id": self.metrics.chain_id,
            "height": self.metrics.block_height,
            "tip_height": self.metrics.block_height,
            "utxo_root": self.metrics.utxo_root,
            "min_utxo_dust_eqi": MIN_UTXO_DUST_EQI as u64,
            "script_versions": [
                ScriptVersion::V1Ed25519.as_u8(),
                ScriptVersion::V2HybridPq.as_u8()
            ],
            "active_peers": self.metrics.active_peers,
            "pending_txns": self.metrics.pending_txns
        })
    }

    /// Processes raw JSON-RPC 2.0 HTTP/WS text with full anti-DoS, batch, and auth enforcement.
    pub fn handle_raw(
        &mut self,
        client_ip: IpAddr,
        now_ms: u64,
        bearer_token: Option<&str>,
        raw_body: &str,
    ) -> String {
        if raw_body.len() > MAX_RPC_BODY_BYTES {
            let resp = JsonRpcResponse::err(Value::Null, ERR_PAYLOAD_TOO_LARGE, "Payload exceeds 1 MiB limit");
            return serde_json::to_string(&resp).unwrap();
        }

        let parsed: Value = match serde_json::from_str(raw_body) {
            Ok(v) => v,
            Err(_) => {
                if !self.guard.allow_request(client_ip, now_ms) {
                    let resp = JsonRpcResponse::err(Value::Null, ERR_RATE_LIMITED, "RPC rate limit exceeded");
                    return serde_json::to_string(&resp).unwrap();
                }
                let resp = JsonRpcResponse::err(Value::Null, ERR_PARSE, "Invalid JSON");
                return serde_json::to_string(&resp).unwrap();
            }
        };

        if let Value::Array(items) = parsed {
            if items.is_empty() {
                if !self.guard.allow_request(client_ip, now_ms) {
                    let resp = JsonRpcResponse::err(Value::Null, ERR_RATE_LIMITED, "RPC rate limit exceeded");
                    return serde_json::to_string(&resp).unwrap();
                }
                let resp = JsonRpcResponse::err(Value::Null, ERR_INVALID_REQUEST, "Empty batch");
                return serde_json::to_string(&resp).unwrap();
            }
            if items.len() > MAX_RPC_BATCH_SIZE {
                let resp = JsonRpcResponse::err(
                    Value::Null,
                    ERR_BATCH_LIMIT,
                    "Batch exceeds 20-call anti-DoS limit",
                );
                return serde_json::to_string(&resp).unwrap();
            }
            // Charge one rate-limit token per batched RPC call so batching cannot amplify traffic 20x.
            for _ in 0..items.len() {
                if !self.guard.allow_request(client_ip, now_ms) {
                    let resp = JsonRpcResponse::err(Value::Null, ERR_RATE_LIMITED, "RPC rate limit exceeded");
                    return serde_json::to_string(&resp).unwrap();
                }
            }
            let responses: Vec<JsonRpcResponse> = items
                .into_iter()
                .map(|item| self.dispatch_value(item, bearer_token))
                .collect();
            return serde_json::to_string(&responses).unwrap();
        }

        if !self.guard.allow_request(client_ip, now_ms) {
            let resp = JsonRpcResponse::err(Value::Null, ERR_RATE_LIMITED, "RPC rate limit exceeded");
            return serde_json::to_string(&resp).unwrap();
        }

        let resp = self.dispatch_value(parsed, bearer_token);
        serde_json::to_string(&resp).unwrap()
    }

    fn dispatch_value(&mut self, val: Value, bearer_token: Option<&str>) -> JsonRpcResponse {
        let req: JsonRpcRequest = match serde_json::from_value(val) {
            Ok(r) => r,
            Err(_) => {
                return JsonRpcResponse::err(
                    Value::Null,
                    ERR_INVALID_REQUEST,
                    "Malformed JSON-RPC 2.0 object",
                );
            }
        };

        if req.jsonrpc != "2.0" {
            return JsonRpcResponse::err(req.id, ERR_INVALID_REQUEST, "jsonrpc must be 2.0");
        }

        // Strict constant-time Bearer token check for all admin_* methods
        if req.method.starts_with("admin_") && !self.guard.verify_admin_token(bearer_token) {
            return JsonRpcResponse::err(req.id, ERR_UNAUTHORIZED, "Admin authorization required");
        }

        match req.method.as_str() {
            "eqx_chainId" => JsonRpcResponse::ok(req.id, json!(self.metrics.chain_id)),
            "eqx_blockNumber" => JsonRpcResponse::ok(req.id, json!(self.metrics.block_height)),
            "eqx_getExplorerStats" | "eqx_getChainInfo" | "eqx_getMetrics" => {
                JsonRpcResponse::ok(req.id, serde_json::to_value(&self.metrics).unwrap())
            }
            "getblockheader" | "eqx_getBlockHeader" | "eqx_getBlockByHeight" => {
                let target_height = req
                    .params
                    .as_array()
                    .and_then(|a| a.first())
                    .and_then(|v| v.as_u64())
                    .or_else(|| req.params.get("height").and_then(|v| v.as_u64()))
                    .unwrap_or(self.metrics.block_height);
                if let Some(hdr) = self.headers_by_height.get(&target_height) {
                    JsonRpcResponse::ok(
                        req.id,
                        json!({
                            "height": hdr.height,
                            "hash": hdr.hash,
                            "prev_block_hash": hdr.prev_block_hash,
                            "merkle_root": hdr.merkle_root,
                            "utxo_root": hdr.utxo_root,
                            "timestamp": hdr.timestamp,
                            "nonce": hdr.nonce,
                            "tx_count": hdr.tx_count,
                            "min_utxo_dust_eqi": MIN_UTXO_DUST_EQI as u64,
                            "script_versions": [
                                ScriptVersion::V1Ed25519.as_u8(),
                                ScriptVersion::V2HybridPq.as_u8()
                            ]
                        }),
                    )
                } else if target_height == self.metrics.block_height {
                    JsonRpcResponse::ok(
                        req.id,
                        json!({
                            "height": self.metrics.block_height,
                            "utxo_root": self.metrics.utxo_root,
                            "min_utxo_dust_eqi": MIN_UTXO_DUST_EQI as u64,
                            "script_versions": [
                                ScriptVersion::V1Ed25519.as_u8(),
                                ScriptVersion::V2HybridPq.as_u8()
                            ]
                        }),
                    )
                } else {
                    JsonRpcResponse::err(
                        req.id,
                        ERR_INVALID_PARAMS,
                        format!("Block header #{} not found", target_height),
                    )
                }
            }
            "eqx_getBalance" => {
                let addr = req
                    .params
                    .as_array()
                    .and_then(|a| a.first())
                    .and_then(|v| v.as_str());
                match addr {
                    Some(a) if is_valid_eqx_addr_format(a) => {
                        let bal = self.balances.get(a).copied().unwrap_or(0);
                        JsonRpcResponse::ok(req.id, json!({ "address": a, "balance_atomic": bal.to_string() }))
                    }
                    _ => JsonRpcResponse::err(req.id, ERR_INVALID_PARAMS, "Expected valid EQX address (eqx..., teqx..., or E...)"),
                }
            }
            "eqx_subscribe" => {
                let topic_name = req
                    .params
                    .as_array()
                    .and_then(|a| a.first())
                    .and_then(|v| v.as_str());
                let topic = match topic_name {
                    Some("newHeads") => SubscriptionTopic::NewHeads,
                    Some("newPendingTransactions") => SubscriptionTopic::NewPendingTransactions,
                    Some("addressActivity") => {
                        match req.params.as_array().and_then(|a| a.get(1)).and_then(|v| v.as_str()) {
                            Some(addr) if is_valid_eqx_addr_format(addr) => {
                                SubscriptionTopic::AddressActivity(addr.to_string())
                            }
                            _ => {
                                return JsonRpcResponse::err(
                                    req.id,
                                    ERR_INVALID_PARAMS,
                                    "addressActivity requires a valid EQX address",
                                );
                            }
                        }
                    }
                    _ => return JsonRpcResponse::err(req.id, ERR_INVALID_PARAMS, "Unknown topic"),
                };
                match self.subscriptions.subscribe(topic) {
                    Some(sub_id) => JsonRpcResponse::ok(req.id, json!({ "subscription_id": sub_id })),
                    None => JsonRpcResponse::err(req.id, ERR_RATE_LIMITED, "Max WebSocket subscribers reached"),
                }
            }
            "admin_setMining" => {
                let enable = req
                    .params
                    .as_array()
                    .and_then(|a| a.first())
                    .and_then(|v| v.as_bool());
                match enable {
                    Some(flag) => {
                        self.mining_enabled = flag;
                        JsonRpcResponse::ok(req.id, json!({ "mining_enabled": flag }))
                    }
                    None => JsonRpcResponse::err(req.id, ERR_INVALID_PARAMS, "Expected boolean flag"),
                }
            }
            _ => JsonRpcResponse::err(req.id, ERR_METHOD_NOT_FOUND, "Method not found"),
        }
    }
}
