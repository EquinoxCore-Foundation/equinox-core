#![forbid(unsafe_code)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use equinox_consensus::MAX_SUPPLY_ATOMIC;
use equinox_crypto::address::decode_and_verify_address;
use equinox_network::protocol::WireMessage;
use serde_json::{json, Value};

use crate::genesis::{from_hex, to_hex};
use crate::runtime::{NodeState, PeerBroadcaster, SharedNode};
use crate::script::format_eqx_handle;
use crate::tx::SignedTransaction;

const MAX_HTTP_BYTES: usize = 262_144;

fn format_http_response(status: &str, body: &str, include_body: bool) -> String {
    let content_len = if include_body { body.len() } else { 0 };
    let body_out = if include_body { body } else { "" };
    format!(
        "HTTP/1.1 {}\r\nContent-Type: application/json\r\nAccess-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: POST, GET, OPTIONS, HEAD\r\nAccess-Control-Allow-Headers: Content-Type, Authorization\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        status,
        content_len,
        body_out
    )
}

fn send_http_response(stream: &mut TcpStream, status: &str, body: &str) {
    let resp = format_http_response(status, body, !body.is_empty());
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

fn route_http_request(
    head: &str,
    body: &[u8],
    node: &SharedNode,
    broadcaster: &Arc<PeerBroadcaster>,
) -> (&'static str, String, bool) {
    let request_line = head.lines().next().unwrap_or("");
    let mut parts = request_line.split_whitespace();
    let http_method = parts.next().unwrap_or("");
    let raw_target = parts.next().unwrap_or("/");
    let path = raw_target.split('?').next().unwrap_or("/");

    if http_method == "OPTIONS" {
        return ("204 No Content", String::new(), false);
    }

    if http_method == "HEAD" {
        return ("200 OK", String::new(), false);
    }

    if http_method == "GET" {
        if path == "/health" {
            let health = {
                let st = node.lock().unwrap();
                json!({
                    "status": "ok",
                    "network": st.mode.name(),
                    "chain_id": st.mode.chain_id(),
                    "tip_height": st.storage.tip_height(),
                    "finalized_height": st.bft.finalized_height,
                    "tip_hash": to_hex(&st.storage.tip_hash()),
                    "connected_peers": st.slots.total_connected(),
                    "pending_txns": st.mempool.len()
                })
            };
            return ("200 OK", health.to_string(), true);
        }

        let info = dispatch_rpc(
            br#"{"jsonrpc":"2.0","method":"eqx_getMetrics","params":[],"id":0}"#,
            node,
            broadcaster,
        );
        return ("200 OK", info.to_string(), true);
    }

    let reply = dispatch_rpc(body, node, broadcaster);
    ("200 OK", reply.to_string(), true)
}

fn dispatch_rpc(body: &[u8], node: &SharedNode, broadcaster: &Arc<PeerBroadcaster>) -> Value {
    let req: Value = match serde_json::from_slice(body) {
        Ok(v) => v,
        Err(_) => {
            return json!({
                "jsonrpc": "2.0",
                "error": { "code": -32700, "message": "Malformed JSON payload" },
                "id": null
            });
        }
    };

    let id = req.get("id").cloned().unwrap_or(Value::Null);
    let method = req.get("method").and_then(|v| v.as_str()).unwrap_or("");
    let params = req.get("params").cloned().unwrap_or(json!([]));

    let mut broadcast_tx: Option<Vec<u8>> = None;

    let reply = {
        let mut st = node.lock().unwrap();
        match method {
            "eqx_getChainInfo" => {
                let query_addr = params
                    .get(0)
                    .and_then(|v| v.as_str())
                    .unwrap_or(&st.miner_address);
                let bal = st.balances.get(query_addr).copied().unwrap_or(0);
                json!({
                    "jsonrpc": "2.0",
                    "result": {
                        "network": st.mode.name(),
                        "chain_id": st.mode.chain_id(),
                        "height": st.storage.tip_height(),
                        "tip_hash": to_hex(&st.storage.tip_hash()),
                        "state_root": to_hex(&st.storage.compute_state_root()),
                        "peers": st.slots.total_connected(),
                        "pending_txns": st.mempool.len(),
                        "registered_names": st.name_registry.len(),
                        "anchored_proofs": st.document_proofs.len(),
                        "miner_address": st.miner_address,
                        "dao_address": st.dao_address,
                        "balance": bal as u64,
                        "balance_eqx": NodeState::format_eqx(bal)
                    },
                    "id": id
                })
            }
            "eqx_getMetrics" => json!({
                "jsonrpc": "2.0",
                "result": {
                    "network": st.mode.name(),
                    "chain_id": st.mode.chain_id(),
                    "tip_height": st.storage.tip_height(),
                    "finalized_height": st.bft.finalized_height,
                    "tip_hash": to_hex(&st.storage.tip_hash()),
                    "total_txns": st.total_txns,
                    "pending_txns": st.mempool.len(),
                    "utxo_count": st.storage.utxo_count(),
                    "total_addresses": st.balances.len(),
                    "registered_names": st.name_registry.len(),
                    "anchored_proofs": st.document_proofs.len(),
                    "circulating_supply_atomic": st.circulating_supply_atomic().to_string(),
                    "max_supply_atomic": MAX_SUPPLY_ATOMIC.to_string(),
                    "connected_peers": st.slots.total_connected()
                },
                "id": id
            }),
            "eqx_getMempoolInfo" => json!({
                "jsonrpc": "2.0",
                "result": {
                    "pending_txns": st.mempool.len(),
                    "min_fee_atomic": st.mempool.min_fee_atomic().to_string()
                },
                "id": id
            }),
            "eqx_resolveName" => {
                let query = params.get(0).and_then(|v| v.as_str()).unwrap_or("");
                match st.resolve_name(query) {
                    Ok(Some(rec)) => {
                        let bal = st.balances.get(&rec.owner_address).copied().unwrap_or(0);
                        json!({
                            "jsonrpc": "2.0",
                            "result": {
                                "found": true,
                                "handle": format_eqx_handle(&rec.name),
                                "owner_address": rec.owner_address,
                                "registered_height": rec.registered_height,
                                "expires_height": rec.expires_height,
                                "txid": rec.txid_hex,
                                "balance_atomic": bal.to_string(),
                                "balance_eqx": NodeState::format_eqx(bal)
                            },
                            "id": id
                        })
                    }
                    Ok(None) => json!({
                        "jsonrpc": "2.0",
                        "result": { "found": false, "query": query },
                        "id": id
                    }),
                    Err(msg) => json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32602, "message": msg },
                        "id": id
                    }),
                }
            }
            "eqx_verifyProof" => {
                let hash_hex = params.get(0).and_then(|v| v.as_str()).unwrap_or("");
                match from_hex(hash_hex) {
                    Ok(bytes) if bytes.len() == 32 => {
                        let doc_hash: [u8; 32] = bytes.try_into().unwrap();
                        if let Some(rec) = st.document_proofs.get(&doc_hash) {
                            json!({
                                "jsonrpc": "2.0",
                                "result": {
                                    "verified": true,
                                    "doc_hash": rec.doc_hash_hex,
                                    "metadata": rec.metadata_utf8,
                                    "block_height": rec.block_height,
                                    "timestamp": rec.timestamp,
                                    "txid": rec.txid_hex
                                },
                                "id": id
                            })
                        } else {
                            json!({
                                "jsonrpc": "2.0",
                                "result": { "verified": false, "doc_hash": hash_hex },
                                "id": id
                            })
                        }
                    }
                    _ => json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32602, "message": "Expected 64-char hex SHA-256/pHash" },
                        "id": id
                    }),
                }
            }
            "eqx_getBalance" => {
                let input = params.get(0).and_then(|v| v.as_str()).unwrap_or("");
                let resolved_addr = if input.starts_with('@') || input.ends_with(".eqx") {
                    match st.resolve_name(input) {
                        Ok(Some(rec)) => Ok(rec.owner_address.clone()),
                        Ok(None) => Err("Unregistered @name.eqx handle".to_string()),
                        Err(e) => Err(e),
                    }
                } else if input.starts_with('E') && input.len() == 34 {
                    Ok(input.to_string())
                } else {
                    Err("Invalid 34-char EQX address or @name.eqx handle".to_string())
                };

                match resolved_addr {
                    Ok(addr) => {
                        let bal = st.balances.get(&addr).copied().unwrap_or(0);
                        json!({
                            "jsonrpc": "2.0",
                            "result": {
                                "address": addr,
                                "balance_atomic": bal.to_string(),
                                "balance_eqx": NodeState::format_eqx(bal)
                            },
                            "id": id
                        })
                    }
                    Err(msg) => json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32602, "message": msg },
                        "id": id
                    }),
                }
            }
            "eqx_getUtxos" => {
                let addr = params.get(0).and_then(|v| v.as_str()).unwrap_or("");
                match decode_and_verify_address(addr) {
                    Ok(h160) => {
                        let list: Vec<Value> = st
                            .utxos_for_hash160(&h160)
                            .into_iter()
                            .map(|(op, val)| {
                                json!({
                                    "txid": to_hex(&op.txid),
                                    "vout": op.vout,
                                    "value_atomic": val.to_string()
                                })
                            })
                            .collect();
                        json!({ "jsonrpc": "2.0", "result": list, "id": id })
                    }
                    Err(_) => json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32602, "message": "Invalid Base58Check EQX address" },
                        "id": id
                    }),
                }
            }
            "eqx_sendRawTransaction" => {
                let raw_hex = match params.get(0).and_then(|v| v.as_str()) {
                    Some(h) => h,
                    None => {
                        return json!({
                            "jsonrpc": "2.0",
                            "error": { "code": -32602, "message": "Expected raw transaction hex string as params[0]" },
                            "id": id
                        });
                    }
                };
                let raw_bytes = match from_hex(raw_hex) {
                    Ok(b) => b,
                    Err(e) => {
                        return json!({
                            "jsonrpc": "2.0",
                            "error": { "code": -32602, "message": e },
                            "id": id
                        });
                    }
                };
                let tx = match SignedTransaction::decode_bytes(&raw_bytes) {
                    Ok(t) => t,
                    Err(e) => {
                        return json!({
                            "jsonrpc": "2.0",
                            "error": { "code": -32602, "message": e },
                            "id": id
                        });
                    }
                };
                match st.submit_transaction(tx) {
                    Ok((txid, fee)) => {
                        broadcast_tx = Some(raw_bytes);
                        json!({
                            "jsonrpc": "2.0",
                            "result": {
                                "txid": to_hex(&txid),
                                "fee_atomic": fee.to_string(),
                                "status": "accepted_in_mempool"
                            },
                            "id": id
                        })
                    }
                    Err(reason) => json!({
                        "jsonrpc": "2.0",
                        "error": { "code": -32010, "message": reason },
                        "id": id
                    }),
                }
            }
            "eqx_getRecentBlocks" => {
                let blocks: Vec<Value> = st
                    .recent_blocks
                    .iter()
                    .rev()
                    .take(15)
                    .map(|b| {
                        json!({
                            "height": b.height,
                            "hash": b.hash_hex,
                            "nonce": b.nonce,
                            "timestamp": b.timestamp,
                            "miner_reward_eqx": NodeState::format_eqx(b.miner_reward_atomic),
                            "dao_reward_eqx": NodeState::format_eqx(b.dao_reward_atomic),
                            "tx_count": b.tx_count
                        })
                    })
                    .collect();
                json!({ "jsonrpc": "2.0", "result": blocks, "id": id })
            }
            _ => json!({
                "jsonrpc": "2.0",
                "error": { "code": -32601, "message": format!("Method not found: {}", method) },
                "id": id
            }),
        }
    };

    if let Some(raw_tx) = broadcast_tx {
        broadcaster.broadcast(WireMessage::TxData(raw_tx), None);
    }

    reply
}

