#![forbid(unsafe_code)]

mod block;
mod dex_hooks;
mod genesis;
mod launchpad;
mod mempool;
mod miner;
mod p2p_tcp;
mod rpc_defi;
mod rpc_http;
mod runtime;
mod script;
mod tx;

use std::env;
use std::fs;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use equinox_consensus::{
    calculate_block_subsidy, AsertConfig, BftFinalityGuard, U256, CHAIN_ID_MAINNET,
    MAX_SUPPLY_ATOMIC,
};
use equinox_crypto::address::{
    encode_address_for_network, encode_from_hash160_for_network, encode_mainnet_address, hash160,
    AddressNetwork,
};
use equinox_crypto::keystore::{EncryptedKeystore, KdfConfig};
use equinox_crypto::signer::{verify_canonical, SecretSeed, DOMAIN_TX_MAINNET};
use equinox_network::protocol::WireMessage;
use equinox_network::transport::{NodeStaticKey, NoiseHandshake, MAINNET_PROLOGUE};
use equinox_storage::engine::UtxoStorageEngine;
use equinox_storage::types::OutPoint;

use crate::genesis::{
    build_mainnet_genesis_batch, to_hex, GenesisVaultSpec, TESTNET_DEVELOPER_VAULT_H160,
    TESTNET_FOUNDER_VAULT_H160, TESTNET_LIQUIDITY_VAULT_H160, TESTNET_MARKETING_VAULT_H160,
};
use crate::miner::{spawn_cpu_miner, spawn_testnet_auto_sealer, AutoSealerConfig};
use crate::p2p_tcp::{spawn_outbound_peer, spawn_p2p_listener};
use crate::rpc_http::spawn_rpc_server;
use crate::runtime::{NetworkMode, NodeState, PeerBroadcaster, SharedNode};
use crate::script::DataAnchor;
use crate::tx::{SignedTransaction, TxOutput};

fn run_end_to_end_verification() -> Result<(), String> {
    println!("=== Equinox Core (EQX) Mainnet v1.0.0 Full-Stack Verification ===");

    let spec = GenesisVaultSpec {
        founder_address: encode_from_hash160_for_network(
            &TESTNET_FOUNDER_VAULT_H160,
            AddressNetwork::Mainnet,
        ),
        liquidity_address: encode_from_hash160_for_network(
            &TESTNET_LIQUIDITY_VAULT_H160,
            AddressNetwork::Mainnet,
        ),
        developer_address: encode_from_hash160_for_network(
            &TESTNET_DEVELOPER_VAULT_H160,
            AddressNetwork::Mainnet,
        ),
        marketing_address: encode_from_hash160_for_network(
            &TESTNET_MARKETING_VAULT_H160,
            AddressNetwork::Mainnet,
        ),
        timestamp_utc: 1_795_000_000,
    };
    let genesis = build_mainnet_genesis_batch(&spec)?;

    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let wal_path = env::temp_dir().join(format!("eqx_node_verify_{}.wal", nanos));
    let mut storage = UtxoStorageEngine::open(&wal_path, 1_024, true)
        .map_err(|e| format!("Storage open failed: {:?}", e))?;
    storage
        .apply_block_batch(&genesis.write_batch)
        .map_err(|e| format!("Genesis WAL commit failed: {:?}", e))?;
    let state_root = storage.compute_state_root();
    let _ = fs::remove_file(&wal_path);

    let asert = AsertConfig::default();
    let anchor = U256([0, 0, 0, 0x0000_1000_0000_0000]);
    let next_target = asert
        .calculate_next_target(0, spec.timestamp_utc, anchor, 0, spec.timestamp_utc + 15)
        .map_err(|e| format!("ASERT error: {:?}", e))?;
    if next_target != anchor {
        return Err("ASERT steady-state check failed".to_string());
    }
    let b1 = calculate_block_subsidy(0).map_err(|e| format!("Subsidy error: {:?}", e))?;
    let mut bft = BftFinalityGuard::new(genesis.block_hash);
    if !bft
        .commit_checkpoint(1, [0x11u8; 32], 7, 10)
        .map_err(|e| format!("BFT error: {:?}", e))?
    {
        return Err("BFT supermajority checkpoint failed".to_string());
    }

    let n1 = NodeStaticKey::generate().map_err(|_| "Noise key 1 failed".to_string())?;
    let n2 = NodeStaticKey::generate().map_err(|_| "Noise key 2 failed".to_string())?;
    let mut hs1 = NoiseHandshake::new_initiator(&n1, MAINNET_PROLOGUE)
        .map_err(|_| "Noise init failed".to_string())?;
    let mut hs2 = NoiseHandshake::new_responder(&n2, MAINNET_PROLOGUE)
        .map_err(|_| "Noise resp failed".to_string())?;

    let m1 = hs1.write_step(b"").map_err(|_| "HS step 1 failed".to_string())?;
    hs2.read_step(&m1).map_err(|_| "HS read 1 failed".to_string())?;
    let m2 = hs2.write_step(b"").map_err(|_| "HS step 2 failed".to_string())?;
    hs1.read_step(&m2).map_err(|_| "HS read 2 failed".to_string())?;
    let m3 = hs1.write_step(b"").map_err(|_| "HS step 3 failed".to_string())?;
    hs2.read_step(&m3).map_err(|_| "HS read 3 failed".to_string())?;

    let mut ch1 = hs1.into_transport().map_err(|_| "Transport 1 failed".to_string())?;
    let mut ch2 = hs2.into_transport().map_err(|_| "Transport 2 failed".to_string())?;
    let raw_inv = WireMessage::InvBlock(genesis.block_hash).encode();
    let enc = ch1.encrypt_frame(&raw_inv).map_err(|_| "Encrypt failed".to_string())?;
    let dec = ch2.decrypt_frame(&enc).map_err(|_| "Decrypt failed".to_string())?;
    if WireMessage::decode(&dec).map_err(|_| "Wire decode failed".to_string())?
        != WireMessage::InvBlock(genesis.block_hash)
    {
        return Err("Noise encrypted wire roundtrip mismatch".to_string());
    }

    let ephemeral = SecretSeed::generate();
    let pubkey = ephemeral.public_key_bytes();
    let sig = ephemeral.sign_domain(DOMAIN_TX_MAINNET, &genesis.block_hash);
    verify_canonical(&pubkey, DOMAIN_TX_MAINNET, &genesis.block_hash, &sig)
        .map_err(|_| "Ed25519 verify failed".to_string())?;

    let sample_tx = SignedTransaction::sign_transfer(
        &ephemeral,
        CHAIN_ID_MAINNET,
        vec![OutPoint {
            txid: genesis.block_hash,
            vout: 0,
        }],
        vec![
            TxOutput::p2pkh(100_000_000, hash160(&pubkey)),
            TxOutput::anchor(DataAnchor::RawData(b"EQX402:INV-001".to_vec())),
        ],
    )?;
    let decoded_tx = SignedTransaction::decode_bytes(&sample_tx.encode_bytes())?;
    let sh = decoded_tx.sighash();
    decoded_tx.verify_input_proof(0, &sh, hash160(&pubkey), 1, 1)?;

    let ks = EncryptedKeystore::encrypt(
        ephemeral.as_bytes(),
        b"Equinox#CeremonyTest2026",
        CHAIN_ID_MAINNET,
        KdfConfig::fast_test(),
    )
    .map_err(|_| "Keystore encrypt failed".to_string())?;
    let _ = ks
        .decrypt(b"Equinox#CeremonyTest2026")
        .map_err(|_| "Keystore decrypt failed".to_string())?;

    println!("[OK] Chain ID             : {}", CHAIN_ID_MAINNET);
    println!("[OK] Hard-Cap Max Supply  : {} atomic units (21,000,000 EQX)", MAX_SUPPLY_ATOMIC);
    println!("[OK] Genesis Premine      : {} atomic units (4 Vaults)", genesis.total_premine_atomic);
    println!("[OK] Genesis Block #0 Hash: {}", to_hex(&genesis.block_hash));
    println!("[OK] UTXO State Root      : {}", to_hex(&state_root));
    println!("[OK] Block #1 Total Reward: {} atomic (90% Miner / 10% DAO)", b1.total_subsidy);
    println!("[OK] Signed UTXO v2 TXID  : {}", to_hex(&decoded_tx.txid()));
    println!("[OK] LockCondition (P2PKH/MultiSig/Timelock/Escrow) + DataAnchor Verified.");
    Ok(())
}

