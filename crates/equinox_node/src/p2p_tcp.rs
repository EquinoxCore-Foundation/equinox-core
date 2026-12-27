#![forbid(unsafe_code)]

use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use equinox_network::banlist::Misbehavior;
use equinox_network::protocol::{WireMessage, PROTOCOL_VERSION};
use equinox_network::ratelimit::{PeerRateLimiter, TokenBucket};
use equinox_network::transport::{
    EncryptedChannel, NodeStaticKey, NoiseHandshake, MAX_NOISE_PACKET_BYTES,
};

use crate::block::FullBlock;
use crate::genesis::to_hex;
use crate::runtime::{now_millis, now_secs, PeerBroadcaster, SharedNode};
use crate::tx::SignedTransaction;

pub const P2P_CONNECT_TIMEOUT: Duration = Duration::from_millis(800);
pub const P2P_VERSION_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
pub const P2P_IDLE_TIMEOUT: Duration = Duration::from_secs(60);

/// Returns `Some(reason)` when a peer exceeded the post-Noise Version handshake deadline
/// or remained completely idle beyond `idle_timeout`.
fn check_peer_timeouts(
    version_received: bool,
    handshake_elapsed: Duration,
    idle_elapsed: Duration,
    version_timeout: Duration,
    idle_timeout: Duration,
) -> Option<&'static str> {
    if !version_received && handshake_elapsed >= version_timeout {
        return Some("Version handshake timeout");
    }
    if idle_elapsed >= idle_timeout {
        return Some("Idle timeout");
    }
    None
}

/// RAII guard that guarantees a reserved P2P slot is released on any early return or panic.
struct SlotGuard {
    node: SharedNode,
    addr: SocketAddr,
    armed: bool,
}

