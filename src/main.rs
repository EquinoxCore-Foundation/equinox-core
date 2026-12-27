#![allow(dead_code)]
// src/main.rs
// Equinox (EQX) L1 — Audit-Grade Mainnet & Testnet Full Node, Fresh Wallet Generator ('new-wallet'),
// Live P2P TCP Server (Port 9333), Background Sync & Tx Relay Worker, 1.70% Royalty Split & JSON-RPC 2.0.

pub mod config;
pub mod security_hardening;
pub mod token_registry;
pub mod token_rpc;
pub mod token_auth;
pub mod evm_precompile;
pub mod evm_engine;
pub mod evm_rpc;
pub mod consensus;
pub mod crypto;
pub mod dex;
pub mod gui_wallet;
pub mod mempool;
pub mod network;
pub mod primitives;
pub mod rpc;
pub use rpc::rpc_server;
pub mod state;
pub mod storage;
pub mod wallet;

use crate::config::{
    Network, NetworkConfig, DAA_AVERAGING_WINDOW, MAX_SUPPLY, PROTOCOL_VERSION, SYMBOL,
    TOKEN_NAME,
};
use crate::consensus::fork_choice::ForkResolver;
use crate::consensus::pow::{ProofOfWorkEngine, MEDIAN_TIME_PAST_WINDOW};
use crate::consensus::royalty::ProtocolRoyaltyEngine;
use crate::consensus::tokenomics::TokenomicsEngine;
use crate::consensus::validator::{BlockUndoData, ConsensusValidator};
use crate::crypto::hash::{constant_time_eq, sha256d, Hash256};
use crate::dex::LiquidityPool;
use crate::gui_wallet::GuiWalletApp;
use crate::mempool::pool::Mempool;
use crate::network::discovery::PeerDiscovery;
use crate::network::peer_manager::{
    P2PMessage, PeerDirection, PeerManager, MAX_P2P_MESSAGE_BYTES, WIRE_HEADER_BYTES,
};
use crate::network::sync::BlockSyncEngine;
use crate::primitives::block::Block;
use crate::primitives::transaction::{Transaction, TxOutput};
use crate::rpc::cli_commands::{CliCommandHandler, NodeCliCommand};
use crate::rpc::rpc_server::{RpcServer, RpcSharedState};
use crate::state::snapshot::ChainstateSnapshot;
use crate::state::utxo_set::UtxoSet;
use crate::storage::flatfile::FlatFileStorage;
use crate::wallet::address::is_valid_address_for_network;
use crate::wallet::manager::WalletManager;

use std::collections::{HashMap, HashSet};
use std::env;
use std::fs;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use zeroize::Zeroize;

static ACTIVE_P2P_THREADS: AtomicUsize = AtomicUsize::new(0);
const MAX_CONCURRENT_P2P_THREADS: usize = 64;

pub struct EquinoxNodeEngine {
    pub network_config: NetworkConfig,
    pub network_mode: String,
    pub data_dir: PathBuf,
    pub chainstate_path: PathBuf,
    pub dex_state_path: PathBuf,
    pub wallet_path: PathBuf,
    pub genesis_owner_address: String,
    pub local_node_id: Hash256,
    pub shared_state: Arc<Mutex<RpcSharedState>>,
    pub fork_resolver: Arc<Mutex<ForkResolver>>,
    pub spent_key_images: Arc<Mutex<HashSet<Hash256>>>,
    pub current_total_supply: u64,
    pub peer_manager: Arc<Mutex<PeerManager>>,
    pub peer_discovery: Arc<Mutex<PeerDiscovery>>,
    pub sync_engine: Arc<Mutex<BlockSyncEngine>>,
    pub gui_controller: GuiWalletApp,
}

impl EquinoxNodeEngine {
    pub fn initialize<P: AsRef<Path>>(data_dir: P) -> Result<Self, String> {
        Self::initialize_with_config(data_dir, NetworkConfig::mainnet())
    }

    pub fn initialize_for_network(network: Network) -> Result<Self, String> {
        let config = NetworkConfig::for_network(network);
        let dir = config.data_dir.clone();
        Self::initialize_with_config(dir, config)
    }

    pub fn create_master_wallet_files<P: AsRef<Path>>(
        data_dir: P,
        password: &str,
    ) -> Result<(String, String, String, String), String> {
        Self::create_master_wallet_files_for_network(
            data_dir,
            password,
            &NetworkConfig::default(),
        )
    }

    pub fn create_master_wallet_files_for_network<P: AsRef<Path>>(
        data_dir: P,
        password: &str,
        config: &NetworkConfig,
    ) -> Result<(String, String, String, String), String> {
        let base_dir = data_dir.as_ref().to_path_buf();
        if !base_dir.exists() {
            fs::create_dir_all(&base_dir)
                .map_err(|e| format!("ডেটা ডিরেক্টরি তৈরি ব্যর্থ: {}", e))?;
        }

        let wallet_path = base_dir.join("wallet.dat");
        let (mut manager, mut mnemonic_phrase) =
            WalletManager::create_new_24_words(&wallet_path, password)?;

        let owner_addr = manager.get_address_for_network(0, 0, config)?;
        let liquidity_addr = manager.get_address_for_network(0, 1, config)?;
        let marketing_addr = manager.get_address_for_network(0, 2, config)?;
        let reserve_addr = manager.get_address_for_network(0, 3, config)?;

        manager.scrub_mnemonic_from_ram();
        mnemonic_phrase.zeroize();

        let addr_file = base_dir.join("genesis_owner_address.txt");
        fs::write(&addr_file, &owner_addr)
            .map_err(|e| format!("ওনার অ্যাড্রেস ফাইল সেভ ব্যর্থ: {}", e))?;

        let vaults_file = base_dir.join("genesis_vault_addresses.txt");
        let vaults_content = format!("{}\n{}\n{}\n", liquidity_addr, marketing_addr, reserve_addr);
        fs::write(&vaults_file, vaults_content)
            .map_err(|e| format!("ভল্ট অ্যাড্রেস ফাইল সেভ ব্যর্থ: {}", e))?;

        println!("\n================================================================");
        println!("   নতুন ২৪-শব্দের মাস্টার ওনার ওয়ালেট সফলভাবে তৈরি হয়েছে!");
        println!("================================================================");
        println!("  [নিরাপত্তা] রিকভারি সিড ফ্রেজ ডিফল্টভাবে stdout-এ প্রিন্ট করা হয়নি;");
        println!("              এটি আপনার পাসওয়ার্ডে এনক্রিপ্ট হয়ে wallet.dat-এ সংরক্ষিত রয়েছে।");
        println!("  ১. Owner Vault Address (Index 0)     : {}", owner_addr);
        println!("  ২. Liquidity Vault Address (Index 1) : {}", liquidity_addr);
        println!("  ৩. Marketing Vault Address (Index 2) : {}", marketing_addr);
        println!("  ৪. Reserve Vault Address (Index 3)   : {}", reserve_addr);
        println!("  Encrypted Keystore File              : {}", wallet_path.display());
        println!("================================================================\n");

        Ok((owner_addr, liquidity_addr, marketing_addr, reserve_addr))
    }

    fn resolve_genesis_vault_addresses(
        base_dir: &Path,
        config: &NetworkConfig,
    ) -> (String, String, String, String) {
        let genesis_addr_file = base_dir.join("genesis_owner_address.txt");
        let vaults_file = base_dir.join("genesis_vault_addresses.txt");

        let (default_owner, mut liquidity_addr, mut marketing_addr, mut reserve_addr) =
            config.genesis_vault_addresses();

        let owner_addr = if let Ok(custom_addr) = fs::read_to_string(&genesis_addr_file) {
            let trimmed = custom_addr.trim().to_string();
            if is_valid_address_for_network(&trimmed, config.network) {
                trimmed
            } else {
                default_owner
            }
        } else {
            default_owner
        };

        if let Ok(vaults_raw) = fs::read_to_string(&vaults_file) {
            let lines: Vec<&str> = vaults_raw
                .lines()
                .map(|l| l.trim())
                .filter(|l| !l.is_empty())
                .collect();
            if lines.len() >= 3
                && is_valid_address_for_network(lines[0], config.network)
                && is_valid_address_for_network(lines[1], config.network)
                && is_valid_address_for_network(lines[2], config.network)
            {
                liquidity_addr = lines[0].to_string();
                marketing_addr = lines[1].to_string();
                reserve_addr = lines[2].to_string();
            }
        }

        (owner_addr, liquidity_addr, marketing_addr, reserve_addr)
    }

    pub fn initialize_with_mode<P: AsRef<Path>>(
        data_dir: P,
        network_mode: &str,
    ) -> Result<Self, String> {
        let network = Network::from_str_name(network_mode)?;
        Self::initialize_with_config(data_dir, NetworkConfig::for_network(network))
    }

