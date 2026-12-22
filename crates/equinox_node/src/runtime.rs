#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use equinox_consensus::{
    atomic_unit_symbol, calculate_block_subsidy, compute_median_time_past, format_dual_eqx_eqi,
    format_eqi_as_eqx, format_eqi_with_unit, validate_block_timestamp, AsertConfig,
    BftFinalityGuard, U256, CHAIN_ID_MAINNET,
    CHAIN_ID_TESTNET as CONSENSUS_CHAIN_ID_TESTNET, GENESIS_PREMINE_ATOMIC, MAX_SUPPLY_ATOMIC,
    MEDIAN_TIME_PAST_WINDOW,
};
use equinox_crypto::address::{
    decode_and_verify_address_for_network, encode_address_for_network, encode_from_hash160,
    encode_from_hash160_for_network, encode_mainnet_address, AddressNetwork,
};
use equinox_crypto::session::SessionSpendTracker;
use equinox_crypto::signer::SecretSeed;
use equinox_network::banlist::BanManager;
use equinox_network::nat::ConnectionSlotManager;
use equinox_network::protocol::WireMessage;
use equinox_network::transport::{NodeStaticKey, MAINNET_PROLOGUE};
use equinox_storage::engine::UtxoStorageEngine;
use equinox_storage::types::{OutPoint, UtxoEntry, WriteBatch};
use sha2::{Digest, Sha256};

use crate::block::{
    compute_tx_merkle_root, has_duplicate_txs, FullBlock, MAX_BLOCK_BYTES, MAX_SINGLE_TX_BYTES,
};
use crate::dex_hooks::TestnetDexEngine;
use crate::genesis::{
    build_genesis_batch_for_chain, public_testnet_genesis_vault_spec, to_hex,
    DEVELOPER_VAULT_ATOMIC, FOUNDER_VAULT_ATOMIC, LIQUIDITY_VAULT_ATOMIC, MARKETING_VAULT_ATOMIC,
};
use crate::launchpad::FairLaunchpadRegistry;
use crate::mempool::{Mempool, DEFAULT_MAX_MEMPOOL_TXS, DEFAULT_MIN_FEE_ATOMIC};
use crate::script::{
    normalize_eqx_name, DataAnchor, DocumentProofRecord, NameRecord, NAME_LEASE_BLOCKS,
    NAME_REGISTRATION_MIN_FEE_ATOMIC,
};
use crate::tx::{OutputPayload, SignedTransaction};

/// Safety switch: remains false during public Testnet until final offline Mainnet Ceremony.
pub const MAINNET_ACTIVATED: bool = false;
pub const CHAIN_ID_TESTNET: u64 = CONSENSUS_CHAIN_ID_TESTNET;
pub const TESTNET_NOISE_PROLOGUE: &[u8] = b"EQX_TESTNET_9333_NOISE_XX_V1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NetworkMode {
    Testnet,
    Mainnet,
}

impl NetworkMode {
    pub fn name(self) -> &'static str {
        match self {
            NetworkMode::Testnet => "equinox-testnet",
            NetworkMode::Mainnet => "equinox-mainnet",
        }
    }

    pub fn chain_id(self) -> u64 {
        match self {
            NetworkMode::Testnet => CHAIN_ID_TESTNET,
            NetworkMode::Mainnet => CHAIN_ID_MAINNET,
        }
    }

    pub fn address_network(self) -> AddressNetwork {
        match self {
            NetworkMode::Testnet => AddressNetwork::Testnet,
            NetworkMode::Mainnet => AddressNetwork::Mainnet,
        }
    }

    pub fn noise_prologue(self) -> &'static [u8] {
        match self {
            NetworkMode::Testnet => TESTNET_NOISE_PROLOGUE,
            NetworkMode::Mainnet => MAINNET_PROLOGUE,
        }
    }

    pub const fn atomic_unit(self) -> &'static str {
        atomic_unit_symbol(matches!(self, NetworkMode::Testnet))
    }

    pub const fn is_testnet(self) -> bool {
        matches!(self, NetworkMode::Testnet)
    }
}

#[derive(Debug, Clone)]
pub struct BlockSummary {
    pub height: u64,
    pub hash_hex: String,
    pub nonce: u64,
    pub timestamp: u64,
    pub miner_reward_atomic: u128,
    pub dao_reward_atomic: u128,
    pub tx_count: u32,
}

const PEER_BROADCAST_QUEUE_CAP: usize = 256;

pub struct PeerBroadcaster {
    next_id: Mutex<u64>,
    peers: Mutex<Vec<(u64, SyncSender<WireMessage>)>>,
}

impl PeerBroadcaster {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            next_id: Mutex::new(1),
            peers: Mutex::new(Vec::new()),
        })
    }

    pub fn register(&self) -> (u64, Receiver<WireMessage>) {
        let (tx, rx) = mpsc::sync_channel(PEER_BROADCAST_QUEUE_CAP);
        let mut id_guard = self.next_id.lock().unwrap();
        let id = *id_guard;
        *id_guard = id_guard.saturating_add(1);
        drop(id_guard);

        self.peers.lock().unwrap().push((id, tx));
        (id, rx)
    }

    pub fn unregister(&self, id: u64) {
        self.peers.lock().unwrap().retain(|(pid, _)| *pid != id);
    }

    pub fn broadcast(&self, msg: WireMessage, exclude_peer: Option<u64>) {
        let mut peers = self.peers.lock().unwrap();
        peers.retain(|(pid, tx)| {
            if Some(*pid) == exclude_peer {
                return true;
            }
            match tx.try_send(msg.clone()) {
                Ok(()) | Err(TrySendError::Full(_)) => true,
                Err(TrySendError::Disconnected(_)) => false,
            }
        });
    }
}

pub const MAX_X402_SPENT_NONCES: usize = 100_000;

/// Bounded FIFO replay-protection cache for HTTP x402 nonces with flat-file persistence.
#[derive(Debug, Clone)]
pub struct BoundedX402NonceCache {
    set: HashSet<[u8; 32]>,
    order: VecDeque<[u8; 32]>,
    max_entries: usize,
}

impl Default for BoundedX402NonceCache {
    fn default() -> Self {
        Self::new(MAX_X402_SPENT_NONCES)
    }
}

impl BoundedX402NonceCache {
    pub fn new(max_entries: usize) -> Self {
        Self {
            set: HashSet::new(),
            order: VecDeque::new(),
            max_entries: max_entries.max(1),
        }
    }

    pub fn contains(&self, key: &[u8; 32]) -> bool {
        self.set.contains(key)
    }

    pub fn insert(&mut self, key: [u8; 32]) -> bool {
        if self.set.contains(&key) {
            return false;
        }
        while self.set.len() >= self.max_entries {
            if let Some(oldest) = self.order.pop_front() {
                self.set.remove(&oldest);
            } else {
                break;
            }
        }
        if self.set.insert(key) {
            self.order.push_back(key);
            true
        } else {
            false
        }
    }

    pub fn len(&self) -> usize {
        self.set.len()
    }

    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.set.is_empty()
    }

    pub fn encode_bytes(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(16 + self.order.len() * 32);
        buf.extend_from_slice(b"EQXX402N");
        buf.extend_from_slice(&(self.order.len() as u32).to_le_bytes());
        for key in &self.order {
            buf.extend_from_slice(key);
        }
        let crc = crc32fast::hash(&buf);
        buf.extend_from_slice(&crc.to_le_bytes());
        buf
    }

    pub fn decode_bytes(raw: &[u8]) -> Result<Self, String> {
        if raw.len() < 16 {
            return Err("Invalid x402 nonce snapshot length".to_string());
        }
        let body = &raw[..raw.len() - 4];
        let stored_crc = u32::from_le_bytes(raw[raw.len() - 4..].try_into().unwrap());
        if crc32fast::hash(body) != stored_crc || &body[0..8] != b"EQXX402N" {
            return Err("Invalid x402 nonce snapshot header or checksum".to_string());
        }
        let count = u32::from_le_bytes(body[8..12].try_into().unwrap()) as usize;
        let expected_body_len = 12usize
            .checked_add(
                count
                    .checked_mul(32)
                    .ok_or_else(|| "x402 nonce snapshot size overflow".to_string())?,
            )
            .ok_or_else(|| "x402 nonce snapshot size overflow".to_string())?;
        if body.len() != expected_body_len {
            return Err("Corrupt x402 nonce snapshot length".to_string());
        }
        let mut cache = Self::new(MAX_X402_SPENT_NONCES);
        let mut off = 12usize;
        for _ in 0..count {
            let mut key = [0u8; 32];
            key.copy_from_slice(&body[off..off + 32]);
            off += 32;
            cache.insert(key);
        }
        Ok(cache)
    }
}

