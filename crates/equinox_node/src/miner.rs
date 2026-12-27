#![forbid(unsafe_code)]

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use equinox_consensus::U256;
use equinox_network::protocol::WireMessage;

use crate::block::{
    compute_header_pow_hash, compute_tx_merkle_root, FullBlock, MAX_BLOCK_TXS, POW_MEMORY_KIB,
};
use crate::runtime::{now_secs, BlockSummary, NodeState, PeerBroadcaster, SharedNode};
use crate::tx::SignedTransaction;

/// Configuration for the Testnet (`chain_id == 9333`) Auto-Block Sealer.
#[derive(Debug, Clone, Copy)]
pub struct AutoSealerConfig {
    /// Interval between mempool checks (default: 3s).
    pub poll_interval: Duration,
}

impl Default for AutoSealerConfig {
    fn default() -> Self {
        Self {
            poll_interval: Duration::from_secs(3),
        }
    }
}

fn sleep_interruptible(duration: Duration, shutdown: &AtomicBool) {
    let step = Duration::from_millis(50);
    let mut slept = Duration::ZERO;
    while slept < duration && !shutdown.load(Ordering::Relaxed) {
        let chunk = step.min(duration - slept);
        thread::sleep(chunk);
        slept += chunk;
    }
}

/// Mines one valid PoW block using a single worker (preserved for unit tests).
pub fn mine_one_block(
    node: &SharedNode,
    shutdown: &AtomicBool,
) -> Result<Option<(BlockSummary, FullBlock, u64)>, String> {
    mine_one_block_parallel(node, shutdown, 1)
}