    pub fn initialize_with_config<P: AsRef<Path>>(
        data_dir: P,
        network_config: NetworkConfig,
    ) -> Result<Self, String> {
        let base_dir = data_dir.as_ref().to_path_buf();
        let blocks_dir = base_dir.join("blocks");
        let chainstate_path = base_dir.join("chainstate.dat");
        let dex_state_path = base_dir.join("dex_state.dat");
        let wallet_path = base_dir.join("wallet.dat");

        if !base_dir.exists() {
            fs::create_dir_all(&base_dir)
                .map_err(|e| format!("ডেটা ডিরেক্টরি তৈরি ব্যর্থ: {}", e))?;
        }

        let (owner_addr, liquidity_addr, marketing_addr, reserve_addr) =
            Self::resolve_genesis_vault_addresses(&base_dir, &network_config);

        let mut storage = FlatFileStorage::open_with_network(&blocks_dir, &network_config)
            .map_err(|e| format!("ব্লক স্টোরেজ খুলতে ব্যর্থ: {}", e))?;

        let mut utxo_set = UtxoSet::new();
        let mut spent_key_images: HashSet<Hash256> = HashSet::new();
        let mut current_total_supply = 0u64;
        let mut initial_undo_data: HashMap<Hash256, BlockUndoData> = HashMap::new();
        let mut initial_blocks_by_hash: HashMap<Hash256, Block> = HashMap::new();
        let fork_resolver: ForkResolver;

        if storage.total_stored_blocks() == 0 {
            let mut genesis_block = Block::genesis_for_network(
                &network_config,
                &owner_addr,
                &liquidity_addr,
                &marketing_addr,
                &reserve_addr,
            );
            genesis_block.header.difficulty_target = network_config.initial_difficulty_bits;

            if !genesis_block.mine(Some(5_000_000)) {
                return Err("জেনেসিস ব্লক প্রুফ-অফ-ওয়ার্ক মাইনিং ব্যর্থ হয়েছে".to_string());
            }

            let outcome = ConsensusValidator::validate_and_apply_block_for_network(
                &genesis_block,
                None,
                &mut utxo_set,
                &mut spent_key_images,
                0,
                &network_config,
            )?;

            current_total_supply = outcome.new_total_supply_atomic;
            initial_undo_data.insert(genesis_block.hash(), outcome.undo_data);
            initial_blocks_by_hash.insert(genesis_block.hash(), genesis_block.clone());
            storage
                .append_block(&genesis_block)
                .map_err(|e| format!("জেনেসিস ব্লক ডিস্কে সেভ ব্যর্থ: {}", e))?;

            ChainstateSnapshot::save_full_state(
                &chainstate_path,
                &utxo_set.utxos,
                &spent_key_images,
                0,
            )?;
            fork_resolver = ForkResolver::new_for_network(genesis_block.header, &network_config);
        } else {
            let genesis_block = storage
                .read_block_by_height(0)
                .map_err(|e| format!("ডিস্ক থেকে জেনেসিস ব্লক (#0) রিড ব্যর্থ: {}", e))?;
            initial_blocks_by_hash.insert(genesis_block.hash(), genesis_block.clone());

            let mut resolver =
                ForkResolver::new_for_network(genesis_block.header.clone(), &network_config);
            let latest_height = storage.latest_stored_height().unwrap_or(0);
            let mut snapshot_loaded = false;
            let replay_now_ts = Self::current_unix_timestamp();

            if let Ok((snap_ledger, snap_ki, snap_height)) =
                ChainstateSnapshot::load_full_state(&chainstate_path)
            {
                if snap_height <= latest_height {
                    let mut temp_utxo = UtxoSet { utxos: snap_ledger };
                    let mut temp_ki = snap_ki;

                    if let Ok(mut temp_supply) = temp_utxo.verify_supply_invariant() {
                        if temp_supply > 0 {
                            let mut chain_ok = true;

                            for h in 1..=snap_height {
                                match storage.read_block_by_height(h) {
                                    Ok(blk) => {
                                        initial_blocks_by_hash.insert(blk.hash(), blk.clone());
                                        if resolver.append_to_main_chain(blk.header).is_err() {
                                            chain_ok = false;
                                            break;
                                        }
                                    }
                                    Err(_) => {
                                        chain_ok = false;
                                        break;
                                    }
                                }
                            }

                            if chain_ok {
                                let mut prev_hdr =
                                    resolver.headers_by_height.get(&snap_height).cloned();
                                for h in (snap_height + 1)..=latest_height {
                                    match storage.read_block_by_height(h) {
                                        Ok(blk) => {
                                            let anchor_h = h.saturating_sub(DAA_AVERAGING_WINDOW);
                                            let anchor_hdr =
                                                resolver.headers_by_height.get(&anchor_h).cloned();
                                            let recent_hdrs =
                                                resolver.recent_headers(MEDIAN_TIME_PAST_WINDOW);
                                            match ConsensusValidator::validate_and_apply_block_with_context(
                                                &blk,
                                                prev_hdr.as_ref(),
                                                anchor_hdr.as_ref(),
                                                &recent_hdrs,
                                                replay_now_ts,
                                                &mut temp_utxo,
                                                &mut temp_ki,
                                                temp_supply,
                                                Some(&network_config),
                                            ) {
                                                Ok(outcome) => {
                                                    temp_supply = outcome.new_total_supply_atomic;
                                                    initial_undo_data
                                                        .insert(blk.hash(), outcome.undo_data);
                                                    initial_blocks_by_hash
                                                        .insert(blk.hash(), blk.clone());
                                                    if resolver
                                                        .append_to_main_chain(blk.header.clone())
                                                        .is_err()
                                                    {
                                                        chain_ok = false;
                                                        break;
                                                    }
                                                    prev_hdr = Some(blk.header);
                                                }
                                                Err(_) => {
                                                    chain_ok = false;
                                                    break;
                                                }
                                            }
                                        }
                                        Err(_) => {
                                            chain_ok = false;
                                            break;
                                        }
                                    }
                                }
                            }

                            if chain_ok {
                                utxo_set = temp_utxo;
                                spent_key_images = temp_ki;
                                current_total_supply = temp_supply;
                                snapshot_loaded = true;
                            }
                        }
                    }
                }
            }

            if !snapshot_loaded {
                utxo_set = UtxoSet::new();
                spent_key_images.clear();
                current_total_supply = 0;
                initial_undo_data.clear();
                resolver = ForkResolver::new_for_network(
                    genesis_block.header.clone(),
                    &network_config,
                );

                let mut prev_header = None;
                for h in 0..=latest_height {
                    let blk = storage
                        .read_block_by_height(h)
                        .map_err(|e| format!("ব্লক #{} ডিস্ক থেকে রিড ব্যর্থ: {}", h, e))?;

                    let anchor_hdr = if h == 0 {
                        None
                    } else {
                        let anchor_h = h.saturating_sub(DAA_AVERAGING_WINDOW);
                        resolver.headers_by_height.get(&anchor_h).cloned()
                    };
                    let recent_hdrs = if h == 0 {
                        Vec::new()
                    } else {
                        resolver.recent_headers(MEDIAN_TIME_PAST_WINDOW)
                    };
                    let outcome = ConsensusValidator::validate_and_apply_block_with_context(
                        &blk,
                        prev_header.as_ref(),
                        anchor_hdr.as_ref(),
                        &recent_hdrs,
                        replay_now_ts,
                        &mut utxo_set,
                        &mut spent_key_images,
                        current_total_supply,
                        Some(&network_config),
                    )?;

                    current_total_supply = outcome.new_total_supply_atomic;
                    initial_undo_data.insert(blk.hash(), outcome.undo_data);
                    initial_blocks_by_hash.insert(blk.hash(), blk.clone());
                    if h > 0 {
                        resolver.append_to_main_chain(blk.header.clone())?;
                    }
                    prev_header = Some(blk.header);
                }
            }

            ChainstateSnapshot::save_full_state(
                &chainstate_path,
                &utxo_set.utxos,
                &spent_key_images,
                latest_height,
            )?;
            fork_resolver = resolver;
        }

        let tip_state = fork_resolver.current_state();
        let mut rpc_state = RpcSharedState::new_with_network(
            utxo_set,
            Mempool::with_network(&network_config),
            Some(storage),
            tip_state.height,
            tip_state.finalized_height,
            0,
            network_config.clone(),
            base_dir.clone(),
        );
        rpc_state.block_undo_data = initial_undo_data;
        rpc_state.known_blocks_by_hash = initial_blocks_by_hash;

        if let Ok(loaded_dex) = LiquidityPool::load_from_file(&dex_state_path) {
            rpc_state.dex_pool = loaded_dex;
        } else {
            let _ = rpc_state.dex_pool.save_to_file(&dex_state_path);
        }

        let shared_state = Arc::new(Mutex::new(rpc_state));
        let now_ts = Self::current_unix_timestamp();
        let local_node_id = sha256d(base_dir.to_string_lossy().as_bytes());

        let peer_discovery = Arc::new(Mutex::new(PeerDiscovery::new(local_node_id, now_ts)));
        let peer_manager = Arc::new(Mutex::new(PeerManager::with_network(network_config.clone())));
        let sync_engine = Arc::new(Mutex::new(BlockSyncEngine::new()));
        let fork_resolver_arc = Arc::new(Mutex::new(fork_resolver));
        let spent_ki_arc = Arc::new(Mutex::new(spent_key_images));
        let gui_controller = GuiWalletApp::new(&wallet_path, Arc::clone(&shared_state));
        let network_mode = network_config.network.as_str().to_ascii_uppercase();

        Ok(Self {
            network_config,
            network_mode,
            data_dir: base_dir,
            chainstate_path,
            dex_state_path,
            wallet_path,
            genesis_owner_address: owner_addr,
            local_node_id,
            shared_state,
            fork_resolver: fork_resolver_arc,
            spent_key_images: spent_ki_arc,
            current_total_supply,
            peer_manager,
            peer_discovery,
            sync_engine,
            gui_controller,
        })
    }

    pub fn generate_fresh_master_wallet(&mut self, password: &str) -> Result<(), String> {
        let (owner_addr, liquidity_addr, marketing_addr, reserve_addr) =
            Self::create_master_wallet_files_for_network(
                &self.data_dir,
                password,
                &self.network_config,
            )?;
        self.genesis_owner_address = owner_addr.clone();

        let current_height = self
            .fork_resolver
            .lock()
            .map(|fr| fr.current_state().height)
            .unwrap_or(0);

        if current_height == 0 {
            let mut genesis_block = Block::genesis_for_network(
                &self.network_config,
                &owner_addr,
                &liquidity_addr,
                &marketing_addr,
                &reserve_addr,
            );
            genesis_block.header.difficulty_target = self.network_config.initial_difficulty_bits;

            if !genesis_block.mine(Some(5_000_000)) {
                return Err("নতুন ওয়ালেটের জন্য জেনেসিস ব্লক মাইনিং ব্যর্থ হয়েছে".to_string());
            }

            let mut new_utxos = UtxoSet::new();
            let mut new_ki: HashSet<Hash256> = HashSet::new();
            let outcome = ConsensusValidator::validate_and_apply_block_for_network(
                &genesis_block,
                None,
                &mut new_utxos,
                &mut new_ki,
                0,
                &self.network_config,
            )?;

            let blocks_dir = self.data_dir.join("blocks");
            let mut st = self
                .shared_state
                .lock()
                .map_err(|_| "SharedState লক ত্রুটি".to_string())?;
            let mut fr = self
                .fork_resolver
                .lock()
                .map_err(|_| "ForkResolver লক ত্রুটি".to_string())?;
            let mut ki = self
                .spent_key_images
                .lock()
                .map_err(|_| "KeyImage লক ত্রুটি".to_string())?;

            st.storage = None;
            let _ = fs::remove_dir_all(&blocks_dir);
            let mut fresh_storage = FlatFileStorage::open_with_network(&blocks_dir, &self.network_config)
                .map_err(|e| format!("স্টোরেজ পুনরায় খুলতে ব্যর্থ: {}", e))?;
            fresh_storage
                .append_block(&genesis_block)
                .map_err(|e| format!("নতুন জেনেসিস ব্লক সেভ ব্যর্থ: {}", e))?;

            ChainstateSnapshot::save_full_state(
                &self.chainstate_path,
                &new_utxos.utxos,
                &new_ki,
                0,
            )?;

            st.utxo_set = new_utxos;
            st.storage = Some(fresh_storage);
            st.best_height = 0;
            st.finalized_height = 0;
            st.block_undo_data.clear();
            st.block_undo_data.insert(genesis_block.hash(), outcome.undo_data);
            st.known_blocks_by_hash.clear();
            st.known_blocks_by_hash.insert(genesis_block.hash(), genesis_block.clone());
            *fr = ForkResolver::new_for_network(genesis_block.header, &self.network_config);
            *ki = new_ki;
            self.current_total_supply = outcome.new_total_supply_atomic;
        }

        Ok(())
    }