fn handle_http_client(
    mut stream: TcpStream,
    node: SharedNode,
    broadcaster: Arc<PeerBroadcaster>,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let mut buf = Vec::with_capacity(4096);
    let mut chunk = [0u8; 4096];
    let mut expected_total_len: Option<usize> = None;
    let mut header_end: Option<usize> = None;
    let mut content_length: usize = 0;
    let read_deadline = std::time::Instant::now() + Duration::from_secs(10);

    loop {
        if std::time::Instant::now() > read_deadline {
            send_http_response(
                &mut stream,
                "408 Request Timeout",
                r#"{"jsonrpc":"2.0","error":{"code":-32000,"message":"Request timeout"},"id":null}"#,
            );
            return;
        }

        let to_read = match expected_total_len {
            Some(target_len) => {
                let remaining = target_len.saturating_sub(buf.len());
                if remaining == 0 {
                    break;
                }
                remaining.min(chunk.len())
            }
            None => chunk.len(),
        };

        match stream.read(&mut chunk[..to_read]) {
            Ok(0) => break,
            Ok(n) => {
                if buf.len().saturating_add(n) > MAX_HTTP_BYTES {
                    send_http_response(
                        &mut stream,
                        "413 Payload Too Large",
                        r#"{"jsonrpc":"2.0","error":{"code":-32003,"message":"Payload too large"},"id":null}"#,
                    );
                    return;
                }
                buf.extend_from_slice(&chunk[..n]);
                if header_end.is_none() {
                    let sep_opt = buf
                        .windows(4)
                        .position(|w| w == b"\r\n\r\n")
                        .map(|p| (p, 4))
                        .or_else(|| buf.windows(2).position(|w| w == b"\n\n").map(|p| (p, 2)));
                    if let Some((pos, sep_len)) = sep_opt {
                        let h_end = pos + sep_len;
                        header_end = Some(h_end);
                        let headers_str = String::from_utf8_lossy(&buf[..pos]);
                        let mut parsed_len: Option<usize> = None;
                        let mut has_transfer_encoding = false;
                        for line in headers_str.lines().skip(1) {
                            if let Some((k, v)) = line.split_once(':') {
                                if k.trim().eq_ignore_ascii_case("Content-Length") {
                                    if parsed_len.is_some() {
                                        send_http_response(
                                            &mut stream,
                                            "400 Bad Request",
                                            r#"{"jsonrpc":"2.0","error":{"code":-32600,"message":"Duplicate Content-Length header"},"id":null}"#,
                                        );
                                        return;
                                    }
                                    let Ok(len) = v.trim().parse::<usize>() else {
                                        send_http_response(
                                            &mut stream,
                                            "400 Bad Request",
                                            r#"{"jsonrpc":"2.0","error":{"code":-32600,"message":"Invalid Content-Length header"},"id":null}"#,
                                        );
                                        return;
                                    };
                                    parsed_len = Some(len);
                                } else if k.trim().eq_ignore_ascii_case("Transfer-Encoding") {
                                    has_transfer_encoding = true;
                                }
                            }
                        }
                        let is_post = headers_str
                            .lines()
                            .next()
                            .map(|line| line.starts_with("POST "))
                            .unwrap_or(false);
                        if has_transfer_encoding || (is_post && parsed_len.is_none()) {
                            send_http_response(
                                &mut stream,
                                "400 Bad Request",
                                r#"{"jsonrpc":"2.0","error":{"code":-32600,"message":"Unsupported or missing HTTP framing"},"id":null}"#,
                            );
                            return;
                        }
                        content_length = parsed_len.unwrap_or(0);
                        if content_length > MAX_HTTP_BYTES {
                            send_http_response(
                                &mut stream,
                                "413 Payload Too Large",
                                r#"{"jsonrpc":"2.0","error":{"code":-32003,"message":"Content-Length exceeds 256KB limit"},"id":null}"#,
                            );
                            return;
                        }
                        let Some(total_len) = h_end.checked_add(content_length) else {
                            send_http_response(
                                &mut stream,
                                "400 Bad Request",
                                r#"{"jsonrpc":"2.0","error":{"code":-32600,"message":"Content-Length overflow"},"id":null}"#,
                            );
                            return;
                        };
                        if total_len > MAX_HTTP_BYTES {
                            send_http_response(
                                &mut stream,
                                "413 Payload Too Large",
                                r#"{"jsonrpc":"2.0","error":{"code":-32003,"message":"Payload too large"},"id":null}"#,
                            );
                            return;
                        }
                        expected_total_len = Some(total_len);
                    }
                }
                if let Some(target_len) = expected_total_len {
                    if buf.len() > target_len {
                        send_http_response(
                            &mut stream,
                            "400 Bad Request",
                            r#"{"jsonrpc":"2.0","error":{"code":-32600,"message":"Unexpected trailing bytes after HTTP body"},"id":null}"#,
                        );
                        return;
                    }
                    if buf.len() == target_len {
                        break;
                    }
                }
            }
            Err(ref e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                send_http_response(
                    &mut stream,
                    "408 Request Timeout",
                    r#"{"jsonrpc":"2.0","error":{"code":-32000,"message":"Socket read timed out"},"id":null}"#,
                );
                return;
            }
            Err(_) => return,
        }
    }

    let Some(h_end) = header_end else {
        return;
    };
    if let Some(target_len) = expected_total_len {
        if buf.len() < target_len {
            send_http_response(
                &mut stream,
                "400 Bad Request",
                r#"{"jsonrpc":"2.0","error":{"code":-32600,"message":"Incomplete HTTP request body"},"id":null}"#,
            );
            return;
        }
    }
    let head = String::from_utf8_lossy(&buf[..h_end]);
    let body = &buf[h_end..buf.len().min(h_end + content_length)];
    let (status, reply_body, include_body) = route_http_request(&head, body, &node, &broadcaster);
    let resp = format_http_response(status, &reply_body, include_body);
    let _ = stream.write_all(resp.as_bytes());
    let _ = stream.flush();
}