/// Mines one valid Argon2id PoW block across `threads` CPU cores and commits it atomically.
pub fn mine_one_block_parallel(
    node: &SharedNode,
    shutdown: &AtomicBool,
    threads: usize,
) -> Result<Option<(BlockSummary, FullBlock, u64)>, String> {
    let worker_count = threads.max(1);
    let (
        next_height,
        prev_hash,
        state_root,
        utxo_root,
        merkle_root,
        selected_txs,
        miner_h160,
        target,
        initial_ts,
    ) = {
        let mut st = node.lock().unwrap();
        let next_h = st.storage.tip_height().saturating_add(1);
        let prev = st.storage.tip_hash();
        let root = st.storage.compute_state_root();
        let txs: Vec<SignedTransaction> = st
            .mempool
            .select_for_block(MAX_BLOCK_TXS)
            .into_iter()
            .map(|e| e.tx)
            .collect();
        let merkle = compute_tx_merkle_root(&txs);
        let miner_h160 = st.miner_h160;
        let u_root = st.compute_candidate_post_block_utxo_root(
            next_h,
            &prev,
            &root,
            &merkle,
            miner_h160,
            &txs,
        )?;
        let t = st.next_valid_block_timestamp();
        (next_h, prev, root, u_root, merkle, txs, miner_h160, st.current_target, t)
    };

    let start = Instant::now();
    if worker_count == 1 {
        let mut nonce = 0u64;
        let mut hashes = 0u64;
        let mut ts = initial_ts;

        loop {
            if shutdown.load(Ordering::Relaxed) {
                return Ok(None);
            }

            let hash = compute_header_pow_hash(
                next_height,
                &prev_hash,
                &state_root,
                &utxo_root,
                &merkle_root,
                &miner_h160,
                ts,
                nonce,
            );
            hashes = hashes.saturating_add(1);

            if U256::meets_target(hash, target) {
                let elapsed_ms = start.elapsed().as_millis().max(1) as u64;
                let hashrate = hashes.saturating_mul(1_000) / elapsed_ms;
                let mut st = node.lock().unwrap();
                let (summary, full_block) = st.commit_mined_block(
                    next_height,
                    prev_hash,
                    state_root,
                    utxo_root,
                    merkle_root,
                    nonce,
                    ts,
                    selected_txs,
                )?;
                return Ok(Some((summary, full_block, hashrate)));
            }

            nonce = nonce.wrapping_add(1);
            if hashes % 16 == 0 {
                ts = now_secs().max(ts);
                if node.lock().unwrap().storage.tip_height() >= next_height {
                    return Err("Stale mining template (tip advanced during mining)".to_string());
                }
            }
        }
    }

    let found = Arc::new(AtomicBool::new(false));
    let stale = Arc::new(AtomicBool::new(false));
    let total_hashes = Arc::new(AtomicU64::new(0));
    let winner: Arc<Mutex<Option<(u64, u64)>>> = Arc::new(Mutex::new(None));

    thread::scope(|scope| {
        for tid in 0..worker_count {
            let node_ref = Arc::clone(node);
            let found_ref = Arc::clone(&found);
            let stale_ref = Arc::clone(&stale);
            let hashes_ref = Arc::clone(&total_hashes);
            let winner_ref = Arc::clone(&winner);

            scope.spawn(move || {
                let stride = worker_count as u64;
                let mut nonce = tid as u64;
                let mut local_hashes = 0u64;
                let mut ts = initial_ts;

                while !shutdown.load(Ordering::Relaxed)
                    && !found_ref.load(Ordering::Relaxed)
                    && !stale_ref.load(Ordering::Relaxed)
                {
                    let hash = compute_header_pow_hash(
                        next_height,
                        &prev_hash,
                        &state_root,
                        &utxo_root,
                        &merkle_root,
                        &miner_h160,
                        ts,
                        nonce,
                    );
                    local_hashes = local_hashes.saturating_add(1);

                    if U256::meets_target(hash, target) {
                        if !found_ref.swap(true, Ordering::SeqCst) {
                            *winner_ref.lock().unwrap() = Some((nonce, ts));
                        }
                        break;
                    }

                    nonce = nonce.wrapping_add(stride);
                    if local_hashes % 16 == 0 {
                        ts = now_secs().max(ts);
                        if node_ref.lock().unwrap().storage.tip_height() >= next_height {
                            stale_ref.store(true, Ordering::Relaxed);
                            break;
                        }
                    }
                }
                hashes_ref.fetch_add(local_hashes, Ordering::Relaxed);
            });
        }
    });

    if shutdown.load(Ordering::Relaxed) {
        return Ok(None);
    }
    if stale.load(Ordering::Relaxed) && !found.load(Ordering::Relaxed) {
        return Err("Stale mining template (tip advanced during mining)".to_string());
    }

    let Some((win_nonce, win_ts)) = *winner.lock().unwrap() else {
        return Ok(None);
    };

    let elapsed_ms = start.elapsed().as_millis().max(1) as u64;
    let hashrate = total_hashes
        .load(Ordering::Relaxed)
        .saturating_mul(1_000)
        / elapsed_ms;
    let mut st = node.lock().unwrap();
    let (summary, full_block) = st.commit_mined_block(
        next_height,
        prev_hash,
        state_root,
        utxo_root,
        merkle_root,
        win_nonce,
        win_ts,
        selected_txs,
    )?;
    Ok(Some((summary, full_block, hashrate)))
}

/// Spawns continuous multi-thread background Argon2id CPU PoW miner with live P2P broadcast.
pub fn spawn_cpu_miner(
    node: SharedNode,
    broadcaster: Arc<PeerBroadcaster>,
    shutdown: Arc<AtomicBool>,
    threads: usize,
) -> thread::JoinHandle<()> {
    let worker_count = threads.max(1);
    thread::spawn(move || {
        println!(
            "[MINER] ASIC-Resistant Argon2id CPU PoW started ({} KiB RAM/hash | {} threads | ASERT3-2d + Live P2P Sync)",
            POW_MEMORY_KIB, worker_count
        );
        while !shutdown.load(Ordering::Relaxed) {
            match mine_one_block_parallel(&node, &shutdown, worker_count) {
                Ok(Some((blk, full_block, hashrate))) => {
                    broadcaster.broadcast(WireMessage::BlockData(full_block.encode_bytes()), None);
                    println!(
                        "[BLOCK #{}] Mined (Argon2id) & Broadcasted! Hash: {}.. | Txs: {} | Miner: +{} EQX | DAO: +{} EQX | Speed: {} H/s ({}T)",
                        blk.height,
                        &blk.hash_hex[..16],
                        blk.tx_count,
                        NodeState::format_eqx(blk.miner_reward_atomic),
                        NodeState::format_eqx(blk.dao_reward_atomic),
                        hashrate,
                        worker_count
                    );
                    thread::sleep(Duration::from_millis(250));
                }
                Ok(None) => break,
                Err(e) => {
                    if !e.contains("Stale mining template") {
                        eprintln!("[MINER ERROR] {}", e);
                        let _ = node.lock().unwrap().prune_invalid_mempool_txs();
                        thread::sleep(Duration::from_secs(1));
                    }
                }
            }
        }
    })
}