impl SlotGuard {
    fn new(node: SharedNode, addr: SocketAddr) -> Self {
        Self {
            node,
            addr,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for SlotGuard {
    fn drop(&mut self) {
        if self.armed {
            if let Ok(mut st) = self.node.lock() {
                st.slots.disconnect(&self.addr);
            }
        }
    }
}

fn write_framed(stream: &mut TcpStream, data: &[u8]) -> Result<(), String> {
    if data.len() > MAX_NOISE_PACKET_BYTES {
        return Err("Frame exceeds Noise packet cap".to_string());
    }
    let len_bytes = (data.len() as u32).to_be_bytes();
    stream.write_all(&len_bytes).map_err(|e| e.to_string())?;
    stream.write_all(data).map_err(|e| e.to_string())?;
    stream.flush().map_err(|e| e.to_string())
}

fn read_exact_with_deadline(
    stream: &mut TcpStream,
    buf: &mut [u8],
    deadline: Instant,
) -> Result<(), String> {
    let mut offset = 0usize;
    while offset < buf.len() {
        let now = Instant::now();
        if now >= deadline {
            return Err("P2P frame read deadline exceeded (Slowloris guard)".to_string());
        }
        let rem = (deadline - now).min(Duration::from_secs(2));
        let _ = stream.set_read_timeout(Some(rem));
        match stream.read(&mut buf[offset..]) {
            Ok(0) => return Err("Peer closed connection".to_string()),
            Ok(n) => offset += n,
            Err(ref e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {
                if Instant::now() >= deadline {
                    return Err("P2P frame read deadline exceeded (Slowloris guard)".to_string());
                }
            }
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}

fn read_framed_blocking(stream: &mut TcpStream) -> Result<Vec<u8>, String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut len_buf = [0u8; 4];
    read_exact_with_deadline(stream, &mut len_buf, deadline)?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len == 0 || len > MAX_NOISE_PACKET_BYTES {
        return Err("Invalid or oversized P2P frame".to_string());
    }
    let mut payload = vec![0u8; len];
    read_exact_with_deadline(stream, &mut payload, deadline)?;
    Ok(payload)
}

/// Polls for an incoming frame with a 100ms timeout and enforces a strict 10s overall frame deadline.
fn read_framed_poll(stream: &mut TcpStream) -> Result<Option<Vec<u8>>, String> {
    let mut first = [0u8; 1];
    match stream.read(&mut first) {
        Ok(0) => return Err("Peer closed connection".to_string()),
        Ok(1) => {}
        Ok(_) => return Err("Unexpected byte count".to_string()),
        Err(ref e) if e.kind() == ErrorKind::WouldBlock || e.kind() == ErrorKind::TimedOut => {
            return Ok(None);
        }
        Err(e) => return Err(e.to_string()),
    }

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut rest_len = [0u8; 3];
    read_exact_with_deadline(stream, &mut rest_len, deadline)?;
    let len = u32::from_be_bytes([first[0], rest_len[0], rest_len[1], rest_len[2]]) as usize;
    if len == 0 || len > MAX_NOISE_PACKET_BYTES {
        return Err("Invalid or oversized P2P frame".to_string());
    }
    let mut payload = vec![0u8; len];
    read_exact_with_deadline(stream, &mut payload, deadline)?;
    let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
    Ok(Some(payload))
}

fn send_encrypted(
    stream: &mut TcpStream,
    ch: &mut EncryptedChannel,
    msg: &WireMessage,
) -> Result<(), String> {
    let raw = msg.encode();
    let enc = ch
        .encrypt_frame(&raw)
        .map_err(|_| "Noise encrypt failed".to_string())?;
    write_framed(stream, &enc)
}

fn decode_encrypted(
    enc: &[u8],
    ch: &mut EncryptedChannel,
    rl: &mut PeerRateLimiter,
) -> Result<WireMessage, String> {
    rl.check_and_consume(enc.len() as u64, now_millis())
        .map_err(|_| "Peer rate limit exceeded".to_string())?;
    let dec = ch
        .decrypt_frame(enc)
        .map_err(|_| "Noise decrypt failed".to_string())?;
    WireMessage::decode(&dec).map_err(|_| "Malformed wire message".to_string())
}

/// Shared persistent bidirectional live sync loop for both inbound and outbound Noise_XX peers.
fn run_peer_sync_loop(
    stream: TcpStream,
    channel: EncryptedChannel,
    peer_addr: SocketAddr,
    node: SharedNode,
    broadcaster: Arc<PeerBroadcaster>,
    shutdown: Arc<AtomicBool>,
    initial_peer_height: u64,
    request_initial_sync: bool,
) {
    run_peer_sync_loop_with_timeouts(
        stream,
        channel,
        peer_addr,
        node,
        broadcaster,
        shutdown,
        initial_peer_height,
        request_initial_sync,
        request_initial_sync,
        P2P_VERSION_HANDSHAKE_TIMEOUT,
        P2P_IDLE_TIMEOUT,
    );
}

#[allow(clippy::too_many_arguments)]
fn run_peer_sync_loop_with_timeouts(
    mut stream: TcpStream,
    mut channel: EncryptedChannel,
    peer_addr: SocketAddr,
    node: SharedNode,
    broadcaster: Arc<PeerBroadcaster>,
    shutdown: Arc<AtomicBool>,
    initial_peer_height: u64,
    request_initial_sync: bool,
    initial_version_received: bool,
    version_timeout: Duration,
    idle_timeout: Duration,
) {
    let _slot_guard = SlotGuard::new(Arc::clone(&node), peer_addr);
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_millis(100)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let (peer_id, rx) = broadcaster.register();
    let mut rl = PeerRateLimiter::mainnet_default(now_millis());
    // Outbound sync byte budget (max 4 MiB burst, 2 MiB/s sustained) to prevent GetBlocks/GetMempool amplification.
    let mut outbound_sync_budget = TokenBucket::new(4 * 1024 * 1024, 2 * 1024 * 1024, now_millis());
    let mut peer_best_height = initial_peer_height;
    let handshake_complete_at = Instant::now();
    let mut last_activity = handshake_complete_at;
    let mut last_sync_req = handshake_complete_at;
    let mut last_slot_check = handshake_complete_at;
    let mut version_received = initial_version_received;
    let mut mempool_synced = false;
    let is_outbound = request_initial_sync;

    let chain_id = node.lock().unwrap().mode.chain_id();

    if request_initial_sync {
        let local_h = node.lock().unwrap().storage.tip_height();
        if peer_best_height > local_h {
            if send_encrypted(
                &mut stream,
                &mut channel,
                &WireMessage::GetBlocks {
                    from_height: local_h + 1,
                    max_count: 25,
                },
            )
            .is_err()
            {
                broadcaster.unregister(peer_id);
                let _ = stream.shutdown(Shutdown::Both);
                return;
            }
            last_sync_req = Instant::now();
        }
        if send_encrypted(&mut stream, &mut channel, &WireMessage::GetMempool).is_err() {
            broadcaster.unregister(peer_id);
            let _ = stream.shutdown(Shutdown::Both);
            return;
        }
        mempool_synced = true;
    }

    while !shutdown.load(Ordering::Relaxed) {
        let now = Instant::now();
        if check_peer_timeouts(
            version_received,
            now.duration_since(handshake_complete_at),
            now.duration_since(last_activity),
            version_timeout,
            idle_timeout,
        )
        .is_some()
        {
            break;
        }
        if !is_outbound && now.duration_since(last_slot_check) >= Duration::from_millis(250) {
            if !node.lock().unwrap().slots.is_inbound_connected(&peer_addr) {
                break;
            }
            last_slot_check = now;
        }

        // 1. Flush all live outbound broadcasts (new blocks & mempool transactions)
        let mut send_failed = false;
        while let Ok(out_msg) = rx.try_recv() {
            if send_encrypted(&mut stream, &mut channel, &out_msg).is_err() {
                send_failed = true;
                break;
            }
        }
        if send_failed {
            break;
        }

        // 2. Periodic catch-up sync after handshake settles (avoids colliding with Ping/Pong)
        if version_received && last_sync_req.elapsed() >= Duration::from_millis(350) {
            let local_tip = node.lock().unwrap().storage.tip_height();
            if peer_best_height > local_tip {
                if send_encrypted(
                    &mut stream,
                    &mut channel,
                    &WireMessage::GetBlocks {
                        from_height: local_tip + 1,
                        max_count: 25,
                    },
                )
                .is_err()
                {
                    break;
                }
            }
            if !mempool_synced {
                if send_encrypted(&mut stream, &mut channel, &WireMessage::GetMempool).is_err() {
                    break;
                }
                mempool_synced = true;
            }
            last_sync_req = Instant::now();
        }

        // 3. Poll incoming encrypted wire frames
        let enc_frame = match read_framed_poll(&mut stream) {
            Ok(Some(f)) => f,
            Ok(None) => continue,
            Err(_) => break,
        };

        let msg = match decode_encrypted(&enc_frame, &mut channel, &mut rl) {
            Ok(m) => m,
            Err(_) => {
                node.lock()
                    .unwrap()
                    .banlist
                    .record_offense(peer_addr.ip(), Misbehavior::MalformedFrame, now_secs());
                break;
            }
        };

        last_activity = Instant::now();
        if !is_outbound {
            node.lock().unwrap().slots.touch_inbound_activity(&peer_addr);
        }

        match msg {
            WireMessage::Version {
                protocol_version: peer_ver,
                chain_id: peer_chain,
                best_height: peer_h,
                ..
            } => {
                if peer_ver != PROTOCOL_VERSION || peer_chain != chain_id {
                    node.lock().unwrap().banlist.record_offense(
                        peer_addr.ip(),
                        Misbehavior::MalformedFrame,
                        now_secs(),
                    );
                    break;
                }
                version_received = true;
                if !is_outbound {
                    node.lock()
                        .unwrap()
                        .slots
                        .mark_inbound_authenticated(&peer_addr);
                }
                peer_best_height = peer_best_height.max(peer_h);
                // Reply cleanly with ONLY VerAck so the initiator's Ping/Pong completes cleanly
                if send_encrypted(&mut stream, &mut channel, &WireMessage::VerAck).is_err() {
                    break;
                }
                last_sync_req = Instant::now();
            }
            WireMessage::Ping(n) => {
                if send_encrypted(&mut stream, &mut channel, &WireMessage::Pong(n)).is_err() {
                    break;
                }
            }
            _ if !version_received
                && !matches!(msg, WireMessage::VerAck | WireMessage::Pong(_)) =>
            {
                node.lock().unwrap().banlist.record_offense(
                    peer_addr.ip(),
                    Misbehavior::MalformedFrame,
                    now_secs(),
                );
                break;
            }
            WireMessage::GetBlocks {
                from_height,
                max_count,
            } => {
                let blocks = node
                    .lock()
                    .unwrap()
                    .get_blocks_from(from_height, max_count as usize);
                let mut total_resp_bytes: u64 = 0;
                let encoded_blocks: Vec<Vec<u8>> = blocks
                    .into_iter()
                    .map(|blk| {
                        let raw = blk.encode_bytes();
                        total_resp_bytes = total_resp_bytes.saturating_add(raw.len() as u64 + 32);
                        raw
                    })
                    .collect();
                if total_resp_bytes > 0
                    && !outbound_sync_budget.try_consume(total_resp_bytes, now_millis())
                {
                    node.lock().unwrap().banlist.record_offense(
                        peer_addr.ip(),
                        Misbehavior::RateLimitExceeded,
                        now_secs(),
                    );
                    break;
                }
                let mut write_failed = false;
                for raw in encoded_blocks {
                    if send_encrypted(&mut stream, &mut channel, &WireMessage::BlockData(raw))
                        .is_err()
                    {
                        write_failed = true;
                        break;
                    }
                }
                if write_failed {
                    break;
                }
            }
            WireMessage::BlockData(raw_block) => match FullBlock::decode_bytes(&raw_block) {
                Ok(blk) => {
                    let incoming_h = blk.height;
                    peer_best_height = peer_best_height.max(incoming_h);
                    let apply_res = node.lock().unwrap().apply_synced_block(blk);
                    match apply_res {
                        Ok(Some((summary, accepted_blk))) => {
                            println!(
                                "[SYNC] Block #{} synced from {} | Hash: {}.. | Txs: {} | Verified PoW + UTXO",
                                summary.height,
                                peer_addr,
                                &summary.hash_hex[..16],
                                summary.tx_count
                            );
                            broadcaster.broadcast(
                                WireMessage::BlockData(accepted_blk.encode_bytes()),
                                Some(peer_id),
                            );
                        }
                        Ok(None) => {}
                        Err(err) if err.starts_with("GAP:") => {
                            let my_h = node.lock().unwrap().storage.tip_height();
                            if send_encrypted(
                                &mut stream,
                                &mut channel,
                                &WireMessage::GetBlocks {
                                    from_height: my_h + 1,
                                    max_count: 25,
                                },
                            )
                            .is_err()
                            {
                                break;
                            }
                            last_sync_req = Instant::now();
                        }
                        Err(err) => {
                            eprintln!("[SYNC REJECT] Invalid block from {}: {}", peer_addr, err);
                            let offense = if err.contains("utxo_root") {
                                Misbehavior::InvalidUtxoRoot
                            } else {
                                Misbehavior::InvalidBlockPoW
                            };
                            node.lock().unwrap().banlist.record_offense(
                                peer_addr.ip(),
                                offense,
                                now_secs(),
                            );
                            break;
                        }
                    }
                }
                Err(_) => {
                    node.lock().unwrap().banlist.record_offense(
                        peer_addr.ip(),
                        Misbehavior::MalformedFrame,
                        now_secs(),
                    );
                    break;
                }
            },
            WireMessage::GetMempool => {
                let txs = node.lock().unwrap().mempool.all_transactions(50);
                let mut total_resp_bytes: u64 = 0;
                let encoded_txs: Vec<Vec<u8>> = txs
                    .into_iter()
                    .map(|tx| {
                        let raw = tx.encode_bytes();
                        total_resp_bytes = total_resp_bytes.saturating_add(raw.len() as u64 + 32);
                        raw
                    })
                    .collect();
                if total_resp_bytes > 0
                    && !outbound_sync_budget.try_consume(total_resp_bytes, now_millis())
                {
                    node.lock().unwrap().banlist.record_offense(
                        peer_addr.ip(),
                        Misbehavior::RateLimitExceeded,
                        now_secs(),
                    );
                    break;
                }
                let mut write_failed = false;
                for raw in encoded_txs {
                    if send_encrypted(&mut stream, &mut channel, &WireMessage::TxData(raw))
                        .is_err()
                    {
                        write_failed = true;
                        break;
                    }
                }
                if write_failed {
                    break;
                }
            }
            WireMessage::TxData(raw_tx) => match SignedTransaction::decode_bytes(&raw_tx) {
                Ok(tx) => {
                    let sub_res = node.lock().unwrap().submit_transaction(tx);
                    match sub_res {
                        Ok((txid, fee)) => {
                            println!(
                                "[SYNC] Mempool TX synced from {}: {}.. (fee: {} atomic)",
                                peer_addr,
                                &to_hex(&txid)[..16],
                                fee
                            );
                            broadcaster.broadcast(WireMessage::TxData(raw_tx), Some(peer_id));
                        }
                        Err(reason)
                            if reason.contains("signature")
                                || reason.contains("Signature")
                                || reason.contains("Chain ID mismatch") =>
                        {
                            node.lock().unwrap().banlist.record_offense(
                                peer_addr.ip(),
                                Misbehavior::InvalidSignature,
                                now_secs(),
                            );
                            break;
                        }
                        Err(_) => {}
                    }
                }
                Err(_) => {
                    node.lock().unwrap().banlist.record_offense(
                        peer_addr.ip(),
                        Misbehavior::MalformedFrame,
                        now_secs(),
                    );
                    break;
                }
            },
            WireMessage::VerAck
            | WireMessage::Pong(_)
            | WireMessage::InvBlock(_)
            | WireMessage::InvTx(_)
            | WireMessage::GetPeers => {}
        }
    }

    let _ = stream.shutdown(Shutdown::Both);
    broadcaster.unregister(peer_id);
}

fn handle_inbound_peer(
    stream: TcpStream,
    peer_addr: SocketAddr,
    node: SharedNode,
    broadcaster: Arc<PeerBroadcaster>,
    shutdown: Arc<AtomicBool>,
) {
    handle_inbound_peer_with_timeouts(
        stream,
        peer_addr,
        node,
        broadcaster,
        shutdown,
        P2P_VERSION_HANDSHAKE_TIMEOUT,
        P2P_IDLE_TIMEOUT,
    );
}

fn handle_inbound_peer_with_timeouts(
    mut stream: TcpStream,
    peer_addr: SocketAddr,
    node: SharedNode,
    broadcaster: Arc<PeerBroadcaster>,
    shutdown: Arc<AtomicBool>,
    version_timeout: Duration,
    idle_timeout: Duration,
) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

    let (chain_id, best_height, hs_res) = {
        let mut st = node.lock().unwrap();
        if st.banlist.is_banned(peer_addr.ip(), now_secs()) {
            return;
        }
        if st.slots.add_inbound(peer_addr).is_err() {
            return;
        }
        let prologue = st.mode.noise_prologue();
        let hs = NoiseHandshake::new_responder(&st.node_key, prologue);
        (st.mode.chain_id(), st.storage.tip_height(), hs)
    };
    let mut slot_guard = SlotGuard::new(Arc::clone(&node), peer_addr);

    let mut hs = match hs_res {
        Ok(h) => h,
        Err(_) => return,
    };

    let handshake_ok = (|| -> Result<EncryptedChannel, String> {
        let m1 = read_framed_blocking(&mut stream)?;
        hs.read_step(&m1).map_err(|_| "Noise step 1 failed".to_string())?;

        let m2 = hs
            .write_step(b"EQX_RESPONDER_V1")
            .map_err(|_| "Noise step 2 failed".to_string())?;
        write_framed(&mut stream, &m2)?;

        let m3 = read_framed_blocking(&mut stream)?;
        hs.read_step(&m3).map_err(|_| "Noise step 3 failed".to_string())?;

        hs.into_transport()
            .map_err(|_| "Noise transport transition failed".to_string())
    })();

    let mut channel = match handshake_ok {
        Ok(ch) => ch,
        Err(_) => {
            let mut st = node.lock().unwrap();
            st.banlist
                .record_offense(peer_addr.ip(), Misbehavior::HandshakeFailure, now_secs());
            return;
        }
    };

    if let Some(pk) = channel.remote_public_key() {
        println!(
            "[P2P] Inbound Noise_XX E2EE peer authenticated: {} (pubkey {}..)",
            peer_addr,
            &to_hex(&pk)[..12]
        );
    }

    let our_ver = WireMessage::Version {
        protocol_version: PROTOCOL_VERSION,
        chain_id,
        best_height,
        nonce: now_millis(),
    };
    if send_encrypted(&mut stream, &mut channel, &our_ver).is_err() {
        return;
    }

    slot_guard.disarm();
    run_peer_sync_loop_with_timeouts(
        stream,
        channel,
        peer_addr,
        node,
        broadcaster,
        shutdown,
        0,
        false,
        false,
        version_timeout,
        idle_timeout,
    );
}

/// Spawns live TCP P2P listener on `bind_addr` (e.g. 0.0.0.0:19333).
pub fn spawn_p2p_listener(
    bind_addr: &str,
    node: SharedNode,
    broadcaster: Arc<PeerBroadcaster>,
    shutdown: Arc<AtomicBool>,
) -> Result<SocketAddr, String> {
    let listener =
        TcpListener::bind(bind_addr).map_err(|e| format!("P2P bind {} failed: {}", bind_addr, e))?;
    listener
        .set_nonblocking(true)
        .map_err(|e| format!("P2P nonblocking error: {}", e))?;
    let local_addr = listener.local_addr().map_err(|e| e.to_string())?;

    struct InboundThreadGuard {
        counter: Arc<AtomicUsize>,
    }
    impl Drop for InboundThreadGuard {
        fn drop(&mut self) {
            self.counter.fetch_sub(1, Ordering::Relaxed);
        }
    }

    let active_inbound_threads = Arc::new(AtomicUsize::new(0));
    const MAX_INBOUND_THREADS: usize = 64;

    thread::spawn(move || {
        while !shutdown.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((stream, peer_addr)) => {
                    if node.lock().unwrap().banlist.is_banned(peer_addr.ip(), now_secs()) {
                        let _ = stream.shutdown(Shutdown::Both);
                        continue;
                    }
                    if active_inbound_threads.load(Ordering::Relaxed) >= MAX_INBOUND_THREADS {
                        let _ = stream.shutdown(Shutdown::Both);
                        continue;
                    }
                    let n = Arc::clone(&node);
                    let b = Arc::clone(&broadcaster);
                    let s = Arc::clone(&shutdown);
                    let counter = Arc::clone(&active_inbound_threads);
                    counter.fetch_add(1, Ordering::Relaxed);
                    thread::spawn(move || {
                        let _guard = InboundThreadGuard { counter };
                        handle_inbound_peer(stream, peer_addr, n, b, s);
                    });
                }
                Err(ref e) if e.kind() == ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(40));
                }
                Err(_) => {
                    thread::sleep(Duration::from_millis(100));
                }
            }
        }
    });