pub struct NodeState {
    pub mode: NetworkMode,
    pub storage: UtxoStorageEngine,
    pub mempool: Mempool,
    pub asert: AsertConfig,
    pub bft: BftFinalityGuard,
    pub banlist: BanManager,
    pub slots: ConnectionSlotManager,
    pub node_key: NodeStaticKey,
    pub miner_address: String,
    pub miner_h160: [u8; 20],
    pub dao_address: String,
    pub dao_h160: [u8; 20],
    pub already_mined_atomic: u128,
    pub anchor_height: u64,
    pub anchor_timestamp: u64,
    pub anchor_target: U256,
    pub current_target: U256,
    pub last_block_timestamp: u64,
    pub total_txns: u64,
    pub balances: HashMap<String, u128>,
    pub utxo_index: HashMap<[u8; 20], Vec<(OutPoint, u128)>>,
    pub name_registry: HashMap<String, NameRecord>,
    pub document_proofs: HashMap<[u8; 32], DocumentProofRecord>,
    pub blocks_by_height: BTreeMap<u64, FullBlock>,
    pub blocks_path: PathBuf,
    pub sessions_path: PathBuf,
    pub x402_sessions_path: PathBuf,
    pub x402_nonces_path: PathBuf,
    pub faucet_path: PathBuf,
    pub genesis_summary: BlockSummary,
    pub recent_blocks: Vec<BlockSummary>,
    pub faucet_nonce: u64,
    pub faucet_minted_atomic: u128,
    pub faucet_records: Vec<(OutPoint, UtxoEntry)>,
    pub dex: TestnetDexEngine,
    pub launchpad: FairLaunchpadRegistry,
    pub session_tracker: SessionSpendTracker,
    pub x402_session_tracker: SessionSpendTracker,
    pub x402_spent_nonces: BoundedX402NonceCache,
    pub auto_sealer_enabled: bool,
}

pub type SharedNode = Arc<Mutex<NodeState>>;

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

const SAVED_BLOCK_MAGIC: [u8; 4] = *b"EQXB";
const MAX_SAVED_BLOCK_BYTES: usize = 32 * 1024 * 1024;

fn load_and_heal_saved_blocks(path: &Path, max_height: u64) -> Vec<FullBlock> {
    let mut file = match OpenOptions::new().read(true).write(true).open(path) {
        Ok(f) => f,
        Err(_) => return Vec::new(),
    };
    let mut raw = Vec::new();
    if file.read_to_end(&mut raw).is_err() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut offset = 0usize;
    let mut committed_end_offset = 0usize;
    while offset + 4 <= raw.len() {
        let (blk, next_offset) = if raw.len() >= offset + 12
            && &raw[offset..offset + 4] == &SAVED_BLOCK_MAGIC
        {
            let len = u32::from_le_bytes(raw[offset + 4..offset + 8].try_into().unwrap()) as usize;
            let stored_crc = u32::from_le_bytes(raw[offset + 8..offset + 12].try_into().unwrap());
            if len == 0 || len > MAX_SAVED_BLOCK_BYTES || offset + 12 + len > raw.len() {
                break;
            }
            let payload = &raw[offset + 12..offset + 12 + len];
            if crc32fast::hash(payload) != stored_crc {
                break;
            }
            match FullBlock::decode_bytes(payload) {
                Ok(blk) => (blk, offset + 12 + len),
                Err(_) => break,
            }
        } else {
            // Backward-compatible legacy unframed read
            let len = u32::from_le_bytes(raw[offset..offset + 4].try_into().unwrap()) as usize;
            if len == 0 || len > MAX_SAVED_BLOCK_BYTES || offset + 4 + len > raw.len() {
                break;
            }
            match FullBlock::decode_bytes(&raw[offset + 4..offset + 4 + len]) {
                Ok(blk) => (blk, offset + 4 + len),
                Err(_) => break,
            }
        };
        if blk.height > max_height {
            break;
        }
        out.push(blk);
        offset = next_offset;
        committed_end_offset = offset;
    }
    if committed_end_offset < raw.len() {
        let _ = file.set_len(committed_end_offset as u64);
        let _ = file.sync_data();
    }
    out
}

fn append_saved_block(path: &Path, blk: &FullBlock) -> Result<u64, String> {
    let encoded = blk.encode_bytes();
    if encoded.len() > MAX_SAVED_BLOCK_BYTES {
        return Err("Encoded block exceeds maximum saved block size".to_string());
    }
    let crc = crc32fast::hash(&encoded);

    let mut frame = Vec::with_capacity(12 + encoded.len());
    frame.extend_from_slice(&SAVED_BLOCK_MAGIC);
    frame.extend_from_slice(&(encoded.len() as u32).to_le_bytes());
    frame.extend_from_slice(&crc.to_le_bytes());
    frame.extend_from_slice(&encoded);

    let mut file = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| format!("Failed to open block store: {}", e))?;
    let start_len = file.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
    if let Err(e) = file.write_all(&frame).and_then(|_| file.sync_data()) {
        let _ = file.set_len(start_len);
        let _ = file.sync_data();
        return Err(e.to_string());
    }
    Ok(start_len)
}

fn truncate_saved_blocks_to(path: &Path, len: u64) {
    if let Ok(file) = OpenOptions::new().read(true).write(true).open(path) {
        let _ = file.set_len(len);
        let _ = file.sync_data();
    }
}

/// Atomically writes `data` to `path` via write-temp + fsync + rename so crash/power loss never leaves partial state.
fn atomic_write_file(path: &Path, data: &[u8]) -> Result<(), String> {
    let mut tmp_os = path.as_os_str().to_os_string();
    tmp_os.push(".tmp");
    let tmp = PathBuf::from(tmp_os);
    {
        let mut f = File::create(&tmp)
            .map_err(|e| format!("Failed to create temp file {}: {}", tmp.display(), e))?;
        f.write_all(data)
            .map_err(|e| format!("Failed to write temp file {}: {}", tmp.display(), e))?;
        f.sync_all()
            .map_err(|e| format!("Failed to fsync temp file {}: {}", tmp.display(), e))?;
    }
    fs::rename(&tmp, path)
        .map_err(|e| format!("Failed to rename {} -> {}: {}", tmp.display(), path.display(), e))?;
    Ok(())
}

fn encode_faucet_records(records: &[(OutPoint, UtxoEntry)]) -> Vec<u8> {
    let mut buf = Vec::with_capacity(12 + records.len() * 81);
    buf.extend_from_slice(b"EQXFAUC1");
    buf.extend_from_slice(&(records.len() as u32).to_le_bytes());
    for (op, entry) in records {
        op.encode(&mut buf);
        entry.encode(&mut buf);
    }
    let crc = crc32fast::hash(&buf);
    buf.extend_from_slice(&crc.to_le_bytes());
    buf
}

fn load_faucet_records(path: &Path) -> Vec<(OutPoint, UtxoEntry)> {
    let Ok(raw) = fs::read(path) else {
        return Vec::new();
    };
    if raw.len() < 16 {
        return Vec::new();
    }
    let body = &raw[..raw.len() - 4];
    let stored_crc = u32::from_le_bytes(raw[raw.len() - 4..].try_into().unwrap());
    if crc32fast::hash(body) != stored_crc || &body[0..8] != b"EQXFAUC1" {
        return Vec::new();
    }
    let count = u32::from_le_bytes(body[8..12].try_into().unwrap()) as usize;
    let mut rest = &body[12..];
    if rest.len() != count.saturating_mul(81) {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        let Ok((op, n1)) = OutPoint::decode(rest) else {
            return Vec::new();
        };
        let Ok((entry, n2)) = UtxoEntry::decode(n1) else {
            return Vec::new();
        };
        out.push((op, entry));
        rest = n2;
    }
    out
}