    fn current_unix_timestamp() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(1_729_468_800)
    }

    pub fn start_p2p_server_background(&self, bind_addr: Option<&str>) -> Result<String, String> {
        let addr_str = bind_addr
            .map(|s| s.to_string())
            .unwrap_or_else(|| format!("0.0.0.0:{}", self.network_config.p2p_port));

        let listener = TcpListener::bind(&addr_str)
            .map_err(|e| format!("P2P পোর্ট ({}) বাইন্ড ব্যর্থ: {}", addr_str, e))?;

        let bound_addr = listener
            .local_addr()
            .map(|a| a.to_string())
            .unwrap_or_else(|_| addr_str);

        let pm_clone = Arc::clone(&self.peer_manager);
        let pd_clone = Arc::clone(&self.peer_discovery);
        let ss_clone = Arc::clone(&self.shared_state);
        let fr_clone = Arc::clone(&self.fork_resolver);
        let ki_clone = Arc::clone(&self.spent_key_images);
        let sync_clone = Arc::clone(&self.sync_engine);
        let chainstate_path = self.chainstate_path.clone();
        let node_id = self.local_node_id;
        let net_cfg = self.network_config.clone();

        // ১. ইনবাউন্ড P2P লিসেনার থ্রেড
        thread::spawn(move || {
            for stream_res in listener.incoming() {
                if let Ok(stream) = stream_res {
                    let active = ACTIVE_P2P_THREADS.load(Ordering::SeqCst);
                    if active >= MAX_CONCURRENT_P2P_THREADS {
                        drop(stream);
                        continue;
                    }

                    ACTIVE_P2P_THREADS.fetch_add(1, Ordering::SeqCst);
                    let pm = Arc::clone(&pm_clone);
                    let pd = Arc::clone(&pd_clone);
                    let ss = Arc::clone(&ss_clone);
                    let fr = Arc::clone(&fr_clone);
                    let ki = Arc::clone(&ki_clone);
                    let se = Arc::clone(&sync_clone);
                    let cs_path = chainstate_path.clone();
                    let cfg = net_cfg.clone();

                    thread::spawn(move || {
                        let _ = Self::handle_incoming_p2p_stream(
                            stream, node_id, cs_path, cfg, pm, pd, ss, fr, ki, se,
                        );
                        ACTIVE_P2P_THREADS.fetch_sub(1, Ordering::SeqCst);
                    });
                }
            }
        });

        // ২. ব্যাকগ্রাউন্ড RPC-to-P2P রিলে ও অ্যাক্টিভ সিঙ্ক ওয়ার্কার থ্রেড
        let ss_worker = Arc::clone(&self.shared_state);
        let pm_worker = Arc::clone(&self.peer_manager);
        let pd_worker = Arc::clone(&self.peer_discovery);
        let fr_worker = Arc::clone(&self.fork_resolver);
        let ki_worker = Arc::clone(&self.spent_key_images);
        let se_worker = Arc::clone(&self.sync_engine);
        let cs_worker = self.chainstate_path.clone();
        let cfg_worker = self.network_config.clone();
        let node_id_worker = self.local_node_id;
        thread::spawn(move || {
            let mut tick: u64 = 0;
            loop {
                thread::sleep(Duration::from_secs(2));
                tick = tick.wrapping_add(1);

                let pending_txs: Vec<Transaction> = {
                    if let Ok(mut st) = ss_worker.lock() {
                        st.pending_p2p_relays.drain(..).collect()
                    } else {
                        Vec::new()
                    }
                };

                if !pending_txs.is_empty() {
                    let targets = pm_worker
                        .lock()
                        .map(|pm| pm.broadcast_targets())
                        .unwrap_or_default();

                    for tx in pending_txs {
                        if let Ok(frame) = PeerManager::encode_wire_frame_with_magic(
                            &P2PMessage::RelayTransaction(tx),
                            cfg_worker.magic_bytes,
                        ) {
                            for addr in &targets {
                                if let Ok(sock) = addr.parse::<SocketAddr>() {
                                    if let Ok(mut s) =
                                        TcpStream::connect_timeout(&sock, Duration::from_secs(2))
                                    {
                                        let _ = s.write_all(&frame);
                                        let _ = s.flush();
                                    }
                                }
                            }
                        }
                    }
                }

                // প্রতি ১০ সেকেন্ডে অ্যাক্টিভ/ডিসকভার্ড পিয়ার থেকে হেডার-ফার্স্ট সিঙ্ক চেষ্টা
                if tick % 5 == 0 {
                    let mut candidates = pm_worker
                        .lock()
                        .map(|pm| pm.broadcast_targets())
                        .unwrap_or_default();
                    if let Ok(pd) = pd_worker.lock() {
                        for p in pd.select_best_sync_peers(4) {
                            if !candidates.contains(&p.socket_addr) {
                                candidates.push(p.socket_addr);
                            }
                        }
                    }
                    let local_port_suffix = format!(":{}", cfg_worker.p2p_port);
                    for addr in candidates.into_iter().take(4) {
                        if addr.ends_with(&local_port_suffix)
                            && (addr.starts_with("127.0.0.1:") || addr.starts_with("0.0.0.0:"))
                        {
                            continue;
                        }
                        let _ = Self::sync_with_peer_once(
                            &addr,
                            node_id_worker,
                            &cs_worker,
                            &cfg_worker,
                            &pm_worker,
                            &ss_worker,
                            &fr_worker,
                            &ki_worker,
                            &se_worker,
                        );
                    }
                }
            }
        });

        Ok(bound_addr)
    }

    fn read_wire_frame_from_stream(
        stream: &mut TcpStream,
        expected_magic: [u8; 4],
        peer_addr: &str,
        peer_manager: &Arc<Mutex<PeerManager>>,
        now: u64,
    ) -> Result<Option<P2PMessage>, String> {
        let mut header_buf = [0u8; WIRE_HEADER_BYTES];
        match stream.read_exact(&mut header_buf) {
            Ok(()) => {}
            Err(ref e)
                if e.kind() == std::io::ErrorKind::UnexpectedEof
                    || e.kind() == std::io::ErrorKind::WouldBlock
                    || e.kind() == std::io::ErrorKind::TimedOut =>
            {
                return Ok(None);
            }
            Err(e) => return Err(e.to_string()),
        }

        if !constant_time_eq(&header_buf[0..4], &expected_magic) {
            if let Ok(mut pm) = peer_manager.lock() {
                pm.penalize_peer(
                    peer_addr,
                    crate::network::banman::MisbehaviorReason::InvalidMagicBytes,
                    now,
                );
            }
            return Err("Invalid network magic bytes (peer penalized)".to_string());
        }

        let mut len_bytes = [0u8; 4];
        len_bytes.copy_from_slice(&header_buf[4..8]);
        let payload_len = u32::from_le_bytes(len_bytes) as usize;

        if payload_len == 0 || payload_len > MAX_P2P_MESSAGE_BYTES {
            if let Ok(mut pm) = peer_manager.lock() {
                pm.penalize_peer(
                    peer_addr,
                    crate::network::banman::MisbehaviorReason::MalformedMessage,
                    now,
                );
            }
            return Err("P2P পেলোড সাইজ সীমার বাইরে".to_string());
        }

        let mut full_frame = Vec::with_capacity(WIRE_HEADER_BYTES + payload_len);
        full_frame.extend_from_slice(&header_buf);
        let mut payload_buf = vec![0u8; payload_len];

        let p2p_deadline = std::time::Instant::now() + Duration::from_secs(15);
        let mut total_read = 0usize;
        while total_read < payload_len {
            if std::time::Instant::now() > p2p_deadline {
                if let Ok(mut pm) = peer_manager.lock() {
                    pm.penalize_peer(
                        peer_addr,
                        crate::network::banman::MisbehaviorReason::SpammingOrRateLimit,
                        now,
                    );
                }
                return Err("P2P read timeout: Slowloris payload starvation prevented".to_string());
            }
            let n = match stream.read(&mut payload_buf[total_read..]) {
                Ok(0) => return Err("Unexpected EOF reading P2P payload".to_string()),
                Ok(bytes) => bytes,
                Err(ref e)
                    if e.kind() == std::io::ErrorKind::WouldBlock
                        || e.kind() == std::io::ErrorKind::TimedOut =>
                {
                    continue;
                }
                Err(e) => return Err(e.to_string()),
            };
            total_read += n;
        }
        full_frame.extend_from_slice(&payload_buf);

        match PeerManager::decode_wire_frame_with_magic(&full_frame, expected_magic) {
            Ok(msg) => Ok(Some(msg)),
            Err(e) => {
                if let Ok(mut pm) = peer_manager.lock() {
                    pm.penalize_peer(
                        peer_addr,
                        crate::network::banman::MisbehaviorReason::MalformedMessage,
                        now,
                    );
                }
                Err(e.to_string())
            }
        }
    }

    fn lookup_known_block(st: &RpcSharedState, block_hash: &Hash256) -> Result<Block, String> {
        if let Some(blk) = st.known_blocks_by_hash.get(block_hash) {
            return Ok(blk.clone());
        }
        if let Some(storage) = &st.storage {
            if let Ok(blk) = storage.read_block_by_hash(block_hash) {
                return Ok(blk);
            }
        }
        Err(format!(
            "Missing block body for hash {}",
            hex::encode(block_hash)
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_synced_block_atomically(
        block: Block,
        chainstate_path: &Path,
        network_config: &NetworkConfig,
        st: &mut RpcSharedState,
        fr: &mut ForkResolver,
        ki: &mut HashSet<Hash256>,
    ) -> Result<(), String> {
        block.verify_structural_integrity()?;
        let block_hash = block.hash();
        if fr.blocks_by_hash.contains_key(&block_hash) {
            return Ok(());
        }

        let mut staged_fr = fr.clone();
        let Some(plan) = staged_fr.stage_candidate_header(block.header.clone())? else {
            // Side-fork block with <= cumulative work: keep staged in ForkResolver; cap memory cache.
            *fr = staged_fr;
            const MAX_KNOWN_BLOCKS_CACHE: usize = 4096;
            if st.known_blocks_by_hash.len() < MAX_KNOWN_BLOCKS_CACHE {
                st.known_blocks_by_hash.insert(block_hash, block);
            }
            return Ok(());
        };

        let now_ts = Self::current_unix_timestamp();

        if plan.disconnected_hashes.is_empty() {
            let parent_hash = block.header.prev_block_hash;
            let parent_hdr = staged_fr
                .blocks_by_hash
                .get(&parent_hash)
                .map(|n| n.header.clone())
                .ok_or_else(|| "Canonical UTXO parent header is missing".to_string())?;
            let anchor_h = block.header.height.saturating_sub(DAA_AVERAGING_WINDOW);
            let anchor_hdr = staged_fr.ancestor_at_height(parent_hash, anchor_h)?;
            let recent_hdrs = staged_fr.recent_headers_for_parent(parent_hash, MEDIAN_TIME_PAST_WINDOW);

            let mut staged_utxos = st.utxo_set.clone();
            let mut staged_ki = ki.clone();
            let current_supply = staged_utxos.verify_supply_invariant()?;

            let outcome = ConsensusValidator::validate_and_apply_block_with_context(
                &block,
                Some(&parent_hdr),
                Some(&anchor_hdr),
                &recent_hdrs,
                now_ts,
                &mut staged_utxos,
                &mut staged_ki,
                current_supply,
                Some(network_config),
            )?;

            if let Some(storage) = &mut st.storage {
                storage
                    .append_block(&block)
                    .map_err(|e| format!("Failed to persist accepted block: {}", e))?;
                let _ = storage.set_canonical_block_at_height(block.header.height, &block_hash);
            }
            ChainstateSnapshot::save_full_state(
                chainstate_path,
                &staged_utxos.utxos,
                &staged_ki,
                block.header.height,
            )?;

            *fr = staged_fr;
            st.utxo_set = staged_utxos;
            *ki = staged_ki;
            st.block_undo_data.insert(block_hash, outcome.undo_data);
            st.known_blocks_by_hash.insert(block_hash, block.clone());
            for tx in &block.transactions {
                st.tx_height_index.insert(tx.txid(), block.header.height);
            }
            st.mempool.remove_confirmed_block_transactions(&block);
            let new_tip = fr.current_state();
            st.best_height = new_tip.height;
            st.finalized_height = new_tip.finalized_height;
            return Ok(());
        }

        // Live Chain Reorg: rollback old branch via BlockUndoData, then replay winning fork
        let mut staged_utxos = st.utxo_set.clone();
        let mut staged_ki = ki.clone();
        let mut staged_undo = st.block_undo_data.clone();
        let mut staged_supply = staged_utxos.verify_supply_invariant()?;
        let mut disconnected_blocks: Vec<Block> =
            Vec::with_capacity(plan.disconnected_hashes.len());

        for disc_hash in &plan.disconnected_hashes {
            let undo = staged_undo.get(disc_hash).ok_or_else(|| {
                format!(
                    "Missing BlockUndoData for reorg rollback of block {}",
                    hex::encode(disc_hash)
                )
            })?;
            staged_supply =
                ConsensusValidator::rollback_block(undo, &mut staged_utxos, &mut staged_ki)?;
            if let Ok(disc_blk) = Self::lookup_known_block(st, disc_hash) {
                disconnected_blocks.push(disc_blk);
            }
        }

        let mut replayed_blocks: Vec<Block> = Vec::with_capacity(plan.connected_hashes.len());
        for conn_hash in &plan.connected_hashes {
            let conn_blk = if *conn_hash == block_hash {
                block.clone()
            } else {
                Self::lookup_known_block(st, conn_hash)?
            };
            let p_hash = conn_blk.header.prev_block_hash;
            let p_hdr = staged_fr
                .blocks_by_hash
                .get(&p_hash)
                .map(|n| n.header.clone())
                .ok_or_else(|| "Missing parent header during reorg replay".to_string())?;
            let anchor_h = conn_blk.header.height.saturating_sub(DAA_AVERAGING_WINDOW);
            let anchor_hdr = staged_fr.ancestor_at_height(p_hash, anchor_h)?;
            let recent_hdrs = staged_fr.recent_headers_for_parent(p_hash, MEDIAN_TIME_PAST_WINDOW);

            let outcome = ConsensusValidator::validate_and_apply_block_with_context(
                &conn_blk,
                Some(&p_hdr),
                Some(&anchor_hdr),
                &recent_hdrs,
                now_ts,
                &mut staged_utxos,
                &mut staged_ki,
                staged_supply,
                Some(network_config),
            )?;
            staged_supply = outcome.new_total_supply_atomic;
            staged_undo.insert(*conn_hash, outcome.undo_data);
            replayed_blocks.push(conn_blk);
        }

        staged_fr.commit_reorg_plan(&plan)?;
        let new_tip = staged_fr.current_state();

        if let Some(storage) = &mut st.storage {
            for blk in &replayed_blocks {
                storage
                    .append_block(blk)
                    .map_err(|e| format!("Failed to persist reorg block: {}", e))?;
                let _ = storage.set_canonical_block_at_height(blk.header.height, &blk.hash());
            }
            storage.remove_canonical_heights_above(new_tip.height);
        }
        ChainstateSnapshot::save_full_state(
            chainstate_path,
            &staged_utxos.utxos,
            &staged_ki,
            new_tip.height,
        )?;

        *fr = staged_fr;
        st.utxo_set = staged_utxos;
        *ki = staged_ki;
        st.block_undo_data = staged_undo;
        st.known_blocks_by_hash.insert(block_hash, block);

        for disc_blk in &disconnected_blocks {
            for tx in &disc_blk.transactions {
                st.tx_height_index.remove(&tx.txid());
            }
        }
        for disc_blk in &disconnected_blocks {
            for tx in disc_blk.transactions.iter().skip(1) {
                let _ = st.mempool.add_transaction_verified(
                    tx.clone(),
                    &st.utxo_set,
                    new_tip.height.saturating_add(1),
                );
            }
        }
        for conn_blk in &replayed_blocks {
            for tx in &conn_blk.transactions {
                st.tx_height_index.insert(tx.txid(), conn_blk.header.height);
            }
            st.mempool.remove_confirmed_block_transactions(conn_blk);
        }

        st.best_height = new_tip.height;
        st.finalized_height = new_tip.finalized_height;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_synced_block_with_peer_penalty(
        block: Block,
        chainstate_path: &Path,
        network_config: &NetworkConfig,
        st: &mut RpcSharedState,
        fr: &mut ForkResolver,
        ki: &mut HashSet<Hash256>,
        peer_addr: &str,
        pm: &mut PeerManager,
        now: u64,
    ) -> Result<(), String> {
        Self::apply_synced_block_atomically(block, chainstate_path, network_config, st, fr, ki)
            .map_err(|e| {
                pm.penalize_peer(
                    peer_addr,
                    crate::network::banman::MisbehaviorReason::InvalidBlockHeaderOrPoW,
                    now,
                );
                e
            })
    }

    #[allow(clippy::too_many_arguments)]
    fn sync_with_peer_once(
        peer_addr: &str,
        local_node_id: Hash256,
        chainstate_path: &Path,
        network_config: &NetworkConfig,
        peer_manager: &Arc<Mutex<PeerManager>>,
        shared_state: &Arc<Mutex<RpcSharedState>>,
        fork_resolver: &Arc<Mutex<ForkResolver>>,
        spent_key_images: &Arc<Mutex<HashSet<Hash256>>>,
        sync_engine: &Arc<Mutex<BlockSyncEngine>>,
    ) -> Result<usize, String> {
        let sock: SocketAddr = peer_addr
            .parse()
            .map_err(|_| "Invalid peer socket address".to_string())?;
        let mut stream = TcpStream::connect_timeout(&sock, Duration::from_secs(3))
            .map_err(|e| format!("Sync connect failed: {}", e))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

        let now = Self::current_unix_timestamp();
        let (local_h, local_fin) = {
            let st = shared_state.lock().map_err(|_| "SS lock")?;
            (st.best_height, st.finalized_height)
        };

        let ver = P2PMessage::Version {
            protocol_version: PROTOCOL_VERSION,
            chain_id: network_config.chain_id,
            best_height: local_h,
            finalized_checkpoint: local_fin,
            node_id: local_node_id,
            listen_port: network_config.p2p_port,
        };
        let ver_frame = PeerManager::encode_wire_frame_with_magic(&ver, network_config.magic_bytes)
            .map_err(|e| e.to_string())?;
        stream.write_all(&ver_frame).map_err(|e| e.to_string())?;
        let _ = stream.flush();

        let Some(P2PMessage::Version {
            chain_id,
            best_height: peer_h,
            ..
        }) = Self::read_wire_frame_from_stream(
            &mut stream,
            network_config.magic_bytes,
            peer_addr,
            peer_manager,
            now,
        )?
        else {
            return Err("Expected Version reply from sync peer".to_string());
        };
        if chain_id != network_config.chain_id {
            return Err("Sync peer chain_id mismatch".to_string());
        }
        if peer_h <= local_h {
            return Ok(0);
        }

        let get_hdrs = {
            let mut se = sync_engine.lock().map_err(|_| "SE lock")?;
            se.build_header_request(local_h)
        };
        let hdr_frame =
            PeerManager::encode_wire_frame_with_magic(&get_hdrs, network_config.magic_bytes)
                .map_err(|e| e.to_string())?;
        stream.write_all(&hdr_frame).map_err(|e| e.to_string())?;
        let _ = stream.flush();

        let Some(P2PMessage::Headers(headers)) = Self::read_wire_frame_from_stream(
            &mut stream,
            network_config.magic_bytes,
            peer_addr,
            peer_manager,
            now,
        )?
        else {
            return Err("Expected Headers reply from sync peer".to_string());
        };

        {
            let fr = fork_resolver.lock().map_err(|_| "FR lock")?;
            let mut staged_fr = fr.clone();
            let mut se = sync_engine.lock().map_err(|_| "SE lock")?;
            let mut pm = peer_manager.lock().map_err(|_| "PM lock")?;
            se.process_incoming_headers(
                peer_addr,
                headers.clone(),
                &mut staged_fr,
                &mut pm,
                now,
            )?;
        }

        let mut applied = 0usize;
        for hdr in headers {
            let req_blk = P2PMessage::GetFullBlock(hdr.hash());
            let blk_frame =
                PeerManager::encode_wire_frame_with_magic(&req_blk, network_config.magic_bytes)
                    .map_err(|e| e.to_string())?;
            stream.write_all(&blk_frame).map_err(|e| e.to_string())?;
            let _ = stream.flush();

            let Some(P2PMessage::FullBlock(block)) = Self::read_wire_frame_from_stream(
                &mut stream,
                network_config.magic_bytes,
                peer_addr,
                peer_manager,
                now,
            )?
            else {
                break;
            };

            let mut st = shared_state.lock().map_err(|_| "SS lock")?;
            let mut fr = fork_resolver.lock().map_err(|_| "FR lock")?;
            let mut ki = spent_key_images.lock().map_err(|_| "KI lock")?;
            let mut pm = peer_manager.lock().map_err(|_| "PM lock")?;
            Self::apply_synced_block_with_peer_penalty(
                block,
                chainstate_path,
                network_config,
                &mut st,
                &mut fr,
                &mut ki,
                peer_addr,
                &mut pm,
                now,
            )?;
            applied += 1;
        }

        Ok(applied)
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_incoming_p2p_stream(
        mut stream: TcpStream,
        local_node_id: Hash256,
        chainstate_path: PathBuf,
        network_config: NetworkConfig,
        peer_manager: Arc<Mutex<PeerManager>>,
        peer_discovery: Arc<Mutex<PeerDiscovery>>,
        shared_state: Arc<Mutex<RpcSharedState>>,
        fork_resolver: Arc<Mutex<ForkResolver>>,
        spent_key_images: Arc<Mutex<HashSet<Hash256>>>,
        sync_engine: Arc<Mutex<BlockSyncEngine>>,
    ) -> Result<(), String> {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));

        let (peer_addr, peer_ip) = match stream.peer_addr() {
            Ok(sock) => (sock.to_string(), sock.ip().to_string()),
            Err(_) => ("0.0.0.0:0".to_string(), "0.0.0.0".to_string()),
        };

        let now = Self::current_unix_timestamp();

        {
            let mut pm = peer_manager.lock().map_err(|_| "PM lock error")?;
            pm.register_peer(&peer_addr, PeerDirection::Inbound, now)
                .map_err(|e| e.to_string())?;
        }

        struct InboundSlotGuard {
            peer_addr: String,
            pm: Arc<Mutex<PeerManager>>,
            ss: Arc<Mutex<RpcSharedState>>,
        }
        impl Drop for InboundSlotGuard {
            fn drop(&mut self) {
                if let Ok(mut pm) = self.pm.lock() {
                    pm.remove_peer(&self.peer_addr);
                    let active = pm.active_peer_count();
                    if let Ok(mut ss) = self.ss.lock() {
                        ss.peer_count = active;
                    }
                }
            }
        }
        let _slot_guard = InboundSlotGuard {
            peer_addr: peer_addr.clone(),
            pm: Arc::clone(&peer_manager),
            ss: Arc::clone(&shared_state),
        };
        let mut handshake_done = false;

        for _frame_idx in 0..64 {
            let now = Self::current_unix_timestamp();
            let Some(incoming_msg) = Self::read_wire_frame_from_stream(
                &mut stream,
                network_config.magic_bytes,
                &peer_addr,
                &peer_manager,
                now,
            )?
            else {
                return Ok(());
            };

            if !handshake_done
                && !matches!(
                    incoming_msg,
                    P2PMessage::Version { .. }
                        | P2PMessage::VerAck
                        | P2PMessage::Ping(_)
                        | P2PMessage::Pong(_)
                )
            {
                return Err("Pre-handshake P2P message rejected: Version required first".to_string());
            }

            let response_opt: Option<P2PMessage> = match incoming_msg {
                P2PMessage::Version {
                    chain_id,
                    best_height,
                    finalized_checkpoint,
                    listen_port,
                    ..
                } => {
                    let active_count = {
                        let mut pm = peer_manager.lock().map_err(|_| "PM lock error")?;
                        pm.validate_handshake_version(
                            &peer_addr,
                            chain_id,
                            best_height,
                            finalized_checkpoint,
                            now,
                        )
                        .map_err(|e| e.to_string())?;
                        handshake_done = true;
                        if listen_port > 0 {
                            let listen_sock = format!("{}:{}", peer_ip, listen_port);
                            if listen_sock != peer_addr {
                                if let Ok(mut pd) = peer_discovery.lock() {
                                    pd.add_or_update_peer(crate::network::discovery::PeerNodeInfo {
                                        node_id: sha256d(listen_sock.as_bytes()),
                                        socket_addr: listen_sock,
                                        last_seen: now,
                                        best_height,
                                        is_seed: false,
                                    });
                                }
                            }
                        }
                        pm.active_peer_count()
                    };

                    if let Ok(mut st) = shared_state.lock() {
                        st.peer_count = active_count;
                    }

                    let tip = fork_resolver
                        .lock()
                        .map_err(|_| "ForkResolver lock error")?
                        .current_state();

                    Some(P2PMessage::Version {
                        protocol_version: PROTOCOL_VERSION,
                        chain_id: network_config.chain_id,
                        best_height: tip.height,
                        finalized_checkpoint: tip.finalized_height,
                        node_id: local_node_id,
                        listen_port: network_config.p2p_port,
                    })
                }
                P2PMessage::VerAck => None,
                P2PMessage::Ping(nonce) => Some(P2PMessage::Pong(nonce)),
                P2PMessage::Pong(_) => None,
                P2PMessage::GetPeers => {
                    let peers = peer_discovery
                        .lock()
                        .map(|pd| pd.find_closest_peers(&local_node_id, 16))
                        .unwrap_or_default();
                    Some(P2PMessage::Peers(peers))
                }
                P2PMessage::Peers(peer_list) => {
                    if let Ok(mut pd) = peer_discovery.lock() {
                        for mut info in peer_list.into_iter().take(64) {
                            info.is_seed = false;
                            pd.add_or_update_peer(info);
                        }
                    }
                    None
                }
                P2PMessage::GetHeaders {
                    start_height,
                    max_count,
                } => {
                    let fr = fork_resolver.lock().map_err(|_| "FR lock")?;
                    let mut headers = Vec::new();
                    let limit = (max_count as u64).min(500);
                    let end_height = start_height
                        .checked_add(limit)
                        .ok_or_else(|| "Requested header range overflow".to_string())?;
                    for h in start_height..end_height {
                        if let Some(hdr) = fr.headers_by_height.get(&h) {
                            headers.push(hdr.clone());
                        } else {
                            break;
                        }
                    }
                    Some(P2PMessage::Headers(headers))
                }
                P2PMessage::Headers(headers) => {
                    let fr_clone = fork_resolver.lock().map_err(|_| "FR lock")?.clone();
                    let mut staged_fr = fr_clone;
                    let mut se = sync_engine.lock().map_err(|_| "SE lock")?;
                    let mut pm = peer_manager.lock().map_err(|_| "PM lock")?;
                    se.process_incoming_headers(
                        &peer_addr,
                        headers.clone(),
                        &mut staged_fr,
                        &mut pm,
                        now,
                    )?;
                    let local_best = shared_state.lock().map_err(|_| "SS lock")?.best_height;
                    headers
                        .into_iter()
                        .find(|h| h.height == local_best.saturating_add(1))
                        .map(|next_hdr| P2PMessage::GetFullBlock(next_hdr.hash()))
                }
                P2PMessage::RelayTransaction(tx) => {
                    if let Ok(mut st) = shared_state.lock() {
                        let snapshot = st.utxo_set.clone();
                        let h = st.best_height;
                        let _ = st.mempool.add_transaction_verified(tx, &snapshot, h);
                    }
                    None
                }
                P2PMessage::NewCompactBlock(compact) => {
                    let mut st = shared_state.lock().map_err(|_| "SS lock")?;
                    let mut fr = fork_resolver.lock().map_err(|_| "FR lock")?;
                    let mut ki = spent_key_images.lock().map_err(|_| "KI lock")?;
                    let mut se = sync_engine.lock().map_err(|_| "SE lock")?;
                    let mut pm = peer_manager.lock().map_err(|_| "PM lock")?;

                    match se.handle_incoming_compact_block(
                        &peer_addr,
                        compact,
                        &st.mempool,
                        &fr,
                        &mut pm,
                        now,
                    ) {
                        Ok(Some(reconstructed_block)) => {
                            Self::apply_synced_block_with_peer_penalty(
                                reconstructed_block,
                                &chainstate_path,
                                &network_config,
                                &mut st,
                                &mut fr,
                                &mut ki,
                                &peer_addr,
                                &mut pm,
                                now,
                            )?;
                            None
                        }
                        Ok(None) => None,
                        Err(req_missing_msg) => Some(req_missing_msg),
                    }
                }
                P2PMessage::GetBlockTransactions {
                    block_hash,
                    missing_indices,
                } => {
                    if missing_indices.len() > crate::network::sync::MAX_SHORT_IDS_PER_COMPACT_BLOCK
                    {
                        if let Ok(mut pm) = peer_manager.lock() {
                            pm.penalize_peer(
                                &peer_addr,
                                crate::network::banman::MisbehaviorReason::MalformedMessage,
                                now,
                            );
                        }
                        return Err("Too many missing_indices requested".to_string());
                    }
                    let loc_info = {
                        let st = shared_state.lock().map_err(|_| "SS lock")?;
                        st.storage.as_ref().and_then(|s| {
                            s.get_block_location_by_hash(&block_hash)
                                .map(|loc| (loc, s.data_dir().to_path_buf(), s.magic_bytes()))
                        })
                    };
                    if let Some((loc, dir, magic)) = loc_info {
                        if let Ok(blk) = FlatFileStorage::read_block_from_dir(&dir, magic, &loc) {
                            let mut txs = Vec::with_capacity(missing_indices.len());
                            for slot_idx in missing_indices {
                                let Some(tx_idx) = slot_idx.checked_add(1) else {
                                    return Err("Missing tx index overflow".to_string());
                                };
                                let tx = blk
                                    .transactions
                                    .get(tx_idx)
                                    .ok_or_else(|| "Requested tx index out of range".to_string())?
                                    .clone();
                                txs.push(tx);
                            }
                            Some(P2PMessage::BlockTransactions {
                                block_hash,
                                transactions: txs,
                            })
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                }
                P2PMessage::BlockTransactions {
                    block_hash,
                    transactions,
                } => {
                    let mut st = shared_state.lock().map_err(|_| "SS lock")?;
                    let mut fr = fork_resolver.lock().map_err(|_| "FR lock")?;
                    let mut ki = spent_key_images.lock().map_err(|_| "KI lock")?;
                    let mut se = sync_engine.lock().map_err(|_| "SE lock")?;
                    let mut pm = peer_manager.lock().map_err(|_| "PM lock")?;

                    let completed = se.complete_compact_block(
                        &peer_addr,
                        block_hash,
                        transactions,
                        &st.mempool,
                        &mut pm,
                        now,
                    )?;
                    Self::apply_synced_block_with_peer_penalty(
                        completed,
                        &chainstate_path,
                        &network_config,
                        &mut st,
                        &mut fr,
                        &mut ki,
                        &peer_addr,
                        &mut pm,
                        now,
                    )?;
                    None
                }
                P2PMessage::GetFullBlock(block_hash) => {
                    let loc_info = {
                        let st = shared_state.lock().map_err(|_| "SS lock")?;
                        st.storage.as_ref().and_then(|s| {
                            s.get_block_location_by_hash(&block_hash)
                                .map(|loc| (loc, s.data_dir().to_path_buf(), s.magic_bytes()))
                        })
                    };
                    if let Some((loc, dir, magic)) = loc_info {
                        FlatFileStorage::read_block_from_dir(&dir, magic, &loc)
                            .ok()
                            .map(P2PMessage::FullBlock)
                    } else {
                        None
                    }
                }
                P2PMessage::FullBlock(block) => {
                    if let Err(e) = block.verify_structural_integrity() {
                        if let Ok(mut pm) = peer_manager.lock() {
                            pm.penalize_peer(
                                &peer_addr,
                                crate::network::banman::MisbehaviorReason::InvalidBlockHeaderOrPoW,
                                now,
                            );
                        }
                        return Err(e);
                    }
                    let mut st = shared_state.lock().map_err(|_| "SS lock")?;
                    let mut fr = fork_resolver.lock().map_err(|_| "FR lock")?;
                    let mut ki = spent_key_images.lock().map_err(|_| "KI lock")?;
                    let mut pm = peer_manager.lock().map_err(|_| "PM lock")?;
                    Self::apply_synced_block_with_peer_penalty(
                        block,
                        &chainstate_path,
                        &network_config,
                        &mut st,
                        &mut fr,
                        &mut ki,
                        &peer_addr,
                        &mut pm,
                        now,
                    )?;
                    None
                }
            };

            if let Some(reply_msg) = response_opt {
                if let Ok(encoded_reply) = PeerManager::encode_wire_frame_with_magic(
                    &reply_msg,
                    network_config.magic_bytes,
                ) {
                    if stream.write_all(&encoded_reply).is_err() {
                        return Ok(());
                    }
                    let _ = stream.flush();
                }
            }
        }

        Ok(())
    }

    pub fn broadcast_p2p_message(&self, msg: &P2PMessage) -> usize {
        let Ok(encoded_frame) =
            PeerManager::encode_wire_frame_with_magic(msg, self.network_config.magic_bytes)
        else {
            return 0;
        };

        let targets = self
            .peer_manager
            .lock()
            .map(|pm| pm.broadcast_targets())
            .unwrap_or_default();

        let mut sent_count = 0usize;
        for addr in targets {
            let parsed_sock: Option<SocketAddr> = addr
                .parse::<SocketAddr>()
                .ok()
                .or_else(|| {
                    format!("{}:{}", addr, self.network_config.p2p_port)
                        .parse()
                        .ok()
                });

            if let Some(sock_addr) = parsed_sock {
                if let Ok(mut stream) =
                    TcpStream::connect_timeout(&sock_addr, Duration::from_secs(2))
                {
                    let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
                    if stream.write_all(&encoded_frame).is_ok() {
                        let _ = stream.flush();
                        sent_count += 1;
                    }
                }
            }
        }
        sent_count
    }

    pub fn mine_next_block(&mut self, miner_address: &str) -> Result<Block, String> {
        let clean_miner = miner_address.trim();
        if !is_valid_address_for_network(clean_miner, self.network_config.network) {
            return Err(format!("অবৈধ মাইনার ওয়ালেট অ্যাড্রেস: {}", clean_miner));
        }

        let (tip_state, parent_header, window_start, recent_headers, next_difficulty) = {
            let resolver = self
                .fork_resolver
                .lock()
                .map_err(|_| "ফর্ক রিজলভার লক ত্রুটি".to_string())?;
            let tip = resolver.current_state();
            let next_h = tip
                .height
                .checked_add(1)
                .ok_or_else(|| "Block height overflow".to_string())?;
            let parent = resolver
                .headers_by_height
                .get(&tip.height)
                .cloned()
                .ok_or_else(|| "প্যারেন্ট ব্লক হেডার খুঁজে পাওয়া যায়নি".to_string())?;

            let window_start = if next_h >= DAA_AVERAGING_WINDOW {
                resolver
                    .headers_by_height
                    .get(&(next_h - DAA_AVERAGING_WINDOW))
                    .cloned()
            } else {
                resolver.headers_by_height.get(&0).cloned()
            };

            let recent = resolver.recent_headers_for_parent(parent.hash(), MEDIAN_TIME_PAST_WINDOW);
            let diff = ProofOfWorkEngine::calculate_next_difficulty(&parent, window_start.as_ref());
            (tip, parent, window_start, recent, diff)
        };

        let next_height = tip_state
            .height
            .checked_add(1)
            .ok_or_else(|| "Block height overflow".to_string())?;
        let parent_min_timestamp = parent_header
            .timestamp
            .checked_add(1)
            .ok_or_else(|| "Parent timestamp overflow".to_string())?;
        let now_ts = Self::current_unix_timestamp().max(parent_min_timestamp);

        let (selected_txs, live_supply, base_utxos) = {
            let state = self
                .shared_state
                .lock()
                .map_err(|_| "নোড স্টেট লক ত্রুটি".to_string())?;
            let verified_supply = state.utxo_set.verify_supply_invariant()?;
            (
                state.mempool.select_transactions_for_block(500),
                verified_supply,
                state.utxo_set.clone(),
            )
        };
        self.current_total_supply = live_supply;

        let user_tx_count = selected_txs.len();
        let total_fees = selected_txs.iter().try_fold(0u64, |total, tx| {
            total
                .checked_add(tx.fee)
                .ok_or_else(|| "Selected transaction fees overflow".to_string())
        })?;

        let allowed_subsidy =
            crate::config::calculate_capped_block_reward(next_height, self.current_total_supply);

        // ১.৭০% মাইনিং রয়্যালটি স্প্লিট (৯৮.৩০% মাইনার + ১.৭০% প্রটোকল ওনার ও ডিভিডেন্ড পুল)
        let split = ProtocolRoyaltyEngine::split_block_subsidy(allowed_subsidy);
        let miner_total = split
            .miner_share_atomic
            .checked_add(total_fees)
            .ok_or_else(|| "Miner coinbase amount overflow".to_string())?
            .min(MAX_SUPPLY);

        let mut coinbase_outputs = Vec::with_capacity(2);
        if miner_total > 0 {
            coinbase_outputs.push(TxOutput::new(miner_total, clean_miner.to_string()));
        }
        if split.total_royalty_atomic > 0 {
            if clean_miner == self.genesis_owner_address && !coinbase_outputs.is_empty() {
                // যদি মাইনার নিজেই জেনেসিস ওনার হন, তবে একক আউটপুটে যোগ করে দেওয়া
                coinbase_outputs[0].amount = coinbase_outputs[0]
                    .amount
                    .checked_add(split.total_royalty_atomic)
                    .ok_or_else(|| "Owner royalty output overflow".to_string())?;
            } else {
                coinbase_outputs.push(TxOutput::new(
                    split.total_royalty_atomic,
                    self.genesis_owner_address.clone(),
                ));
            }
        }
        if coinbase_outputs.is_empty() {
            let total_available = allowed_subsidy
                .checked_add(total_fees)
                .ok_or_else(|| "Coinbase subsidy and fees overflow".to_string())?;
            if total_available > 0 {
                coinbase_outputs.push(TxOutput::new(total_available, clean_miner.to_string()));
            } else {
                return Err("Block mining aborted: 21M hard cap reached and zero transaction fees available".to_string());
            }
        }

        let coinbase_tx = Transaction {
            version: 1,
            chain_id: self.network_config.chain_id,
            block_height: Some(next_height),
            inputs: Vec::new(),
            outputs: coinbase_outputs,
            timestamp: now_ts,
            fee: 0,
        };

        let transaction_capacity = selected_txs
            .len()
            .checked_add(1)
            .ok_or_else(|| "Block transaction count overflow".to_string())?;
        let mut block_txs = Vec::with_capacity(transaction_capacity);
        block_txs.push(coinbase_tx);
        block_txs.extend(selected_txs);

        let mut candidate_block = Block::new(
            next_height,
            parent_header.hash(),
            block_txs,
            next_difficulty,
            now_ts,
        );
        candidate_block.header.utxo_root =
            candidate_block.compute_post_block_utxo_root(&base_utxos)?;

        if !candidate_block.mine(Some(10_000_000)) {
            return Err("নির্ধারিত ইটারেশনের মধ্যে ব্লক মাইনিং সম্পন্ন হয়নি".to_string());
        }

        {
            let mut state = self
                .shared_state
                .lock()
                .map_err(|_| "নোড স্টেট লক ত্রুটি".to_string())?;
            let mut resolver = self
                .fork_resolver
                .lock()
                .map_err(|_| "ফর্ক রিজলভার লক ত্রুটি".to_string())?;
            let mut ki_guard = self
                .spent_key_images
                .lock()
                .map_err(|_| "Key-Image লক ত্রুটি".to_string())?;

            let mut staged_utxos = state.utxo_set.clone();
            let mut staged_ki = ki_guard.clone();

            let outcome = ConsensusValidator::validate_and_apply_block_with_context(
                &candidate_block,
                Some(&parent_header),
                window_start.as_ref(),
                &recent_headers,
                now_ts,
                &mut staged_utxos,
                &mut staged_ki,
                self.current_total_supply,
                Some(&self.network_config),
            )?;

            if let Some(storage) = &mut state.storage {
                storage
                    .append_block(&candidate_block)
                    .map_err(|e| format!("মাইনকৃত ব্লক ডিস্কে সেভ ব্যর্থ: {}", e))?;
                let _ = storage.set_canonical_block_at_height(next_height, &candidate_block.hash());
            }

            ChainstateSnapshot::save_full_state(
                &self.chainstate_path,
                &staged_utxos.utxos,
                &staged_ki,
                next_height,
            )?;

            resolver.append_to_main_chain(candidate_block.header.clone())?;

            state.utxo_set = staged_utxos;
            *ki_guard = staged_ki;
            state
                .block_undo_data
                .insert(candidate_block.hash(), outcome.undo_data);
            state
                .known_blocks_by_hash
                .insert(candidate_block.hash(), candidate_block.clone());
            for tx in &candidate_block.transactions {
                state.tx_height_index.insert(tx.txid(), next_height);
            }
            state
                .mempool
                .remove_confirmed_block_transactions(&candidate_block);
            state
                .fee_estimator
                .record_confirmed_block_fees(total_fees, user_tx_count);

            let new_tip = resolver.current_state();
            state.best_height = new_tip.height;
            state.finalized_height = new_tip.finalized_height;
            self.current_total_supply = outcome.new_total_supply_atomic;
        }

        let compact_msg = P2PMessage::NewCompactBlock(candidate_block.to_compact_block());
        let _ = self.broadcast_p2p_message(&compact_msg);

        Ok(candidate_block)
    }

    pub fn print_node_status(&self) {
        let Ok(state) = self.shared_state.lock() else {
            return;
        };
        let ki_len = self.spent_key_images.lock().map(|k| k.len()).unwrap_or(0);
        let peers_known = self
            .peer_discovery
            .lock()
            .map(|d| d.known_peers_count())
            .unwrap_or(0);
        let report = TokenomicsEngine::get_supply_report_at_height(state.best_height);
        let state_root = hex::encode(state.utxo_set.compute_state_root());

        println!("================================================================");
        println!(
            "   {} ({}) — L1 {} Full Node Status",
            TOKEN_NAME, SYMBOL, self.network_mode
        );
        println!("================================================================");
        println!(
            "  Network                : {} (magic: 0x{})",
            self.network_config.network.as_str(),
            hex::encode(self.network_config.magic_bytes)
        );
        println!(
            "  Chain ID               : {} (0x{:x})",
            self.network_config.chain_id, self.network_config.chain_id
        );
        println!("  Data Directory         : {}", self.data_dir.display());
        println!(
            "  Ports (P2P / RPC)      : {} / {}",
            self.network_config.p2p_port, self.network_config.rpc_port
        );
        println!(
            "  Faucet Enabled         : {}",
            self.network_config.is_faucet_enabled()
        );
        println!("  Genesis Owner Address  : {}", self.genesis_owner_address);
        println!("  Best Block Height      : #{}", state.best_height);
        println!("  BFT Finalized Height   : #{}", state.finalized_height);
        println!("  Active UTXO Notes      : {}", state.utxo_set.len());
        println!("  Spent Key-Images       : {}", ki_len);
        println!("  Mempool Pending Txs    : {}", state.mempool.len());
        println!("  Known DHT Peers        : {}", peers_known);
        println!(
            "  Total Minted Supply    : {} {}",
            RpcServer::format_atomic_to_eqx(report.total_minted_supply),
            SYMBOL
        );
        println!(
            "  Circulating Supply     : {} {}",
            RpcServer::format_atomic_to_eqx(report.circulating_supply),
            SYMBOL
        );
        println!(
            "  Locked Owner Supply    : {} {}",
            RpcServer::format_atomic_to_eqx(report.locked_owner_supply),
            SYMBOL
        );
        println!(
            "  Current Block Subsidy  : {} {}",
            RpcServer::format_atomic_to_eqx(report.current_block_reward),
            SYMBOL
        );
        println!("  State Merkle Root      : {}", state_root);
        println!("================================================================");
    }
}

fn require_wallet_password(arg: Option<&str>) -> Result<&str, String> {
    let pass = arg
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| {
            "ওয়ালেট পাসওয়ার্ড দেওয়া বাধ্যতামূলক (--new-wallet <password> বা 'new-wallet <password>')"
                .to_string()
        })?;
    WalletManager::validate_password_policy(pass)?;
    Ok(pass)
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let network_config = match NetworkConfig::from_cli_args(&args) {
        Ok(cfg) => cfg,
        Err(e) => {
            eprintln!("[ERROR] {}", e);
            eprintln!("Usage: equinox-core [--network mainnet|testnet]");
            std::process::exit(1);
        }
    };

    let data_dir = env::var("EQX_DATA_DIR").unwrap_or_else(|_| network_config.data_dir.clone());

    if let Some(pos) = args.iter().position(|a| a == "--new-wallet") {
        let pass = match require_wallet_password(args.get(pos + 1).map(|s| s.as_str())) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("[ERROR] {}", e);
                std::process::exit(1);
            }
        };
        if let Err(e) = EquinoxNodeEngine::create_master_wallet_files_for_network(
            &data_dir,
            pass,
            &network_config,
        ) {
            eprintln!("[ERROR] নতুন ওয়ালেট তৈরি ব্যর্থ: {}", e);
            std::process::exit(1);
        }
        if let Err(e) = EquinoxNodeEngine::initialize_with_config(&data_dir, network_config.clone())
        {
            eprintln!("[ERROR] নোড ইনিশিয়ালাইজেশন ব্যর্থ: {}", e);
            std::process::exit(1);
        }
        return;
    }

    let mut engine =
        match EquinoxNodeEngine::initialize_with_config(&data_dir, network_config.clone()) {
            Ok(eng) => eng,
            Err(e) => {
                eprintln!("[FATAL] Equinox L1 নোড ইনিশিয়ালাইজেশন ব্যর্থ: {}", e);
                std::process::exit(1);
            }
        };

    // P2P পোর্ট সবসময় 0.0.0.0-তে বাইন্ড হবে যাতে ইন্টারনেট ও লোকাল উভয় পিয়ার যুক্ত হতে পারে
    let p2p_bind = env::var("EQX_P2P_BIND")
        .unwrap_or_else(|_| format!("0.0.0.0:{}", network_config.p2p_port));
    if let Ok(bound_p2p) = engine.start_p2p_server_background(Some(&p2p_bind)) {
        println!("[OK] P2P TCP Wire-Frame সার্ভার সচল: {}", bound_p2p);
    }

    let rpc_bind = env::var("EQX_RPC_BIND")
        .unwrap_or_else(|_| format!("127.0.0.1:{}", network_config.rpc_port));
    if let Some(cli_or_env_token) = RpcServer::resolve_bearer_token_from_cli_or_env(&args) {
        if let Ok(mut guard) = engine.shared_state.lock() {
            guard.required_api_bearer_token = Some(cli_or_env_token);
        }
    }
    if let Ok(bound_rpc) =
        RpcServer::start_background(Some(&rpc_bind), Arc::clone(&engine.shared_state))
    {
        println!(
            "[OK] JSON-RPC 2.0 & Web3 API সার্ভার সচল: http://{}",
            bound_rpc
        );
    }

    engine.print_node_status();
    println!("কমান্ড তালিকা: 'new-wallet <password>', 'status', 'mine [count]', 'balance <addr>', 'supply [height]', 'quit'");

    let stdin = io::stdin();
    loop {
        print!("\nequinox-core> ");
        let _ = io::stdout().flush();

        let mut line = String::new();
        match stdin.read_line(&mut line) {
            Ok(0) | Err(_) => {
                let _ = engine
                    .shared_state
                    .lock()
                    .map(|s| s.dex_pool.save_to_file(&engine.dex_state_path));
                break;
            }
            Ok(_) => {}
        }

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        if trimmed.starts_with("new-wallet") {
            let parts: Vec<&str> = trimmed.split_whitespace().collect();
            match require_wallet_password(parts.get(1).copied()) {
                Ok(pass) => {
                    if let Err(e) = engine.generate_fresh_master_wallet(pass) {
                        println!("[ERROR] {}", e);
                    }
                }
                Err(e) => println!("[ERROR] {}", e),
            }
            continue;
        }

        match CliCommandHandler::parse_command_line(trimmed) {
            Ok(NodeCliCommand::Status) => engine.print_node_status(),
            Ok(NodeCliCommand::Mine { count, address }) => {
                let default_miner = engine.genesis_owner_address.clone();
                let miner = address.as_deref().unwrap_or(&default_miner);
                for _ in 0..count {
                    match engine.mine_next_block(miner) {
                        Ok(blk) => println!(
                            "[MINED] Block #{} | Hash: {} | Nonce: {}",
                            blk.header.height,
                            hex::encode(blk.hash()),
                            blk.header.nonce
                        ),
                        Err(e) => {
                            eprintln!("[ERROR] {}", e);
                            break;
                        }
                    }
                }
            }
            Ok(NodeCliCommand::Quit) => {
                let _ = engine
                    .shared_state
                    .lock()
                    .map(|s| s.dex_pool.save_to_file(&engine.dex_state_path));
                println!("নোড এবং DEX স্টেট নিরাপদে ডিস্কে সংরক্ষণ করে বন্ধ করা হচ্ছে...");
                break;
            }
            Ok(other_cmd) => {
                if let Ok(output) =
                    CliCommandHandler::execute_readonly_query(&other_cmd, &engine.shared_state)
                {
                    println!("{}", output);
                }
            }
            Err(e) => println!("{}", e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::PREMINE_SUPPLY;

    fn temp_node_dir(name: &str) -> PathBuf {
        let mut p = env::temp_dir();
        p.push(format!("eqx_fullnode_fastboot_test_{}", name));
        let _ = fs::remove_dir_all(&p);
        p
    }

    #[test]
    fn test_full_mainnet_node_instant_snapshot_fastboot_and_p2p_handshake() {
        let dir = temp_node_dir("fastboot_and_p2p");

        let mut node = EquinoxNodeEngine::initialize(&dir).expect("Node bootstrap must succeed");
        assert_eq!(node.current_total_supply, PREMINE_SUPPLY);

        let miner_addr = node.genesis_owner_address.clone();
        for expected_h in 1..=3 {
            let mined = node
                .mine_next_block(&miner_addr)
                .expect("Mining block must succeed");
            assert_eq!(mined.header.height, expected_h);
        }

        let supply_after_3 = node.current_total_supply;

        let bound_p2p = node
            .start_p2p_server_background(Some("127.0.0.1:0"))
            .expect("P2P TCP listener must bind");

        let mut client = TcpStream::connect(&bound_p2p).unwrap();
        let ping_frame = PeerManager::encode_wire_frame(&P2PMessage::Ping(777)).unwrap();
        client.write_all(&ping_frame).unwrap();
        client.flush().unwrap();

        let mut reply_buf = vec![0u8; 256];
        let n = client.read(&mut reply_buf).unwrap();
        let decoded_reply = PeerManager::decode_wire_frame(&reply_buf[..n]).unwrap();
        assert_eq!(decoded_reply, P2PMessage::Pong(777));

        drop(node);
        let restarted_node =
            EquinoxNodeEngine::initialize(&dir).expect("Instant fast-boot recovery must succeed");
        assert_eq!(
            restarted_node
                .fork_resolver
                .lock()
                .unwrap()
                .current_state()
                .height,
            3
        );
        assert_eq!(restarted_node.current_total_supply, supply_after_3);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_p2p_invalid_magic_penalty_and_ban() {
        let dir = temp_node_dir("p2p_invalid_magic_ban");
        let node = EquinoxNodeEngine::initialize(&dir).expect("Node init");

        let bound_p2p = node
            .start_p2p_server_background(Some("127.0.0.1:0"))
            .expect("P2P TCP listener must bind");

        // Attacker sends 12-byte header with invalid magic bytes
        {
            let mut client = TcpStream::connect(&bound_p2p).unwrap();
            let mut bogus_header = [0u8; 12];
            bogus_header[0..4].copy_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]); // Invalid magic!
            bogus_header[4..8].copy_from_slice(&10u32.to_le_bytes());
            client.write_all(&bogus_header).unwrap();
            client.flush().unwrap();
            // Server should drop/close stream
            thread::sleep(Duration::from_millis(50));
        }

        // Verify peer manager has recorded 100-point penalty and banned the IP
        let now = EquinoxNodeEngine::current_unix_timestamp();
        let is_banned = node
            .peer_manager
            .lock()
            .unwrap()
            .ban_manager
            .is_banned("127.0.0.1", now);
        assert!(is_banned, "IP must be auto-banned after sending invalid magic bytes");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_mainnet_testnet_node_isolation_genesis_faucet_and_p2p_handshake() {
        let base = temp_node_dir("mainnet_testnet_isolation");
        let mainnet_dir = base.join("data/mainnet");
        let testnet_dir = base.join("data/testnet");

        let mainnet_cfg = NetworkConfig::mainnet();
        let testnet_cfg = NetworkConfig::testnet();

        let mainnet_node =
            EquinoxNodeEngine::initialize_with_config(&mainnet_dir, mainnet_cfg.clone())
                .expect("Mainnet node init must succeed");
        let testnet_node =
            EquinoxNodeEngine::initialize_with_config(&testnet_dir, testnet_cfg.clone())
                .expect("Testnet node init must succeed");

        // 1. Storage directories & genesis block hashes are strictly isolated
        assert!(mainnet_dir.join("blocks/blk00000.dat").exists());
        assert!(testnet_dir.join("blocks/blk00000.dat").exists());
        assert!(mainnet_dir.join("chainstate.dat").exists());
        assert!(testnet_dir.join("chainstate.dat").exists());

        let mainnet_genesis_hash = mainnet_node
            .fork_resolver
            .lock()
            .unwrap()
            .headers_by_height
            .get(&0)
            .unwrap()
            .hash();
        let testnet_genesis_hash = testnet_node
            .fork_resolver
            .lock()
            .unwrap()
            .headers_by_height
            .get(&0)
            .unwrap()
            .hash();
        assert_ne!(mainnet_genesis_hash, testnet_genesis_hash);

        // 2. Mainnet has faucet_enabled == false and rejects all faucet RPC calls
        assert!(!mainnet_node.network_config.faucet_enabled);
        assert!(!mainnet_node.network_config.is_faucet_enabled());
        assert!(testnet_node.network_config.is_faucet_enabled());

        for method in ["eqx_evmFund", "eqx_faucet", "eqx_testMint"] {
            let req = format!(
                r#"{{"jsonrpc":"2.0","id":1,"method":"{}","params":{{"address":"0x1111111111111111111111111111111111111111"}}}}"#,
                method
            );
            let main_resp = RpcServer::process_json_rpc_payload(&req, &mainnet_node.shared_state);
            assert!(main_resp.error.is_some());
        }

        // Testnet allows faucet calls
        let evm_req = r#"{"jsonrpc":"2.0","id":2,"method":"eqx_evmFund","params":{"address":"0x1111111111111111111111111111111111111111"}}"#;
        let test_resp = RpcServer::process_json_rpc_payload(evm_req, &testnet_node.shared_state);
        assert!(test_resp.error.is_none());

        // 3. Cross-network P2P handshakes are rejected (both magic_bytes and chain_id)
        let now = EquinoxNodeEngine::current_unix_timestamp();
        let testnet_ver = P2PMessage::Version {
            protocol_version: PROTOCOL_VERSION,
            chain_id: testnet_cfg.chain_id,
            best_height: 0,
            finalized_checkpoint: 0,
            node_id: testnet_node.local_node_id,
            listen_port: testnet_cfg.p2p_port,
        };
        let testnet_frame = testnet_node
            .peer_manager
            .lock()
            .unwrap()
            .encode_frame(&testnet_ver)
            .unwrap();
        let reject_magic = mainnet_node
            .peer_manager
            .lock()
            .unwrap()
            .process_handshake_frame(
                "203.0.113.50:19332",
                &testnet_frame,
                mainnet_node.local_node_id,
                0,
                0,
                now,
            );
        assert!(reject_magic.is_err());

        let mainnet_ver = P2PMessage::Version {
            protocol_version: PROTOCOL_VERSION,
            chain_id: mainnet_cfg.chain_id,
            best_height: 0,
            finalized_checkpoint: 0,
            node_id: mainnet_node.local_node_id,
            listen_port: mainnet_cfg.p2p_port,
        };
        let mainnet_frame = mainnet_node
            .peer_manager
            .lock()
            .unwrap()
            .encode_frame(&mainnet_ver)
            .unwrap();
        let reject_magic_reverse = testnet_node
            .peer_manager
            .lock()
            .unwrap()
            .process_handshake_frame(
                "203.0.113.51:9332",
                &mainnet_frame,
                testnet_node.local_node_id,
                0,
                0,
                now,
            );
        assert!(reject_magic_reverse.is_err());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_unlocked_rpc_index_lookup_and_sync_block_commit() {
        let base = temp_node_dir("rpc_index_and_sync_commit");
        let dir_a = base.join("node_a");
        let dir_b = base.join("node_b");
        let cfg = NetworkConfig::mainnet();

        let mut node_a =
            EquinoxNodeEngine::initialize_with_config(&dir_a, cfg.clone()).expect("init a");
        let node_b =
            EquinoxNodeEngine::initialize_with_config(&dir_b, cfg).expect("init b");

        let miner_addr = node_a.genesis_owner_address.clone();
        let mined = node_a.mine_next_block(&miner_addr).expect("mine block 1");
        let block_hash_hex = hex::encode(mined.header.hash());
        let coinbase_txid_hex = hex::encode(mined.transactions[0].txid());

        // RPC O(1) lookup by height and txid on miner node
        let blk_req = r#"{"jsonrpc":"2.0","id":1,"method":"eqx_getBlockByHeight","params":[1]}"#;
        let blk_resp = RpcServer::process_json_rpc_payload(blk_req, &node_a.shared_state);
        assert!(blk_resp.error.is_none());
        assert_eq!(blk_resp.result.unwrap()["hash"], block_hash_hex);

        let tx_req = format!(
            r#"{{"jsonrpc":"2.0","id":2,"method":"eqx_getTransactionByHash","params":["{}"]}}"#,
            coinbase_txid_hex
        );
        let tx_resp = RpcServer::process_json_rpc_payload(&tx_req, &node_a.shared_state);
        assert!(tx_resp.error.is_none());
        let tx_val = tx_resp.result.unwrap();
        assert_eq!(tx_val["block_height"], 1);
        assert_eq!(tx_val["lookup_mode"], "O1_HASH_INDEX_LOCK_FREE_DISK");
        assert_eq!(tx_val["txid"], coinbase_txid_hex);

        // Apply synced block on peer node_b and verify both state height and O(1) RPC lookup update
        {
            let mut st = node_b.shared_state.lock().unwrap();
            let mut fr = node_b.fork_resolver.lock().unwrap();
            let mut ki = node_b.spent_key_images.lock().unwrap();
            EquinoxNodeEngine::apply_synced_block_atomically(
                mined.clone(),
                &node_b.chainstate_path,
                &node_b.network_config,
                &mut st,
                &mut fr,
                &mut ki,
            )
            .expect("peer sync block commit");
        }
        assert_eq!(node_b.shared_state.lock().unwrap().best_height, 1);

        let peer_tx_resp = RpcServer::process_json_rpc_payload(&tx_req, &node_b.shared_state);
        assert!(peer_tx_resp.error.is_none());
        assert_eq!(peer_tx_resp.result.unwrap()["block_height"], 1);

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_live_chain_reorg_rollback_and_replay_with_undo_data() {
        use crate::crypto::keys::KeyPair;
        use crate::primitives::transaction::TxInput;
        use crate::state::outpoint::OutPoint;
        use crate::wallet::address::pubkey_to_address_for_network;

        let base = temp_node_dir("live_chain_reorg");
        let dir_node = base.join("node");
        let cfg = NetworkConfig::testnet();

        let kp_miner_a = KeyPair::generate();
        let kp_miner_b = KeyPair::generate();
        let kp_alice = KeyPair::generate();
        let miner_a = pubkey_to_address_for_network(&kp_miner_a.public_key(), &cfg);
        let miner_b = pubkey_to_address_for_network(&kp_miner_b.public_key(), &cfg);
        let alice = pubkey_to_address_for_network(&kp_alice.public_key(), &cfg);

        let node =
            EquinoxNodeEngine::initialize_with_config(&dir_node, cfg.clone()).expect("init node");

        let genesis_hdr = node
            .fork_resolver
            .lock()
            .unwrap()
            .headers_by_height
            .get(&0)
            .unwrap()
            .clone();
        let genesis_hash = genesis_hdr.hash();
        let diff = genesis_hdr.difficulty_target;

        let mut utxo_a = node.shared_state.lock().unwrap().utxo_set.clone();
        let mut utxo_b = utxo_a.clone();
        let apply_utxo_preview = |utxos: &mut UtxoSet, blk: &mut Block| {
            blk.header.utxo_root = blk.compute_post_block_utxo_root(utxos).unwrap();
            for (idx, tx) in blk.transactions.iter().enumerate() {
                if idx > 0 {
                    for inp in &tx.inputs {
                        utxos.remove_utxo(&inp.prev_out);
                    }
                }
                let txid = tx.txid();
                for (vout, out) in tx.outputs.iter().enumerate() {
                    utxos
                        .add_utxo_checked(OutPoint::new(txid, vout as u32), out.clone())
                        .unwrap();
                }
            }
        };

        // Branch A: Block A1 pays miner_a, plus a tx from miner_a -> alice in A2
        let cb_a1 = Transaction::new_coinbase_for_chain(
            1,
            miner_a.clone(),
            0,
            genesis_hdr.timestamp + 15,
            cfg.chain_id,
        );
        let cb_a1_txid = cb_a1.txid();
        let cb_a1_amt = cb_a1.outputs[0].amount;
        let mut blk_a1 = Block::new(
            1,
            genesis_hash,
            vec![cb_a1],
            diff,
            genesis_hdr.timestamp + 15,
        );
        apply_utxo_preview(&mut utxo_a, &mut blk_a1);
        assert!(blk_a1.mine(Some(100_000)));

        let mut spend_a1 = Transaction::new_for_chain(
            vec![TxInput::new(
                OutPoint::new(cb_a1_txid, 0),
                kp_miner_a.public_key(),
            )],
            vec![TxOutput::new(cb_a1_amt - 10_000, alice.clone())],
            genesis_hdr.timestamp + 30,
            10_000,
            cfg.chain_id,
        );
        spend_a1
            .sign_input_for_chain(0, &kp_miner_a, cfg.chain_id)
            .unwrap();
        let spend_a1_ki = spend_a1.inputs[0].key_image();
        let spend_a1_txid = spend_a1.txid();

        let cb_a2 = Transaction::new_coinbase_for_chain(
            2,
            miner_a.clone(),
            10_000,
            genesis_hdr.timestamp + 30,
            cfg.chain_id,
        );
        let diff_a2 = ProofOfWorkEngine::calculate_next_difficulty(&blk_a1.header, Some(&genesis_hdr));
        let mut blk_a2 = Block::new(
            2,
            blk_a1.hash(),
            vec![cb_a2, spend_a1],
            diff_a2,
            genesis_hdr.timestamp + 30,
        );
        apply_utxo_preview(&mut utxo_a, &mut blk_a2);
        assert!(blk_a2.mine(Some(100_000)));

        // Branch B (fork from Genesis): B1 -> B2 -> B3 paying miner_b (strictly higher cumulative work!)
        let cb_b1 = Transaction::new_coinbase_for_chain(
            1,
            miner_b.clone(),
            0,
            genesis_hdr.timestamp + 16,
            cfg.chain_id,
        );
        let mut blk_b1 = Block::new(
            1,
            genesis_hash,
            vec![cb_b1],
            diff,
            genesis_hdr.timestamp + 16,
        );
        apply_utxo_preview(&mut utxo_b, &mut blk_b1);
        assert!(blk_b1.mine(Some(100_000)));
        // Ensure blk_b1 doesn't win tie-break at height 1 so we test multi-block overtaking fork
        if blk_b1.hash() < blk_a1.hash() {
            blk_b1.header.nonce = blk_b1.header.nonce.wrapping_add(1);
            while !blk_b1.header.meets_difficulty() || blk_b1.hash() < blk_a1.hash() {
                blk_b1.header.nonce = blk_b1.header.nonce.wrapping_add(1);
            }
        }

        let cb_b2 = Transaction::new_coinbase_for_chain(
            2,
            miner_b.clone(),
            0,
            genesis_hdr.timestamp + 31,
            cfg.chain_id,
        );
        let diff_b2 = ProofOfWorkEngine::calculate_next_difficulty(&blk_b1.header, Some(&genesis_hdr));
        let mut blk_b2 = Block::new(
            2,
            blk_b1.hash(),
            vec![cb_b2],
            diff_b2,
            genesis_hdr.timestamp + 31,
        );
        apply_utxo_preview(&mut utxo_b, &mut blk_b2);
        assert!(blk_b2.mine(Some(100_000)));
        if blk_b2.hash() < blk_a2.hash() {
            blk_b2.header.nonce = blk_b2.header.nonce.wrapping_add(1);
            while !blk_b2.header.meets_difficulty() || blk_b2.hash() < blk_a2.hash() {
                blk_b2.header.nonce = blk_b2.header.nonce.wrapping_add(1);
            }
        }

        let cb_b3 = Transaction::new_coinbase_for_chain(
            3,
            miner_b.clone(),
            0,
            genesis_hdr.timestamp + 46,
            cfg.chain_id,
        );
        let diff_b3 = ProofOfWorkEngine::calculate_next_difficulty(&blk_b2.header, Some(&genesis_hdr));
        let mut blk_b3 = Block::new(
            3,
            blk_b2.hash(),
            vec![cb_b3],
            diff_b3,
            genesis_hdr.timestamp + 46,
        );
        apply_utxo_preview(&mut utxo_b, &mut blk_b3);
        assert!(blk_b3.mine(Some(100_000)));

        // 1. Apply A1 and A2 onto canonical chain
        {
            let mut st = node.shared_state.lock().unwrap();
            let mut fr = node.fork_resolver.lock().unwrap();
            let mut ki = node.spent_key_images.lock().unwrap();
            EquinoxNodeEngine::apply_synced_block_atomically(
                blk_a1.clone(),
                &node.chainstate_path,
                &node.network_config,
                &mut st,
                &mut fr,
                &mut ki,
            )
            .expect("apply A1");
            EquinoxNodeEngine::apply_synced_block_atomically(
                blk_a2.clone(),
                &node.chainstate_path,
                &node.network_config,
                &mut st,
                &mut fr,
                &mut ki,
            )
            .expect("apply A2");
            assert_eq!(st.best_height, 2);
            assert!(ki.contains(&spend_a1_ki));
            assert!(st.utxo_set.get_balance(&alice, 2).0 > 0);
            assert!(st.block_undo_data.contains_key(&blk_a1.hash()));
            assert!(st.block_undo_data.contains_key(&blk_a2.hash()));
        }

        // 2. Stage B1 and B2 (lower/equal cumulative work -> must NOT reorg yet!)
        {
            let mut st = node.shared_state.lock().unwrap();
            let mut fr = node.fork_resolver.lock().unwrap();
            let mut ki = node.spent_key_images.lock().unwrap();
            EquinoxNodeEngine::apply_synced_block_atomically(
                blk_b1.clone(),
                &node.chainstate_path,
                &node.network_config,
                &mut st,
                &mut fr,
                &mut ki,
            )
            .expect("stage B1");
            EquinoxNodeEngine::apply_synced_block_atomically(
                blk_b2.clone(),
                &node.chainstate_path,
                &node.network_config,
                &mut st,
                &mut fr,
                &mut ki,
            )
            .expect("stage B2");
            assert_eq!(fr.current_state().tip_hash, blk_a2.hash());
            assert_eq!(st.best_height, 2);
        }

        // 3. Apply B3 (higher cumulative work -> triggers rollback of A2, A1 and replay of B1, B2, B3)
        {
            let mut st = node.shared_state.lock().unwrap();
            let mut fr = node.fork_resolver.lock().unwrap();
            let mut ki = node.spent_key_images.lock().unwrap();
            EquinoxNodeEngine::apply_synced_block_atomically(
                blk_b3.clone(),
                &node.chainstate_path,
                &node.network_config,
                &mut st,
                &mut fr,
                &mut ki,
            )
            .expect("reorg to B3");

            assert_eq!(fr.current_state().tip_hash, blk_b3.hash());
            assert_eq!(st.best_height, 3);
            assert_eq!(fr.headers_by_height.get(&1).unwrap().hash(), blk_b1.hash());
            assert_eq!(fr.headers_by_height.get(&2).unwrap().hash(), blk_b2.hash());
            assert_eq!(fr.headers_by_height.get(&3).unwrap().hash(), blk_b3.hash());

            // A2's key image and Alice's UTXO from Branch A must be completely rolled back!
            assert!(!ki.contains(&spend_a1_ki));
            assert_eq!(st.utxo_set.get_balance(&alice, 3).0, 0);
            assert_eq!(st.utxo_set.get_balance(&miner_a, 3).0, 0);
            assert!(st.utxo_set.get_balance(&miner_b, 3).0 > 0);
            assert!(!st.tx_height_index.contains_key(&spend_a1_txid));
            assert_eq!(st.mempool.len(), 0);

            // FlatFileStorage canonical height index must point to Branch B
            let disk = st.storage.as_ref().unwrap();
            assert_eq!(disk.read_block_by_height(1).unwrap().hash(), blk_b1.hash());
            assert_eq!(disk.read_block_by_height(2).unwrap().hash(), blk_b2.hash());
            assert_eq!(disk.read_block_by_height(3).unwrap().hash(), blk_b3.hash());
        }

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn test_wallet_password_required_without_hardcoded_fallback() {
        assert!(require_wallet_password(None).is_err());
        assert!(require_wallet_password(Some("")).is_err());
        assert!(require_wallet_password(Some("short")).is_err());
        assert!(require_wallet_password(Some("StrongPass#2026")).is_ok());
    }
}