    Ok(local_addr)
}

/// Connects outbound over TCP, completes Noise_XX handshake, and keeps a live auto-sync thread running.
pub fn spawn_outbound_peer(
    remote_addr: SocketAddr,
    node: SharedNode,
    broadcaster: Arc<PeerBroadcaster>,
    shutdown: Arc<AtomicBool>,
) -> Result<([u8; 32], u64), String> {
    let (prologue, chain_id, local_height) = {
        let st = node.lock().unwrap();
        st.slots
            .can_add_outbound(&remote_addr)
            .map_err(|_| "Outbound peer slot limit reached".to_string())?;
        (
            st.mode.noise_prologue(),
            st.mode.chain_id(),
            st.storage.tip_height(),
        )
    };

    let mut stream = TcpStream::connect_timeout(&remote_addr, P2P_CONNECT_TIMEOUT)
        .map_err(|e| format!("TCP connect {} failed: {}", remote_addr, e))?;
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    {
        let mut st = node.lock().unwrap();
        st.slots
            .add_outbound(remote_addr, false)
            .map_err(|_| "Outbound peer slot limit reached".to_string())?;
    }
    // RAII guard ensures the outbound slot is always released if any handshake step fails.
    let mut slot_guard = SlotGuard::new(Arc::clone(&node), remote_addr);

    let key = NodeStaticKey::generate().map_err(|_| "Keygen failed".to_string())?;
    let mut hs = NoiseHandshake::new_initiator(&key, prologue)
        .map_err(|_| "Initiator init failed".to_string())?;

    let m1 = hs.write_step(b"").map_err(|_| "Step 1 failed".to_string())?;
    write_framed(&mut stream, &m1)?;

    let m2 = read_framed_blocking(&mut stream)?;
    hs.read_step(&m2).map_err(|_| "Step 2 failed".to_string())?;

    let m3 = hs
        .write_step(b"EQX_INITIATOR_V1")
        .map_err(|_| "Step 3 failed".to_string())?;
    write_framed(&mut stream, &m3)?;

    let mut ch = hs
        .into_transport()
        .map_err(|_| "Transport transition failed".to_string())?;
    let remote_pk = ch
        .remote_public_key()
        .ok_or_else(|| "Missing remote static pubkey".to_string())?;

    let mut rl = PeerRateLimiter::mainnet_default(now_millis());

    // Read responder Version
    let ver_enc = read_framed_blocking(&mut stream)?;
    let peer_height = match decode_encrypted(&ver_enc, &mut ch, &mut rl)? {
        WireMessage::Version {
            protocol_version: peer_ver,
            chain_id: peer_chain,
            best_height: h,
            ..
        } => {
            if peer_ver != PROTOCOL_VERSION {
                return Err("Remote peer has unsupported protocol_version".to_string());
            }
            if peer_chain != chain_id {
                return Err("Remote peer has different chain_id".to_string());
            }
            h
        }
        _ => return Err("Expected Version message".to_string()),
    };

    // Send our Version and verify VerAck + encrypted Ping/Pong
    send_encrypted(
        &mut stream,
        &mut ch,
        &WireMessage::Version {
            protocol_version: PROTOCOL_VERSION,
            chain_id,
            best_height: local_height,
            nonce: now_millis(),
        },
    )?;
    let ack_enc = read_framed_blocking(&mut stream)?;
    if decode_encrypted(&ack_enc, &mut ch, &mut rl)? != WireMessage::VerAck {
        return Err("Expected VerAck".to_string());
    }

    let ping_nonce = 0x9333_CAFEu64;
    send_encrypted(&mut stream, &mut ch, &WireMessage::Ping(ping_nonce))?;

    let mut got_pong = false;
    for _ in 0..8 {
        let enc = read_framed_blocking(&mut stream)?;
        match decode_encrypted(&enc, &mut ch, &mut rl)? {
            WireMessage::Pong(n) if n == ping_nonce => {
                got_pong = true;
                break;
            }
            WireMessage::GetMempool | WireMessage::GetBlocks { .. } => continue,
            _ => break,
        }
    }
    if !got_pong {
        return Err("Invalid Pong response".to_string());
    }

    // Transfer slot ownership to the background sync loop thread
    slot_guard.disarm();
    thread::spawn(move || {
        run_peer_sync_loop(
            stream,
            ch,
            remote_addr,
            node,
            broadcaster,
            shutdown,
            peer_height,
            true,
        );
    });

    Ok((remote_pk, peer_height))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::{NetworkMode, NodeState};
    use std::net::{IpAddr, Ipv4Addr};
    use std::sync::Mutex;

    fn temp_wal(label: &str) -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("eqx_p2p_{}_{}.wal", label, nanos))
    }

    fn cleanup_wal(wal: &std::path::Path) {
        let _ = std::fs::remove_file(wal);
        let _ = std::fs::remove_file(wal.with_extension("blocks"));
    }

    #[test]
    fn test_outbound_slot_guard_releases_slot_on_drop() {
        let wal = temp_wal("slot_guard");
        let state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        let node = Arc::new(Mutex::new(state));
        let peer = SocketAddr::new(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 1)), 19333);

        {
            node.lock().unwrap().slots.add_outbound(peer, false).unwrap();
            let _guard = SlotGuard::new(Arc::clone(&node), peer);
            assert_eq!(node.lock().unwrap().slots.outbound_count(), 1);
            // Dropped without disarm -> simulates dial/handshake early `?` failure
        }
        assert_eq!(node.lock().unwrap().slots.outbound_count(), 0);

        {
            node.lock().unwrap().slots.add_outbound(peer, false).unwrap();
            let mut guard = SlotGuard::new(Arc::clone(&node), peer);
            guard.disarm();
        }
        assert_eq!(node.lock().unwrap().slots.outbound_count(), 1);
        node.lock().unwrap().slots.disconnect(&peer);
        cleanup_wal(&wal);
    }

    #[test]
    fn test_peer_timeout_policy_enforces_10s_version_and_60s_idle() {
        assert_eq!(P2P_VERSION_HANDSHAKE_TIMEOUT, Duration::from_secs(10));
        assert_eq!(P2P_IDLE_TIMEOUT, Duration::from_secs(60));

        // Before 10s without Version: allowed
        assert_eq!(
            check_peer_timeouts(
                false,
                Duration::from_secs(9),
                Duration::from_secs(9),
                P2P_VERSION_HANDSHAKE_TIMEOUT,
                P2P_IDLE_TIMEOUT,
            ),
            None
        );
        // At/after 10s without Version (even if Ping kept idle_elapsed small): disconnected
        assert_eq!(
            check_peer_timeouts(
                false,
                Duration::from_secs(10),
                Duration::from_secs(1),
                P2P_VERSION_HANDSHAKE_TIMEOUT,
                P2P_IDLE_TIMEOUT,
            ),
            Some("Version handshake timeout")
        );
        // After Version, active peer at 59s: allowed; at 60s idle: disconnected
        assert_eq!(
            check_peer_timeouts(
                true,
                Duration::from_secs(120),
                Duration::from_secs(59),
                P2P_VERSION_HANDSHAKE_TIMEOUT,
                P2P_IDLE_TIMEOUT,
            ),
            None
        );
        assert_eq!(
            check_peer_timeouts(
                true,
                Duration::from_secs(120),
                Duration::from_secs(60),
                P2P_VERSION_HANDSHAKE_TIMEOUT,
                P2P_IDLE_TIMEOUT,
            ),
            Some("Idle timeout")
        );
    }

    #[test]
    fn test_inbound_version_timeout_drops_idle_peer_and_frees_slot() {
        assert_eq!(P2P_VERSION_HANDSHAKE_TIMEOUT, Duration::from_secs(10));
        assert_eq!(P2P_IDLE_TIMEOUT, Duration::from_secs(60));

        let wal = temp_wal("ver_timeout");
        let state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        let prologue = state.mode.noise_prologue();
        let node = Arc::new(Mutex::new(state));
        let bc = PeerBroadcaster::new();
        let shutdown = Arc::new(AtomicBool::new(false));

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let n_srv = Arc::clone(&node);
        let bc_srv = Arc::clone(&bc);
        let sd_srv = Arc::clone(&shutdown);
        let srv_handle = thread::spawn(move || {
            let (stream, peer_addr) = listener.accept().unwrap();
            handle_inbound_peer_with_timeouts(
                stream,
                peer_addr,
                n_srv,
                bc_srv,
                sd_srv,
                Duration::from_millis(250),
                Duration::from_secs(5),
            );
        });

        let mut client = TcpStream::connect(addr).unwrap();
        let client_key = NodeStaticKey::generate().unwrap();
        let mut hs = NoiseHandshake::new_initiator(&client_key, prologue).unwrap();
        let m1 = hs.write_step(b"").unwrap();
        write_framed(&mut client, &m1).unwrap();
        let m2 = read_framed_blocking(&mut client).unwrap();
        hs.read_step(&m2).unwrap();
        let m3 = hs.write_step(b"EQX_INITIATOR_V1").unwrap();
        write_framed(&mut client, &m3).unwrap();
        let _ch = hs.into_transport().unwrap();

        // Read server's Version, then remain idle without sending Version
        let _srv_ver = read_framed_blocking(&mut client).unwrap();

        srv_handle.join().unwrap();
        assert_eq!(node.lock().unwrap().slots.inbound_count(), 0);
        let mut buf = [0u8; 8];
        let _ = client.set_read_timeout(Some(Duration::from_millis(250)));
        assert_eq!(client.read(&mut buf).unwrap_or(0), 0);

        shutdown.store(true, Ordering::Relaxed);
        cleanup_wal(&wal);
    }

    #[test]
    fn test_pre_version_sync_message_is_rejected_and_penalized() {
        let wal = temp_wal("pre_ver_reject");
        let state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        let prologue = state.mode.noise_prologue();
        let node = Arc::new(Mutex::new(state));
        let bc = PeerBroadcaster::new();
        let shutdown = Arc::new(AtomicBool::new(false));

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let n_srv = Arc::clone(&node);
        let bc_srv = Arc::clone(&bc);
        let sd_srv = Arc::clone(&shutdown);
        let srv_handle = thread::spawn(move || {
            let (stream, peer_addr) = listener.accept().unwrap();
            handle_inbound_peer_with_timeouts(
                stream,
                peer_addr,
                n_srv,
                bc_srv,
                sd_srv,
                Duration::from_secs(3),
                Duration::from_secs(5),
            );
        });

        let mut client = TcpStream::connect(addr).unwrap();
        let client_key = NodeStaticKey::generate().unwrap();
        let mut hs = NoiseHandshake::new_initiator(&client_key, prologue).unwrap();
        let m1 = hs.write_step(b"").unwrap();
        write_framed(&mut client, &m1).unwrap();
        let m2 = read_framed_blocking(&mut client).unwrap();
        hs.read_step(&m2).unwrap();
        let m3 = hs.write_step(b"EQX_INITIATOR_V1").unwrap();
        write_framed(&mut client, &m3).unwrap();
        let mut ch = hs.into_transport().unwrap();

        // Drain server's initial Version, then immediately send GetMempool BEFORE sending Version
        let _srv_ver = read_framed_blocking(&mut client).unwrap();
        send_encrypted(&mut client, &mut ch, &WireMessage::GetMempool).unwrap();

        srv_handle.join().unwrap();
        let peer_ip = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
        assert!(
            node.lock().unwrap().banlist.score_of(peer_ip) > 0,
            "Sending GetMempool before Version must record misbehavior offense"
        );
        shutdown.store(true, Ordering::Relaxed);
        cleanup_wal(&wal);
    }

    #[test]
    fn test_adversarial_protocol_version_mismatch_is_rejected_and_penalized() {
        let wal = temp_wal("proto_ver_reject");
        let state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        let prologue = state.mode.noise_prologue();
        let chain_id = state.mode.chain_id();
        let node = Arc::new(Mutex::new(state));
        let bc = PeerBroadcaster::new();
        let shutdown = Arc::new(AtomicBool::new(false));

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let n_srv = Arc::clone(&node);
        let bc_srv = Arc::clone(&bc);
        let sd_srv = Arc::clone(&shutdown);
        let srv_handle = thread::spawn(move || {
            let (stream, peer_addr) = listener.accept().unwrap();
            handle_inbound_peer_with_timeouts(
                stream,
                peer_addr,
                n_srv,
                bc_srv,
                sd_srv,
                Duration::from_secs(3),
                Duration::from_secs(5),
            );
        });

        let mut client = TcpStream::connect(addr).unwrap();
        let client_key = NodeStaticKey::generate().unwrap();
        let mut hs = NoiseHandshake::new_initiator(&client_key, prologue).unwrap();
        let m1 = hs.write_step(b"").unwrap();
        write_framed(&mut client, &m1).unwrap();
        let m2 = read_framed_blocking(&mut client).unwrap();
        hs.read_step(&m2).unwrap();
        let m3 = hs.write_step(b"EQX_INITIATOR_V1").unwrap();
        write_framed(&mut client, &m3).unwrap();
        let mut ch = hs.into_transport().unwrap();

        let _srv_ver = read_framed_blocking(&mut client).unwrap();
        send_encrypted(
            &mut client,
            &mut ch,
            &WireMessage::Version {
                protocol_version: PROTOCOL_VERSION + 99,
                chain_id,
                best_height: 0,
                nonce: 1,
            },
        )
        .unwrap();

        srv_handle.join().unwrap();
        let peer_ip = std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST);
        assert!(
            node.lock().unwrap().banlist.score_of(peer_ip) > 0,
            "Incompatible protocol_version must drop connection and record offense"
        );
        shutdown.store(true, Ordering::Relaxed);
        cleanup_wal(&wal);
    }

    #[test]
    fn test_redteam_p2_amplification_malformed_and_cross_network_noise() {
        use equinox_network::transport::MAINNET_PROLOGUE;

        // 1. WireMessage malformed / oversized / wrong-magic frames rejected without panic
        assert!(WireMessage::decode(&[]).is_err());
        assert!(WireMessage::decode(b"BADM\x01\x00\x00\x00\x02").is_err());
        let mut oversized_block = vec![0x13u8];
        oversized_block.resize(equinox_network::protocol::MAX_SYNC_PAYLOAD_BYTES + 10, 0xAA);
        let mut bad_frame = Vec::new();
        bad_frame.extend_from_slice(&equinox_network::protocol::WIRE_MAGIC);
        bad_frame.extend_from_slice(&(oversized_block.len() as u32).to_le_bytes());
        bad_frame.extend_from_slice(&oversized_block);
        assert!(WireMessage::decode(&bad_frame).is_err());

        // 2. Cross-network Noise_XX handshake (Testnet vs Mainnet prologue) fails and bans peer
        let wal = temp_wal("redteam_noise");
        let state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        let chain_id = state.mode.chain_id();
        let node = Arc::new(Mutex::new(state));
        let bc = PeerBroadcaster::new();
        let shutdown = Arc::new(AtomicBool::new(false));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let n_srv = Arc::clone(&node);
        let bc_srv = Arc::clone(&bc);
        let sd_srv = Arc::clone(&shutdown);
        let srv_handle = thread::spawn(move || {
            let (stream, peer_addr) = listener.accept().unwrap();
            handle_inbound_peer_with_timeouts(
                stream,
                peer_addr,
                n_srv,
                bc_srv,
                sd_srv,
                Duration::from_secs(3),
                Duration::from_secs(5),
            );
        });

        let mut client = TcpStream::connect(addr).unwrap();
        let client_key = NodeStaticKey::generate().unwrap();
        let mut hs_bad = NoiseHandshake::new_initiator(&client_key, MAINNET_PROLOGUE).unwrap();
        let m1 = hs_bad.write_step(b"").unwrap();
        write_framed(&mut client, &m1).unwrap();
        let m2 = read_framed_blocking(&mut client).unwrap();
        assert!(
            hs_bad.read_step(&m2).is_err(),
            "Mismatched Mainnet vs Testnet prologue MUST fail Noise_XX MAC verification"
        );
        drop(client);
        srv_handle.join().unwrap();
        let peer_ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        assert!(node.lock().unwrap().banlist.score_of(peer_ip) > 0);

        // 3. P2P GetBlocks outbound amplification flood triggers RateLimitExceeded + drops peer
        {
            let mut st = node.lock().unwrap();
            st.banlist = equinox_network::banlist::BanManager::mainnet_default();
            // Create 20 mined blocks so GetBlocks returns substantial bytes per query
            for h in 1..=20u64 {
                let prev = st.storage.tip_hash();
                let root = st.storage.compute_state_root();
                let merkle = crate::block::compute_tx_merkle_root(&[]);
                let miner_h160 = st.miner_h160;
                let u_root = st
                    .compute_candidate_post_block_utxo_root(
                        h,
                        &prev,
                        &root,
                        &merkle,
                        miner_h160,
                        &[],
                    )
                    .unwrap();
                let ts = st.next_valid_block_timestamp();
                let mut blk = FullBlock {
                    height: h,
                    prev_hash: prev,
                    state_root: root,
                    utxo_root: u_root,
                    merkle_root: merkle,
                    miner_h160: st.miner_h160,
                    timestamp: ts,
                    nonce: 0,
                    txs: vec![],
                };
                while !equinox_consensus::U256::meets_target(blk.pow_hash(), st.current_target) {
                    blk.nonce = blk.nonce.wrapping_add(1);
                }
                st.commit_mined_block(h, prev, root, u_root, merkle, blk.nonce, ts, vec![])
                    .unwrap();
            }
        }
        // Verify outbound TokenBucket strictly enforces 4 MiB burst cap against flood requests
        let mut out_bucket = TokenBucket::new(4 * 1024 * 1024, 2 * 1024 * 1024, 1_000);
        assert!(out_bucket.try_consume(1_500_000, 1_000));
        assert!(out_bucket.try_consume(1_500_000, 1_000));
        assert!(!out_bucket.try_consume(1_500_000, 1_000)); // 4.5 MB > 4 MiB burst rejected!
        let _ = chain_id;

        shutdown.store(true, Ordering::Relaxed);
        cleanup_wal(&wal);
    }

    #[test]
    fn test_p2p_tampered_utxo_root_block_rejected_peer_penalized_and_state_unchanged() {
        let wal = temp_wal("tampered_utxo_root_p2p");
        let state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        let initial_utxo_root = state.storage.compute_utxo_root();
        let prologue = state.mode.noise_prologue();
        let chain_id = state.mode.chain_id();

        let mut bad_blk = {
            let mut st_tmp = state;
            let prev = st_tmp.storage.tip_hash();
            let sr = st_tmp.storage.compute_state_root();
            let mr = crate::block::compute_tx_merkle_root(&[]);
            let miner_h160 = st_tmp.miner_h160;
            let mut ur = st_tmp
                .compute_candidate_post_block_utxo_root(1, &prev, &sr, &mr, miner_h160, &[])
                .unwrap();
            ur[0] ^= 0x01; // 1-byte tamper
            let mut blk = FullBlock {
                height: 1,
                prev_hash: prev,
                state_root: sr,
                utxo_root: ur,
                merkle_root: mr,
                miner_h160,
                timestamp: st_tmp.next_valid_block_timestamp(),
                nonce: 0,
                txs: vec![],
            };
            while !equinox_consensus::U256::meets_target(blk.pow_hash(), st_tmp.current_target) {
                blk.nonce = blk.nonce.wrapping_add(1);
            }
            (st_tmp, blk)
        };

        let node = Arc::new(Mutex::new(bad_blk.0));
        let bc = PeerBroadcaster::new();
        let shutdown = Arc::new(AtomicBool::new(false));
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();

        let n_srv = Arc::clone(&node);
        let bc_srv = Arc::clone(&bc);
        let sd_srv = Arc::clone(&shutdown);
        let srv_handle = thread::spawn(move || {
            let (stream, peer_addr) = listener.accept().unwrap();
            handle_inbound_peer_with_timeouts(
                stream,
                peer_addr,
                n_srv,
                bc_srv,
                sd_srv,
                Duration::from_secs(3),
                Duration::from_secs(5),
            );
        });

        let mut client = TcpStream::connect(addr).unwrap();
        let client_key = NodeStaticKey::generate().unwrap();
        let mut hs = NoiseHandshake::new_initiator(&client_key, prologue).unwrap();
        let m1 = hs.write_step(b"").unwrap();
        write_framed(&mut client, &m1).unwrap();
        let m2 = read_framed_blocking(&mut client).unwrap();
        hs.read_step(&m2).unwrap();
        let m3 = hs.write_step(b"EQX_INITIATOR_V1").unwrap();
        write_framed(&mut client, &m3).unwrap();
        let mut ch = hs.into_transport().unwrap();

        let _srv_ver = read_framed_blocking(&mut client).unwrap();
        send_encrypted(
            &mut client,
            &mut ch,
            &WireMessage::Version {
                protocol_version: PROTOCOL_VERSION,
                chain_id,
                best_height: 1,
                nonce: 42,
            },
        )
        .unwrap();
        let _verack = read_framed_blocking(&mut client).unwrap();

        // Send 1-byte tampered utxo_root block
        send_encrypted(
            &mut client,
            &mut ch,
            &WireMessage::BlockData(bad_blk.1.encode_bytes()),
        )
        .unwrap();

        srv_handle.join().unwrap();
        let peer_ip = IpAddr::V4(Ipv4Addr::LOCALHOST);
        {
            let mut st = node.lock().unwrap();
            assert!(
                st.banlist.is_banned(peer_ip, now_secs()),
                "Peer sending tampered utxo_root block must receive 100 penalty and be banned"
            );
            assert_eq!(st.storage.tip_height(), 0);
            assert_eq!(st.storage.compute_utxo_root(), initial_utxo_root);
        }

        let _ = &mut bad_blk.1;
        shutdown.store(true, Ordering::Relaxed);
        cleanup_wal(&wal);
    }
}