impl NodeState {
    pub fn bootstrap(
        mode: NetworkMode,
        wal_path: impl AsRef<Path>,
        custom_miner_addr: Option<String>,
    ) -> Result<Self, String> {
        if mode == NetworkMode::Mainnet && !MAINNET_ACTIVATED {
            return Err(
                "UPCOMING MAINNET GUARD: Mainnet is locked (MAINNET_ACTIVATED = false). Run with --testnet during the public testnet phase."
                    .to_string(),
            );
        }

        let genesis_ts = 1_795_000_000u64;
        let spec = public_testnet_genesis_vault_spec(genesis_ts);
        let genesis = build_genesis_batch_for_chain(&spec, mode.chain_id(), mode.address_network())?;

        let wal_ref = wal_path.as_ref();
        let blocks_path = wal_ref.with_extension("blocks");
        let sessions_path = wal_ref.with_extension("sessions");
        let x402_sessions_path = wal_ref.with_extension("x402_sessions");
        let x402_nonces_path = wal_ref.with_extension("x402_nonces");
        let faucet_path = wal_ref.with_extension("faucet");
        let saved_faucet = if mode == NetworkMode::Testnet {
            load_faucet_records(&faucet_path)
        } else {
            Vec::new()
        };
        let mut storage = UtxoStorageEngine::open_with_seed_utxos(
            wal_ref,
            50_000,
            mode == NetworkMode::Mainnet,
            &saved_faucet,
        )
        .map_err(|e| format!("Failed to open WAL storage: {:?}", e))?;

        let is_uninitialized_chain = storage.tip_hash() == [0u8; 32] && storage.utxo_count() == 0;
        if is_uninitialized_chain {
            storage
                .apply_block_batch(&genesis.write_batch)
                .map_err(|e| format!("Failed to commit Genesis Block #0: {:?}", e))?;
        }

        let (miner_address, miner_h160) = match custom_miner_addr {
            Some(addr) => {
                let h = decode_and_verify_address_for_network(&addr, mode.address_network())
                    .map_err(|_| format!("Invalid --miner address: {}", addr))?;
                let canonical = match mode {
                    NetworkMode::Testnet => encode_from_hash160(&h),
                    NetworkMode::Mainnet => {
                        encode_from_hash160_for_network(&h, AddressNetwork::Mainnet)
                    }
                };
                (canonical, h)
            }
            None => {
                let fresh = SecretSeed::generate();
                let addr = match mode {
                    NetworkMode::Testnet => encode_mainnet_address(&fresh.public_key_bytes()),
                    NetworkMode::Mainnet => encode_address_for_network(
                        &fresh.public_key_bytes(),
                        AddressNetwork::Mainnet,
                    ),
                };
                let h = decode_and_verify_address_for_network(&addr, mode.address_network())
                    .map_err(|_| "Failed to decode generated miner address".to_string())?;
                (addr, h)
            }
        };

        let dao_address = spec.developer_address.clone();
        let dao_h160 = decode_and_verify_address_for_network(&dao_address, mode.address_network())
            .map_err(|_| "Invalid DAO treasury address".to_string())?;

        let mut balances = HashMap::new();
        let mut utxo_index: HashMap<[u8; 20], Vec<(OutPoint, u128)>> = HashMap::new();
        let tip_h = storage.tip_height();
        if tip_h == 0 {
            for (op, entry) in &genesis.write_batch.creates {
                if storage.get_utxo(op).is_some() {
                    utxo_index
                        .entry(entry.script_hash160)
                        .or_default()
                        .push((*op, entry.value_atomic));
                }
            }
            balances.insert(spec.founder_address.clone(), FOUNDER_VAULT_ATOMIC);
            balances.insert(spec.liquidity_address.clone(), LIQUIDITY_VAULT_ATOMIC);
            balances.insert(spec.developer_address.clone(), DEVELOPER_VAULT_ATOMIC);
            balances.insert(spec.marketing_address.clone(), MARKETING_VAULT_ATOMIC);
        } else {
            // Rebuild authoritative utxo_index and balances from WAL-recovered UTXO set on restart.
            for (op, entry) in storage.utxos() {
                utxo_index
                    .entry(entry.script_hash160)
                    .or_default()
                    .push((*op, entry.value_atomic));
                let addr = match mode {
                    NetworkMode::Testnet => encode_from_hash160(&entry.script_hash160),
                    NetworkMode::Mainnet => encode_from_hash160_for_network(
                        &entry.script_hash160,
                        AddressNetwork::Mainnet,
                    ),
                };
                *balances.entry(addr).or_insert(0) += entry.value_atomic;
            }
        }
        balances.entry(miner_address.clone()).or_insert(0);

        let mut asert = AsertConfig::default();
        asert.max_target = U256([u64::MAX, u64::MAX, u64::MAX, 0x3FFF_FFFF_FFFF_FFFF]);
        let initial_target = if mode == NetworkMode::Testnet {
            // Keep Testnet PoW lightweight and difficulty-bounded so Render free-tier Auto-Sealer stays responsive.
            asert.min_target = U256([u64::MAX, u64::MAX, u64::MAX, 0x07FF_FFFF_FFFF_FFFF]);
            U256([u64::MAX, u64::MAX, u64::MAX, 0x3FFF_FFFF_FFFF_FFFF])
        } else {
            #[cfg(test)]
            {
                U256([u64::MAX, u64::MAX, u64::MAX, 0x3FFF_FFFF_FFFF_FFFF])
            }
            #[cfg(not(test))]
            {
                U256([u64::MAX, u64::MAX, u64::MAX, 0x01FF_FFFF_FFFF_FFFF])
            }
        };

        let node_key = NodeStaticKey::generate().map_err(|_| "Noise keygen failed".to_string())?;
        let tip_hash = storage.tip_hash();
        let saved_sessions = fs::read(&sessions_path)
            .ok()
            .and_then(|raw| SessionSpendTracker::decode_bytes(&raw).ok())
            .unwrap_or_default();
        let saved_x402_sessions = fs::read(&x402_sessions_path)
            .ok()
            .and_then(|raw| SessionSpendTracker::decode_bytes(&raw).ok())
            .unwrap_or_default();
        let saved_x402_nonces = fs::read(&x402_nonces_path)
            .ok()
            .and_then(|raw| BoundedX402NonceCache::decode_bytes(&raw).ok())
            .unwrap_or_default();

        let genesis_summary = BlockSummary {
            height: 0,
            hash_hex: to_hex(&genesis.block_hash),
            nonce: 0,
            timestamp: genesis_ts,
            miner_reward_atomic: GENESIS_PREMINE_ATOMIC,
            dao_reward_atomic: 0,
            tx_count: 1,
        };

        let mut state = Self {
            mode,
            storage,
            mempool: Mempool::new(DEFAULT_MAX_MEMPOOL_TXS, DEFAULT_MIN_FEE_ATOMIC),
            asert,
            bft: BftFinalityGuard::new(tip_hash),
            banlist: BanManager::mainnet_default(),
            slots: ConnectionSlotManager::mainnet_default(),
            node_key,
            miner_address,
            miner_h160,
            dao_address,
            dao_h160,
            already_mined_atomic: 0,
            anchor_height: 0,
            anchor_timestamp: genesis_ts,
            anchor_target: initial_target,
            current_target: initial_target,
            last_block_timestamp: genesis_ts,
            total_txns: 1,
            balances,
            utxo_index,
            name_registry: HashMap::new(),
            document_proofs: HashMap::new(),
            blocks_by_height: BTreeMap::new(),
            blocks_path: blocks_path.clone(),
            sessions_path,
            x402_sessions_path,
            x402_nonces_path,
            faucet_path,
            genesis_summary: genesis_summary.clone(),
            recent_blocks: vec![genesis_summary],
            faucet_nonce: saved_faucet.len() as u64,
            faucet_minted_atomic: 0,
            faucet_records: saved_faucet,
            dex: if mode == NetworkMode::Testnet {
                TestnetDexEngine::new_with_testnet_defaults(
                    spec.developer_address.clone(),
                    spec.founder_address.clone(),
                )
            } else {
                TestnetDexEngine::new_empty()
            },
            launchpad: FairLaunchpadRegistry::new(),
            session_tracker: saved_sessions,
            x402_session_tracker: saved_x402_sessions,
            x402_spent_nonces: saved_x402_nonces,
            auto_sealer_enabled: false,
        };

        let healed_blocks = load_and_heal_saved_blocks(&blocks_path, tip_h);
        if tip_h > 0 {
            let mut replayed_h = 0u64;
            for blk in healed_blocks {
                if blk.height > 0 && blk.height <= tip_h {
                    if blk.height != replayed_h + 1 {
                        return Err(format!(
                            "Corrupt block store sequence: expected block #{}, found #{}",
                            replayed_h + 1,
                            blk.height
                        ));
                    }
                    replayed_h = blk.height;
                    state.replay_loaded_block_metadata(blk);
                }
            }
            if replayed_h != tip_h {
                return Err(format!(
                    "Block store height ({}) behind WAL tip ({}); refusing diverged startup",
                    replayed_h, tip_h
                ));
            }
            if mode == NetworkMode::Testnet && !state.faucet_records.is_empty() {
                for (_, entry) in &state.faucet_records {
                    state.faucet_minted_atomic =
                        state.faucet_minted_atomic.saturating_add(entry.value_atomic);
                }
            }
        } else if mode == NetworkMode::Testnet && !state.faucet_records.is_empty() {
            let records = state.faucet_records.clone();
            for (op, entry) in records {
                state.faucet_minted_atomic =
                    state.faucet_minted_atomic.saturating_add(entry.value_atomic);
                if state.storage.get_utxo(&op).is_some() {
                    state
                        .utxo_index
                        .entry(entry.script_hash160)
                        .or_default()
                        .push((op, entry.value_atomic));
                    let addr = state.format_address(&entry.script_hash160);
                    *state.balances.entry(addr).or_insert(0) += entry.value_atomic;
                }
            }
        }

        Ok(state)
    }