/// Seals a single consensus-valid block for Testnet (`chain_id == 9333`) using minimal single-thread PoW,
/// pruning any stale/invalid mempool transactions if block assembly hits a non-stale validation error.
pub fn seal_one_testnet_block(
    node: &SharedNode,
    shutdown: &AtomicBool,
) -> Result<Option<(BlockSummary, FullBlock, u64)>, String> {
    node.lock().unwrap().ensure_testnet_9333()?;
    match mine_one_block_parallel(node, shutdown, 1) {
        Ok(res) => Ok(res),
        Err(err) if err.contains("Stale mining template") => Err(err),
        Err(err) => {
            let pruned = node.lock().unwrap().prune_invalid_mempool_txs();
            if pruned > 0 {
                eprintln!(
                    "[AUTO-SEALER] Pruned {} invalid/expired mempool tx(s) after error ({}); retrying",
                    pruned, err
                );
                return mine_one_block_parallel(node, shutdown, 1);
            }
            Err(err)
        }
    }
}

/// Spawns a reliable background Auto-Block Sealer strictly for Testnet (`chain_id == 9333`).
///
/// Checks the mempool every `cfg.poll_interval` (default 3s) and seals a consensus-valid
/// block on top of the current chain tip whenever at least 1 valid transaction is pending.
pub fn spawn_testnet_auto_sealer(
    node: SharedNode,
    broadcaster: Arc<PeerBroadcaster>,
    shutdown: Arc<AtomicBool>,
    cfg: AutoSealerConfig,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        if let Err(reason) = node.lock().unwrap().ensure_testnet_9333() {
            eprintln!("[AUTO-SEALER] Disabled: {}", reason);
            return;
        }

        println!(
            "[AUTO-SEALER] Testnet Auto-Block Sealer active (Chain ID: 9333 | Mempool Check: {:?})",
            cfg.poll_interval
        );

        while !shutdown.load(Ordering::Relaxed) {
            let mempool_len = node.lock().unwrap().mempool.len();
            if mempool_len > 0 {
                match seal_one_testnet_block(&node, &shutdown) {
                    Ok(Some((blk, full_block, hashrate))) => {
                        broadcaster.broadcast(WireMessage::BlockData(full_block.encode_bytes()), None);
                        println!(
                            "[AUTO-SEALER] Block #{} sealed (Chain 9333) | Hash: {}.. | Txs: {} | Nonce: {} | Speed: {} H/s",
                            blk.height,
                            &blk.hash_hex[..16],
                            blk.tx_count,
                            blk.nonce,
                            hashrate
                        );
                    }
                    Ok(None) => break,
                    Err(e) => {
                        if !e.contains("Stale mining template") {
                            eprintln!("[AUTO-SEALER ERROR] {}", e);
                            sleep_interruptible(Duration::from_millis(500), &shutdown);
                        }
                    }
                }
            }

            sleep_interruptible(cfg.poll_interval, &shutdown);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::runtime::NetworkMode;

    #[test]
    fn test_multithread_argon2id_miner_mines_valid_block() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let wal = env::temp_dir().join(format!("eqx_argon2_mt_{}.wal", nanos));
        let state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        let expected_target = state.current_target;
        let node = Arc::new(Mutex::new(state));
        let shutdown = AtomicBool::new(false);

        let (summary, full_block, _hashrate) =
            mine_one_block_parallel(&node, &shutdown, 2).unwrap().unwrap();
        assert_eq!(summary.height, 1);
        assert!(U256::meets_target(full_block.pow_hash(), expected_target));

        let _ = fs::remove_file(&wal);
        let _ = fs::remove_file(wal.with_extension("blocks"));
    }

    #[test]
    fn test_testnet_auto_sealer_leaves_block_zero_and_confirms_transactions() {
        use equinox_crypto::address::{encode_mainnet_address, hash160};
        use equinox_crypto::signer::SecretSeed;

        use crate::genesis::to_hex;
        use crate::runtime::now_secs;
        use crate::tx::TxOutput;

        assert_eq!(AutoSealerConfig::default().poll_interval, Duration::from_secs(3));

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let wal = env::temp_dir().join(format!("eqx_auto_seal_{}.wal", nanos));
        let _ = fs::remove_file(&wal);
        let _ = fs::remove_file(wal.with_extension("blocks"));

        let alice_seed = SecretSeed::generate();
        let alice_pk = alice_seed.public_key_bytes();
        let alice_h160 = hash160(&alice_pk);
        let alice_addr = encode_mainnet_address(&alice_pk);

        let bob_seed = SecretSeed::generate();
        let bob_pk = bob_seed.public_key_bytes();
        let bob_h160 = hash160(&bob_pk);
        let bob_addr = encode_mainnet_address(&bob_pk);

        let mut state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        state.auto_sealer_enabled = true;
        assert_eq!(state.mode.chain_id(), 9333);
        assert_eq!(state.storage.tip_height(), 0);

        let chain_id = state.mode.chain_id();
        let node = Arc::new(Mutex::new(state));
        let bc = PeerBroadcaster::new();
        let shutdown = Arc::new(AtomicBool::new(false));

        let sealer_handle = spawn_testnet_auto_sealer(
            Arc::clone(&node),
            Arc::clone(&bc),
            Arc::clone(&shutdown),
            AutoSealerConfig {
                poll_interval: Duration::from_millis(50),
            },
        );

        // 1. Fund Alice via faucet and submit a signed transaction into mempool
        node.lock()
            .unwrap()
            .faucet_mint(&alice_addr, 500_000_000)
            .unwrap();
        let (utxo_op, utxo_val) = node.lock().unwrap().utxos_for_hash160(&alice_h160)[0];
        let send_amt: u128 = 125_000_000;
        let fee: u128 = 2_000;
        let tx = SignedTransaction::sign_transfer(
            &alice_seed,
            chain_id,
            vec![utxo_op],
            vec![
                TxOutput::p2pkh(send_amt, bob_h160),
                TxOutput::p2pkh(utxo_val - send_amt - fee, alice_h160),
            ],
        )
        .unwrap();
        let (txid, _) = node.lock().unwrap().submit_transaction(tx).unwrap();
        let txid_hex = to_hex(&txid);

        // 2. Auto-sealer must advance #0 -> #1 and confirm the transaction automatically
        let tx_deadline = Instant::now() + Duration::from_secs(10);
        let mut confirmed = false;
        while Instant::now() < tx_deadline {
            let st = node.lock().unwrap();
            let bob_bal = st.balances.get(&bob_addr).copied().unwrap_or(0);
            if st.storage.tip_height() >= 1 && st.mempool.len() == 0 && bob_bal == send_amt {
                confirmed = st.blocks_by_height.values().any(|blk| {
                    blk.txs.iter().any(|t| to_hex(&t.txid()) == txid_hex)
                });
                if confirmed {
                    break;
                }
            }
            drop(st);
            thread::sleep(Duration::from_millis(25));
        }
        assert!(confirmed, "Auto-sealer failed to confirm mempool transaction");

        // 3. Submit a second transaction to verify #1 -> #2 progression and flat-file block persistence
        let (bob_op, bob_val) = node.lock().unwrap().utxos_for_hash160(&bob_h160)[0];
        let charlie_seed = SecretSeed::generate();
        let charlie_h160 = hash160(&charlie_seed.public_key_bytes());
        let charlie_addr = encode_mainnet_address(&charlie_seed.public_key_bytes());
        let send_amt_2: u128 = 50_000_000;
        let tx2 = SignedTransaction::sign_transfer(
            &bob_seed,
            chain_id,
            vec![bob_op],
            vec![
                TxOutput::p2pkh(send_amt_2, charlie_h160),
                TxOutput::p2pkh(bob_val - send_amt_2 - fee, bob_h160),
            ],
        )
        .unwrap();
        node.lock().unwrap().submit_transaction(tx2).unwrap();

        let tx2_deadline = Instant::now() + Duration::from_secs(10);
        let mut confirmed_2 = false;
        while Instant::now() < tx2_deadline {
            let st = node.lock().unwrap();
            if st.storage.tip_height() >= 2
                && st.mempool.len() == 0
                && st.balances.get(&charlie_addr).copied().unwrap_or(0) == send_amt_2
            {
                confirmed_2 = true;
                break;
            }
            drop(st);
            thread::sleep(Duration::from_millis(25));
        }
        assert!(confirmed_2, "Auto-sealer failed to advance block #1 -> #2");
        assert!(wal.exists(), "WAL file must exist");
        assert!(wal.with_extension("blocks").exists(), "Flat-file .blocks storage must exist");
        assert!(node.lock().unwrap().last_block_timestamp <= now_secs() + 10);

        shutdown.store(true, Ordering::Relaxed);
        let _ = sealer_handle.join();

        // Reopen from WAL + .blocks flat-file storage to verify persisted height #2
        let reopened = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        assert_eq!(reopened.storage.tip_height(), 2);
        assert_eq!(reopened.blocks_by_height.len(), 2);

        let _ = fs::remove_file(&wal);
        let _ = fs::remove_file(wal.with_extension("blocks"));
    }

    #[test]
    fn test_testnet_auto_sealer_prunes_expired_tx_and_confirms_valid_tx() {
        use equinox_crypto::address::{encode_from_hash160_for_network, hash160, AddressNetwork};
        use equinox_crypto::pq::MlDsa44KeyPair;
        use equinox_crypto::session::SessionKeyGrant;
        use equinox_crypto::signer::SecretSeed;

        use crate::tx::TxOutput;

        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let wal = env::temp_dir().join(format!("eqx_auto_seal_prune_{}.wal", nanos));
        let _ = fs::remove_file(&wal);
        let _ = fs::remove_file(wal.with_extension("blocks"));

        let owner_seed = SecretSeed::generate();
        let owner_h160 = hash160(&owner_seed.public_key_bytes());
        let owner_addr = encode_from_hash160_for_network(&owner_h160, AddressNetwork::Testnet);

        let agent_seed = SecretSeed::generate();
        let agent_pq = MlDsa44KeyPair::generate().unwrap();
        let merchant_h160 = hash160(&SecretSeed::generate().public_key_bytes());

        let mut state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        let chain_id = state.mode.chain_id();
        state.faucet_mint(&owner_addr, 500_000_000).unwrap();
        state.faucet_mint(&owner_addr, 500_000_000).unwrap();
        let utxos = state.utxos_for_hash160(&owner_h160);
        let (op1, val1) = utxos[0];
        let (op2, val2) = utxos[1];

        // Session grant expires after height 1 (`expires_at_height = 2`, valid when next_height == 1, expired at next_height == 2)
        let grant = SessionKeyGrant::sign_grant(
            &owner_seed,
            agent_seed.public_key_bytes(),
            100_000_000,
            200_000_000,
            2,
            chain_id,
        )
        .unwrap();
        let expiring_tx = SignedTransaction::sign_session_v3_transfer(
            grant,
            &agent_seed,
            &agent_pq,
            chain_id,
            vec![op1],
            vec![
                TxOutput::p2pkh(10_000_000, merchant_h160),
                TxOutput::p2pkh(val1 - 10_000_000 - 10_000, owner_h160),
            ],
        )
        .unwrap();
        let expiring_txid = expiring_tx.txid();
        state.submit_transaction(expiring_tx).unwrap();

        let node = Arc::new(Mutex::new(state));
        let shutdown = AtomicBool::new(false);

        // Seal Block #1 with empty txs directly to simulate height advancing to 1 while expiring_tx sits in mempool
        {
            let mut st = node.lock().unwrap();
            let h = st.storage.tip_height() + 1;
            let prev = st.storage.tip_hash();
            let root = st.storage.compute_state_root();
            let empty_merkle = compute_tx_merkle_root(&[]);
            let miner_h160 = st.miner_h160;
            let utxo_root = st
                .compute_candidate_post_block_utxo_root(
                    h,
                    &prev,
                    &root,
                    &empty_merkle,
                    miner_h160,
                    &[],
                )
                .unwrap();
            let ts = st.next_valid_block_timestamp();
            let mut nonce = 0u64;
            loop {
                let pow = compute_header_pow_hash(
                    h,
                    &prev,
                    &root,
                    &utxo_root,
                    &empty_merkle,
                    &st.miner_h160,
                    ts,
                    nonce,
                );
                if U256::meets_target(pow, st.current_target) {
                    break;
                }
                nonce = nonce.wrapping_add(1);
            }
            st.commit_mined_block(h, prev, root, utxo_root, empty_merkle, nonce, ts, vec![])
                .unwrap();
        }

        // Now add a valid transaction while the now-expired tx is still in mempool
        let valid_tx = SignedTransaction::sign_transfer(
            &owner_seed,
            chain_id,
            vec![op2],
            vec![
                TxOutput::p2pkh(25_000_000, merchant_h160),
                TxOutput::p2pkh(val2 - 25_000_000 - 2_000, owner_h160),
            ],
        )
        .unwrap();
        // Block #1 commit eagerly prunes the expired session tx; only valid_tx remains.
        let valid_txid = valid_tx.txid();
        node.lock().unwrap().submit_transaction(valid_tx).unwrap();
        assert_eq!(node.lock().unwrap().mempool.len(), 1);

        // seal_one_testnet_block must prune the expired tx and confirm valid_tx in Block #2
        let (blk2, full2, _) = seal_one_testnet_block(&node, &shutdown).unwrap().unwrap();
        assert_eq!(blk2.height, 2);
        assert_eq!(full2.txs.len(), 1);
        assert_eq!(full2.txs[0].txid(), valid_txid);
        assert!(full2.txs.iter().all(|t| t.txid() != expiring_txid));
        assert_eq!(node.lock().unwrap().mempool.len(), 0);

        let _ = fs::remove_file(&wal);
        let _ = fs::remove_file(wal.with_extension("blocks"));
    }

    #[test]
    fn test_rapid_burst_sealing_respects_mtp_and_avoids_future_drift() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let wal = env::temp_dir().join(format!("eqx_burst_mtp_{}.wal", nanos));
        let _ = fs::remove_file(&wal);
        let _ = fs::remove_file(wal.with_extension("blocks"));

        let state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        let node = Arc::new(Mutex::new(state));
        let shutdown = AtomicBool::new(false);

        for expected_h in 1..=15u64 {
            let (blk, _, _) = seal_one_testnet_block(&node, &shutdown).unwrap().unwrap();
            assert_eq!(blk.height, expected_h);
        }
        let st = node.lock().unwrap();
        assert_eq!(st.storage.tip_height(), 15);
        assert!(st.last_block_timestamp <= now_secs() + 10);

        drop(st);
        let _ = fs::remove_file(&wal);
        let _ = fs::remove_file(wal.with_extension("blocks"));
    }
}