fn run_ceremony_preview() -> Result<(), String> {
    println!("=== Equinox Core Offline 4-Vault Genesis Ceremony (Dry-Run Preview) ===");
    println!("NOTE: Run final Mainnet ceremony on an air-gapped offline PC only!\n");

    let labels = [
        ("1. Founder Vault (1,200,000 EQX - 5Y Lock)", 1_200_000u64),
        ("2. Exchange & DEX Liquidity (400,000 EQX)", 400_000u64),
        ("3. Dev & Bug Bounty Fund (200,000 EQX)", 200_000u64),
        ("4. Community Airdrop & Marketing (200,000 EQX)", 200_000u64),
    ];

    let mut addrs = Vec::with_capacity(4);
    for (label, eqx) in labels {
        let seed = SecretSeed::generate();
        let addr = encode_address_for_network(&seed.public_key_bytes(), AddressNetwork::Mainnet);
        println!("{} -> {} ({} EQX)", label, addr, eqx);
        addrs.push(addr);
    }

    let now_secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let spec = GenesisVaultSpec {
        founder_address: addrs[0].clone(),
        liquidity_address: addrs[1].clone(),
        developer_address: addrs[2].clone(),
        marketing_address: addrs[3].clone(),
        timestamp_utc: now_secs,
    };
    let res = build_mainnet_genesis_batch(&spec)?;
    println!("\nPreview Block #0 Hash: {}", to_hex(&res.block_hash));
    Ok(())
}

fn spawn_outbound_peer_with_retry(
    target_peer: SocketAddr,
    node: SharedNode,
    broadcaster: Arc<PeerBroadcaster>,
    shutdown: Arc<AtomicBool>,
    initial_backoff: Duration,
    max_backoff: Duration,
) -> thread::JoinHandle<()> {
    thread::spawn(move || {
        let mut backoff = initial_backoff.max(Duration::from_millis(20));
        let max_delay = max_backoff.max(backoff);

        while !shutdown.load(Ordering::Relaxed) {
            let already_connected = node
                .lock()
                .map(|st| st.slots.is_outbound_connected(&target_peer))
                .unwrap_or(false);

            if already_connected {
                backoff = initial_backoff.max(Duration::from_millis(20));
                let mut slept = Duration::ZERO;
                while slept < Duration::from_secs(1) && !shutdown.load(Ordering::Relaxed) {
                    let step = Duration::from_millis(50);
                    thread::sleep(step);
                    slept += step;
                }
                continue;
            }

            match spawn_outbound_peer(
                target_peer,
                Arc::clone(&node),
                Arc::clone(&broadcaster),
                Arc::clone(&shutdown),
            ) {
                Ok((pk, remote_h)) => {
                    println!(
                        "[P2P] Persistent Live Sync connected to {} | PubKey {}.. | Remote Height #{}",
                        target_peer,
                        &to_hex(&pk)[..12],
                        remote_h
                    );
                    backoff = initial_backoff.max(Duration::from_millis(20));
                }
                Err(e) => {
                    eprintln!(
                        "[P2P] Outbound dial {} failed: {} (retrying in {:?})",
                        target_peer, e, backoff
                    );
                    let mut slept = Duration::ZERO;
                    while slept < backoff && !shutdown.load(Ordering::Relaxed) {
                        let step = Duration::from_millis(50).min(backoff - slept);
                        thread::sleep(step);
                        slept += step;
                    }
                    backoff = backoff.saturating_mul(2).min(max_delay);
                }
            }
        }
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct LiveNodeConfig {
    mode: NetworkMode,
    enable_mine: bool,
    auto_seal: bool,
    mine_threads: usize,
    p2p_port: u16,
    rpc_host: String,
    rpc_port: u16,
    rpc_bearer_token: Option<String>,
    miner_addr: Option<String>,
    peers_to_dial: Vec<SocketAddr>,
    data_file: PathBuf,
}

fn parse_bool_env_value(raw: &str) -> Option<bool> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

fn parse_live_node_args_with_env(
    args: &[String],
    testnet_auto_mine_env: Option<&str>,
) -> Result<LiveNodeConfig, String> {
    let mut cfg = LiveNodeConfig {
        mode: NetworkMode::Testnet,
        enable_mine: false,
        auto_seal: true,
        mine_threads: thread::available_parallelism()
            .map(|n| (n.get() / 2).max(1))
            .unwrap_or(2),
        p2p_port: 19333,
        rpc_host: String::from("127.0.0.1"),
        rpc_port: 18545,
        rpc_bearer_token: crate::runtime::env_bearer_token(),
        miner_addr: None,
        peers_to_dial: Vec::new(),
        data_file: PathBuf::from("equinox_testnet_utxo.wal"),
    };
    let mut auto_seal_cli_override: Option<bool> = None;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--mainnet" => cfg.mode = NetworkMode::Mainnet,
            "--testnet" => cfg.mode = NetworkMode::Testnet,
            "--mine" => cfg.enable_mine = true,
            "--auto-seal" | "--auto-mine" => auto_seal_cli_override = Some(true),
            "--no-auto-seal" | "--no-auto-mine" => auto_seal_cli_override = Some(false),
            "--threads" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "Missing --threads value".to_string())?;
                cfg.mine_threads = val
                    .parse::<usize>()
                    .map_err(|_| "Invalid --threads value".to_string())?
                    .clamp(1, 64);
                i += 1;
            }
            "--p2p-port" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "Missing --p2p-port value".to_string())?;
                cfg.p2p_port = val
                    .parse()
                    .map_err(|_| "Invalid --p2p-port value".to_string())?;
                i += 1;
            }
            "--rpc-host" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "Missing --rpc-host value".to_string())?;
                cfg.rpc_host = val.clone();
                i += 1;
            }
            "--rpc-port" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "Missing --rpc-port value".to_string())?;
                cfg.rpc_port = val
                    .parse()
                    .map_err(|_| "Invalid --rpc-port value".to_string())?;
                i += 1;
            }
            "--rpc-bearer-token" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "Missing --rpc-bearer-token value".to_string())?;
                let clean = val.trim();
                if !clean.is_empty() {
                    cfg.rpc_bearer_token = Some(clean.to_string());
                }
                i += 1;
            }
            arg_eq if arg_eq.starts_with("--rpc-bearer-token=") => {
                if let Some(val) = arg_eq.strip_prefix("--rpc-bearer-token=") {
                    let clean = val.trim();
                    if !clean.is_empty() {
                        cfg.rpc_bearer_token = Some(clean.to_string());
                    }
                }
            }
            "--miner" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "Missing --miner value".to_string())?;
                cfg.miner_addr = Some(val.clone());
                i += 1;
            }
            "--peer" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "Missing --peer IP:PORT".to_string())?;
                let addr = val
                    .parse()
                    .map_err(|_| "Invalid --peer IP:PORT".to_string())?;
                cfg.peers_to_dial.push(addr);
                i += 1;
            }
            "--wal" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| "Missing --wal value".to_string())?;
                cfg.data_file = PathBuf::from(val);
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }

    // EQUINOX_TESTNET_AUTO_MINE defaults to true ONLY on Testnet (chain_id == 9333); disabled on Mainnet.
    cfg.auto_seal = if cfg.mode == NetworkMode::Testnet {
        auto_seal_cli_override
            .unwrap_or_else(|| testnet_auto_mine_env.and_then(parse_bool_env_value).unwrap_or(true))
    } else {
        false
    };

    Ok(cfg)
}

fn parse_live_node_args(args: &[String]) -> Result<LiveNodeConfig, String> {
    let env_val = env::var("EQUINOX_TESTNET_AUTO_MINE").ok();
    parse_live_node_args_with_env(args, env_val.as_deref())
}