    fn index_anchors_from_tx(&mut self, tx: &SignedTransaction, height: u64, timestamp: u64) {
        let txid_hex = to_hex(&tx.txid());
        for out in &tx.outputs {
            if let OutputPayload::Anchor(anchor) = &out.payload {
                match anchor {
                    DataAnchor::DocumentProof { doc_hash, metadata } => {
                        self.document_proofs
                            .entry(*doc_hash)
                            .or_insert_with(|| DocumentProofRecord {
                                doc_hash_hex: to_hex(doc_hash),
                                metadata_utf8: String::from_utf8_lossy(metadata).to_string(),
                                block_height: height,
                                timestamp,
                                txid_hex: txid_hex.clone(),
                            });
                    }
                    DataAnchor::NameRegister { name, owner_h160 } => {
                        self.name_registry.insert(
                            name.clone(),
                            NameRecord {
                                name: name.clone(),
                                owner_h160: *owner_h160,
                                owner_address: self.format_address(owner_h160),
                                registered_height: height,
                                expires_height: height.saturating_add(NAME_LEASE_BLOCKS),
                                txid_hex: txid_hex.clone(),
                            },
                        );
                    }
                    DataAnchor::RawData(_) => {}
                }
            }
        }
    }

    fn replay_loaded_block_metadata(&mut self, blk: FullBlock) {
        let block_hash = blk.pow_hash();
        let split = match calculate_block_subsidy(self.already_mined_atomic) {
            Ok(s) => s,
            Err(_) => return,
        };
        for tx in &blk.txs {
            self.index_anchors_from_tx(tx, blk.height, blk.timestamp);
        }
        self.already_mined_atomic = self
            .already_mined_atomic
            .saturating_add(split.total_subsidy);
        self.total_txns = self.total_txns.saturating_add(1 + blk.txs.len() as u64);
        self.last_block_timestamp = blk.timestamp;

        if blk.height == 1 {
            self.anchor_height = 1;
            self.anchor_timestamp = blk.timestamp;
            self.anchor_target = self.current_target;
        } else if self.anchor_height == 1 {
            if let Ok(next_t) = self.asert.calculate_next_target(
                self.anchor_height,
                self.anchor_timestamp,
                self.anchor_target,
                blk.height,
                blk.timestamp,
            ) {
                self.current_target = next_t;
            }
        }

        let summary = BlockSummary {
            height: blk.height,
            hash_hex: to_hex(&block_hash),
            nonce: blk.nonce,
            timestamp: blk.timestamp,
            miner_reward_atomic: split.miner_reward,
            dao_reward_atomic: split.dao_treasury_reward,
            tx_count: 1 + blk.txs.len() as u32,
        };
        self.recent_blocks.push(summary);
        if self.recent_blocks.len() > 50 {
            self.recent_blocks.remove(0);
        }
        self.blocks_by_height.insert(blk.height, blk);
    }

    pub fn submit_transaction(&mut self, tx: SignedTransaction) -> Result<([u8; 32], u128), String> {
        let chain_id = self.mode.chain_id();
        let next_height = self.storage.tip_height().saturating_add(1);
        self.mempool.validate_and_insert_with_sessions(
            tx,
            &mut self.storage,
            chain_id,
            next_height,
            &self.name_registry,
            &self.session_tracker,
        )
    }

    /// Computes a consensus-valid block timestamp strictly above MTP-11 without drifting into the future on bursts.
    pub fn next_valid_block_timestamp(&self) -> u64 {
        let mut recent_timestamps: Vec<u64> = self
            .recent_blocks
            .iter()
            .rev()
            .take(MEDIAN_TIME_PAST_WINDOW)
            .map(|b| b.timestamp)
            .collect();
        recent_timestamps.reverse();
        let mtp = compute_median_time_past(&recent_timestamps);
        now_secs().max(mtp.saturating_add(1))
    }

    /// Revalidates pending mempool entries against current chain tip state, dropping stale/invalid txs.
    pub fn prune_invalid_mempool_txs(&mut self) -> usize {
        let entries = self.mempool.drain_entries();
        let before = entries.len();
        let chain_id = self.mode.chain_id();
        let next_height = self.storage.tip_height().saturating_add(1);
        for entry in entries {
            let _ = self.mempool.validate_and_insert_with_sessions(
                entry.tx,
                &mut self.storage,
                chain_id,
                next_height,
                &self.name_registry,
                &self.session_tracker,
            );
        }
        before.saturating_sub(self.mempool.len())
    }

    pub fn resolve_name(&self, query: &str) -> Result<Option<&NameRecord>, String> {
        let normalized = normalize_eqx_name(query)?;
        let tip = self.storage.tip_height();
        Ok(self
            .name_registry
            .get(&normalized)
            .filter(|rec| rec.expires_height > tip))
    }

    pub fn utxos_for_hash160(&self, h160: &[u8; 20]) -> Vec<(OutPoint, u128)> {
        self.utxo_index.get(h160).cloned().unwrap_or_default()
    }

    pub fn get_blocks_from(&self, from_height: u64, max_count: usize) -> Vec<FullBlock> {
        let cap = max_count.min(25);
        self.blocks_by_height
            .range(from_height..)
            .take(cap)
            .map(|(_, blk)| blk.clone())
            .collect()
    }

    pub fn commit_mined_block(
        &mut self,
        height: u64,
        prev_hash: [u8; 32],
        state_root: [u8; 32],
        merkle_root: [u8; 32],
        nonce: u64,
        timestamp: u64,
        txs: Vec<SignedTransaction>,
    ) -> Result<(BlockSummary, FullBlock), String> {
        if height != self.storage.tip_height().saturating_add(1)
            || prev_hash != self.storage.tip_hash()
            || state_root != self.storage.compute_state_root()
        {
            return Err("Stale mining template (tip advanced during mining)".to_string());
        }

        let full_block = FullBlock {
            height,
            prev_hash,
            state_root,
            merkle_root,
            miner_h160: self.miner_h160,
            timestamp,
            nonce,
            txs,
        };
        let encoded_len = full_block.encode_bytes().len();
        if encoded_len > MAX_BLOCK_BYTES {
            return Err(format!(
                "Mined block size {} bytes exceeds MAX_BLOCK_BYTES ({})",
                encoded_len, MAX_BLOCK_BYTES
            ));
        }
        self.apply_verified_block(full_block)
    }

    pub fn apply_synced_block(
        &mut self,
        block: FullBlock,
    ) -> Result<Option<(BlockSummary, FullBlock)>, String> {
        let tip = self.storage.tip_height();
        if block.height <= tip {
            return Ok(None);
        }
        if block.height != tip.saturating_add(1) {
            return Err(format!(
                "GAP: expected block #{}, received #{}",
                tip + 1,
                block.height
            ));
        }
        let applied = self.apply_verified_block(block)?;
        Ok(Some(applied))
    }