pub fn spawn_rpc_server(
    bind_addr: &str,
    node: SharedNode,
    broadcaster: Arc<PeerBroadcaster>,
    shutdown: Arc<AtomicBool>,
) -> Result<SocketAddr, String> {
    let listener =
        TcpListener::bind(bind_addr).map_err(|e| format!("RPC bind {} failed: {}", bind_addr, e))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("RPC nonblocking error: {}", e))?;
    let local_addr = listener.local_addr().map_err(|e| e.to_string())?;

    thread::spawn(move || {
        while !shutdown.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, _)) => {
                    let n = Arc::clone(&node);
                    let b = Arc::clone(&broadcaster);
                    thread::spawn(move || handle_http_client(stream, n, b));
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(30));
                }
                Err(_) => {
                    thread::sleep(Duration::from_millis(100));
                }
            }
        }
    });

    Ok(local_addr)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::fs;
    use std::sync::Mutex;
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::runtime::NetworkMode;

    fn test_node(label: &str) -> (SharedNode, Arc<PeerBroadcaster>, std::path::PathBuf) {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let wal = env::temp_dir().join(format!("eqx_rpc_http_{}_{}.wal", label, nanos));
        let state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        (Arc::new(Mutex::new(state)), PeerBroadcaster::new(), wal)
    }

    fn cleanup(wal: &std::path::Path) {
        let _ = fs::remove_file(wal);
        let _ = fs::remove_file(wal.with_extension("blocks"));
    }

    #[test]
    fn test_get_health_and_root_return_200_ok_json() {
        let (node, bc, wal) = test_node("health_root");

        let (status_health, body_health, inc_health) =
            route_http_request("GET /health HTTP/1.1\r\nHost: localhost\r\n\r\n", b"", &node, &bc);
        assert_eq!(status_health, "200 OK");
        assert!(inc_health);
        let json_health: Value = serde_json::from_str(&body_health).unwrap();
        assert_eq!(json_health["status"], "ok");
        assert_eq!(json_health["network"], "equinox-testnet");
        assert_eq!(json_health["chain_id"], 9333);

        let raw_health = format_http_response(status_health, &body_health, inc_health);
        assert!(raw_health.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(raw_health.contains("Content-Type: application/json\r\n"));

        let (status_root, body_root, inc_root) =
            route_http_request("GET / HTTP/1.1\r\nHost: localhost\r\n\r\n", b"", &node, &bc);
        assert_eq!(status_root, "200 OK");
        assert!(inc_root);
        let json_root: Value = serde_json::from_str(&body_root).unwrap();
        assert_eq!(json_root["jsonrpc"], "2.0");
        assert_eq!(json_root["result"]["network"], "equinox-testnet");
        assert_eq!(json_root["result"]["chain_id"], 9333);

        let (status_head, body_head, inc_head) =
            route_http_request("HEAD /health HTTP/1.1\r\nHost: localhost\r\n\r\n", b"", &node, &bc);
        assert_eq!(status_head, "200 OK");
        assert!(!inc_head);
        assert!(body_head.is_empty());

        let (status_post, body_post, inc_post) = route_http_request(
            "POST / HTTP/1.1\r\nHost: localhost\r\n\r\n",
            br#"{"jsonrpc":"2.0","method":"eqx_getChainInfo","params":[],"id":1}"#,
            &node,
            &bc,
        );
        assert_eq!(status_post, "200 OK");
        assert!(inc_post);
        let json_post: Value = serde_json::from_str(&body_post).unwrap();
        assert_eq!(json_post["result"]["network"], "equinox-testnet");

        cleanup(&wal);
    }
}