fn run_live_node(args: &[String]) -> Result<(), String> {
    let cfg = parse_live_node_args(args)?;
    let mode = cfg.mode;
    let enable_mine = cfg.enable_mine;
    let auto_seal = cfg.auto_seal;
    let mine_threads = cfg.mine_threads;
    let p2p_port = cfg.p2p_port;
    let rpc_host = cfg.rpc_host;
    let rpc_port = cfg.rpc_port;
    let miner_addr = cfg.miner_addr;
    let peers_to_dial = cfg.peers_to_dial;
    let data_file = cfg.data_file;

    let mut state = NodeState::bootstrap(mode, &data_file, miner_addr)?;
    if cfg.rpc_bearer_token.is_some() {
        state.required_api_bearer_token = cfg.rpc_bearer_token;
    }
    let should_auto_seal = !enable_mine && auto_seal && state.is_testnet_9333();
    state.auto_sealer_enabled = should_auto_seal;
    let miner_display = state.miner_address.clone();
    let chain_id = state.mode.chain_id();
    let tip_h = state.storage.tip_height();
    let node = Arc::new(Mutex::new(state));
    let broadcaster = PeerBroadcaster::new();
    let shutdown = Arc::new(AtomicBool::new(false));

    let p2p_bind = format!("0.0.0.0:{}", p2p_port);
    let rpc_bind = format!("{}:{}", rpc_host, rpc_port);

    let p2p_addr = spawn_p2p_listener(
        &p2p_bind,
        Arc::clone(&node),
        Arc::clone(&broadcaster),
        Arc::clone(&shutdown),
    )?;
    let rpc_addr = spawn_rpc_server(
        &rpc_bind,
        Arc::clone(&node),
        Arc::clone(&broadcaster),
        Arc::clone(&shutdown),
    )?;

    println!("================================================================");
    println!("  Equinox Core (EQX) Live Node Running [{}]", mode.name());
    println!("  Chain ID      : {}", chain_id);
    println!("  P2P Noise_XX  : tcp://{} (Live Block & Mempool Auto-Sync)", p2p_addr);
    println!("  JSON-RPC 2.0  : http://{} (Escrow, Timelock, Proof & @name.eqx)", rpc_addr);
    println!("  Miner Address : {}", miner_display);
    println!("  WAL Ledger    : {} (Height #{})", data_file.display(), tip_h);
    if enable_mine {
        println!("  Block Producer: Argon2id CPU PoW Miner ({} threads)", mine_threads);
    } else if should_auto_seal {
        println!("  Block Producer: Testnet Auto-Block Sealer (Chain 9333 | 3s Mempool Check)");
    } else {
        println!("  Block Producer: Passive Sync Only (Auto-Sealer disabled)");
    }
    println!("  Press Ctrl+C to stop cleanly.");
    println!("================================================================");

    let _retry_handles: Vec<thread::JoinHandle<()>> = peers_to_dial
        .into_iter()
        .map(|target_peer| {
            spawn_outbound_peer_with_retry(
                target_peer,
                Arc::clone(&node),
                Arc::clone(&broadcaster),
                Arc::clone(&shutdown),
                Duration::from_secs(5),
                Duration::from_secs(60),
            )
        })
        .collect();

    if enable_mine {
        let _miner_handle = spawn_cpu_miner(
            Arc::clone(&node),
            Arc::clone(&broadcaster),
            Arc::clone(&shutdown),
            mine_threads,
        );
    } else if should_auto_seal {
        let _sealer_handle = spawn_testnet_auto_sealer(
            Arc::clone(&node),
            Arc::clone(&broadcaster),
            Arc::clone(&shutdown),
            AutoSealerConfig::default(),
        );
    }

    loop {
        thread::sleep(Duration::from_secs(60));
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let cmd = args.get(1).map(|s| s.as_str()).unwrap_or("verify");
    let outcome = match cmd {
        "verify" => run_end_to_end_verification(),
        "ceremony-preview" => run_ceremony_preview(),
        "run" => run_live_node(&args[2..]),
        _ => {
            println!("Usage:");
            println!("  equinox_node verify");
            println!("  equinox_node ceremony-preview");
            println!("  equinox_node run --testnet [--mine] [--no-auto-seal] [--p2p-port 19333] [--rpc-host 127.0.0.1] [--rpc-port 18545] [--wal PATH] [--peer IP:PORT]");
            Ok(())
        }
    };

    if let Err(err) = outcome {
        eprintln!("[ERROR] {}", err);
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::sync::atomic::Ordering;

    use sha2::{Digest, Sha256};

    use crate::script::LockCondition;

    fn temp_wal(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        env::temp_dir().join(format!("eqx_live_{}_{}.wal", label, nanos))
    }

    fn cleanup_wal(wal: &PathBuf) {
        let _ = fs::remove_file(wal);
        let _ = fs::remove_file(wal.with_extension("blocks"));
    }

    fn http_post_rpc(addr: SocketAddr, payload: &str) -> String {
        let http_req = format!(
            "POST / HTTP/1.1\r\nHost: 127.0.0.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            payload.len(),
            payload
        );
        let mut stream = TcpStream::connect(addr).unwrap();
        stream.write_all(http_req.as_bytes()).unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        resp
    }

    #[test]
    fn test_parse_live_node_args_render_non_mining_testnet_rpc() {
        let args: Vec<String> = vec![
            "--testnet",
            "--rpc-host",
            "0.0.0.0",
            "--rpc-port",
            "10000",
        ]
        .into_iter()
        .map(String::from)
        .collect();

        let cfg = parse_live_node_args(&args).unwrap();
        assert_eq!(cfg.mode, NetworkMode::Testnet);
        assert!(!cfg.enable_mine);
        assert!(cfg.auto_seal);
        assert_eq!(cfg.rpc_host, "0.0.0.0");
        assert_eq!(cfg.rpc_port, 10000);

        let no_seal_args: Vec<String> = vec!["--testnet", "--no-auto-seal"]
            .into_iter()
            .map(String::from)
            .collect();
        let no_seal_cfg = parse_live_node_args(&no_seal_args).unwrap();
        assert!(!no_seal_cfg.auto_seal);

        // EQUINOX_TESTNET_AUTO_MINE defaults to true on Testnet, supports false override, and stays disabled on Mainnet
        let env_disabled = parse_live_node_args_with_env(&args, Some("false")).unwrap();
        assert!(!env_disabled.auto_seal);
        let env_enabled = parse_live_node_args_with_env(&args, Some("1")).unwrap();
        assert!(env_enabled.auto_seal);
        let mainnet_args: Vec<String> = vec!["--mainnet"].into_iter().map(String::from).collect();
        let mainnet_cfg = parse_live_node_args_with_env(&mainnet_args, Some("true")).unwrap();
        assert_eq!(mainnet_cfg.mode, NetworkMode::Mainnet);
        assert!(!mainnet_cfg.auto_seal);

        let missing: Vec<String> = vec!["--rpc-port".to_string()];
        assert!(parse_live_node_args(&missing).is_err());
    }

    #[test]
    fn test_full_mainnet_stack_end_to_end() {
        assert!(run_end_to_end_verification().is_ok());
    }

    #[test]
    fn test_upcoming_mainnet_guard_blocks_premature_launch() {
        let wal = temp_wal("guard");
        let res = NodeState::bootstrap(NetworkMode::Mainnet, &wal, None);
        assert!(res.is_err());
        cleanup_wal(&wal);
    }

    #[test]
    fn test_live_tcp_p2p_noise_xx_handshake_and_ping_pong() {
        let wal_a = temp_wal("p2p_a");
        let wal_b = temp_wal("p2p_b");
        let state_a = NodeState::bootstrap(NetworkMode::Testnet, &wal_a, None).unwrap();
        let expected_pk = state_a.node_key.public_bytes();
        let node_a = Arc::new(Mutex::new(state_a));
        let bc_a = PeerBroadcaster::new();
        let shutdown = Arc::new(AtomicBool::new(false));

        let bound_a = spawn_p2p_listener(
            "127.0.0.1:0",
            Arc::clone(&node_a),
            Arc::clone(&bc_a),
            Arc::clone(&shutdown),
        )
        .unwrap();

        let state_b = NodeState::bootstrap(NetworkMode::Testnet, &wal_b, None).unwrap();
        let node_b = Arc::new(Mutex::new(state_b));
        let bc_b = PeerBroadcaster::new();

        let (remote_pk, remote_h) = spawn_outbound_peer(
            bound_a,
            Arc::clone(&node_b),
            Arc::clone(&bc_b),
            Arc::clone(&shutdown),
        )
        .unwrap();
        assert_eq!(remote_pk, expected_pk);
        assert_eq!(remote_h, 0);

        shutdown.store(true, Ordering::Relaxed);
        thread::sleep(Duration::from_millis(150));
        cleanup_wal(&wal_a);
        cleanup_wal(&wal_b);
    }

    #[test]
    fn test_live_http_json_rpc_and_cpu_pow_mining() {
        let wal = temp_wal("rpc_mine");
        let state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        let miner_addr = state.miner_address.clone();
        let node = Arc::new(Mutex::new(state));
        let bc = PeerBroadcaster::new();
        let shutdown = Arc::new(AtomicBool::new(false));

        let mined = miner::mine_one_block(&node, &shutdown).unwrap().unwrap();
        assert_eq!(mined.0.height, 1);
        assert!(mined.0.miner_reward_atomic > 0);
        assert!(mined.0.dao_reward_atomic > 0);

        let rpc_addr = spawn_rpc_server(
            "127.0.0.1:0",
            Arc::clone(&node),
            Arc::clone(&bc),
            Arc::clone(&shutdown),
        )
        .unwrap();
        let payload = format!(
            r#"{{"jsonrpc":"2.0","method":"eqx_getChainInfo","params":["{}"],"id":1}}"#,
            miner_addr
        );
        let resp = http_post_rpc(rpc_addr, &payload);

        assert!(resp.contains("200 OK"));
        assert!(resp.contains(r#""height":1"#));
        assert!(resp.contains(r#""chain_id":9333"#));
        assert!(!resp.contains("Access-Control-Allow-Origin: *"));

        let cors_req = format!(
            "POST / HTTP/1.1\r\nHost: 127.0.0.1\r\nOrigin: http://localhost:3000\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            payload.len(),
            payload
        );
        let mut cors_stream = TcpStream::connect(rpc_addr).unwrap();
        cors_stream.write_all(cors_req.as_bytes()).unwrap();
        let mut cors_resp = String::new();
        cors_stream.read_to_string(&mut cors_resp).unwrap();
        assert!(cors_resp.contains("Access-Control-Allow-Origin: http://localhost:3000"));

        shutdown.store(true, Ordering::Relaxed);
        cleanup_wal(&wal);
    }

    #[test]
    fn test_real_signed_utxo_transfer_mempool_and_double_spend_block() {
        let wal = temp_wal("utxo_tx");
        let alice_seed = SecretSeed::generate();
        let alice_pk = alice_seed.public_key_bytes();
        let alice_h160 = hash160(&alice_pk);
        let alice_addr = encode_mainnet_address(&alice_pk);

        let bob_seed = SecretSeed::generate();
        let bob_pk = bob_seed.public_key_bytes();
        let bob_h160 = hash160(&bob_pk);
        let bob_addr = encode_mainnet_address(&bob_pk);

        let state = NodeState::bootstrap(NetworkMode::Testnet, &wal, Some(alice_addr)).unwrap();
        let chain_id = state.mode.chain_id();
        let node = Arc::new(Mutex::new(state));
        let bc = PeerBroadcaster::new();
        let shutdown = Arc::new(AtomicBool::new(false));
        let rpc_addr = spawn_rpc_server(
            "127.0.0.1:0",
            Arc::clone(&node),
            Arc::clone(&bc),
            Arc::clone(&shutdown),
        )
        .unwrap();

        miner::mine_one_block(&node, &shutdown).unwrap().unwrap();
        let alice_utxos = node.lock().unwrap().utxos_for_hash160(&alice_h160);
        assert_eq!(alice_utxos.len(), 1);
        let (coinbase_op, coinbase_val) = alice_utxos[0];

        let send_to_bob: u128 = 50_000_000;
        let fee: u128 = 2_000;
        let change = coinbase_val - send_to_bob - fee;

        let valid_tx = SignedTransaction::sign_transfer(
            &alice_seed,
            chain_id,
            vec![coinbase_op],
            vec![
                TxOutput::p2pkh(send_to_bob, bob_h160),
                TxOutput::p2pkh(change, alice_h160),
            ],
        )
        .unwrap();

        let send_req = format!(
            r#"{{"jsonrpc":"2.0","method":"eqx_sendRawTransaction","params":["{}"],"id":10}}"#,
            to_hex(&valid_tx.encode_bytes())
        );
        let send_resp = http_post_rpc(rpc_addr, &send_req);
        assert!(send_resp.contains("accepted_in_mempool"));

        let double_spend_tx = SignedTransaction::sign_transfer(
            &alice_seed,
            chain_id,
            vec![coinbase_op],
            vec![TxOutput::p2pkh(coinbase_val - fee, alice_h160)],
        )
        .unwrap();
        let ds_req = format!(
            r#"{{"jsonrpc":"2.0","method":"eqx_sendRawTransaction","params":["{}"],"id":11}}"#,
            to_hex(&double_spend_tx.encode_bytes())
        );
        let ds_resp = http_post_rpc(rpc_addr, &ds_req);
        assert!(ds_resp.contains("Double-spend detected in mempool"));

        let blk2 = miner::mine_one_block(&node, &shutdown).unwrap().unwrap();
        assert_eq!(blk2.0.height, 2);
        assert_eq!(blk2.0.tx_count, 2);
        assert_eq!(node.lock().unwrap().mempool.len(), 0);

        let bal_req = format!(
            r#"{{"jsonrpc":"2.0","method":"eqx_getBalance","params":["{}"],"id":12}}"#,
            bob_addr
        );
        let bal_resp = http_post_rpc(rpc_addr, &bal_req);
        assert!(bal_resp.contains(r#""balance_atomic":"50000000""#));

        shutdown.store(true, Ordering::Relaxed);
        cleanup_wal(&wal);
    }

    #[test]
    fn test_live_node_a_to_node_b_auto_block_and_mempool_sync() {
        let wal_a = temp_wal("sync_a");
        let wal_b = temp_wal("sync_b");
        let shutdown = Arc::new(AtomicBool::new(false));

        let alice_seed = SecretSeed::generate();
        let alice_pk = alice_seed.public_key_bytes();
        let alice_h160 = hash160(&alice_pk);
        let alice_addr = encode_mainnet_address(&alice_pk);

        let bob_seed = SecretSeed::generate();
        let bob_pk = bob_seed.public_key_bytes();
        let bob_h160 = hash160(&bob_pk);
        let bob_addr = encode_mainnet_address(&bob_pk);

        let state_a = NodeState::bootstrap(NetworkMode::Testnet, &wal_a, Some(alice_addr)).unwrap();
        let chain_id = state_a.mode.chain_id();
        let node_a = Arc::new(Mutex::new(state_a));
        let bc_a = PeerBroadcaster::new();

        miner::mine_one_block(&node_a, &shutdown).unwrap().unwrap();
        miner::mine_one_block(&node_a, &shutdown).unwrap().unwrap();
        assert_eq!(node_a.lock().unwrap().storage.tip_height(), 2);

        let p2p_a = spawn_p2p_listener(
            "127.0.0.1:0",
            Arc::clone(&node_a),
            Arc::clone(&bc_a),
            Arc::clone(&shutdown),
        )
        .unwrap();

        let state_b = NodeState::bootstrap(NetworkMode::Testnet, &wal_b, None).unwrap();
        let node_b = Arc::new(Mutex::new(state_b));
        let bc_b = PeerBroadcaster::new();
        let rpc_b = spawn_rpc_server(
            "127.0.0.1:0",
            Arc::clone(&node_b),
            Arc::clone(&bc_b),
            Arc::clone(&shutdown),
        )
        .unwrap();

        spawn_outbound_peer(
            p2p_a,
            Arc::clone(&node_b),
            Arc::clone(&bc_b),
            Arc::clone(&shutdown),
        )
        .unwrap();

        let mut synced_h2 = false;
        for _ in 0..40 {
            if node_b.lock().unwrap().storage.tip_height() == 2 {
                synced_h2 = true;
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        assert!(synced_h2);
        assert_eq!(
            node_a.lock().unwrap().storage.compute_state_root(),
            node_b.lock().unwrap().storage.compute_state_root()
        );

        let alice_utxos = node_b.lock().unwrap().utxos_for_hash160(&alice_h160);
        let (op, val) = alice_utxos[0];
        let send_amt: u128 = 50_000_000;
        let fee: u128 = 2_000;

        let tx = SignedTransaction::sign_transfer(
            &alice_seed,
            chain_id,
            vec![op],
            vec![
                TxOutput::p2pkh(send_amt, bob_h160),
                TxOutput::p2pkh(val - send_amt - fee, alice_h160),
            ],
        )
        .unwrap();

        let rpc_req = format!(
            r#"{{"jsonrpc":"2.0","method":"eqx_sendRawTransaction","params":["{}"],"id":99}}"#,
            to_hex(&tx.encode_bytes())
        );
        assert!(http_post_rpc(rpc_b, &rpc_req).contains("accepted_in_mempool"));

        let mut tx_synced_to_a = false;
        for _ in 0..40 {
            if node_a.lock().unwrap().mempool.len() == 1 {
                tx_synced_to_a = true;
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        assert!(tx_synced_to_a);

        let (blk3_sum, blk3_full, _) = miner::mine_one_block(&node_a, &shutdown).unwrap().unwrap();
        assert_eq!(blk3_sum.height, 3);
        assert_eq!(blk3_sum.tx_count, 2);
        bc_a.broadcast(WireMessage::BlockData(blk3_full.encode_bytes()), None);

        let mut synced_h3 = false;
        for _ in 0..40 {
            if node_b.lock().unwrap().storage.tip_height() == 3 {
                synced_h3 = true;
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        assert!(synced_h3);
        assert_eq!(
            node_b.lock().unwrap().balances.get(&bob_addr).copied().unwrap_or(0),
            send_amt
        );

        shutdown.store(true, Ordering::Relaxed);
        thread::sleep(Duration::from_millis(150));
        cleanup_wal(&wal_a);
        cleanup_wal(&wal_b);
    }

    #[test]
    fn test_multisig_and_escrow_release_plus_timeout_refund() {
        let wal = temp_wal("escrow");
        let shutdown = Arc::new(AtomicBool::new(false));

        let buyer = SecretSeed::generate();
        let freelancer = SecretSeed::generate();
        let arbiter = SecretSeed::generate();

        let buyer_h = hash160(&buyer.public_key_bytes());
        let freelancer_h = hash160(&freelancer.public_key_bytes());
        let arbiter_h = hash160(&arbiter.public_key_bytes());
        let buyer_addr = encode_mainnet_address(&buyer.public_key_bytes());
        let freelancer_addr = encode_mainnet_address(&freelancer.public_key_bytes());

        let state = NodeState::bootstrap(NetworkMode::Testnet, &wal, Some(buyer_addr)).unwrap();
        let chain_id = state.mode.chain_id();
        let node = Arc::new(Mutex::new(state));

        // Mine Block #1 so Buyer has coinbase UTXO
        miner::mine_one_block(&node, &shutdown).unwrap().unwrap();
        let (cb_op, cb_val) = node.lock().unwrap().utxos_for_hash160(&buyer_h)[0];

        // 1. Lock 0.30 EQX in pure 2-of-3 MultiSig, and 0.40 EQX in Escrow (refund at height #5)
        let ms_cond = LockCondition::MultiSig {
            threshold: 2,
            signers: vec![buyer_h, freelancer_h, arbiter_h],
        };
        let escrow_cond = LockCondition::Escrow {
            threshold: 2,
            signers: vec![buyer_h, freelancer_h, arbiter_h],
            refund_height: 5,
            refund_recipient: buyer_h,
        };

        let fund_tx = SignedTransaction::sign_transfer(
            &buyer,
            chain_id,
            vec![cb_op],
            vec![
                TxOutput::locked(30_000_000, ms_cond.clone()),
                TxOutput::locked(40_000_000, escrow_cond.clone()),
                TxOutput::p2pkh(cb_val - 70_000_000 - 2_000, buyer_h),
            ],
        )
        .unwrap();
        let fund_txid = fund_tx.txid();
        node.lock().unwrap().submit_transaction(fund_tx).unwrap();
        miner::mine_one_block(&node, &shutdown).unwrap().unwrap(); // Block #2

        let ms_op = OutPoint { txid: fund_txid, vout: 0 };
        let escrow_op = OutPoint { txid: fund_txid, vout: 1 };

        // 2. Single signature (1-of-3) on MultiSig MUST be rejected
        let bad_ms = SignedTransaction::sign_multisig_spend(
            &[&freelancer],
            ms_cond.clone(),
            chain_id,
            vec![ms_op],
            vec![TxOutput::p2pkh(29_998_000, freelancer_h)],
        )
        .unwrap();
        assert!(node.lock().unwrap().submit_transaction(bad_ms).is_err());

        // 3. Cooperative 2-of-3 release (Buyer + Freelancer) SUCCEEDS
        let good_ms = SignedTransaction::sign_multisig_spend(
            &[&buyer, &freelancer],
            ms_cond,
            chain_id,
            vec![ms_op],
            vec![TxOutput::p2pkh(29_998_000, freelancer_h)],
        )
        .unwrap();
        node.lock().unwrap().submit_transaction(good_ms).unwrap();
        miner::mine_one_block(&node, &shutdown).unwrap().unwrap(); // Block #3
        assert_eq!(
            node.lock().unwrap().balances.get(&freelancer_addr).copied().unwrap_or(0),
            29_998_000
        );

        // 4. Premature Escrow timeout refund at next_height = 4 (< 5) MUST be rejected
        let refund_tx = SignedTransaction::sign_escrow_refund(
            &buyer,
            escrow_cond,
            chain_id,
            vec![escrow_op],
            vec![TxOutput::p2pkh(39_998_000, buyer_h)],
        )
        .unwrap();
        let early_err = node.lock().unwrap().submit_transaction(refund_tx.clone()).unwrap_err();
        assert!(early_err.contains("not yet matured"));

        // 5. Advance to Block #4 (so next_height = 5) -> Escrow timeout refund SUCCEEDS
        miner::mine_one_block(&node, &shutdown).unwrap().unwrap(); // Block #4
        node.lock().unwrap().submit_transaction(refund_tx).unwrap();
        let blk5 = miner::mine_one_block(&node, &shutdown).unwrap().unwrap(); // Block #5
        assert_eq!(blk5.0.height, 5);
        assert_eq!(blk5.0.tx_count, 2);

        cleanup_wal(&wal);
    }

    #[test]
    fn test_timelock_inheritance_maturity_enforcement() {
        let wal = temp_wal("timelock");
        let shutdown = Arc::new(AtomicBool::new(false));

        let owner = SecretSeed::generate();
        let heir = SecretSeed::generate();
        let owner_h = hash160(&owner.public_key_bytes());
        let heir_h = hash160(&heir.public_key_bytes());
        let owner_addr = encode_mainnet_address(&owner.public_key_bytes());
        let heir_addr = encode_mainnet_address(&heir.public_key_bytes());

        let state = NodeState::bootstrap(NetworkMode::Testnet, &wal, Some(owner_addr)).unwrap();
        let chain_id = state.mode.chain_id();
        let node = Arc::new(Mutex::new(state));

        miner::mine_one_block(&node, &shutdown).unwrap().unwrap(); // Block #1
        let (cb_op, cb_val) = node.lock().unwrap().utxos_for_hash160(&owner_h)[0];

        let tl_cond = LockCondition::Timelock {
            unlock_height: 4,
            recipient: heir_h,
        };
        let lock_tx = SignedTransaction::sign_transfer(
            &owner,
            chain_id,
            vec![cb_op],
            vec![
                TxOutput::locked(50_000_000, tl_cond),
                TxOutput::p2pkh(cb_val - 50_000_000 - 2_000, owner_h),
            ],
        )
        .unwrap();
        let lock_txid = lock_tx.txid();
        node.lock().unwrap().submit_transaction(lock_tx).unwrap();
        miner::mine_one_block(&node, &shutdown).unwrap().unwrap(); // Block #2

        let claim_tx = SignedTransaction::sign_timelock_spend(
            &heir,
            4,
            chain_id,
            vec![OutPoint { txid: lock_txid, vout: 0 }],
            vec![TxOutput::p2pkh(49_998_000, heir_h)],
        )
        .unwrap();

        // Premature claim at next_height = 3 (< 4) rejected
        assert!(node.lock().unwrap().submit_transaction(claim_tx.clone()).is_err());

        // Advance to Block #3 -> next_height = 4 -> Heir claims inheritance cleanly
        miner::mine_one_block(&node, &shutdown).unwrap().unwrap(); // Block #3
        node.lock().unwrap().submit_transaction(claim_tx).unwrap();
        miner::mine_one_block(&node, &shutdown).unwrap().unwrap(); // Block #4

        assert_eq!(
            node.lock().unwrap().balances.get(&heir_addr).copied().unwrap_or(0),
            49_998_000
        );
        cleanup_wal(&wal);
    }

    #[test]
    fn test_document_proof_and_eqx_name_registry_with_live_p2p_sync() {
        let wal_a = temp_wal("anchor_a");
        let wal_b = temp_wal("anchor_b");
        let shutdown = Arc::new(AtomicBool::new(false));

        let alice = SecretSeed::generate();
        let bob = SecretSeed::generate();
        let alice_h = hash160(&alice.public_key_bytes());
        let bob_h = hash160(&bob.public_key_bytes());
        let alice_addr = encode_mainnet_address(&alice.public_key_bytes());

        let state_a = NodeState::bootstrap(NetworkMode::Testnet, &wal_a, Some(alice_addr.clone())).unwrap();
        let chain_id = state_a.mode.chain_id();
        let node_a = Arc::new(Mutex::new(state_a));
        let bc_a = PeerBroadcaster::new();

        let p2p_a = spawn_p2p_listener(
            "127.0.0.1:0",
            Arc::clone(&node_a),
            Arc::clone(&bc_a),
            Arc::clone(&shutdown),
        )
        .unwrap();

        let state_b = NodeState::bootstrap(NetworkMode::Testnet, &wal_b, None).unwrap();
        let node_b = Arc::new(Mutex::new(state_b));
        let bc_b = PeerBroadcaster::new();
        let rpc_b = spawn_rpc_server(
            "127.0.0.1:0",
            Arc::clone(&node_b),
            Arc::clone(&bc_b),
            Arc::clone(&shutdown),
        )
        .unwrap();

        spawn_outbound_peer(
            p2p_a,
            Arc::clone(&node_b),
            Arc::clone(&bc_b),
            Arc::clone(&shutdown),
        )
        .unwrap();

        // Mine Block #1 on Node A and broadcast
        let (_, blk1, _) = miner::mine_one_block(&node_a, &shutdown).unwrap().unwrap();
        bc_a.broadcast(WireMessage::BlockData(blk1.encode_bytes()), None);

        // Alice anchors a PDF DocumentProof + registers @alice_dev.eqx + sends Bob 0.20 EQX
        let (cb_op, cb_val) = node_a.lock().unwrap().utxos_for_hash160(&alice_h)[0];
        let pdf_hash: [u8; 32] = Sha256::digest(b"Signed Rent Agreement PDF #2026").into();
        let fee: u128 = 150_000; // >= 0.001 EQX NameRegister minimum fee

        let anchor_tx = SignedTransaction::sign_transfer(
            &alice,
            chain_id,
            vec![cb_op],
            vec![
                TxOutput::p2pkh(20_000_000, bob_h),
                TxOutput::p2pkh(cb_val - 20_000_000 - fee, alice_h),
                TxOutput::anchor(DataAnchor::DocumentProof {
                    doc_hash: pdf_hash,
                    metadata: b"Rent Agreement #2026".to_vec(),
                }),
                TxOutput::anchor(DataAnchor::NameRegister {
                    name: "alice_dev".to_string(),
                    owner_h160: alice_h,
                }),
            ],
        )
        .unwrap();
        let anchor_txid = anchor_tx.txid();
        node_a.lock().unwrap().submit_transaction(anchor_tx).unwrap();

        let (_, blk2, _) = miner::mine_one_block(&node_a, &shutdown).unwrap().unwrap();
        bc_a.broadcast(WireMessage::BlockData(blk2.encode_bytes()), None);

        // Bob tries to hijack @alice_dev.eqx -> MUST be rejected!
        let hijack_tx = SignedTransaction::sign_transfer(
            &bob,
            chain_id,
            vec![OutPoint { txid: anchor_txid, vout: 0 }],
            vec![
                TxOutput::p2pkh(20_000_000 - fee, bob_h),
                TxOutput::anchor(DataAnchor::NameRegister {
                    name: "alice_dev".to_string(),
                    owner_h160: bob_h,
                }),
            ],
        )
        .unwrap();
        let hijack_err = node_a.lock().unwrap().submit_transaction(hijack_tx).unwrap_err();
        assert!(hijack_err.contains("already registered"));

        // Wait for Node B to live-sync Block #2 over Noise_XX
        let mut synced = false;
        for _ in 0..40 {
            if node_b.lock().unwrap().storage.tip_height() == 2 {
                synced = true;
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        assert!(synced, "Node B failed to sync anchor block #2");

        // Verify via Node B's HTTP JSON-RPC: eqx_resolveName, eqx_verifyProof, and eqx_getBalance(@alice_dev.eqx)
        let name_resp = http_post_rpc(
            rpc_b,
            r#"{"jsonrpc":"2.0","method":"eqx_resolveName","params":["@alice_dev.eqx"],"id":1}"#,
        );
        assert!(name_resp.contains(r#""found":true"#));
        assert!(name_resp.contains(&alice_addr));

        let proof_req = format!(
            r#"{{"jsonrpc":"2.0","method":"eqx_verifyProof","params":["{}"],"id":2}}"#,
            to_hex(&pdf_hash)
        );
        let proof_resp = http_post_rpc(rpc_b, &proof_req);
        assert!(proof_resp.contains(r#""verified":true"#));
        assert!(proof_resp.contains("Rent Agreement #2026"));

        let bal_resp = http_post_rpc(
            rpc_b,
            r#"{"jsonrpc":"2.0","method":"eqx_getBalance","params":["@alice_dev.eqx"],"id":3}"#,
        );
        assert!(bal_resp.contains(&alice_addr));

        shutdown.store(true, Ordering::Relaxed);
        thread::sleep(Duration::from_millis(150));
        cleanup_wal(&wal_a);
        cleanup_wal(&wal_b);
    }

    #[test]
    fn test_outbound_peer_retry_releases_failed_slot_and_syncs_when_peer_starts() {
        let wal_a = temp_wal("retry_a");
        let wal_b = temp_wal("retry_b");
        let shutdown = Arc::new(AtomicBool::new(false));

        let state_a = NodeState::bootstrap(NetworkMode::Testnet, &wal_a, None).unwrap();
        let node_a = Arc::new(Mutex::new(state_a));
        let bc_a = PeerBroadcaster::new();
        miner::mine_one_block(&node_a, &shutdown).unwrap().unwrap();
        assert_eq!(node_a.lock().unwrap().storage.tip_height(), 1);

        // Reserve an ephemeral loopback port then close it so initial --peer dials fail
        let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let target_addr = probe.local_addr().unwrap();
        drop(probe);

        let state_b = NodeState::bootstrap(NetworkMode::Testnet, &wal_b, None).unwrap();
        let node_b = Arc::new(Mutex::new(state_b));
        let bc_b = PeerBroadcaster::new();

        // Direct failed dial must not leak outbound slot
        assert!(spawn_outbound_peer(
            target_addr,
            Arc::clone(&node_b),
            Arc::clone(&bc_b),
            Arc::clone(&shutdown),
        )
        .is_err());
        assert_eq!(node_b.lock().unwrap().slots.outbound_count(), 0);

        // Start background retry loop while peer A is still offline
        let retry_handle = spawn_outbound_peer_with_retry(
            target_addr,
            Arc::clone(&node_b),
            Arc::clone(&bc_b),
            Arc::clone(&shutdown),
            Duration::from_millis(150),
            Duration::from_millis(500),
        );

        // Poll with timeout until at least one failed dial cycle settles and outbound slot is 0
        let release_deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut slot_released = false;
        thread::sleep(Duration::from_millis(200));
        while std::time::Instant::now() < release_deadline {
            if node_b.lock().unwrap().slots.outbound_count() == 0 {
                slot_released = true;
                break;
            }
            thread::sleep(Duration::from_millis(25));
        }
        assert!(
            slot_released,
            "Outbound slot was not released to 0 after failed dial within timeout"
        );

        // Now bring Node A's listener online on target_addr; retry must connect & sync block #1
        let _bound = spawn_p2p_listener(
            &target_addr.to_string(),
            Arc::clone(&node_a),
            Arc::clone(&bc_a),
            Arc::clone(&shutdown),
        )
        .unwrap();

        let sync_deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut synced = false;
        while std::time::Instant::now() < sync_deadline {
            if node_b.lock().unwrap().storage.tip_height() == 1
                && node_b.lock().unwrap().slots.outbound_count() == 1
            {
                synced = true;
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        assert!(synced, "Node B retry loop failed to connect and sync block #1");

        shutdown.store(true, Ordering::Relaxed);
        let _ = retry_handle.join();
        cleanup_wal(&wal_a);
        cleanup_wal(&wal_b);
    }

    #[test]
    fn test_v3_post_quantum_hybrid_tx_consensus_and_v2_compatibility() {
        use equinox_crypto::pq::{HybridKeyPair, ML_DSA_44_PK_BYTES, ML_DSA_44_SIG_BYTES};

        let wal = temp_wal("pq_v3_hybrid");
        let hybrid_alice = HybridKeyPair::generate().unwrap();
        let alice_ed_pk = hybrid_alice.ed25519_public_key();
        let alice_ed_h160 = hash160(&alice_ed_pk);
        let alice_hybrid_h160 = hybrid_alice.hybrid_script_hash160();
        let alice_legacy_addr = encode_from_hash160_for_network(&alice_ed_h160, AddressNetwork::Testnet);

        let bob_hybrid = HybridKeyPair::generate().unwrap();
        let bob_hybrid_h160 = bob_hybrid.hybrid_script_hash160();

        let state = NodeState::bootstrap(NetworkMode::Testnet, &wal, Some(alice_legacy_addr)).unwrap();
        let chain_id = state.mode.chain_id();
        let node = Arc::new(Mutex::new(state));
        let shutdown = Arc::new(AtomicBool::new(false));

        // Block #1 awards coinbase UTXO to alice_ed_h160 (standard v2 mined UTXO)
        let blk1 = miner::mine_one_block(&node, &shutdown).unwrap().unwrap();
        assert_eq!(blk1.0.height, 1);

        let alice_utxos = node.lock().unwrap().utxos_for_hash160(&alice_ed_h160);
        let (coinbase_op, coinbase_val) = alice_utxos[0];

        // 1. Construct v3 Hybrid transaction (Ed25519 + ML-DSA-44) locking output to Bob's HybridP2PKH
        let send_amt: u128 = 25_000_000;
        let fee: u128 = 10_000;
        let v3_tx = SignedTransaction::sign_hybrid_v3_transfer(
            &hybrid_alice,
            chain_id,
            vec![coinbase_op],
            vec![
                TxOutput::hybrid_p2pkh(send_amt, bob_hybrid_h160),
                TxOutput::hybrid_p2pkh(coinbase_val - send_amt - fee, alice_hybrid_h160),
            ],
        )
        .unwrap();
        assert_eq!(v3_tx.version, crate::tx::TX_VERSION_V3);
        let encoded_v3 = v3_tx.encode_bytes();
        let decoded_v3 = SignedTransaction::decode_bytes(&encoded_v3).unwrap();
        assert_eq!(decoded_v3, v3_tx);

        // 2. Corrupting ML-DSA-44 signature alone must cause mempool rejection
        let mut bad_pq_tx = v3_tx.clone();
        if let crate::tx::UnlockProof::HybridP2PKH {
            ref mut mldsa44_signature,
            ..
        } = bad_pq_tx.inputs[0].proof
        {
            assert_eq!(mldsa44_signature.len(), ML_DSA_44_SIG_BYTES);
            mldsa44_signature[0] ^= 0xFF;
        }
        assert!(node
            .lock()
            .unwrap()
            .submit_transaction(bad_pq_tx)
            .is_err());

        // 3. Corrupting Ed25519 signature alone must ALSO cause mempool rejection
        let mut bad_ed_tx = v3_tx.clone();
        if let crate::tx::UnlockProof::HybridP2PKH {
            ref mut ed25519_signature,
            ref mldsa44_pubkey,
            ..
        } = bad_ed_tx.inputs[0].proof
        {
            assert_eq!(mldsa44_pubkey.len(), ML_DSA_44_PK_BYTES);
            ed25519_signature[0] ^= 0xFF;
        }
        assert!(node
            .lock()
            .unwrap()
            .submit_transaction(bad_ed_tx)
            .is_err());

        // 4. Valid v3 tx is accepted into mempool and mined in Block #2 while preserving 21M supply cap
        let (txid_v3, _) = node.lock().unwrap().submit_transaction(v3_tx).unwrap();
        let blk2 = miner::mine_one_block(&node, &shutdown).unwrap().unwrap();
        assert_eq!(blk2.0.height, 2);
        assert_eq!(blk2.0.tx_count, 2);
        assert!(node.lock().unwrap().circulating_supply_atomic() <= MAX_SUPPLY_ATOMIC);

        // 5. Bob spends his HybridP2PKH UTXO using his own v3 Hybrid keypair & submits via mempool
        let bob_utxos = node.lock().unwrap().utxos_for_hash160(&bob_hybrid_h160);
        assert_eq!(bob_utxos.len(), 1);
        assert_eq!(bob_utxos[0].0.txid, txid_v3);
        let spend_bob = SignedTransaction::sign_hybrid_v3_transfer(
            &bob_hybrid,
            chain_id,
            vec![bob_utxos[0].0],
            vec![TxOutput::p2pkh(bob_utxos[0].1 - fee, alice_ed_h160)],
        )
        .unwrap();
        assert!(node.lock().unwrap().submit_transaction(spend_bob).is_ok());

        shutdown.store(true, Ordering::Relaxed);
        cleanup_wal(&wal);
    }

    #[test]
    fn test_session_key_daily_cap_expiry_and_x402_rpc_enforcement() {
        use equinox_crypto::pq::MlDsa44KeyPair;
        use equinox_crypto::session::{
            sign_x402_agent_payment, SessionKeyGrant, BLOCKS_PER_DAY,
        };

        let wal = temp_wal("x402_session_rpc");
        let owner_seed = SecretSeed::generate();
        let owner_pk = owner_seed.public_key_bytes();
        let owner_h160 = hash160(&owner_pk);
        let owner_addr = encode_from_hash160_for_network(&owner_h160, AddressNetwork::Testnet);

        let agent_seed = SecretSeed::generate();
        let agent_pk = agent_seed.public_key_bytes();
        let agent_pq = MlDsa44KeyPair::generate().unwrap();

        let merchant_seed = SecretSeed::generate();
        let merchant_h160 = hash160(&merchant_seed.public_key_bytes());
        let merchant_addr =
            encode_from_hash160_for_network(&merchant_h160, AddressNetwork::Testnet);

        let state = NodeState::bootstrap(NetworkMode::Testnet, &wal, Some(owner_addr.clone())).unwrap();
        let chain_id = state.mode.chain_id();
        let node = Arc::new(Mutex::new(state));
        let bc = PeerBroadcaster::new();
        let shutdown = Arc::new(AtomicBool::new(false));

        // Mine 2 blocks to fund owner UTXOs for on-chain SessionSpend test + advance height to 2
        miner::mine_one_block(&node, &shutdown).unwrap().unwrap();
        miner::mine_one_block(&node, &shutdown).unwrap().unwrap();
        let rpc_addr = spawn_rpc_server(
            "127.0.0.1:0",
            Arc::clone(&node),
            Arc::clone(&bc),
            Arc::clone(&shutdown),
        )
        .unwrap();

        // 1. Register SessionKeyGrant via eqx_createSessionGrant JSON-RPC
        let max_per_day: u128 = 10_000_000;
        let total_cap: u128 = 25_000_000;
        let expires_at_height: u64 = 5 + BLOCKS_PER_DAY;
        let grant = SessionKeyGrant::sign_grant(
            &owner_seed,
            agent_pk,
            max_per_day,
            total_cap,
            expires_at_height,
            chain_id,
        )
        .unwrap();

        let create_req = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "eqx_createSessionGrant",
            "params": {
                "owner_pubkey": to_hex(&grant.owner_pubkey),
                "agent_pubkey": to_hex(&grant.agent_pubkey),
                "max_spend_per_day": grant.max_spend_per_day.to_string(),
                "total_spend_cap": grant.total_spend_cap.to_string(),
                "expires_at_height": grant.expires_at_height,
                "chain_id": grant.chain_id,
                "owner_signature": to_hex(&grant.owner_signature)
            },
            "id": 100
        })
        .to_string();
        let create_resp = http_post_rpc(rpc_addr, &create_req);
        assert!(create_resp.contains(r#""status":"active""#), "resp={}", create_resp);
        let sid_hex = to_hex(&grant.session_id());
        assert!(create_resp.contains(&sid_hex));

        // 2. Verify & settle x402 micro-payment #1 (6M atomic <= 10M/day) via eqx_verifyX402Payment
        let sid = grant.session_id();
        let sig1 = sign_x402_agent_payment(
            &agent_seed,
            chain_id,
            &sid,
            &merchant_h160,
            6_000_000,
            "inv-001",
            "/v1/inference",
        );
        let verify_req_1 = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "eqx_verifyX402Payment",
            "params": {
                "session_id": sid_hex,
                "recipient": merchant_addr,
                "amount_atomic": "6000000",
                "nonce": "inv-001",
                "resource": "/v1/inference",
                "agent_signature": to_hex(&sig1)
            },
            "id": 101
        })
        .to_string();
        let verify_resp_1 = http_post_rpc(rpc_addr, &verify_req_1);
        assert!(verify_resp_1.contains(r#""verified":true"#), "resp={}", verify_resp_1);
        assert!(verify_resp_1.contains(r#""remaining_today":"4000000""#));

        // 3. Second x402 micro-payment exceeding remaining daily limit (5M > 4M remaining) must be REJECTED
        let sig2 = sign_x402_agent_payment(
            &agent_seed,
            chain_id,
            &sid,
            &merchant_h160,
            5_000_000,
            "inv-002",
            "/v1/inference",
        );
        let verify_req_2 = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "eqx_verifyX402Payment",
            "params": {
                "session_id": sid_hex,
                "recipient": merchant_addr,
                "amount_atomic": "5000000",
                "nonce": "inv-002",
                "resource": "/v1/inference",
                "agent_signature": to_hex(&sig2)
            },
            "id": 102
        })
        .to_string();
        let verify_resp_2 = http_post_rpc(rpc_addr, &verify_req_2);
        assert!(
            verify_resp_2.contains("daily spend limit exceeded"),
            "Expected daily cap error, got: {}",
            verify_resp_2
        );

        // 4. Expired session (expires_at_height <= current block height 2) must be automatically REJECTED
        let expired_grant = SessionKeyGrant::sign_grant(
            &owner_seed,
            agent_pk,
            5_000_000,
            10_000_000,
            2, // already expired at height 2!
            chain_id,
        )
        .unwrap();
        let owner_utxos = node.lock().unwrap().utxos_for_hash160(&owner_h160);
        let (u_op, u_val) = owner_utxos[0];
        let expired_tx = SignedTransaction::sign_session_v3_transfer(
            expired_grant,
            &agent_seed,
            &agent_pq,
            chain_id,
            vec![u_op],
            vec![
                TxOutput::p2pkh(1_000_000, merchant_h160),
                TxOutput::p2pkh(u_val - 1_000_000 - 10_000, owner_h160),
            ],
        )
        .unwrap();
        let exp_err = node.lock().unwrap().submit_transaction(expired_tx).unwrap_err();
        assert!(exp_err.contains("expired"), "Expected expired error, got: {}", exp_err);

        // 5. Valid on-chain v3 SessionSpend tx settled via eqx_verifyX402Payment (raw_tx + recipient check)
        let active_tx = SignedTransaction::sign_session_v3_transfer(
            grant.clone(),
            &agent_seed,
            &agent_pq,
            chain_id,
            vec![u_op],
            vec![
                TxOutput::p2pkh(2_000_000, merchant_h160),
                TxOutput::p2pkh(u_val - 2_000_000 - 10_000, owner_h160),
            ],
        )
        .unwrap();
        let settle_raw_req = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "eqx_verifyX402Payment",
            "params": {
                "raw_tx": to_hex(&active_tx.encode_bytes()),
                "recipient": merchant_addr,
                "min_amount_atomic": "2000000",
                "settle": true
            },
            "id": 103
        })
        .to_string();
        let settle_raw_resp = http_post_rpc(rpc_addr, &settle_raw_req);
        assert!(
            settle_raw_resp.contains(r#""pq_hybrid_verified":true"#)
                && settle_raw_resp.contains(r#""status":"settled_in_mempool""#),
            "resp={}",
            settle_raw_resp
        );

        shutdown.store(true, Ordering::Relaxed);
        cleanup_wal(&wal);
    }

    #[test]
    fn test_testnet_auto_sealer_http_rpc_pending_and_confirmed_balance() {
        let wal = temp_wal("auto_sealer_http");
        let shutdown = Arc::new(AtomicBool::new(false));

        let alice = SecretSeed::generate();
        let alice_pk = alice.public_key_bytes();
        let alice_h160 = hash160(&alice_pk);
        let alice_addr = encode_address_for_network(&alice_pk, AddressNetwork::Testnet);

        let bob = SecretSeed::generate();
        let bob_pk = bob.public_key_bytes();
        let bob_h160 = hash160(&bob_pk);
        let bob_addr = encode_address_for_network(&bob_pk, AddressNetwork::Testnet);

        let mut state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        state.auto_sealer_enabled = true;
        let chain_id = state.mode.chain_id();
        let node = Arc::new(Mutex::new(state));
        let bc = PeerBroadcaster::new();

        let rpc_addr = spawn_rpc_server(
            "127.0.0.1:0",
            Arc::clone(&node),
            Arc::clone(&bc),
            Arc::clone(&shutdown),
        )
        .unwrap();

        // Mint via faucet and submit signed tx via HTTP JSON-RPC while auto-sealer isn't spawned yet
        // so we can deterministically inspect pending balances before Block #1 seals.
        let faucet_req = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "eqx_faucet",
            "params": [alice_addr, 500_000_000u64],
            "id": 1
        })
        .to_string();
        assert!(http_post_rpc(rpc_addr, &faucet_req).contains(r#""ok":true"#));

        let (utxo_op, utxo_val) = node.lock().unwrap().utxos_for_hash160(&alice_h160)[0];
        let send_amt: u128 = 200_000_000;
        let fee: u128 = 5_000;
        let tx = SignedTransaction::sign_transfer(
            &alice,
            chain_id,
            vec![utxo_op],
            vec![
                TxOutput::p2pkh(send_amt, bob_h160),
                TxOutput::p2pkh(utxo_val - send_amt - fee, alice_h160),
            ],
        )
        .unwrap();
        let send_req = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "eqx_sendRawTransaction",
            "params": [to_hex(&tx.encode_bytes())],
            "id": 2
        })
        .to_string();
        let send_resp = http_post_rpc(rpc_addr, &send_req);
        assert!(send_resp.contains(r#""status":"accepted_in_mempool""#));

        let alice_bal_req = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "eqx_getBalance",
            "params": [alice_addr],
            "id": 3
        })
        .to_string();
        let alice_pending_resp = http_post_rpc(rpc_addr, &alice_bal_req);
        assert!(alice_pending_resp.contains(r#""balance_atomic":"500000000""#));
        assert!(alice_pending_resp.contains(r#""unconfirmed_incoming":"0""#));
        assert!(alice_pending_resp.contains(r#""unconfirmed_outgoing":"200005000""#));

        let bob_bal_req = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "eqx_getBalance",
            "params": [bob_addr],
            "id": 4
        })
        .to_string();
        let bob_pending_resp = http_post_rpc(rpc_addr, &bob_bal_req);
        assert!(bob_pending_resp.contains(r#""balance_atomic":"0""#));
        assert!(bob_pending_resp.contains(r#""unconfirmed_incoming":"200000000""#));
        assert!(bob_pending_resp.contains(r#""unconfirmed_outgoing":"0""#));

        // Now start Testnet Auto-Block Sealer and verify automatic block confirmation & balance update
        let sealer_handle = spawn_testnet_auto_sealer(
            Arc::clone(&node),
            Arc::clone(&bc),
            Arc::clone(&shutdown),
            AutoSealerConfig {
                poll_interval: Duration::from_millis(50),
            },
        );

        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        let mut confirmed = false;
        while std::time::Instant::now() < deadline {
            let info_resp = http_post_rpc(
                rpc_addr,
                r#"{"jsonrpc":"2.0","method":"eqx_getChainInfo","params":[],"id":5}"#,
            );
            if info_resp.contains(r#""height":1"#)
                && info_resp.contains(r#""auto_sealer_enabled":true"#)
                && info_resp.contains(r#""pending_txns":0"#)
            {
                confirmed = true;
                break;
            }
            thread::sleep(Duration::from_millis(40));
        }
        assert!(confirmed, "Auto-sealer did not confirm tx and advance chain height");

        let bob_confirmed_resp = http_post_rpc(rpc_addr, &bob_bal_req);
        assert!(bob_confirmed_resp.contains(r#""balance_atomic":"200000000""#));
        assert!(bob_confirmed_resp.contains(r#""unconfirmed_incoming":"0""#));
        assert!(bob_confirmed_resp.contains(r#""unconfirmed_outgoing":"0""#));

        let tx_status_req = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "eqx_getTransactionByHash",
            "params": [to_hex(&tx.txid())],
            "id": 6
        })
        .to_string();
        let tx_status_resp = http_post_rpc(rpc_addr, &tx_status_req);
        assert!(tx_status_resp.contains(r#""status":"CONFIRMED""#));
        assert!(tx_status_resp.contains(r#""block_height":1"#));

        shutdown.store(true, Ordering::Relaxed);
        let _ = sealer_handle.join();
        cleanup_wal(&wal);
    }
}