    fn apply_verified_block(&mut self, block: FullBlock) -> Result<(BlockSummary, FullBlock), String> {
        let expected_height = self.storage.tip_height().saturating_add(1);
        if block.height != expected_height {
            return Err(format!(
                "Height mismatch: expected {}, got {}",
                expected_height, block.height
            ));
        }
        if block.prev_hash != self.storage.tip_hash() {
            return Err("Block prev_hash does not match local chain tip".to_string());
        }
        if block.state_root != self.storage.compute_state_root() {
            return Err("Block pre-state_root mismatch".to_string());
        }
        let encoded_len = block.encode_bytes().len();
        if encoded_len > MAX_BLOCK_BYTES {
            return Err(format!(
                "Block size {} bytes exceeds MAX_BLOCK_BYTES ({})",
                encoded_len, MAX_BLOCK_BYTES
            ));
        }
        if !block.txs.is_empty() && has_duplicate_txs(&block.txs) {
            return Err("Block contains duplicate transactions".to_string());
        }
        if block.merkle_root != compute_tx_merkle_root(&block.txs) {
            return Err("Block merkle_root does not match transactions".to_string());
        }

        let mut recent_timestamps: Vec<u64> = self
            .recent_blocks
            .iter()
            .rev()
            .take(MEDIAN_TIME_PAST_WINDOW)
            .map(|b| b.timestamp)
            .collect();
        recent_timestamps.reverse();
        validate_block_timestamp(block.timestamp, &recent_timestamps, now_secs())?;

        let block_hash = block.pow_hash();
        if !U256::meets_target(block_hash, self.current_target) {
            return Err("Block Proof-of-Work fails current ASERT target".to_string());
        }

        let chain_id = self.mode.chain_id();
        let min_fee = self.mempool.min_fee_atomic();

        let mut seen_spends: HashSet<OutPoint> = HashSet::new();
        let mut seen_block_names: HashSet<String> = HashSet::new();
        let mut total_fees: u128 = 0;
        let mut spends: Vec<OutPoint> = Vec::new();
        let mut spent_details: Vec<(OutPoint, UtxoEntry)> = Vec::new();
        let mut tx_creates: Vec<(OutPoint, UtxoEntry)> = Vec::new();
        let mut confirmed_txids: Vec<[u8; 32]> = Vec::with_capacity(block.txs.len());
        let mut newly_registered_names: Vec<String> = Vec::new();
        let mut staged_sessions = self.session_tracker.clone();

        for tx in &block.txs {
            if tx.chain_id != chain_id {
                return Err("Block contains transaction with wrong chain_id".to_string());
            }
            if tx.encode_bytes().len() > MAX_SINGLE_TX_BYTES {
                return Err(format!(
                    "Block transaction exceeds MAX_SINGLE_TX_BYTES ({})",
                    MAX_SINGLE_TX_BYTES
                ));
            }
            tx.verify_structure_and_outputs()?;
            let txid = tx.txid();
            let sighash = tx.sighash();

            let mut total_in: u128 = 0;
            let mut tx_input_values: Vec<u128> = Vec::with_capacity(tx.inputs.len());
            for (idx, inp) in tx.inputs.iter().enumerate() {
                let op = inp.outpoint();
                if !seen_spends.insert(op) {
                    return Err("Double-spend detected inside synced block".to_string());
                }
                let utxo = self
                    .storage
                    .get_utxo(&op)
                    .ok_or_else(|| "Block tx references missing or spent UTXO".to_string())?;
                tx.verify_input_proof(idx, &sighash, utxo.script_hash160, block.height)?;
                total_in = total_in
                    .checked_add(utxo.value_atomic)
                    .ok_or_else(|| "Block tx input overflow".to_string())?;
                tx_input_values.push(utxo.value_atomic);
                spends.push(op);
                spent_details.push((op, utxo));
            }

            let mut total_out: u128 = 0;
            let mut tx_min_fee = min_fee;

            for (vout, out) in tx.outputs.iter().enumerate() {
                match &out.payload {
                    OutputPayload::Lock(cond) => {
                        total_out = total_out
                            .checked_add(out.value_atomic)
                            .ok_or_else(|| "Block tx output overflow".to_string())?;
                        tx_creates.push((
                            OutPoint {
                                txid,
                                vout: vout as u32,
                            },
                            UtxoEntry {
                                value_atomic: out.value_atomic,
                                script_hash160: cond.script_hash160(),
                                height: block.height,
                                is_coinbase: false,
                            },
                        ));
                    }
                    OutputPayload::Anchor(anchor) => {
                        if let DataAnchor::NameRegister { name, owner_h160 } = anchor {
                            if !seen_block_names.insert(name.clone()) {
                                return Err(
                                    "Duplicate @name.eqx registration inside block".to_string()
                                );
                            }
                            if let Some(existing) = self.name_registry.get(name) {
                                if existing.expires_height > block.height {
                                    let is_owner_renewal = existing.owner_h160 == *owner_h160
                                        && tx.has_signer_hash160(&existing.owner_h160);
                                    if !is_owner_renewal {
                                        return Err(format!(
                                            "Block tx attempts to hijack active name @{}.eqx",
                                            name
                                        ));
                                    }
                                }
                            }
                            tx_min_fee = tx_min_fee.max(NAME_REGISTRATION_MIN_FEE_ATOMIC);
                            newly_registered_names.push(name.clone());
                        }
                    }
                }
            }

            if total_in < total_out {
                return Err("Block tx outputs exceed inputs".to_string());
            }
            let fee = total_in - total_out;
            if fee < tx_min_fee {
                return Err("Block tx fee below minimum policy".to_string());
            }
            if let Some((grant, net_spend)) = tx.session_spend_request(&tx_input_values) {
                staged_sessions.record_spend(&grant, net_spend, block.height, chain_id)?;
            }
            total_fees = total_fees
                .checked_add(fee)
                .ok_or_else(|| "Block fee sum overflow".to_string())?;
            confirmed_txids.push(txid);
        }

        let split = calculate_block_subsidy(self.already_mined_atomic)
            .map_err(|e| format!("Subsidy calculation error: {:?}", e))?;
        let projected_onchain_supply = GENESIS_PREMINE_ATOMIC
            .checked_add(self.already_mined_atomic)
            .and_then(|v| v.checked_add(split.total_subsidy))
            .ok_or_else(|| "Supply calculation overflow".to_string())?;
        if projected_onchain_supply > MAX_SUPPLY_ATOMIC {
            return Err("Block subsidy violates 21,000,000 EQX hard supply cap".to_string());
        }

        let mut tx_h = Sha256::new();
        tx_h.update(b"EQX_COINBASE_TX_V1");
        tx_h.update(&block.height.to_le_bytes());
        tx_h.update(&block_hash);
        let coinbase_txid: [u8; 32] = tx_h.finalize().into();

        let miner_total = split
            .miner_reward
            .checked_add(total_fees)
            .ok_or_else(|| "Miner coinbase reward overflow".to_string())?;
        let mut creates = Vec::with_capacity(2 + tx_creates.len());
        if miner_total > 0 {
            creates.push((
                OutPoint {
                    txid: coinbase_txid,
                    vout: 0,
                },
                UtxoEntry {
                    value_atomic: miner_total,
                    script_hash160: block.miner_h160,
                    height: block.height,
                    is_coinbase: true,
                },
            ));
        }
        if split.dao_treasury_reward > 0 {
            creates.push((
                OutPoint {
                    txid: coinbase_txid,
                    vout: 1,
                },
                UtxoEntry {
                    value_atomic: split.dao_treasury_reward,
                    script_hash160: self.dao_h160,
                    height: block.height,
                    is_coinbase: true,
                },
            ));
        }
        creates.extend(tx_creates);

        // Persist block frame first, then commit WAL batch atomically; if WAL fails,
        // roll back the appended frame so .blocks never drifts ahead of .wal.
        let prev_blocks_len = append_saved_block(&self.blocks_path, &block)?;
        let batch = WriteBatch {
            height: block.height,
            block_hash,
            spends: spends.clone(),
            creates: creates.clone(),
        };
        if let Err(e) = self.storage.apply_block_batch(&batch) {
            truncate_saved_blocks_to(&self.blocks_path, prev_blocks_len);
            return Err(format!("WAL commit failed: {:?}", e));
        }

        for (op, spent_entry) in spent_details {
            let owner_addr = self.format_address(&spent_entry.script_hash160);
            if let Some(bal) = self.balances.get_mut(&owner_addr) {
                *bal = bal.saturating_sub(spent_entry.value_atomic);
            }
            if let Some(list) = self.utxo_index.get_mut(&spent_entry.script_hash160) {
                list.retain(|(existing_op, _)| *existing_op != op);
            }
        }
        for (op, new_entry) in creates {
            let owner_addr = self.format_address(&new_entry.script_hash160);
            *self.balances.entry(owner_addr).or_insert(0) += new_entry.value_atomic;
            self.utxo_index
                .entry(new_entry.script_hash160)
                .or_default()
                .push((op, new_entry.value_atomic));
        }

        for tx in &block.txs {
            self.index_anchors_from_tx(tx, block.height, block.timestamp);
        }
        self.session_tracker = staged_sessions;

        let included_user_txs = confirmed_txids.len() as u32;
        self.mempool.remove_confirmed(&confirmed_txids);
        self.mempool.prune_spent_outpoints(&spends);
        self.mempool.prune_registered_names(&newly_registered_names);

        self.already_mined_atomic = self
            .already_mined_atomic
            .saturating_add(split.total_subsidy);
        self.total_txns = self
            .total_txns
            .saturating_add(1 + included_user_txs as u64);
        self.last_block_timestamp = block.timestamp;

        if block.height == 1 {
            self.anchor_height = 1;
            self.anchor_timestamp = block.timestamp;
            self.anchor_target = self.current_target;
        } else if self.anchor_height == 1 {
            if let Ok(next_t) = self.asert.calculate_next_target(
                self.anchor_height,
                self.anchor_timestamp,
                self.anchor_target,
                block.height,
                block.timestamp,
            ) {
                self.current_target = next_t;
            }
        }

        self.blocks_by_height.insert(block.height, block.clone());
        if !self.session_tracker.grants.is_empty() {
            atomic_write_file(&self.sessions_path, &self.session_tracker.encode_bytes())?;
        }
        self.prune_invalid_mempool_txs();

        let summary = BlockSummary {
            height: block.height,
            hash_hex: to_hex(&block_hash),
            nonce: block.nonce,
            timestamp: block.timestamp,
            miner_reward_atomic: miner_total,
            dao_reward_atomic: split.dao_treasury_reward,
            tx_count: 1 + included_user_txs,
        };
        self.recent_blocks.push(summary.clone());
        if self.recent_blocks.len() > 50 {
            self.recent_blocks.remove(0);
        }
        Ok((summary, block))
    }

    pub fn format_address(&self, h160: &[u8; 20]) -> String {
        match self.mode {
            NetworkMode::Testnet => encode_from_hash160(h160),
            NetworkMode::Mainnet => {
                encode_from_hash160_for_network(h160, AddressNetwork::Mainnet)
            }
        }
    }

    pub fn decode_network_address(&self, addr: &str) -> Result<[u8; 20], String> {
        decode_and_verify_address_for_network(addr, self.mode.address_network()).map_err(|_| {
            format!(
                "Invalid Equinox {} address: {}",
                self.mode.name(),
                addr.trim()
            )
        })
    }

    pub fn balance_for_hash160(&self, h160: &[u8; 20]) -> u128 {
        let canonical = self.format_address(h160);
        self.balances.get(&canonical).copied().unwrap_or(0)
    }

    pub fn persist_x402_state(&self) -> Result<(), String> {
        atomic_write_file(
            &self.x402_sessions_path,
            &self.x402_session_tracker.encode_bytes(),
        )?;
        atomic_write_file(
            &self.x402_nonces_path,
            &self.x402_spent_nonces.encode_bytes(),
        )?;
        Ok(())
    }

    pub fn pending_balance_for_hash160(&mut self, h160: &[u8; 20]) -> (u128, u128) {
        self.mempool.pending_balance_delta(h160, &mut self.storage)
    }

    pub fn faucet_mint(
        &mut self,
        recipient_addr: &str,
        amount_atomic: u128,
    ) -> Result<([u8; 32], String), String> {
        if self.mode == NetworkMode::Mainnet {
            return Err("Faucet is strictly disabled on mainnet".to_string());
        }
        let h160 = self.decode_network_address(recipient_addr)?;
        let canonical = self.format_address(&h160);
        let current_supply = self.circulating_supply_atomic();
        let new_supply = current_supply
            .checked_add(amount_atomic)
            .ok_or_else(|| "Faucet amount overflow".to_string())?;
        if new_supply > MAX_SUPPLY_ATOMIC {
            return Err("Faucet mint would exceed 21M MAX_SUPPLY cap".to_string());
        }

        self.faucet_nonce = self.faucet_nonce.wrapping_add(1);
        let mut h = Sha256::new();
        h.update(b"EQX_TESTNET_FAUCET_UTXO_V1");
        h.update(&self.mode.chain_id().to_le_bytes());
        h.update(&self.faucet_nonce.to_le_bytes());
        h.update(&now_millis().to_le_bytes());
        h.update(canonical.as_bytes());
        let txid: [u8; 32] = h.finalize().into();

        let op = OutPoint { txid, vout: 0 };
        let entry = UtxoEntry {
            value_atomic: amount_atomic,
            script_hash160: h160,
            height: self.storage.tip_height(),
            is_coinbase: false,
        };
        let mut next_records = self.faucet_records.clone();
        next_records.push((op, entry));
        atomic_write_file(&self.faucet_path, &encode_faucet_records(&next_records))?;
        self.storage
            .insert_testnet_faucet_utxo(op, entry)
            .map_err(|e| format!("Failed to mint faucet UTXO: {:?}", e))?;
        self.faucet_records = next_records;
        self.utxo_index
            .entry(h160)
            .or_default()
            .push((op, amount_atomic));
        *self.balances.entry(canonical).or_insert(0) += amount_atomic;
        self.faucet_minted_atomic = self.faucet_minted_atomic.saturating_add(amount_atomic);

        Ok((txid, recipient_addr.trim().to_string()))
    }

    pub fn circulating_supply_atomic(&self) -> u128 {
        GENESIS_PREMINE_ATOMIC
            .saturating_add(self.already_mined_atomic)
            .saturating_add(self.faucet_minted_atomic)
            .min(MAX_SUPPLY_ATOMIC)
    }

    pub fn is_testnet_9333(&self) -> bool {
        self.mode == NetworkMode::Testnet && self.mode.chain_id() == 9333
    }

    pub fn ensure_testnet_9333(&self) -> Result<(), String> {
        if self.is_testnet_9333() {
            Ok(())
        } else {
            Err(format!(
                "Feature is only enabled on Testnet (chain_id == 9333), current mode: {} (chain_id == {})",
                self.mode.name(),
                self.mode.chain_id()
            ))
        }
    }

    pub fn format_eqx(atomic: u128) -> String {
        format_eqi_as_eqx(atomic)
    }

    pub fn format_eqi_unit(eqi: u128, is_testnet: bool) -> String {
        format_eqi_with_unit(eqi, is_testnet)
    }

    pub fn format_dual_eqx(eqi: u128, is_testnet: bool) -> String {
        format_dual_eqx_eqi(eqi, is_testnet)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_runtime_eqi_formatting_helpers() {
        assert!(!NetworkMode::Mainnet.is_testnet());
        assert!(NetworkMode::Testnet.is_testnet());
        assert_eq!(NetworkMode::Mainnet.atomic_unit(), "eqi");
        assert_eq!(NetworkMode::Testnet.atomic_unit(), "teqi");
        assert_eq!(NodeState::format_eqi_unit(1_000, true), "1,000 teqi");
        assert_eq!(
            NodeState::format_dual_eqx(1_000, true),
            "0.00001000 tEQX (1,000 teqi)"
        );
    }

    #[test]
    fn test_saved_blocks_crc32_and_corrupt_tail_healing() {
        let path = std::env::temp_dir().join(format!(
            "eqx_runtime_crc32_heal_{}.blocks",
            now_millis()
        ));
        let _ = std::fs::remove_file(&path);

        let b1 = FullBlock {
            height: 1,
            prev_hash: [0x11u8; 32],
            state_root: [0x22u8; 32],
            merkle_root: compute_tx_merkle_root(&[]),
            miner_h160: [0x33u8; 20],
            timestamp: 1_700_000_001,
            nonce: 42,
            txs: vec![],
        };
        let b2 = FullBlock {
            height: 2,
            prev_hash: [0x44u8; 32],
            state_root: [0x55u8; 32],
            merkle_root: compute_tx_merkle_root(&[]),
            miner_h160: [0x33u8; 20],
            timestamp: 1_700_000_031,
            nonce: 99,
            txs: vec![],
        };

        append_saved_block(&path, &b1).expect("append b1");
        let valid_after_b1 = std::fs::metadata(&path).unwrap().len();
        append_saved_block(&path, &b2).expect("append b2");
        let valid_after_b2 = std::fs::metadata(&path).unwrap().len();

        let loaded = load_and_heal_saved_blocks(&path, u64::MAX);
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].height, 1);
        assert_eq!(loaded[1].height, 2);

        // Append partial / bad-CRC tail frame to simulate power cut
        {
            let mut f = OpenOptions::new().append(true).open(&path).unwrap();
            f.write_all(b"EQXB\x20\x00\x00\x00\xde\xad\xbe\xefpartial").unwrap();
            f.sync_data().unwrap();
        }
        assert!(std::fs::metadata(&path).unwrap().len() > valid_after_b2);

        let healed = load_and_heal_saved_blocks(&path, u64::MAX);
        assert_eq!(healed.len(), 2);
        assert_eq!(
            std::fs::metadata(&path).unwrap().len(),
            valid_after_b2,
            "corrupt trailing tail must be truncated with set_len"
        );

        // Corrupt a payload byte inside block #2 and verify CRC32 truncates cleanly back to block #1
        {
            let mut bytes = std::fs::read(&path).unwrap();
            let last_idx = bytes.len() - 1;
            bytes[last_idx] ^= 0xFF;
            std::fs::write(&path, &bytes).unwrap();
        }
        let healed_crc = load_and_heal_saved_blocks(&path, u64::MAX);
        assert_eq!(healed_crc.len(), 1);
        assert_eq!(healed_crc[0].height, 1);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), valid_after_b1);

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn test_apply_verified_block_rejects_mtp_and_future_drift() {
        let wal = std::env::temp_dir().join(format!(
            "eqx_runtime_mtp_future_{}.wal",
            now_millis()
        ));
        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(wal.with_extension("blocks"));

        let mut state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        let prev_hash = state.storage.tip_hash();
        let state_root = state.storage.compute_state_root();
        let genesis_ts = state.last_block_timestamp;

        // 1. Time-warp block with timestamp <= MTP-11 (genesis_ts) must be rejected
        let mut stale_blk = FullBlock {
            height: 1,
            prev_hash,
            state_root,
            merkle_root: compute_tx_merkle_root(&[]),
            miner_h160: state.miner_h160,
            timestamp: genesis_ts,
            nonce: 0,
            txs: vec![],
        };
        while !U256::meets_target(stale_blk.pow_hash(), state.current_target) {
            stale_blk.nonce = stale_blk.nonce.wrapping_add(1);
        }
        let err_mtp = state.apply_verified_block(stale_blk).unwrap_err();
        assert!(err_mtp.contains("MTP-11"), "unexpected error: {}", err_mtp);

        // 2. Future-drift block beyond MAX_FUTURE_BLOCK_TIME_SECS must be rejected
        let mut future_blk = FullBlock {
            height: 1,
            prev_hash,
            state_root,
            merkle_root: compute_tx_merkle_root(&[]),
            miner_h160: state.miner_h160,
            timestamp: now_secs() + equinox_consensus::MAX_FUTURE_BLOCK_TIME_SECS + 60,
            nonce: 0,
            txs: vec![],
        };
        while !U256::meets_target(future_blk.pow_hash(), state.current_target) {
            future_blk.nonce = future_blk.nonce.wrapping_add(1);
        }
        let err_future = state.apply_verified_block(future_blk).unwrap_err();
        assert!(
            err_future.contains("future drift"),
            "unexpected error: {}",
            err_future
        );

        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(wal.with_extension("blocks"));
    }

    #[test]
    fn test_merkle_root_tampered_or_stripped_tx_rejected_without_consensus_split() {
        use crate::miner::mine_one_block;
        use crate::tx::TxOutput;
        use equinox_crypto::address::hash160;
        use std::sync::atomic::AtomicBool;

        let ts = now_millis();
        let wal_miner = std::env::temp_dir().join(format!("eqx_merkle_miner_{}.wal", ts));
        let wal_peer = std::env::temp_dir().join(format!("eqx_merkle_peer_{}.wal", ts));
        let _ = std::fs::remove_file(&wal_miner);
        let _ = std::fs::remove_file(wal_miner.with_extension("blocks"));
        let _ = std::fs::remove_file(&wal_peer);
        let _ = std::fs::remove_file(wal_peer.with_extension("blocks"));

        let miner_seed = SecretSeed::generate();
        let miner_addr = encode_mainnet_address(&miner_seed.public_key_bytes());
        let recipient_seed = SecretSeed::generate();
        let recipient_h160 = hash160(&recipient_seed.public_key_bytes());

        let node_miner = Arc::new(Mutex::new(
            NodeState::bootstrap(NetworkMode::Testnet, &wal_miner, Some(miner_addr.clone())).unwrap(),
        ));
        let mut node_peer =
            NodeState::bootstrap(NetworkMode::Testnet, &wal_peer, Some(miner_addr)).unwrap();
        let shutdown = AtomicBool::new(false);

        // Mine block #1 to mint spendable coinbase UTXO for miner_seed, sync to peer
        let (_, block1, _) = mine_one_block(&node_miner, &shutdown).unwrap().unwrap();
        assert!(node_peer.apply_synced_block(block1).unwrap().is_some());

        // Spend block #1 coinbase UTXO in block #2
        let (coinbase_op, coinbase_val) = {
            let st = node_miner.lock().unwrap();
            st.utxos_for_hash160(&st.miner_h160)[0]
        };
        let fee = DEFAULT_MIN_FEE_ATOMIC;
        let send_val = coinbase_val - fee;
        let tx = SignedTransaction::sign_transfer(
            &miner_seed,
            NetworkMode::Testnet.chain_id(),
            vec![coinbase_op],
            vec![TxOutput::p2pkh(send_val, recipient_h160)],
        )
        .unwrap();
        node_miner.lock().unwrap().submit_transaction(tx.clone()).unwrap();

        // Mine block #2 deterministically at a nonce where the intact merkle_root passes PoW
        // while the stripped-tx empty merkle_root fails PoW (avoids 25% test-target coincidence).
        let block2 = {
            let mut st = node_miner.lock().unwrap();
            let height = st.storage.tip_height() + 1;
            let prev_hash = st.storage.tip_hash();
            let state_root = st.storage.compute_state_root();
            let selected_txs: Vec<SignedTransaction> = st
                .mempool
                .select_for_block(50)
                .into_iter()
                .map(|e| e.tx)
                .collect();
            let merkle_root = compute_tx_merkle_root(&selected_txs);
            let empty_merkle = compute_tx_merkle_root(&[]);
            let ts_blk = now_secs().max(st.last_block_timestamp.saturating_add(1));
            let mut nonce = 0u64;
            loop {
                let h_valid = crate::block::compute_header_pow_hash(
                    height,
                    &prev_hash,
                    &state_root,
                    &merkle_root,
                    &st.miner_h160,
                    ts_blk,
                    nonce,
                );
                let h_stripped = crate::block::compute_header_pow_hash(
                    height,
                    &prev_hash,
                    &state_root,
                    &empty_merkle,
                    &st.miner_h160,
                    ts_blk,
                    nonce,
                );
                if U256::meets_target(h_valid, st.current_target)
                    && !U256::meets_target(h_stripped, st.current_target)
                {
                    break;
                }
                nonce = nonce.wrapping_add(1);
            }
            let (_, blk) = st
                .commit_mined_block(
                    height,
                    prev_hash,
                    state_root,
                    merkle_root,
                    nonce,
                    ts_blk,
                    selected_txs,
                )
                .unwrap();
            blk
        };
        assert_eq!(block2.txs.len(), 1);
        assert_eq!(block2.merkle_root, compute_tx_merkle_root(&block2.txs));

        // 1. Stripping the transaction from block #2 must be rejected on merkle_root check
        let mut stripped_block = block2.clone();
        stripped_block.txs.clear();
        let err_stripped = node_peer.apply_synced_block(stripped_block).unwrap_err();
        assert!(err_stripped.contains("merkle_root"), "{}", err_stripped);
        assert_eq!(node_peer.storage.tip_height(), 1);

        // 2. Modifying the transaction inside block #2 must be rejected on merkle_root check
        let mut modified_block = block2.clone();
        modified_block.txs[0].outputs[0].value_atomic = send_val.saturating_sub(1);
        let err_modified = node_peer.apply_synced_block(modified_block).unwrap_err();
        assert!(err_modified.contains("merkle_root"), "{}", err_modified);
        assert_eq!(node_peer.storage.tip_height(), 1);

        // 3. Recomputing merkle_root after stripping tx without re-mining must fail PoW
        let mut recomputed_block = block2.clone();
        recomputed_block.txs.clear();
        recomputed_block.merkle_root = compute_tx_merkle_root(&recomputed_block.txs);
        let err_pow = node_peer.apply_synced_block(recomputed_block).unwrap_err();
        assert!(err_pow.contains("Proof-of-Work"), "{}", err_pow);
        assert_eq!(node_peer.storage.tip_height(), 1);

        // 4. Applying the original intact block #2 succeeds with identical state_root (no split)
        assert!(node_peer.apply_synced_block(block2).unwrap().is_some());
        assert_eq!(node_peer.storage.tip_height(), 2);
        assert_eq!(
            node_miner.lock().unwrap().storage.compute_state_root(),
            node_peer.storage.compute_state_root()
        );

        let _ = std::fs::remove_file(&wal_miner);
        let _ = std::fs::remove_file(wal_miner.with_extension("blocks"));
        let _ = std::fs::remove_file(&wal_peer);
        let _ = std::fs::remove_file(wal_peer.with_extension("blocks"));
    }

    #[test]
    fn test_oversized_full_block_rejected_by_apply_verified_block_preventing_fork() {
        use crate::script::LockCondition;
        use crate::tx::TxOutput;
        use equinox_crypto::address::hash160;

        let ts = now_millis();
        let wal = std::env::temp_dir().join(format!("eqx_oversized_blk_{}.wal", ts));
        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(wal.with_extension("blocks"));

        let mut state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        let initial_root = state.storage.compute_state_root();

        let signers: Vec<SecretSeed> = (0..7).map(|_| SecretSeed::generate()).collect();
        let signer_refs: Vec<&SecretSeed> = signers.iter().collect();
        let ms_cond = LockCondition::MultiSig {
            threshold: 7,
            signers: signers
                .iter()
                .map(|s| hash160(&s.public_key_bytes()))
                .collect(),
        };

        // Construct 7 distinct ~10 KB transactions (~70 KB total > MAX_BLOCK_BYTES = 60,000)
        let mut txs = Vec::new();
        for idx in 0..7u32 {
            let op = OutPoint {
                txid: [0xAAu8; 32],
                vout: idx,
            };
            let outs: Vec<TxOutput> = (0..60)
                .map(|_| TxOutput::locked(1_000_000, ms_cond.clone()))
                .collect();
            let tx = SignedTransaction::sign_multisig_spend(
                &signer_refs,
                ms_cond.clone(),
                NetworkMode::Testnet.chain_id(),
                vec![op],
                outs,
            )
            .unwrap();
            txs.push(tx);
        }

        let merkle_root = compute_tx_merkle_root(&txs);
        let mut oversized_blk = FullBlock {
            height: 1,
            prev_hash: state.storage.tip_hash(),
            state_root: initial_root,
            merkle_root,
            miner_h160: state.miner_h160,
            timestamp: state.last_block_timestamp + 15,
            nonce: 0,
            txs,
        };
        assert!(oversized_blk.encode_bytes().len() > MAX_BLOCK_BYTES);

        // Even with valid PoW and valid merkle_root, apply_verified_block MUST reject oversized block
        while !U256::meets_target(oversized_blk.pow_hash(), state.current_target) {
            oversized_blk.nonce = oversized_blk.nonce.wrapping_add(1);
        }
        let err = state.apply_verified_block(oversized_blk).unwrap_err();
        assert!(err.contains("MAX_BLOCK_BYTES"), "unexpected error: {}", err);
        assert_eq!(state.storage.tip_height(), 0);
        assert_eq!(state.storage.compute_state_root(), initial_root);

        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(wal.with_extension("blocks"));
    }

    #[test]
    fn test_bounded_x402_nonce_cache_fifo_eviction_and_snapshot_roundtrip() {
        let mut cache = BoundedX402NonceCache::new(3);
        let k1 = [0x01u8; 32];
        let k2 = [0x02u8; 32];
        let k3 = [0x03u8; 32];
        let k4 = [0x04u8; 32];

        assert!(cache.insert(k1));
        assert!(cache.insert(k2));
        assert!(cache.insert(k3));
        assert!(!cache.insert(k2));
        assert_eq!(cache.len(), 3);

        // Inserting k4 must evict oldest (k1) while preserving k2 and k3
        assert!(cache.insert(k4));
        assert_eq!(cache.len(), 3);
        assert!(!cache.contains(&k1));
        assert!(cache.contains(&k2));
        assert!(cache.contains(&k3));
        assert!(cache.contains(&k4));

        let encoded = cache.encode_bytes();
        let decoded = BoundedX402NonceCache::decode_bytes(&encoded).expect("decode x402 nonces");
        assert_eq!(decoded.len(), 3);
        assert!(!decoded.contains(&k1));
        assert!(decoded.contains(&k2));
        assert!(decoded.contains(&k3));
        assert!(decoded.contains(&k4));
    }

    #[test]
    fn test_adversarial_crash_recovery_blocks_ahead_of_wal_heals_cleanly() {
        let ts = now_millis();
        let wal = std::env::temp_dir().join(format!("eqx_crash_ahead_{}.wal", ts));
        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(wal.with_extension("blocks"));

        // 1. Bootstrap and mine Block #1 cleanly (both .wal and .blocks reach height 1)
        let b1 = {
            let mut state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
            let ts1 = state.next_valid_block_timestamp();
            let mut blk1 = FullBlock {
                height: 1,
                prev_hash: state.storage.tip_hash(),
                state_root: state.storage.compute_state_root(),
                merkle_root: compute_tx_merkle_root(&[]),
                miner_h160: state.miner_h160,
                timestamp: ts1,
                nonce: 0,
                txs: vec![],
            };
            while !U256::meets_target(blk1.pow_hash(), state.current_target) {
                blk1.nonce = blk1.nonce.wrapping_add(1);
            }
            state.apply_verified_block(blk1.clone()).unwrap();
            blk1
        };

        // 2. Simulate crash between writing uncommitted Block #2 (+ partial tail) to .blocks
        // BEFORE committing Block #2 to .wal.
        let orphan_b2 = FullBlock {
            height: 2,
            prev_hash: b1.pow_hash(),
            state_root: [0xEEu8; 32],
            merkle_root: compute_tx_merkle_root(&[]),
            miner_h160: [0x22u8; 20],
            timestamp: b1.timestamp + 30,
            nonce: 123,
            txs: vec![],
        };
        let valid_len_b1 = std::fs::metadata(wal.with_extension("blocks")).unwrap().len();
        append_saved_block(&wal.with_extension("blocks"), &orphan_b2).unwrap();
        {
            let mut f = OpenOptions::new()
                .append(true)
                .open(wal.with_extension("blocks"))
                .unwrap();
            f.write_all(b"EQXB\x10\x00\x00\x00partial_unflushed").unwrap();
            f.sync_data().unwrap();
        }
        assert!(std::fs::metadata(wal.with_extension("blocks")).unwrap().len() > valid_len_b1);

        // 3. Reboot MUST truncate uncommitted Block #2 & tail back to WAL tip (#1), not fail startup
        let rebooted = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        assert_eq!(rebooted.storage.tip_height(), 1);
        assert_eq!(
            std::fs::metadata(wal.with_extension("blocks")).unwrap().len(),
            valid_len_b1
        );
        assert!(!rebooted.blocks_by_height.contains_key(&2));
        assert!(rebooted.blocks_by_height.contains_key(&1));

        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(wal.with_extension("blocks"));
    }

    #[test]
    fn test_adversarial_double_spend_same_tx_and_across_blocks_rejected() {
        use crate::tx::TxOutput;
        use equinox_crypto::address::hash160;
        let ts = now_millis();
        let wal = std::env::temp_dir().join(format!("eqx_doublespend_{}.wal", ts));
        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(wal.with_extension("blocks"));

        let alice = SecretSeed::generate();
        let bob = SecretSeed::generate();
        let alice_addr = encode_mainnet_address(&alice.public_key_bytes());
        let bob_h160 = hash160(&bob.public_key_bytes());

        let mut state = NodeState::bootstrap(NetworkMode::Testnet, &wal, Some(alice_addr)).unwrap();
        // Mine Block #1 so Alice owns a real UTXO
        let mut blk1 = FullBlock {
            height: 1,
            prev_hash: state.storage.tip_hash(),
            state_root: state.storage.compute_state_root(),
            merkle_root: compute_tx_merkle_root(&[]),
            miner_h160: state.miner_h160,
            timestamp: state.next_valid_block_timestamp(),
            nonce: 0,
            txs: vec![],
        };
        while !U256::meets_target(blk1.pow_hash(), state.current_target) {
            blk1.nonce = blk1.nonce.wrapping_add(1);
        }
        state.apply_verified_block(blk1).unwrap();
        let (alice_op, alice_val) = state.utxo_index.get(&state.miner_h160).unwrap()[0];

        // 1. Same-tx duplicate input double-spend rejected at mempool & block level
        let dup_tx = SignedTransaction::sign_transfer(
            &alice,
            NetworkMode::Testnet.chain_id(),
            vec![alice_op, alice_op],
            vec![TxOutput::p2pkh(alice_val - 2_000, bob_h160)],
        )
        .unwrap();
        assert!(state.submit_transaction(dup_tx).is_err());

        // 2. Spend once legitimately in Block #2
        let valid_tx = SignedTransaction::sign_transfer(
            &alice,
            NetworkMode::Testnet.chain_id(),
            vec![alice_op],
            vec![TxOutput::p2pkh(alice_val - 2_000, bob_h160)],
        )
        .unwrap();
        let mut blk2 = FullBlock {
            height: 2,
            prev_hash: state.storage.tip_hash(),
            state_root: state.storage.compute_state_root(),
            merkle_root: compute_tx_merkle_root(&[valid_tx.clone()]),
            miner_h160: state.miner_h160,
            timestamp: state.next_valid_block_timestamp(),
            nonce: 0,
            txs: vec![valid_tx.clone()],
        };
        while !U256::meets_target(blk2.pow_hash(), state.current_target) {
            blk2.nonce = blk2.nonce.wrapping_add(1);
        }
        state.apply_verified_block(blk2).unwrap();

        // 3. Attempting to re-spend the spent OutPoint in Block #3 must fail
        let mut blk3_replay = FullBlock {
            height: 3,
            prev_hash: state.storage.tip_hash(),
            state_root: state.storage.compute_state_root(),
            merkle_root: compute_tx_merkle_root(&[valid_tx.clone()]),
            miner_h160: state.miner_h160,
            timestamp: state.next_valid_block_timestamp(),
            nonce: 0,
            txs: vec![valid_tx],
        };
        while !U256::meets_target(blk3_replay.pow_hash(), state.current_target) {
            blk3_replay.nonce = blk3_replay.nonce.wrapping_add(1);
        }
        let replay_err = state.apply_verified_block(blk3_replay).unwrap_err();
        assert!(
            replay_err.contains("missing or spent"),
            "unexpected replay error: {}",
            replay_err
        );

        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(wal.with_extension("blocks"));
    }

    #[test]
    fn test_adversarial_genesis_summary_retained_past_50_blocks() {
        let ts = now_millis();
        let wal = std::env::temp_dir().join(format!("eqx_gen_retain_{}.wal", ts));
        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(wal.with_extension("blocks"));

        let mut state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        let initial_gen_hash = state.genesis_summary.hash_hex.clone();

        for h in 1..=55u64 {
            let mut blk = FullBlock {
                height: h,
                prev_hash: state.storage.tip_hash(),
                state_root: state.storage.compute_state_root(),
                merkle_root: compute_tx_merkle_root(&[]),
                miner_h160: state.miner_h160,
                timestamp: state.next_valid_block_timestamp(),
                nonce: 0,
                txs: vec![],
            };
            while !U256::meets_target(blk.pow_hash(), state.current_target) {
                blk.nonce = blk.nonce.wrapping_add(1);
            }
            state.apply_verified_block(blk).unwrap();
        }
        assert!(state.recent_blocks.first().unwrap().height > 0);
        assert_eq!(state.genesis_summary.height, 0);
        assert_eq!(state.genesis_summary.hash_hex, initial_gen_hash);

        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(wal.with_extension("blocks"));
    }
}
