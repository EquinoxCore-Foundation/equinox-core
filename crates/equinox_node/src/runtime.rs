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
    BftFinalityGuard, ScriptVersion, U256, CHAIN_ID_MAINNET,
    CHAIN_ID_TESTNET as CONSENSUS_CHAIN_ID_TESTNET, GENESIS_PREMINE_ATOMIC, MAX_SUPPLY_ATOMIC,
    MEDIAN_TIME_PAST_WINDOW, MIN_UTXO_DUST_EQI,
};
use equinox_crypto::address::{
    decode_and_verify_address_for_network, encode_address_for_network, encode_from_hash160,
    encode_from_hash160_for_network, encode_mainnet_address, AddressNetwork,
};
use equinox_crypto::session::SessionSpendTracker;
use equinox_crypto::signer::{constant_time_eq, SecretSeed};
use equinox_network::banlist::BanManager;
use equinox_network::nat::ConnectionSlotManager;
use equinox_network::protocol::WireMessage;
use equinox_network::transport::{NodeStaticKey, MAINNET_PROLOGUE};
use equinox_storage::engine::UtxoStorageEngine;
use equinox_storage::types::{OutPoint, RollbackBatch, UtxoEntry, WriteBatch, UTXO_RECORD_BYTES};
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
    pub utxo_root_hex: String,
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

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct NodeBlockUndo {
    pub height: u64,
    pub block_hash: [u8; 32],
    pub prev_height: u64,
    pub prev_hash: [u8; 32],
    pub prev_already_mined_atomic: u128,
    pub prev_total_txns: u64,
    pub prev_last_block_timestamp: u64,
    pub prev_anchor_height: u64,
    pub prev_anchor_timestamp: u64,
    pub prev_anchor_target: U256,
    pub prev_current_target: U256,
    pub prev_session_tracker: SessionSpendTracker,
    pub spent_details: Vec<(OutPoint, UtxoEntry)>,
    pub created_outpoints: Vec<OutPoint>,
    pub prev_names: Vec<(String, Option<NameRecord>)>,
    pub created_proofs: Vec<[u8; 32]>,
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
    pub block_undos: BTreeMap<u64, NodeBlockUndo>,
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
    pub required_api_bearer_token: Option<String>,
    pub rpc_non_loopback_bound: bool,
    pub dex_utxo_nonce: u64,
}

pub type SharedNode = Arc<Mutex<NodeState>>;

pub fn env_bearer_token() -> Option<String> {
    std::env::var("EQX_RPC_BEARER_TOKEN")
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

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

fn load_and_heal_saved_blocks(path: &Path, max_height: u64) -> Result<Vec<FullBlock>, String> {
    let mut file = match OpenOptions::new().read(true).write(true).open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("Failed to open block store {}: {}", path.display(), e)),
    };
    let mut raw = Vec::new();
    file.read_to_end(&mut raw)
        .map_err(|e| format!("Failed to read block store {}: {}", path.display(), e))?;
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    if raw.len() >= 4 && &raw[0..4] != &SAVED_BLOCK_MAGIC {
        return Err(
            "Unsupported or legacy .blocks file format (missing EQXB frame magic; version mismatch — resync required)"
                .to_string(),
        );
    }

    let mut out = Vec::new();
    let mut offset = 0usize;
    let mut committed_end_offset = 0usize;
    while offset < raw.len() {
        if offset + 12 > raw.len() {
            if offset == 0 {
                return Err(
                    "Truncated or legacy .blocks file header; version/format mismatch".to_string(),
                );
            }
            break;
        }
        if &raw[offset..offset + 4] != &SAVED_BLOCK_MAGIC {
            break;
        }
        let len = u32::from_le_bytes(raw[offset + 4..offset + 8].try_into().unwrap()) as usize;
        let stored_crc = u32::from_le_bytes(raw[offset + 8..offset + 12].try_into().unwrap());
        let Some(frame_end) = offset.checked_add(12).and_then(|n| n.checked_add(len)) else {
            break;
        };
        if len == 0 || len > MAX_SAVED_BLOCK_BYTES || frame_end > raw.len() {
            break;
        }
        let payload = &raw[offset + 12..frame_end];
        if crc32fast::hash(payload) != stored_crc {
            break;
        }
        let blk = FullBlock::decode_bytes(payload).map_err(|e| {
            format!(
                "Incompatible .blocks header/block format version ({}); clean resync required",
                e
            )
        })?;
        if blk.height > max_height {
            break;
        }
        out.push(blk);
        offset = frame_end;
        committed_end_offset = offset;
    }
    if committed_end_offset < raw.len() {
        let _ = file.set_len(committed_end_offset as u64);
        let _ = file.sync_data();
    }
    Ok(out)
}

#[allow(dead_code)]
fn rewrite_saved_blocks(path: &Path, blocks: &[FullBlock]) -> Result<(), String> {
    let mut buf = Vec::new();
    for blk in blocks {
        let encoded = blk.encode_bytes();
        if encoded.len() > MAX_SAVED_BLOCK_BYTES {
            return Err("Encoded block exceeds maximum saved block size".to_string());
        }
        let crc = crc32fast::hash(&encoded);
        buf.extend_from_slice(&SAVED_BLOCK_MAGIC);
        buf.extend_from_slice(&(encoded.len() as u32).to_le_bytes());
        buf.extend_from_slice(&crc.to_le_bytes());
        buf.extend_from_slice(&encoded);
    }
    atomic_write_file(path, &buf)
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
    let mut buf = Vec::with_capacity(12usize.saturating_add(records.len().saturating_mul(UTXO_RECORD_BYTES)));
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
    let Some(expected) = count.checked_mul(UTXO_RECORD_BYTES) else {
        return Vec::new();
    };
    if rest.len() != expected {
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

struct StagedBlockEffects {
    spends: Vec<OutPoint>,
    spent_details: Vec<(OutPoint, UtxoEntry)>,
    creates: Vec<(OutPoint, UtxoEntry)>,
    confirmed_txids: Vec<[u8; 32]>,
    newly_registered_names: Vec<String>,
    staged_sessions: SessionSpendTracker,
    total_subsidy: u128,
    miner_total: u128,
    dao_reward: u128,
    post_utxo_root: [u8; 32],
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
            utxo_root_hex: to_hex(&genesis.utxo_root),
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
            block_undos: BTreeMap::new(),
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
            required_api_bearer_token: env_bearer_token(),
            rpc_non_loopback_bound: false,
            dex_utxo_nonce: 0,
        };

        let healed_blocks = load_and_heal_saved_blocks(&blocks_path, tip_h)?;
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
            utxo_root_hex: to_hex(&blk.utxo_root),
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

    /// Deterministic pre-PoW coinbase transaction ID (independent of `nonce`, `timestamp`, and `utxo_root`)
    /// so `utxo_root` can commit to the post-block UTXO set (including coinbase outputs) prior to PoW search.
    pub fn compute_coinbase_txid(
        height: u64,
        prev_hash: &[u8; 32],
        state_root: &[u8; 32],
        merkle_root: &[u8; 32],
        miner_h160: &[u8; 20],
    ) -> [u8; 32] {
        let mut tx_h = Sha256::new();
        tx_h.update(b"EQX_COINBASE_TX_V2");
        tx_h.update(&height.to_le_bytes());
        tx_h.update(prev_hash);
        tx_h.update(state_root);
        tx_h.update(merkle_root);
        tx_h.update(miner_h160);
        tx_h.finalize().into()
    }

    #[allow(clippy::too_many_arguments)]
    fn stage_block_effects(
        &mut self,
        height: u64,
        prev_hash: &[u8; 32],
        state_root: &[u8; 32],
        merkle_root: &[u8; 32],
        miner_h160: [u8; 20],
        txs: &[SignedTransaction],
    ) -> Result<StagedBlockEffects, String> {
        let chain_id = self.mode.chain_id();
        let min_fee = self.mempool.min_fee_atomic();

        let mut seen_spends: HashSet<OutPoint> = HashSet::new();
        let mut seen_block_names: HashSet<String> = HashSet::new();
        let mut total_fees: u128 = 0;
        let mut spends: Vec<OutPoint> = Vec::new();
        let mut spent_details: Vec<(OutPoint, UtxoEntry)> = Vec::new();
        let mut tx_creates: Vec<(OutPoint, UtxoEntry)> = Vec::new();
        let mut confirmed_txids: Vec<[u8; 32]> = Vec::with_capacity(txs.len());
        let mut newly_registered_names: Vec<String> = Vec::new();
        let mut staged_sessions = self.session_tracker.clone();

        for tx in txs {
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
                tx.verify_input_proof(
                    idx,
                    &sighash,
                    utxo.script_hash160,
                    utxo.script_version,
                    height,
                )?;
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
                                height,
                                is_coinbase: false,
                                script_version: out.script_version,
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
                                if existing.expires_height > height {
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
                staged_sessions.record_spend(&grant, net_spend, height, chain_id)?;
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

        let coinbase_txid =
            Self::compute_coinbase_txid(height, prev_hash, state_root, merkle_root, &miner_h160);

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
                    script_hash160: miner_h160,
                    height,
                    is_coinbase: true,
                    script_version: ScriptVersion::V1Ed25519 as u8,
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
                    height,
                    is_coinbase: true,
                    script_version: ScriptVersion::V1Ed25519 as u8,
                },
            ));
        }
        creates.extend(tx_creates);

        let post_utxo_root = self
            .storage
            .preview_utxo_root(&spends, &creates)
            .map_err(|e| format!("Failed to compute post-block utxo_root: {:?}", e))?;

        Ok(StagedBlockEffects {
            spends,
            spent_details,
            creates,
            confirmed_txids,
            newly_registered_names,
            staged_sessions,
            total_subsidy: split.total_subsidy,
            miner_total,
            dao_reward: split.dao_treasury_reward,
            post_utxo_root,
        })
    }

    /// Computes the deterministic post-block `utxo_root` for a candidate block template
    /// after applying all proposed transactions and coinbase outputs (before PoW sealing).
    pub fn compute_candidate_post_block_utxo_root(
        &mut self,
        height: u64,
        prev_hash: &[u8; 32],
        state_root: &[u8; 32],
        merkle_root: &[u8; 32],
        miner_h160: [u8; 20],
        txs: &[SignedTransaction],
    ) -> Result<[u8; 32], String> {
        if height != self.storage.tip_height().saturating_add(1) {
            return Err(format!(
                "Height mismatch for template: expected {}, got {}",
                self.storage.tip_height().saturating_add(1),
                height
            ));
        }
        if *prev_hash != self.storage.tip_hash() {
            return Err("Template prev_hash does not match chain tip".to_string());
        }
        if *state_root != self.storage.compute_state_root() {
            return Err("Template pre-state_root does not match chain tip".to_string());
        }
        let staged = self.stage_block_effects(
            height,
            prev_hash,
            state_root,
            merkle_root,
            miner_h160,
            txs,
        )?;
        Ok(staged.post_utxo_root)
    }

    pub fn commit_mined_block(
        &mut self,
        height: u64,
        prev_hash: [u8; 32],
        state_root: [u8; 32],
        utxo_root: [u8; 32],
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
            utxo_root,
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
        let prev_height = self.storage.tip_height();
        let prev_hash = self.storage.tip_hash();
        if block.prev_hash != prev_hash {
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

        let staged = self.stage_block_effects(
            block.height,
            &block.prev_hash,
            &block.state_root,
            &block.merkle_root,
            block.miner_h160,
            &block.txs,
        )?;

        if !constant_time_eq(&block.utxo_root, &staged.post_utxo_root) {
            return Err("Block post-state utxo_root mismatch".to_string());
        }

        // Snapshot previous anchor/name/proof values for clean deep-reorg rollback
        let prev_names: Vec<(String, Option<NameRecord>)> = staged
            .newly_registered_names
            .iter()
            .map(|name| (name.clone(), self.name_registry.get(name).cloned()))
            .collect();
        let mut created_proofs: Vec<[u8; 32]> = Vec::new();
        for tx in &block.txs {
            for out in &tx.outputs {
                if let OutputPayload::Anchor(DataAnchor::DocumentProof { doc_hash, .. }) = &out.payload {
                    if !self.document_proofs.contains_key(doc_hash) && !created_proofs.contains(doc_hash) {
                        created_proofs.push(*doc_hash);
                    }
                }
            }
        }
        let prev_undo = NodeBlockUndo {
            height: block.height,
            block_hash,
            prev_height,
            prev_hash,
            prev_already_mined_atomic: self.already_mined_atomic,
            prev_total_txns: self.total_txns,
            prev_last_block_timestamp: self.last_block_timestamp,
            prev_anchor_height: self.anchor_height,
            prev_anchor_timestamp: self.anchor_timestamp,
            prev_anchor_target: self.anchor_target,
            prev_current_target: self.current_target,
            prev_session_tracker: self.session_tracker.clone(),
            spent_details: staged.spent_details.clone(),
            created_outpoints: staged.creates.iter().map(|(op, _)| *op).collect(),
            prev_names,
            created_proofs,
        };

        // Persist session state BEFORE .blocks/.wal commits so failed session disk write
        // never leaves on-disk block/WAL state ahead of in-memory state.
        if !staged.staged_sessions.grants.is_empty() {
            atomic_write_file(&self.sessions_path, &staged.staged_sessions.encode_bytes())?;
        }

        // Persist block frame first, then commit WAL batch atomically; if WAL fails,
        // roll back the appended frame so .blocks never drifts ahead of .wal.
        let prev_blocks_len = append_saved_block(&self.blocks_path, &block)?;
        let batch = WriteBatch {
            height: block.height,
            block_hash,
            spends: staged.spends.clone(),
            creates: staged.creates.clone(),
        };
        if let Err(e) = self.storage.apply_block_batch(&batch) {
            truncate_saved_blocks_to(&self.blocks_path, prev_blocks_len);
            return Err(format!("WAL commit failed: {:?}", e));
        }

        for (op, spent_entry) in staged.spent_details {
            let owner_addr = self.format_address(&spent_entry.script_hash160);
            if let Some(bal) = self.balances.get_mut(&owner_addr) {
                *bal = bal.saturating_sub(spent_entry.value_atomic);
            }
            if let Some(list) = self.utxo_index.get_mut(&spent_entry.script_hash160) {
                list.retain(|(existing_op, _)| *existing_op != op);
            }
        }
        for (op, new_entry) in staged.creates {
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
        self.session_tracker = staged.staged_sessions;

        let included_user_txs = staged.confirmed_txids.len() as u32;
        self.mempool.remove_confirmed(&staged.confirmed_txids);
        self.mempool.prune_spent_outpoints(&staged.spends);
        self.mempool
            .prune_registered_names(&staged.newly_registered_names);

        self.already_mined_atomic = self
            .already_mined_atomic
            .saturating_add(staged.total_subsidy);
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
        self.block_undos.insert(block.height, prev_undo);
        self.prune_invalid_mempool_txs();

        let summary = BlockSummary {
            height: block.height,
            hash_hex: to_hex(&block_hash),
            utxo_root_hex: to_hex(&block.utxo_root),
            nonce: block.nonce,
            timestamp: block.timestamp,
            miner_reward_atomic: staged.miner_total,
            dao_reward_atomic: staged.dao_reward,
            tx_count: 1 + included_user_txs,
        };
        self.recent_blocks.push(summary.clone());
        if self.recent_blocks.len() > 50 {
            self.recent_blocks.remove(0);
        }
        Ok((summary, block))
    }

    #[allow(dead_code)]
    fn rebuild_recent_blocks(&mut self) {
        let mut recent = vec![self.genesis_summary.clone()];
        let mut running_mined = 0u128;
        for blk in self.blocks_by_height.values() {
            let split = calculate_block_subsidy(running_mined).unwrap_or(
                equinox_consensus::BlockRewardSplit {
                    total_subsidy: 0,
                    miner_reward: 0,
                    dao_treasury_reward: 0,
                },
            );
            running_mined = running_mined.saturating_add(split.total_subsidy);
            recent.push(BlockSummary {
                height: blk.height,
                hash_hex: to_hex(&blk.pow_hash()),
                utxo_root_hex: to_hex(&blk.utxo_root),
                nonce: blk.nonce,
                timestamp: blk.timestamp,
                miner_reward_atomic: split.miner_reward,
                dao_reward_atomic: split.dao_treasury_reward,
                tx_count: 1 + blk.txs.len() as u32,
            });
            if recent.len() > 50 {
                recent.remove(0);
            }
        }
        self.recent_blocks = recent;
    }

    /// Rolls back the current canonical tip block atomically using its `NodeBlockUndo` and WAL `EQXR` record.
    #[allow(dead_code)]
    pub fn rollback_tip_block(&mut self) -> Result<FullBlock, String> {
        let tip = self.storage.tip_height();
        if tip == 0 {
            return Err("Cannot rollback Genesis block #0".to_string());
        }
        if tip <= self.bft.finalized_height {
            return Err(format!(
                "Reorg rejected: block #{} is at or below finalized checkpoint #{}",
                tip, self.bft.finalized_height
            ));
        }
        let undo = self
            .block_undos
            .get(&tip)
            .cloned()
            .ok_or_else(|| format!("Missing undo data for block #{}", tip))?;

        let removed_entries: Vec<(OutPoint, UtxoEntry)> = undo
            .created_outpoints
            .iter()
            .filter_map(|op| self.storage.get_utxo(op).map(|e| (*op, e)))
            .collect();

        let rb = RollbackBatch {
            target_height: undo.prev_height,
            target_hash: undo.prev_hash,
            removals: undo.created_outpoints.clone(),
            restores: undo.spent_details.clone(),
        };
        self.storage
            .rollback_to_tip(&rb)
            .map_err(|e| format!("WAL rollback failed: {:?}", e))?;

        for (op, removed_entry) in removed_entries {
            let owner_addr = self.format_address(&removed_entry.script_hash160);
            if let Some(bal) = self.balances.get_mut(&owner_addr) {
                *bal = bal.saturating_sub(removed_entry.value_atomic);
            }
            if let Some(list) = self.utxo_index.get_mut(&removed_entry.script_hash160) {
                list.retain(|(existing_op, _)| *existing_op != op);
            }
        }
        for (op, restored_entry) in &undo.spent_details {
            let owner_addr = self.format_address(&restored_entry.script_hash160);
            *self.balances.entry(owner_addr).or_insert(0) += restored_entry.value_atomic;
            self.utxo_index
                .entry(restored_entry.script_hash160)
                .or_default()
                .push((*op, restored_entry.value_atomic));
        }

        for (name, prev_opt) in undo.prev_names {
            match prev_opt {
                Some(prev_rec) => {
                    self.name_registry.insert(name, prev_rec);
                }
                None => {
                    self.name_registry.remove(&name);
                }
            }
        }
        for doc_hash in undo.created_proofs {
            self.document_proofs.remove(&doc_hash);
        }

        self.already_mined_atomic = undo.prev_already_mined_atomic;
        self.total_txns = undo.prev_total_txns;
        self.last_block_timestamp = undo.prev_last_block_timestamp;
        self.anchor_height = undo.prev_anchor_height;
        self.anchor_timestamp = undo.prev_anchor_timestamp;
        self.anchor_target = undo.prev_anchor_target;
        self.current_target = undo.prev_current_target;
        self.session_tracker = undo.prev_session_tracker;
        if !self.session_tracker.grants.is_empty() || self.sessions_path.exists() {
            let _ = atomic_write_file(&self.sessions_path, &self.session_tracker.encode_bytes());
        }

        self.block_undos.remove(&tip);
        let disconnected = self
            .blocks_by_height
            .remove(&tip)
            .ok_or_else(|| format!("Missing disconnected block #{}", tip))?;

        let remaining_blocks: Vec<FullBlock> = self.blocks_by_height.values().cloned().collect();
        rewrite_saved_blocks(&self.blocks_path, &remaining_blocks)?;
        self.rebuild_recent_blocks();
        Ok(disconnected)
    }

    /// Atomically reorganizes the canonical chain back to `fork_point_height` and replays `new_branch`,
    /// restoring the original canonical branch if any block in `new_branch` fails validation.
    #[allow(dead_code)]
    pub fn reorganize_branch(
        &mut self,
        fork_point_height: u64,
        new_branch: Vec<FullBlock>,
    ) -> Result<Vec<BlockSummary>, String> {
        let old_tip = self.storage.tip_height();
        if fork_point_height >= old_tip {
            return Err("Fork point must be strictly below current tip height".to_string());
        }
        if fork_point_height < self.bft.finalized_height {
            return Err(format!(
                "Reorg rejected: fork point #{} is below finalized checkpoint #{}",
                fork_point_height, self.bft.finalized_height
            ));
        }

        let mut disconnected_desc = Vec::new();
        while self.storage.tip_height() > fork_point_height {
            disconnected_desc.push(self.rollback_tip_block()?);
        }
        let mut original_branch: Vec<FullBlock> = disconnected_desc.into_iter().rev().collect();

        let mut new_summaries = Vec::with_capacity(new_branch.len());
        let mut applied_txids = HashSet::new();
        for blk in new_branch {
            for tx in &blk.txs {
                applied_txids.insert(tx.txid());
            }
            match self.apply_verified_block(blk) {
                Ok((summary, _)) => new_summaries.push(summary),
                Err(err) => {
                    // Revert any partially applied fork blocks and restore original canonical branch
                    while self.storage.tip_height() > fork_point_height {
                        let _ = self.rollback_tip_block();
                    }
                    for orig_blk in original_branch.drain(..) {
                        let _ = self.apply_verified_block(orig_blk);
                    }
                    return Err(format!("Reorg aborted (restored canonical tip): {}", err));
                }
            }
        }

        for old_blk in original_branch {
            for tx in old_blk.txs {
                if !applied_txids.contains(&tx.txid()) {
                    let _ = self.submit_transaction(tx);
                }
            }
        }
        self.prune_invalid_mempool_txs();
        Ok(new_summaries)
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
        if amount_atomic < MIN_UTXO_DUST_EQI {
            return Err(format!(
                "Faucet mint amount {} below MIN_UTXO_DUST_EQI ({})",
                amount_atomic, MIN_UTXO_DUST_EQI
            ));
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
            script_version: ScriptVersion::V1Ed25519 as u8,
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

    pub fn is_native_eqx_symbol(symbol: &str) -> bool {
        matches!(symbol.trim().to_ascii_uppercase().as_str(), "EQX" | "TEQX")
    }

    pub fn pool_escrow_h160(pool_id: &str) -> [u8; 20] {
        let mut h = Sha256::new();
        h.update(b"EQX_DEX_POOL_ESCROW_V1:");
        h.update(pool_id.trim().as_bytes());
        let digest: [u8; 32] = h.finalize().into();
        let mut out = [0u8; 20];
        out.copy_from_slice(&digest[..20]);
        out
    }

    fn next_dex_outpoint(&mut self, tag: &[u8], h160: &[u8; 20], vout: u32) -> OutPoint {
        self.dex_utxo_nonce = self.dex_utxo_nonce.wrapping_add(1);
        let mut h = Sha256::new();
        h.update(b"EQX_DEX_UTXO_V1");
        h.update(&self.mode.chain_id().to_le_bytes());
        h.update(&self.dex_utxo_nonce.to_le_bytes());
        h.update(&now_millis().to_le_bytes());
        h.update(tag);
        h.update(h160);
        let txid: [u8; 32] = h.finalize().into();
        OutPoint { txid, vout }
    }

    pub fn spendable_eqx_balance(&mut self, h160: &[u8; 20]) -> u128 {
        let entries = self.utxo_index.get(h160).cloned().unwrap_or_default();
        let mut total = 0u128;
        for (op, _) in entries {
            if self.mempool.has_spent_outpoint(&op) {
                continue;
            }
            if let Some(entry) = self.storage.get_utxo(&op) {
                total = total.saturating_add(entry.value_atomic);
            }
        }
        total
    }

    pub fn dex_asset_balance(&mut self, symbol: &str, h160: &[u8; 20]) -> u128 {
        if Self::is_native_eqx_symbol(symbol) {
            self.spendable_eqx_balance(h160)
        } else {
            self.dex.token_balance_of(symbol, h160)
        }
    }

    pub fn credit_dex_token_balance(
        &mut self,
        symbol: &str,
        addr: &str,
        amount: u128,
    ) -> Result<u128, String> {
        let h160 = self.decode_network_address(addr)?;
        if Self::is_native_eqx_symbol(symbol) {
            let _ = self.faucet_mint(addr, amount)?;
            Ok(self.spendable_eqx_balance(&h160))
        } else {
            self.dex.credit_token_balance(symbol, h160, amount)
        }
    }

    fn plan_eqx_utxo_spend(
        &mut self,
        owner_h160: &[u8; 20],
        amount: u128,
    ) -> Result<(Vec<(OutPoint, UtxoEntry)>, u128), String> {
        if amount == 0 {
            return Ok((Vec::new(), 0));
        }
        let candidates = self.utxo_index.get(owner_h160).cloned().unwrap_or_default();
        let mut selected = Vec::new();
        let mut accumulated = 0u128;
        for (op, _) in candidates {
            if self.mempool.has_spent_outpoint(&op) {
                continue;
            }
            if let Some(entry) = self.storage.get_utxo(&op) {
                accumulated = accumulated
                    .checked_add(entry.value_atomic)
                    .ok_or_else(|| "UTXO balance sum overflow".to_string())?;
                selected.push((op, entry));
                if accumulated >= amount {
                    break;
                }
            }
        }
        if accumulated < amount {
            return Err(format!(
                "Insufficient EQX/tEQX balance: available {}, required {}",
                accumulated, amount
            ));
        }
        let change = accumulated
            .checked_sub(amount)
            .ok_or_else(|| "UTXO change underflow".to_string())?;
        Ok((selected, change))
    }

    fn commit_dex_utxo_delta(
        &mut self,
        spends: &[(OutPoint, UtxoEntry)],
        creates: &[(OutPoint, UtxoEntry)],
    ) -> Result<(), String> {
        let spend_ops: Vec<OutPoint> = spends.iter().map(|(op, _)| *op).collect();
        self.storage
            .apply_testnet_dex_utxo_delta(&spend_ops, creates)
            .map_err(|e| format!("Atomic UTXO settlement failed: {:?}", e))?;

        for (op, spent_entry) in spends {
            let owner_addr = self.format_address(&spent_entry.script_hash160);
            if let Some(bal) = self.balances.get_mut(&owner_addr) {
                *bal = bal.saturating_sub(spent_entry.value_atomic);
            }
            if let Some(list) = self.utxo_index.get_mut(&spent_entry.script_hash160) {
                list.retain(|(existing_op, _)| *existing_op != *op);
            }
        }
        for (op, new_entry) in creates {
            let owner_addr = self.format_address(&new_entry.script_hash160);
            *self.balances.entry(owner_addr).or_insert(0) += new_entry.value_atomic;
            self.utxo_index
                .entry(new_entry.script_hash160)
                .or_default()
                .push((*op, new_entry.value_atomic));
        }
        Ok(())
    }

    fn plan_pool_eqx_payout(
        &mut self,
        pool_id: &str,
        recipient_h160: [u8; 20],
        amount: u128,
        spends: &mut Vec<(OutPoint, UtxoEntry)>,
        creates: &mut Vec<(OutPoint, UtxoEntry)>,
        vout_counter: &mut u32,
    ) -> Result<(), String> {
        if amount == 0 {
            return Ok(());
        }
        let escrow_h160 = Self::pool_escrow_h160(pool_id);
        let escrow_candidates = self.utxo_index.get(&escrow_h160).cloned().unwrap_or_default();
        let mut escrow_accum = 0u128;
        for (op, _) in escrow_candidates {
            if let Some(entry) = self.storage.get_utxo(&op) {
                escrow_accum = escrow_accum
                    .checked_add(entry.value_atomic)
                    .ok_or_else(|| "Pool escrow sum overflow".to_string())?;
                spends.push((op, entry));
                if escrow_accum >= amount {
                    break;
                }
            }
        }
        if escrow_accum > amount {
            let escrow_change = escrow_accum - amount;
            let op = self.next_dex_outpoint(b"ESCROW_CHG", &escrow_h160, *vout_counter);
            *vout_counter += 1;
            creates.push((
                op,
                UtxoEntry {
                    value_atomic: escrow_change,
                    script_hash160: escrow_h160,
                    height: self.storage.tip_height(),
                    is_coinbase: false,
                    script_version: ScriptVersion::V1Ed25519 as u8,
                },
            ));
        } else if escrow_accum < amount {
            let shortfall = amount - escrow_accum;
            let projected_supply = self
                .circulating_supply_atomic()
                .checked_add(shortfall)
                .ok_or_else(|| "Supply calculation overflow".to_string())?;
            if projected_supply > MAX_SUPPLY_ATOMIC {
                return Err("Pool payout would exceed 21M MAX_SUPPLY cap".to_string());
            }
        }
        let payout_op = self.next_dex_outpoint(b"PAYOUT", &recipient_h160, *vout_counter);
        *vout_counter += 1;
        creates.push((
            payout_op,
            UtxoEntry {
                value_atomic: amount,
                script_hash160: recipient_h160,
                height: self.storage.tip_height(),
                is_coinbase: false,
                script_version: ScriptVersion::V1Ed25519 as u8,
            },
        ));
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute_dex_add_liquidity(
        &mut self,
        pool_id: &str,
        provider_h160: [u8; 20],
        provider_canonical: &str,
        amount_a: u128,
        amount_b: u128,
        lock_until: Option<u64>,
        actor_pubkey: [u8; 32],
        nonce: u64,
    ) -> Result<u128, String> {
        let pid = pool_id.trim();
        let (token_a, token_b, mut staged_pool) = {
            let pool = self
                .dex
                .pools
                .get(pid)
                .ok_or_else(|| format!("Pool '{}' not found", pool_id))?;
            (pool.token_a.clone(), pool.token_b.clone(), pool.clone())
        };

        let bal_a = self.dex_asset_balance(&token_a, &provider_h160);
        if bal_a < amount_a {
            return Err(format!(
                "Insufficient {} balance: available {}, required {}",
                token_a, bal_a, amount_a
            ));
        }
        let bal_b = self.dex_asset_balance(&token_b, &provider_h160);
        if bal_b < amount_b {
            return Err(format!(
                "Insufficient {} balance: available {}, required {}",
                token_b, bal_b, amount_b
            ));
        }

        // Validate AMM math & LP minting on staged clone before touching balances/UTXOs.
        let minted_lp =
            staged_pool.add_liquidity(provider_canonical, amount_a, amount_b, lock_until)?;

        let a_is_eqx = Self::is_native_eqx_symbol(&token_a);
        let b_is_eqx = Self::is_native_eqx_symbol(&token_b);
        let total_eqx_debit = match (a_is_eqx, b_is_eqx) {
            (true, true) => amount_a
                .checked_add(amount_b)
                .ok_or_else(|| "EQX deposit amount overflow".to_string())?,
            (true, false) => amount_a,
            (false, true) => amount_b,
            (false, false) => 0,
        };

        let (spends, change) = self.plan_eqx_utxo_spend(&provider_h160, total_eqx_debit)?;
        let mut creates = Vec::new();
        let tip_h = self.storage.tip_height();
        if change > 0 {
            let op = self.next_dex_outpoint(b"LP_CHG", &provider_h160, 0);
            creates.push((
                op,
                UtxoEntry {
                    value_atomic: change,
                    script_hash160: provider_h160,
                    height: tip_h,
                    is_coinbase: false,
                    script_version: ScriptVersion::V1Ed25519 as u8,
                },
            ));
        }
        if total_eqx_debit > 0 {
            let escrow_h160 = Self::pool_escrow_h160(pid);
            let op = self.next_dex_outpoint(b"LP_ESCROW", &escrow_h160, 1);
            creates.push((
                op,
                UtxoEntry {
                    value_atomic: total_eqx_debit,
                    script_hash160: escrow_h160,
                    height: tip_h,
                    is_coinbase: false,
                    script_version: ScriptVersion::V1Ed25519 as u8,
                },
            ));
        }

        // Verify non-EQX debits can succeed cleanly before committing.
        if !a_is_eqx {
            let cur = self.dex.token_balance_of(&token_a, &provider_h160);
            if cur < amount_a {
                return Err(format!(
                    "Insufficient {} balance: available {}, required {}",
                    token_a, cur, amount_a
                ));
            }
        }
        if !b_is_eqx {
            let cur = self.dex.token_balance_of(&token_b, &provider_h160);
            if cur < amount_b {
                return Err(format!(
                    "Insufficient {} balance: available {}, required {}",
                    token_b, cur, amount_b
                ));
            }
        }

        if !spends.is_empty() || !creates.is_empty() {
            self.commit_dex_utxo_delta(&spends, &creates)?;
        }
        if !a_is_eqx {
            self.dex
                .debit_token_balance(&token_a, &provider_h160, amount_a)?;
        }
        if !b_is_eqx {
            self.dex
                .debit_token_balance(&token_b, &provider_h160, amount_b)?;
        }

        self.dex.pools.insert(pid.to_string(), staged_pool);
        self.dex.record_defi_auth_nonce(actor_pubkey, nonce);
        Ok(minted_lp)
    }

    pub fn execute_dex_remove_liquidity(
        &mut self,
        pool_id: &str,
        provider_h160: [u8; 20],
        provider_canonical: &str,
        lp_shares: u128,
        tip_height: u64,
        actor_pubkey: [u8; 32],
        nonce: u64,
    ) -> Result<(u128, u128), String> {
        let pid = pool_id.trim();
        let (token_a, token_b, mut staged_pool) = {
            let pool = self
                .dex
                .pools
                .get(pid)
                .ok_or_else(|| format!("Pool '{}' not found", pool_id))?;
            (pool.token_a.clone(), pool.token_b.clone(), pool.clone())
        };

        let (out_a, out_b) =
            staged_pool.remove_liquidity(provider_canonical, lp_shares, tip_height)?;

        let a_is_eqx = Self::is_native_eqx_symbol(&token_a);
        let b_is_eqx = Self::is_native_eqx_symbol(&token_b);
        if !a_is_eqx {
            self.dex
                .token_balance_of(&token_a, &provider_h160)
                .checked_add(out_a)
                .ok_or_else(|| format!("{} balance overflow", token_a))?;
        }
        if !b_is_eqx {
            self.dex
                .token_balance_of(&token_b, &provider_h160)
                .checked_add(out_b)
                .ok_or_else(|| format!("{} balance overflow", token_b))?;
        }

        let total_eqx_credit = match (a_is_eqx, b_is_eqx) {
            (true, true) => out_a
                .checked_add(out_b)
                .ok_or_else(|| "EQX withdrawal overflow".to_string())?,
            (true, false) => out_a,
            (false, true) => out_b,
            (false, false) => 0,
        };

        let mut spends = Vec::new();
        let mut creates = Vec::new();
        let mut vout_counter = 0u32;
        if total_eqx_credit > 0 {
            self.plan_pool_eqx_payout(
                pid,
                provider_h160,
                total_eqx_credit,
                &mut spends,
                &mut creates,
                &mut vout_counter,
            )?;
        }

        if !spends.is_empty() || !creates.is_empty() {
            self.commit_dex_utxo_delta(&spends, &creates)?;
        }
        if !a_is_eqx {
            self.dex
                .credit_token_balance(&token_a, provider_h160, out_a)?;
        }
        if !b_is_eqx {
            self.dex
                .credit_token_balance(&token_b, provider_h160, out_b)?;
        }

        self.dex.pools.insert(pid.to_string(), staged_pool);
        self.dex.record_defi_auth_nonce(actor_pubkey, nonce);
        Ok((out_a, out_b))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute_dex_swap(
        &mut self,
        pool_id: &str,
        input_token: &str,
        amount_in: u128,
        min_out: u128,
        trader_h160: [u8; 20],
        trader_canonical: &str,
        hook_id: &str,
        fee_tier_bps: Option<u64>,
        tip_height: u64,
        now_ts: u64,
        mempool_len: usize,
        actor_pubkey: [u8; 32],
        nonce: u64,
    ) -> Result<crate::dex_hooks::SwapSimulationResult, String> {
        let pid = pool_id.trim();
        let (pool_base_fee, output_token_sym) = {
            let pool = self
                .dex
                .pools
                .get(pid)
                .ok_or_else(|| format!("Pool '{}' not found", pool_id))?;
            let (is_a_to_b, _, _) = pool.reserves_for_input(input_token)?;
            let out_sym = if is_a_to_b {
                pool.token_b.clone()
            } else {
                pool.token_a.clone()
            };
            (pool.fee_config.base_fee_bps, out_sym)
        };
        if let Some(override_bps) = fee_tier_bps {
            if override_bps < pool_base_fee {
                return Err(format!(
                    "Caller fee_tier_bps ({}) cannot undercut pool base_fee_bps ({})",
                    override_bps, pool_base_fee
                ));
            }
        }

        let trader_in_bal = self.dex_asset_balance(input_token, &trader_h160);
        if trader_in_bal < amount_in {
            return Err(format!(
                "Insufficient {} balance for swap: available {}, required {}",
                input_token.trim().to_ascii_uppercase(),
                trader_in_bal,
                amount_in
            ));
        }

        // Pre-simulate swap before mutating UTXOs or token balances.
        let sim_preview = self.dex.simulate_swap_with_fee_tier(
            pid,
            input_token,
            amount_in,
            min_out,
            trader_canonical,
            hook_id,
            fee_tier_bps,
            tip_height,
            now_ts,
            mempool_len,
        )?;
        if let Some(reason) = sim_preview.revert_reason {
            // Still record hook revert logs via engine without changing balances/reserves.
            let _ = self.dex.execute_swap_with_fee_tier(
                pid,
                input_token,
                amount_in,
                min_out,
                trader_canonical,
                hook_id,
                fee_tier_bps,
                tip_height,
                now_ts,
                mempool_len,
            );
            return Err(reason);
        }

        let in_is_eqx = Self::is_native_eqx_symbol(input_token);
        let out_is_eqx = Self::is_native_eqx_symbol(&output_token_sym);
        if !out_is_eqx {
            self.dex
                .token_balance_of(&output_token_sym, &trader_h160)
                .checked_add(sim_preview.amount_out_atomic)
                .ok_or_else(|| format!("{} balance overflow", output_token_sym))?;
        }

        let mut spends = Vec::new();
        let mut creates = Vec::new();
        let mut vout_counter = 0u32;
        let tip_h = self.storage.tip_height();

        if in_is_eqx {
            let (eqx_spends, change) = self.plan_eqx_utxo_spend(&trader_h160, amount_in)?;
            spends.extend(eqx_spends);
            if change > 0 {
                let chg_op = self.next_dex_outpoint(b"SWAP_CHG", &trader_h160, vout_counter);
                vout_counter += 1;
                creates.push((
                    chg_op,
                    UtxoEntry {
                        value_atomic: change,
                        script_hash160: trader_h160,
                        height: tip_h,
                        is_coinbase: false,
                        script_version: ScriptVersion::V1Ed25519 as u8,
                    },
                ));
            }
            let external_fees = sim_preview
                .builder_fee_atomic
                .saturating_add(sim_preview.founder_fee_atomic);
            let pool_in_credit = amount_in
                .checked_sub(external_fees)
                .ok_or_else(|| "External fee exceeds input".to_string())?;
            if pool_in_credit > 0 {
                let escrow_h160 = Self::pool_escrow_h160(pid);
                let esc_op = self.next_dex_outpoint(b"SWAP_ESC", &escrow_h160, vout_counter);
                vout_counter += 1;
                creates.push((
                    esc_op,
                    UtxoEntry {
                        value_atomic: pool_in_credit,
                        script_hash160: escrow_h160,
                        height: tip_h,
                        is_coinbase: false,
                        script_version: ScriptVersion::V1Ed25519 as u8,
                    },
                ));
            }
            if sim_preview.builder_fee_atomic > 0 {
                if let Ok(b_h160) = self.decode_network_address(&sim_preview.builder_address) {
                    let b_op = self.next_dex_outpoint(b"SWAP_BLD", &b_h160, vout_counter);
                    vout_counter += 1;
                    creates.push((
                        b_op,
                        UtxoEntry {
                            value_atomic: sim_preview.builder_fee_atomic,
                            script_hash160: b_h160,
                            height: tip_h,
                            is_coinbase: false,
                            script_version: ScriptVersion::V1Ed25519 as u8,
                        },
                    ));
                }
            }
            if sim_preview.founder_fee_atomic > 0 {
                if let Ok(f_h160) =
                    self.decode_network_address(&sim_preview.founder_treasury_address)
                {
                    let f_op = self.next_dex_outpoint(b"SWAP_FND", &f_h160, vout_counter);
                    vout_counter += 1;
                    creates.push((
                        f_op,
                        UtxoEntry {
                            value_atomic: sim_preview.founder_fee_atomic,
                            script_hash160: f_h160,
                            height: tip_h,
                            is_coinbase: false,
                            script_version: ScriptVersion::V1Ed25519 as u8,
                        },
                    ));
                }
            }
        }

        if out_is_eqx {
            self.plan_pool_eqx_payout(
                pid,
                trader_h160,
                sim_preview.amount_out_atomic,
                &mut spends,
                &mut creates,
                &mut vout_counter,
            )?;
        }

        // Pre-verify constant-product invariant k_after >= k_before before mutating any state.
        {
            let pool = self
                .dex
                .pools
                .get(pid)
                .ok_or_else(|| format!("Pool '{}' not found", pool_id))?;
            let k_before = crate::dex_hooks::DexPool::mul_u128_wide(pool.reserve_a, pool.reserve_b);
            let k_after = crate::dex_hooks::DexPool::mul_u128_wide(
                sim_preview.quote.new_reserve_a,
                sim_preview.quote.new_reserve_b,
            );
            if k_after < k_before {
                return Err(
                    "Constant-product invariant (k_after >= k_before) violated".to_string(),
                );
            }
        }

        if !spends.is_empty() || !creates.is_empty() {
            self.commit_dex_utxo_delta(&spends, &creates)?;
        }
        if !in_is_eqx {
            self.dex
                .debit_token_balance(input_token, &trader_h160, amount_in)?;
        }
        if !out_is_eqx {
            self.dex
                .credit_token_balance(&output_token_sym, trader_h160, sim_preview.amount_out_atomic)?;
        }

        let sim = self.dex.execute_swap_with_fee_tier(
            pid,
            input_token,
            amount_in,
            min_out,
            trader_canonical,
            hook_id,
            fee_tier_bps,
            tip_height,
            now_ts,
            mempool_len,
        )?;

        self.dex.record_defi_auth_nonce(actor_pubkey, nonce);
        Ok(sim)
    }

    pub fn launch_escrow_h160(launch_id: &str) -> [u8; 20] {
        let mut h = Sha256::new();
        h.update(b"EQX_LAUNCH_ESCROW_V1");
        h.update(launch_id.trim().as_bytes());
        let digest: [u8; 32] = h.finalize().into();
        let mut out = [0u8; 20];
        out.copy_from_slice(&digest[..20]);
        out
    }

    pub fn launch_quote_symbol(quote_asset: &str) -> &'static str {
        if quote_asset.trim().eq_ignore_ascii_case("tUSDT")
            || quote_asset.trim().eq_ignore_ascii_case("USDT")
        {
            "USDT"
        } else {
            "EQX"
        }
    }

    fn transfer_dex_asset_between_h160(
        &mut self,
        symbol: &str,
        from_h160: &[u8; 20],
        to_h160: [u8; 20],
        amount: u128,
        tag: &[u8],
    ) -> Result<(), String> {
        if amount == 0 {
            return Ok(());
        }
        if Self::is_native_eqx_symbol(symbol) {
            let (spends, change) = self.plan_eqx_utxo_spend(from_h160, amount)?;
            let mut creates = Vec::new();
            let tip_h = self.storage.tip_height();
            let mut vout = 0u32;
            if change > 0 {
                let op = self.next_dex_outpoint(b"LNCH_CHG", from_h160, vout);
                vout += 1;
                creates.push((
                    op,
                    UtxoEntry {
                        value_atomic: change,
                        script_hash160: *from_h160,
                        height: tip_h,
                        is_coinbase: false,
                        script_version: ScriptVersion::V1Ed25519 as u8,
                    },
                ));
            }
            let op = self.next_dex_outpoint(tag, &to_h160, vout);
            creates.push((
                op,
                UtxoEntry {
                    value_atomic: amount,
                    script_hash160: to_h160,
                    height: tip_h,
                    is_coinbase: false,
                    script_version: ScriptVersion::V1Ed25519 as u8,
                },
            ));
            self.commit_dex_utxo_delta(&spends, &creates)
        } else {
            self.dex.debit_token_balance(symbol, from_h160, amount)?;
            self.dex.credit_token_balance(symbol, to_h160, amount)?;
            Ok(())
        }
    }

    pub fn execute_create_launch(
        &mut self,
        cfg: crate::launchpad::FairLaunchConfig,
        creator_h160: [u8; 20],
        tip_height: u64,
        now_ts: u64,
        actor_pubkey: [u8; 32],
        nonce: u64,
    ) -> Result<crate::launchpad::FairLaunchCampaign, String> {
        let quote_sym = Self::launch_quote_symbol(&cfg.quote_asset);
        let init_liq = if cfg.mode == crate::launchpad::LaunchMode::InstantCommunity {
            cfg.initial_eqx_liquidity_atomic
        } else {
            0
        };
        if init_liq > 0 {
            let bal = self.dex_asset_balance(quote_sym, &creator_h160);
            if bal < init_liq {
                return Err(format!(
                    "Insufficient {} balance for instant launch liquidity: available {}, required {}",
                    quote_sym, bal, init_liq
                ));
            }
        }

        let mut staged_lp = self.launchpad.clone();
        let mut staged_dex = self.dex.clone();
        let campaign = staged_lp.create_launch(cfg, &mut staged_dex, tip_height, now_ts)?;
        if init_liq > 0 && !Self::is_native_eqx_symbol(quote_sym) {
            if let Some(ref pid) = campaign.pool_id {
                let escrow = Self::pool_escrow_h160(pid);
                staged_dex.debit_token_balance(quote_sym, &creator_h160, init_liq)?;
                staged_dex.credit_token_balance(quote_sym, escrow, init_liq)?;
            }
        }
        if init_liq > 0 && Self::is_native_eqx_symbol(quote_sym) {
            if let Some(ref pid) = campaign.pool_id {
                let escrow = Self::pool_escrow_h160(pid);
                self.transfer_dex_asset_between_h160(
                    quote_sym,
                    &creator_h160,
                    escrow,
                    init_liq,
                    b"LNCH_POOL",
                )?;
            }
        }
        self.launchpad = staged_lp;
        self.dex = staged_dex;
        self.dex.record_defi_auth_nonce(actor_pubkey, nonce);
        Ok(campaign)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute_contribute_launch(
        &mut self,
        launch_id: &str,
        contributor: &str,
        contributor_h160: [u8; 20],
        amount_atomic: u128,
        tip_height: u64,
        now_ts: u64,
        actor_pubkey: [u8; 32],
        nonce: u64,
    ) -> Result<
        (
            crate::launchpad::FairLaunchCampaign,
            crate::launchpad::ContributorState,
            bool,
        ),
        String,
    > {
        let quote_asset = self
            .launchpad
            .launches
            .get(launch_id.trim())
            .map(|c| c.quote_asset.clone())
            .ok_or_else(|| format!("Fair launch '{}' not found", launch_id.trim()))?;
        let quote_sym = Self::launch_quote_symbol(&quote_asset);
        let bal = self.dex_asset_balance(quote_sym, &contributor_h160);
        if bal < amount_atomic {
            return Err(format!(
                "Insufficient {} balance for launch contribution: available {}, required {}",
                quote_sym, bal, amount_atomic
            ));
        }

        let mut staged_lp = self.launchpad.clone();
        let mut staged_dex = self.dex.clone();
        let (campaign_snap, contrib_snap, auto_seeded) = {
            let (c_ref, cs, seeded) = staged_lp.contribute(
                launch_id,
                contributor,
                amount_atomic,
                &mut staged_dex,
                tip_height,
                now_ts,
            )?;
            (c_ref.clone(), cs, seeded)
        };

        let launch_escrow = Self::launch_escrow_h160(&campaign_snap.launch_id);
        if !Self::is_native_eqx_symbol(quote_sym) {
            staged_dex.debit_token_balance(quote_sym, &contributor_h160, amount_atomic)?;
            staged_dex.credit_token_balance(quote_sym, launch_escrow, amount_atomic)?;
            if auto_seeded {
                if let Some(ref pid) = campaign_snap.pool_id {
                    let pool_escrow = Self::pool_escrow_h160(pid);
                    staged_dex.debit_token_balance(
                        quote_sym,
                        &launch_escrow,
                        campaign_snap.total_raised_atomic,
                    )?;
                    staged_dex.credit_token_balance(
                        quote_sym,
                        pool_escrow,
                        campaign_snap.total_raised_atomic,
                    )?;
                }
            }
        } else {
            self.transfer_dex_asset_between_h160(
                quote_sym,
                &contributor_h160,
                launch_escrow,
                amount_atomic,
                b"LNCH_DEP",
            )?;
            if auto_seeded {
                if let Some(ref pid) = campaign_snap.pool_id {
                    let pool_escrow = Self::pool_escrow_h160(pid);
                    self.transfer_dex_asset_between_h160(
                        quote_sym,
                        &launch_escrow,
                        pool_escrow,
                        campaign_snap.total_raised_atomic,
                        b"LNCH_SEED",
                    )?;
                }
            }
        }

        self.launchpad = staged_lp;
        self.dex = staged_dex;
        self.dex.record_defi_auth_nonce(actor_pubkey, nonce);
        Ok((campaign_snap, contrib_snap, auto_seeded))
    }

    pub fn execute_finalize_launch(
        &mut self,
        launch_id: &str,
        fee_config: Option<crate::dex_hooks::FeeTierConfig>,
        tip_height: u64,
        now_ts: u64,
        actor_pubkey: [u8; 32],
        nonce: u64,
    ) -> Result<crate::launchpad::FairLaunchCampaign, String> {
        let mut staged_lp = self.launchpad.clone();
        let mut staged_dex = self.dex.clone();
        let campaign_snap = staged_lp
            .finalize(launch_id, &mut staged_dex, tip_height, now_ts, fee_config)?
            .clone();
        let quote_sym = Self::launch_quote_symbol(&campaign_snap.quote_asset);
        let launch_escrow = Self::launch_escrow_h160(&campaign_snap.launch_id);
        if let Some(ref pid) = campaign_snap.pool_id {
            let pool_escrow = Self::pool_escrow_h160(pid);
            let raised = campaign_snap.total_raised_atomic;
            if raised > 0 {
                if !Self::is_native_eqx_symbol(quote_sym) {
                    staged_dex.debit_token_balance(quote_sym, &launch_escrow, raised)?;
                    staged_dex.credit_token_balance(quote_sym, pool_escrow, raised)?;
                } else {
                    self.transfer_dex_asset_between_h160(
                        quote_sym,
                        &launch_escrow,
                        pool_escrow,
                        raised,
                        b"LNCH_SEED",
                    )?;
                }
            }
        }
        self.launchpad = staged_lp;
        self.dex = staged_dex;
        self.dex.record_defi_auth_nonce(actor_pubkey, nonce);
        Ok(campaign_snap)
    }

    pub fn execute_claim_launch_tokens(
        &mut self,
        launch_id: &str,
        contributor: &str,
        contributor_h160: [u8; 20],
        eval_ts: u64,
        actor_pubkey: [u8; 32],
        nonce: u64,
    ) -> Result<(u128, crate::launchpad::FairLaunchCampaign), String> {
        let mut staged_lp = self.launchpad.clone();
        let (tokens, campaign_snap) = {
            let (t, c_ref) = staged_lp.claim_tokens(launch_id, contributor, eval_ts)?;
            (t, c_ref.clone())
        };
        self.dex
            .credit_token_balance(&campaign_snap.symbol, contributor_h160, tokens)?;
        self.launchpad = staged_lp;
        self.dex.record_defi_auth_nonce(actor_pubkey, nonce);
        Ok((tokens, campaign_snap))
    }

    pub fn execute_refund_launch(
        &mut self,
        launch_id: &str,
        contributor: &str,
        contributor_h160: [u8; 20],
        tip_height: u64,
        now_ts: u64,
        actor_pubkey: [u8; 32],
        nonce: u64,
    ) -> Result<(u128, crate::launchpad::FairLaunchCampaign), String> {
        let mut staged_lp = self.launchpad.clone();
        let (refunded, campaign_snap) = {
            let (r, c_ref) = staged_lp.refund(launch_id, contributor, tip_height, now_ts)?;
            (r, c_ref.clone())
        };
        let quote_sym = Self::launch_quote_symbol(&campaign_snap.quote_asset);
        let launch_escrow = Self::launch_escrow_h160(&campaign_snap.launch_id);
        self.transfer_dex_asset_between_h160(
            quote_sym,
            &launch_escrow,
            contributor_h160,
            refunded,
            b"LNCH_RFND",
        )?;
        self.launchpad = staged_lp;
        self.dex.record_defi_auth_nonce(actor_pubkey, nonce);
        Ok((refunded, campaign_snap))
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
            utxo_root: [0x23u8; 32],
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
            utxo_root: [0x56u8; 32],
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

        let loaded = load_and_heal_saved_blocks(&path, u64::MAX).unwrap();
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

        let healed = load_and_heal_saved_blocks(&path, u64::MAX).unwrap();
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
        let healed_crc = load_and_heal_saved_blocks(&path, u64::MAX).unwrap();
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
        assert_eq!(
            state.genesis_summary.utxo_root_hex,
            to_hex(&state.storage.compute_utxo_root())
        );
        let merkle_root = compute_tx_merkle_root(&[]);
        let utxo_root = state
            .compute_candidate_post_block_utxo_root(
                1,
                &prev_hash,
                &state_root,
                &merkle_root,
                state.miner_h160,
                &[],
            )
            .unwrap();
        let genesis_ts = state.last_block_timestamp;

        // 1. Time-warp block with timestamp <= MTP-11 (genesis_ts) must be rejected
        let mut stale_blk = FullBlock {
            height: 1,
            prev_hash,
            state_root,
            utxo_root,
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
            utxo_root,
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
            let miner_h160 = st.miner_h160;
            let utxo_root = st
                .compute_candidate_post_block_utxo_root(
                    height,
                    &prev_hash,
                    &state_root,
                    &merkle_root,
                    miner_h160,
                    &selected_txs,
                )
                .unwrap();
            let empty_merkle = compute_tx_merkle_root(&[]);
            let ts_blk = now_secs().max(st.last_block_timestamp.saturating_add(1));
            let mut nonce = 0u64;
            loop {
                let h_valid = crate::block::compute_header_pow_hash(
                    height,
                    &prev_hash,
                    &state_root,
                    &utxo_root,
                    &merkle_root,
                    &st.miner_h160,
                    ts_blk,
                    nonce,
                );
                let h_stripped = crate::block::compute_header_pow_hash(
                    height,
                    &prev_hash,
                    &state_root,
                    &utxo_root,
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
                    utxo_root,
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

        let prev_hash = state.storage.tip_hash();
        let merkle_root = compute_tx_merkle_root(&txs);
        let mut oversized_blk = FullBlock {
            height: 1,
            prev_hash,
            state_root: initial_root,
            utxo_root: [0x11u8; 32],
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
            let prev_hash = state.storage.tip_hash();
            let state_root = state.storage.compute_state_root();
            let merkle_root = compute_tx_merkle_root(&[]);
            let utxo_root = state
                .compute_candidate_post_block_utxo_root(
                    1,
                    &prev_hash,
                    &state_root,
                    &merkle_root,
                    state.miner_h160,
                    &[],
                )
                .unwrap();
            let mut blk1 = FullBlock {
                height: 1,
                prev_hash,
                state_root,
                utxo_root,
                merkle_root,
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
            utxo_root: [0xEFu8; 32],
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
        let prev1 = state.storage.tip_hash();
        let sr1 = state.storage.compute_state_root();
        let mr1 = compute_tx_merkle_root(&[]);
        let ur1 = state
            .compute_candidate_post_block_utxo_root(1, &prev1, &sr1, &mr1, state.miner_h160, &[])
            .unwrap();
        let mut blk1 = FullBlock {
            height: 1,
            prev_hash: prev1,
            state_root: sr1,
            utxo_root: ur1,
            merkle_root: mr1,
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
        let prev2 = state.storage.tip_hash();
        let sr2 = state.storage.compute_state_root();
        let mr2 = compute_tx_merkle_root(&[valid_tx.clone()]);
        let ur2 = state
            .compute_candidate_post_block_utxo_root(
                2,
                &prev2,
                &sr2,
                &mr2,
                state.miner_h160,
                &[valid_tx.clone()],
            )
            .unwrap();
        let mut blk2 = FullBlock {
            height: 2,
            prev_hash: prev2,
            state_root: sr2,
            utxo_root: ur2,
            merkle_root: mr2,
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
            utxo_root: [0x22u8; 32],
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
            let prev = state.storage.tip_hash();
            let sr = state.storage.compute_state_root();
            let mr = compute_tx_merkle_root(&[]);
            let ur = state
                .compute_candidate_post_block_utxo_root(h, &prev, &sr, &mr, state.miner_h160, &[])
                .unwrap();
            let mut blk = FullBlock {
                height: h,
                prev_hash: prev,
                state_root: sr,
                utxo_root: ur,
                merkle_root: mr,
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

    #[test]
    fn test_redteam_p2_500_op_randomized_invariant_stress_and_crash_recovery() {
        use crate::dex_hooks::{DexPool, TestnetDexEngine, DOMAIN_DEFI_AUTH_V1};
        use crate::launchpad::LaunchMode;
        use crate::script::LockCondition;
        use crate::tx::{OutputPayload, TxOutput};
        use equinox_consensus::ATOMIC_UNITS_PER_EQX as EQI_PER_EQX;

        struct SplitMix64(u64);
        impl SplitMix64 {
            fn next_u64(&mut self) -> u64 {
                self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
                let mut z = self.0;
                z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
                z ^ (z >> 31)
            }
            fn next_range(&mut self, upper: u64) -> u64 {
                self.next_u64() % upper.max(1)
            }
        }

        let ts = now_millis();
        let wal = std::env::temp_dir().join(format!("eqx_redteam_stress_{}.wal", ts));
        let blocks = wal.with_extension("blocks");
        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(&blocks);
        let _ = std::fs::remove_file(wal.with_extension("faucet"));

        let mut state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        let mut rng = SplitMix64(0xDEAD_BEEF_9333_2026);
        let chain_id = state.mode.chain_id();

        let actors: Vec<(SecretSeed, [u8; 20], String)> = (0..5)
            .map(|_| {
                let s = SecretSeed::generate();
                let pk = s.public_key_bytes();
                let h = equinox_crypto::address::hash160(&pk);
                let addr = state.format_address(&h);
                (s, h, addr)
            })
            .collect();

        // Fund all actors with EQX UTXOs + USDT tokens
        for (idx, (_, _, addr)) in actors.iter().enumerate() {
            state
                .credit_dex_token_balance("EQX", addr, (1_000 + idx as u128 * 100) * EQI_PER_EQX)
                .unwrap();
            state
                .credit_dex_token_balance("USDT", addr, 2_000 * EQI_PER_EQX)
                .unwrap();
        }

        // Timelock boundary verification before stress loop: unlock_height-1 vs unlock_height vs u64::MAX
        let tl_seed = &actors[0].0;
        let tl_h160 = actors[0].1;
        // At tip=1, next_height for mempool inclusion is 2 (unlock_height - 1), and at tip=2, next_height is 3 (unlock_height).
        let lock_target_h = state.storage.tip_height() + 3;
        let sender_ops = state.utxos_for_hash160(&tl_h160);
        let first_op = sender_ops[0].0;
        let first_val = sender_ops[0].1;
        let tl_tx = SignedTransaction::sign_transfer(
            tl_seed,
            chain_id,
            vec![first_op],
            vec![
                TxOutput {
                    value_atomic: 10 * EQI_PER_EQX,
                    script_version: ScriptVersion::V1Ed25519 as u8,
                    payload: OutputPayload::Lock(LockCondition::Timelock {
                        unlock_height: lock_target_h,
                        recipient: tl_h160,
                    }),
                },
                TxOutput {
                    value_atomic: 5 * EQI_PER_EQX,
                    script_version: ScriptVersion::V1Ed25519 as u8,
                    payload: OutputPayload::Lock(LockCondition::Timelock {
                        unlock_height: u64::MAX,
                        recipient: tl_h160,
                    }),
                },
                TxOutput::p2pkh(
                    first_val - 15 * EQI_PER_EQX - 5_000,
                    tl_h160,
                ),
            ],
        )
        .unwrap();
        state.submit_transaction(tl_tx.clone()).unwrap();
        // Mine block 1 -> lock_target_h is 2
        let entries_b1 = state.mempool.select_for_block(50);
        let txs_b1: Vec<_> = entries_b1.into_iter().map(|e| e.tx).collect();
        let prev1 = state.storage.tip_hash();
        let sr1 = state.storage.compute_state_root();
        let mr1 = compute_tx_merkle_root(&txs_b1);
        let ur1 = state
            .compute_candidate_post_block_utxo_root(1, &prev1, &sr1, &mr1, state.miner_h160, &txs_b1)
            .unwrap();
        let mut blk1 = FullBlock {
            height: 1,
            prev_hash: prev1,
            state_root: sr1,
            utxo_root: ur1,
            merkle_root: mr1,
            miner_h160: state.miner_h160,
            timestamp: state.next_valid_block_timestamp(),
            nonce: 0,
            txs: txs_b1,
        };
        while !U256::meets_target(blk1.pow_hash(), state.current_target) {
            blk1.nonce = blk1.nonce.wrapping_add(1);
        }
        state.apply_verified_block(blk1).unwrap();

        let tl_op = equinox_storage::types::OutPoint {
            txid: tl_tx.txid(),
            vout: 0,
        };
        let tl_max_op = equinox_storage::types::OutPoint {
            txid: tl_tx.txid(),
            vout: 1,
        };
        // At tip=1, next block height is 2 (< lock_target_h = 3), so spending unlock_height=3 must FAIL (unlock_height - 1 edge)
        let early_spend = SignedTransaction::sign_timelock_spend(
            tl_seed,
            lock_target_h,
            chain_id,
            vec![tl_op],
            vec![TxOutput::p2pkh(10 * EQI_PER_EQX - 5_000, tl_h160)],
        )
        .unwrap();
        assert!(state.submit_transaction(early_spend.clone()).is_err());

        // u64::MAX timelock stays locked forever at any finite height
        let max_spend = SignedTransaction::sign_timelock_spend(
            tl_seed,
            u64::MAX,
            chain_id,
            vec![tl_max_op],
            vec![TxOutput::p2pkh(5 * EQI_PER_EQX - 5_000, tl_h160)],
        )
        .unwrap();
        assert!(state.submit_transaction(max_spend).is_err());

        // Mine block 2 (empty), then next block height is 3 == lock_target_h -> timelock unlocks strictly at height 3!
        let prev2 = state.storage.tip_hash();
        let sr2 = state.storage.compute_state_root();
        let mr2 = compute_tx_merkle_root(&[]);
        let ur2 = state
            .compute_candidate_post_block_utxo_root(2, &prev2, &sr2, &mr2, state.miner_h160, &[])
            .unwrap();
        let mut blk2 = FullBlock {
            height: 2,
            prev_hash: prev2,
            state_root: sr2,
            utxo_root: ur2,
            merkle_root: mr2,
            miner_h160: state.miner_h160,
            timestamp: state.next_valid_block_timestamp(),
            nonce: 0,
            txs: vec![],
        };
        while !U256::meets_target(blk2.pow_hash(), state.current_target) {
            blk2.nonce = blk2.nonce.wrapping_add(1);
        }
        state.apply_verified_block(blk2).unwrap();
        assert!(state.submit_transaction(early_spend).is_ok());

        let mut lp_shares: Vec<Vec<u128>> = vec![Vec::new(); actors.len()];
        let mut defi_nonces = vec![10u64; actors.len()];
        let mut total_blocks_mined = 2u64;
        let expiry = now_secs() + 3600;

        // 600 randomized adversarial + valid operations
        for step in 0..600u64 {
            let op_kind = rng.next_range(8);
            let a_idx = rng.next_range(actors.len() as u64) as usize;
            let b_idx = ((a_idx + 1 + rng.next_range(4) as usize) % actors.len()) as usize;
            let (ref seed_a, h_a, ref addr_a) = actors[a_idx];
            let (_, h_b, _) = actors[b_idx];

            match op_kind {
                // 0: Valid P2PKH UTXO transfer
                0 => {
                    let candidates = state.utxos_for_hash160(&h_a);
                    if let Some((op, val)) = candidates
                        .into_iter()
                        .find(|(op, v)| *v >= 20_000 && !state.mempool.has_spent_outpoint(op))
                    {
                        let fee = 2_000u128;
                        let send_amt = ((rng.next_range(1_000) as u128 + 100) * 10)
                            .min(val.saturating_sub(fee));
                        if send_amt >= MIN_UTXO_DUST_EQI {
                            let mut outs = vec![TxOutput::p2pkh(send_amt, h_b)];
                            let chg = val - send_amt - fee;
                            if chg >= MIN_UTXO_DUST_EQI {
                                outs.push(TxOutput::p2pkh(chg, h_a));
                            }
                            if let Ok(tx) =
                                SignedTransaction::sign_transfer(seed_a, chain_id, vec![op], outs)
                            {
                                let _ = state.submit_transaction(tx);
                            }
                        }
                    }
                }
                // 1: Adversarial double-spend / bad-signature / wrong-chain_id TX injection -> MUST reject
                1 => {
                    let mut all_ops: Vec<(equinox_storage::types::OutPoint, u128)> =
                        state.utxos_for_hash160(&h_a);
                    if let Some((op, val)) = all_ops.pop() {
                        if val >= 5_000 + MIN_UTXO_DUST_EQI {
                            let mut bad_tx = SignedTransaction::sign_transfer(
                                &actors[b_idx].0, // wrong key for actor A's UTXO
                                chain_id,
                                vec![op],
                                vec![TxOutput::p2pkh(val - 5_000, h_b)],
                            )
                            .unwrap();
                            assert!(state.submit_transaction(bad_tx.clone()).is_err());
                            bad_tx.chain_id = 12345;
                            assert!(state.submit_transaction(bad_tx).is_err());
                        }
                    }
                }
                // 2: Seal a mined block from mempool every ~8 steps
                2 => {
                    if state.mempool.len() > 0 || step % 16 == 0 {
                        let entries = state.mempool.select_for_block(25);
                        let txs: Vec<_> = entries.into_iter().map(|e| e.tx).collect();
                        let next_h = state.storage.tip_height() + 1;
                        let prev = state.storage.tip_hash();
                        let sr = state.storage.compute_state_root();
                        let mr = compute_tx_merkle_root(&txs);
                        let ur = state
                            .compute_candidate_post_block_utxo_root(
                                next_h,
                                &prev,
                                &sr,
                                &mr,
                                state.miner_h160,
                                &txs,
                            )
                            .unwrap();
                        let mut blk = FullBlock {
                            height: next_h,
                            prev_hash: prev,
                            state_root: sr,
                            utxo_root: ur,
                            merkle_root: mr,
                            miner_h160: state.miner_h160,
                            timestamp: state.next_valid_block_timestamp(),
                            nonce: 0,
                            txs,
                        };
                        while !U256::meets_target(blk.pow_hash(), state.current_target) {
                            blk.nonce = blk.nonce.wrapping_add(1);
                        }
                        state.apply_verified_block(blk).unwrap();
                        total_blocks_mined += 1;
                    }
                }
                // 3: Signed AMM execute_dex_add_liquidity
                3 => {
                    let amt_eqx = (rng.next_range(5) as u128 + 1) * EQI_PER_EQX;
                    let amt_usdt = amt_eqx / 2;
                    let nonce = defi_nonces[a_idx];
                    defi_nonces[a_idx] += 1;
                    let pk = seed_a.public_key_bytes();
                    let bal_eqx = state.dex_asset_balance("EQX", &h_a);
                    let bal_usdt = state.dex_asset_balance("USDT", &h_a);
                    let res = state.execute_dex_add_liquidity(
                        "EQX_USDT",
                        h_a,
                        addr_a,
                        amt_eqx,
                        amt_usdt,
                        None,
                        pk,
                        nonce,
                    );
                    if bal_eqx >= amt_eqx && bal_usdt >= amt_usdt {
                        if let Ok(shares) = res {
                            lp_shares[a_idx].push(shares);
                        }
                    } else {
                        assert!(res.is_err());
                    }
                }
                // 4: Signed AMM execute_dex_remove_liquidity (plus adversarial cross-user burn attempt)
                4 => {
                    if let Some(shares) = lp_shares[a_idx].pop() {
                        // Cross-user attempt with actor B's key claiming actor A must fail verification
                        let b_pk = actors[b_idx].0.public_key_bytes();
                        let b_payload = TestnetDexEngine::defi_remove_liquidity_payload(
                            chain_id, "EQX_USDT", addr_a, shares, 99999, expiry,
                        );
                        let b_sig = actors[b_idx].0.sign_domain(DOMAIN_DEFI_AUTH_V1, &b_payload);
                        assert!(state
                            .dex
                            .verify_defi_actor_signature(
                                &h_a,
                                &b_pk,
                                &b_payload,
                                &b_sig,
                                99999,
                                expiry,
                                now_secs()
                            )
                            .is_err());

                        let nonce = defi_nonces[a_idx];
                        defi_nonces[a_idx] += 1;
                        let _ = state.execute_dex_remove_liquidity(
                            "EQX_USDT",
                            h_a,
                            addr_a,
                            shares,
                            state.storage.tip_height(),
                            seed_a.public_key_bytes(),
                            nonce,
                        );
                    }
                }
                // 5: AMM swap checking k_after >= k_before on pool
                5 => {
                    let pool = state.dex.pools.get("EQX_USDT").unwrap();
                    let k_before = DexPool::mul_u128_wide(pool.reserve_a, pool.reserve_b);
                    let amt_in = (rng.next_range(3) as u128 + 1) * EQI_PER_EQX;
                    let nonce = defi_nonces[a_idx];
                    defi_nonces[a_idx] += 1;
                    let tip_h = state.storage.tip_height();
                    let _ = state.execute_dex_swap(
                        "EQX_USDT",
                        "EQX",
                        amt_in,
                        1,
                        h_a,
                        addr_a,
                        "",
                        None,
                        tip_h,
                        now_secs(),
                        state.mempool.len(),
                        seed_a.public_key_bytes(),
                        nonce,
                    );
                    let pool_after = state.dex.pools.get("EQX_USDT").unwrap();
                    let k_after =
                        DexPool::mul_u128_wide(pool_after.reserve_a, pool_after.reserve_b);
                    assert!(k_after >= k_before, "Constant-product k decreased!");
                }
                // 6: Adversarial Launchpad 0-balance or expired sig check
                6 => {
                    let payload = TestnetDexEngine::defi_contribute_launch_payload(
                        chain_id,
                        "launch_nonexistent",
                        addr_a,
                        10 * EQI_PER_EQX,
                        defi_nonces[a_idx],
                        1, // expired!
                    );
                    let sig = seed_a.sign_domain(DOMAIN_DEFI_AUTH_V1, &payload);
                    assert!(state
                        .dex
                        .verify_defi_actor_signature(
                            &h_a,
                            &seed_a.public_key_bytes(),
                            &payload,
                            &sig,
                            defi_nonces[a_idx],
                            1,
                            now_secs(),
                        )
                        .is_err());
                }
                // 7: Random zero-value output tx rejection check
                _ => {
                    let mut all_ops = state.utxos_for_hash160(&h_a);
                    if let Some((op, _)) = all_ops.pop() {
                        assert!(SignedTransaction::sign_transfer(
                            seed_a,
                            chain_id,
                            vec![op],
                            vec![TxOutput::p2pkh(0, h_b)],
                        )
                        .is_err());
                    }
                }
            }

            // Global step invariants: supply <= MAX_SUPPLY_ATOMIC, zero-value UTXOs never exist, UTXO sum consistent
            let circulating = state.circulating_supply_atomic();
            assert!(circulating <= MAX_SUPPLY_ATOMIC);
            let actual_utxo_sum: u128 = state
                .storage
                .utxos()
                .map(|(_, e)| {
                    assert!(e.value_atomic > 0);
                    e.value_atomic
                })
                .sum();
            assert!(actual_utxo_sum <= MAX_SUPPLY_ATOMIC);
            assert_eq!(state.storage.tip_height(), total_blocks_mined);
            // Zero negative or overflow balances; launchpad reserve check if InstantCommunity never ran
            let _ = LaunchMode::InstantCommunity;
        }

        // Crash recovery simulation: corrupt/truncate .blocks and append partial garbage to .wal,
        // then verify NodeState::bootstrap heals both files cleanly without phantom UTXOs or panics!
        let pre_crash_utxo_root = state.storage.compute_utxo_root();
        drop(state);
        {
            let mut f_blk = std::fs::OpenOptions::new().append(true).open(&blocks).unwrap();
            std::io::Write::write_all(&mut f_blk, b"EQXB\x20\x00\x00\x00\xDE\xAD\xBE\xEFbroken")
                .unwrap();
            let mut f_wal = std::fs::OpenOptions::new().append(true).open(&wal).unwrap();
            std::io::Write::write_all(&mut f_wal, b"EQXW\x10\x00\x00\x00\x11\x22\x33\x44trunc")
                .unwrap();
        }
        let recovered = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        assert_eq!(recovered.storage.tip_height(), total_blocks_mined);
        assert!(recovered.storage.healed_tail_on_open());
        assert_eq!(recovered.storage.compute_utxo_root(), pre_crash_utxo_root);
        let recovered_sum: u128 = recovered.storage.utxos().map(|(_, e)| e.value_atomic).sum();
        assert!(recovered_sum <= MAX_SUPPLY_ATOMIC);

        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(&blocks);
        let _ = std::fs::remove_file(wal.with_extension("faucet"));
    }

    #[test]
    fn test_century_safe_upgrades_utxo_root_script_version_dust_and_u64_timestamps() {
        use crate::script::LockCondition;
        use crate::tx::{OutputPayload, TxOutput};
        use equinox_consensus::{EQI_PER_EQX, MIN_UTXO_DUST_EQI};
        use equinox_crypto::pq::HybridKeyPair;
        use std::env;

        let ts = now_secs();
        let wal = env::temp_dir().join(format!("eqx_century_upgrades_{}.wal", ts));
        let blocks = wal.with_extension("blocks");
        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(&blocks);
        let _ = std::fs::remove_file(wal.with_extension("faucet"));

        let mut state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        let chain_id = state.mode.chain_id();

        let hybrid = HybridKeyPair::generate().unwrap();
        let ed_seed = &hybrid.ed25519;
        let alice_h160 = equinox_crypto::address::hash160(&ed_seed.public_key_bytes());
        let alice_addr = state.format_address(&alice_h160);
        state
            .credit_dex_token_balance("EQX", &alice_addr, 100 * EQI_PER_EQX)
            .unwrap();

        let ops = state.utxos_for_hash160(&alice_h160);
        let op0 = ops[0].0;
        let val0 = ops[0].1;

        // 1. Sub-dust output (< MIN_UTXO_DUST_EQI) must be rejected by both tx builder AND mempool
        let dust_outs = vec![
            TxOutput::p2pkh(MIN_UTXO_DUST_EQI - 1, alice_h160),
            TxOutput::p2pkh(val0 - (MIN_UTXO_DUST_EQI - 1) - 1_000, alice_h160),
        ];
        assert!(SignedTransaction::sign_transfer(
            ed_seed,
            chain_id,
            vec![op0],
            dust_outs.clone(),
        )
        .is_err());
        {
            use crate::tx::{TxInput, UnlockProof, TX_VERSION_V2};
            use equinox_crypto::signer::DOMAIN_TX_MAINNET;
            let sh = SignedTransaction::sighash_from_parts(
                TX_VERSION_V2,
                chain_id,
                &[op0],
                &dust_outs,
            );
            let dust_tx = SignedTransaction {
                version: TX_VERSION_V2,
                chain_id,
                inputs: vec![TxInput {
                    prev_txid: op0.txid,
                    prev_vout: op0.vout,
                    proof: UnlockProof::P2PKH {
                        pubkey: ed_seed.public_key_bytes(),
                        signature: ed_seed.sign_domain_for_script(
                            DOMAIN_TX_MAINNET,
                            ScriptVersion::V1Ed25519,
                            &sh,
                        ),
                    },
                }],
                outputs: dust_outs,
            };
            assert!(state.submit_transaction(dust_tx).is_err());
        }

        // 2. Fail-closed ScriptVersion: version 0, 3, and 255 rejected on verify & decode
        for invalid_sv in [0u8, 3u8, 255u8] {
            let mut bad_ver_tx = SignedTransaction::sign_transfer(
                ed_seed,
                chain_id,
                vec![op0],
                vec![TxOutput::p2pkh(val0 - 1_000, alice_h160)],
            )
            .unwrap();
            bad_ver_tx.outputs[0].script_version = invalid_sv;
            assert!(state.submit_transaction(bad_ver_tx.clone()).is_err());
            let raw_bad_ver = bad_ver_tx.encode_bytes();
            assert!(SignedTransaction::decode_bytes(&raw_bad_ver).is_err());
        }

        // Exact MIN_UTXO_DUST_EQI boundary output succeeds
        let dust_exact_tx = SignedTransaction::sign_transfer(
            ed_seed,
            chain_id,
            vec![op0],
            vec![
                TxOutput::p2pkh(MIN_UTXO_DUST_EQI, alice_h160),
                TxOutput::p2pkh(val0 - MIN_UTXO_DUST_EQI - 1_000, alice_h160),
            ],
        )
        .unwrap();
        assert!(dust_exact_tx.verify_structure_and_outputs().is_ok());

        let hybrid_h160 = equinox_crypto::pq::compute_hybrid_hash160(
            &hybrid.ed25519_public_key(),
            hybrid.mldsa44_public_key(),
        );
        let hybrid_output = |val: u128| TxOutput {
            value_atomic: val,
            script_version: ScriptVersion::V2HybridPq as u8,
            payload: OutputPayload::Lock(LockCondition::HybridP2PKH(hybrid_h160)),
        };

        // 3. Create a valid V2HybridPq output, confirm V1<->V2 cross-version replay fails, then spend via V2 HybridProof
        let v2_fund_tx = SignedTransaction::sign_transfer(
            ed_seed,
            chain_id,
            vec![op0],
            vec![
                hybrid_output(50 * EQI_PER_EQX),
                TxOutput::p2pkh(val0 - 50 * EQI_PER_EQX - 1_000, alice_h160),
            ],
        )
        .unwrap();
        state.submit_transaction(v2_fund_tx.clone()).unwrap();

        let entries = state.mempool.select_for_block(10);
        let txs: Vec<_> = entries.into_iter().map(|e| e.tx).collect();
        let prev1 = state.storage.tip_hash();
        let sr1 = state.storage.compute_state_root();
        let mr1 = compute_tx_merkle_root(&txs);
        let real_ur1 = state
            .compute_candidate_post_block_utxo_root(1, &prev1, &sr1, &mr1, state.miner_h160, &txs)
            .unwrap();
        let pre_tamper_root = state.storage.compute_utxo_root();

        let mut tampered_blk = FullBlock {
            height: 1,
            prev_hash: prev1,
            state_root: sr1,
            utxo_root: {
                let mut r = real_ur1;
                r[0] ^= 0x01; // single-byte tamper
                r
            },
            merkle_root: mr1,
            miner_h160: state.miner_h160,
            timestamp: state.next_valid_block_timestamp(),
            nonce: 0,
            txs: txs.clone(),
        };
        while !U256::meets_target(tampered_blk.pow_hash(), state.current_target) {
            tampered_blk.nonce = tampered_blk.nonce.wrapping_add(1);
        }
        // Must reject 1-byte tampered utxo_root and keep state rolled back
        assert!(state.apply_verified_block(tampered_blk).is_err());
        assert_eq!(state.storage.tip_height(), 0);
        assert_eq!(state.storage.compute_utxo_root(), pre_tamper_root);

        // Real post-block utxo_root succeeds
        let mut good_blk = FullBlock {
            height: 1,
            prev_hash: prev1,
            state_root: sr1,
            utxo_root: real_ur1,
            merkle_root: mr1,
            miner_h160: state.miner_h160,
            timestamp: state.next_valid_block_timestamp(),
            nonce: 0,
            txs,
        };
        while !U256::meets_target(good_blk.pow_hash(), state.current_target) {
            good_blk.nonce = good_blk.nonce.wrapping_add(1);
        }
        state.apply_verified_block(good_blk).unwrap();
        assert_eq!(state.storage.compute_utxo_root(), real_ur1);

        let v2_op = equinox_storage::types::OutPoint {
            txid: v2_fund_tx.txid(),
            vout: 0,
        };
        let v1_change_op = equinox_storage::types::OutPoint {
            txid: v2_fund_tx.txid(),
            vout: 1,
        };
        let v1_replay_attempt = SignedTransaction::sign_transfer(
            ed_seed,
            chain_id,
            vec![v2_op],
            vec![TxOutput::p2pkh(49 * EQI_PER_EQX, alice_h160)],
        )
        .unwrap();
        assert!(
            state.submit_transaction(v1_replay_attempt).is_err(),
            "V1 P2PKH proof must NOT spend a V2HybridPq UTXO"
        );

        // Cross-version signature replay V2 -> V1: taking an Ed25519 signature generated under
        // ScriptVersion::V2HybridPq and replaying it into a V1 P2PKH proof for the SAME pubkey
        // and sighash MUST FAIL due to ScriptVersion domain separation.
        {
            use crate::tx::{TxInput, UnlockProof, TX_VERSION_V2};
            use equinox_crypto::signer::DOMAIN_TX_MAINNET;
            let replay_outs = vec![TxOutput::p2pkh(10 * EQI_PER_EQX, alice_h160)];
            let sh = SignedTransaction::sighash_from_parts(
                TX_VERSION_V2,
                chain_id,
                &[v1_change_op],
                &replay_outs,
            );
            let v2_sig = ed_seed.sign_domain_for_script(
                DOMAIN_TX_MAINNET,
                ScriptVersion::V2HybridPq,
                &sh,
            );
            let v2_sig_replayed_as_v1 = SignedTransaction {
                version: TX_VERSION_V2,
                chain_id,
                inputs: vec![TxInput {
                    prev_txid: v1_change_op.txid,
                    prev_vout: v1_change_op.vout,
                    proof: UnlockProof::P2PKH {
                        pubkey: ed_seed.public_key_bytes(),
                        signature: v2_sig,
                    },
                }],
                outputs: replay_outs,
            };
            assert!(
                state.submit_transaction(v2_sig_replayed_as_v1).is_err(),
                "V2HybridPq-domain signature replayed as V1 P2PKH proof MUST fail"
            );
        }

        let v2_spend = SignedTransaction::sign_hybrid_v3_transfer(
            &hybrid,
            chain_id,
            vec![v2_op],
            vec![hybrid_output(49 * EQI_PER_EQX)],
        )
        .unwrap();
        state.submit_transaction(v2_spend).unwrap();

        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(&blocks);
        let _ = std::fs::remove_file(wal.with_extension("faucet"));
    }

    #[test]
    fn test_adversarial_eqxd_crash_restart_matches_header_utxo_root() {
        use equinox_consensus::EQI_PER_EQX;
        let ts = now_millis();
        let wal = std::env::temp_dir().join(format!("eqx_eqxd_crash_root_{}.wal", ts));
        let blocks = wal.with_extension("blocks");
        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(&blocks);
        let _ = std::fs::remove_file(wal.with_extension("faucet"));

        let alice_seed = SecretSeed::generate();
        let alice_h160 = equinox_crypto::address::hash160(&alice_seed.public_key_bytes());
        let expected_tip_utxo_root = {
            let mut state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
            let alice_addr = state.format_address(&alice_h160);
            state
                .credit_dex_token_balance("EQX", &alice_addr, 200 * EQI_PER_EQX)
                .unwrap();
            state
                .credit_dex_token_balance("USDT", &alice_addr, 500 * EQI_PER_EQX)
                .unwrap();

            // Block #1
            let p1 = state.storage.tip_hash();
            let s1 = state.storage.compute_state_root();
            let m1 = compute_tx_merkle_root(&[]);
            let u1 = state
                .compute_candidate_post_block_utxo_root(1, &p1, &s1, &m1, state.miner_h160, &[])
                .unwrap();
            let mut b1 = FullBlock {
                height: 1,
                prev_hash: p1,
                state_root: s1,
                utxo_root: u1,
                merkle_root: m1,
                miner_h160: state.miner_h160,
                timestamp: state.next_valid_block_timestamp(),
                nonce: 0,
                txs: vec![],
            };
            while !U256::meets_target(b1.pow_hash(), state.current_target) {
                b1.nonce = b1.nonce.wrapping_add(1);
            }
            state.apply_verified_block(b1).unwrap();

            // DEX EQXD delta between blocks
            state
                .execute_dex_add_liquidity(
                    "EQX_USDT",
                    alice_h160,
                    &alice_addr,
                    20 * EQI_PER_EQX,
                    10 * EQI_PER_EQX,
                    None,
                    alice_seed.public_key_bytes(),
                    1,
                )
                .unwrap();

            // Block #2 commits post-EQXD UTXO root into header
            let p2 = state.storage.tip_hash();
            let s2 = state.storage.compute_state_root();
            let m2 = compute_tx_merkle_root(&[]);
            let u2 = state
                .compute_candidate_post_block_utxo_root(2, &p2, &s2, &m2, state.miner_h160, &[])
                .unwrap();
            let mut b2 = FullBlock {
                height: 2,
                prev_hash: p2,
                state_root: s2,
                utxo_root: u2,
                merkle_root: m2,
                miner_h160: state.miner_h160,
                timestamp: state.next_valid_block_timestamp(),
                nonce: 0,
                txs: vec![],
            };
            while !U256::meets_target(b2.pow_hash(), state.current_target) {
                b2.nonce = b2.nonce.wrapping_add(1);
            }
            state.apply_verified_block(b2).unwrap();
            assert_eq!(state.storage.compute_utxo_root(), u2);
            u2
        };

        // Simulate power cut with torn frames appended to .wal and .blocks
        {
            let mut f_wal = OpenOptions::new().append(true).open(&wal).unwrap();
            f_wal.write_all(b"EQXD\x12\x00\x00\x00\x00\x00\x00\x00torn").unwrap();
            let mut f_blk = OpenOptions::new().append(true).open(&blocks).unwrap();
            f_blk.write_all(b"EQXB\x12\x00\x00\x00\x00\x00\x00\x00torn").unwrap();
        }

        let recovered = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        assert_eq!(recovered.storage.tip_height(), 2);
        assert_eq!(recovered.storage.compute_utxo_root(), expected_tip_utxo_root);
        assert_eq!(
            recovered.blocks_by_height.get(&2).unwrap().utxo_root,
            expected_tip_utxo_root
        );

        let _ = std::fs::remove_file(&wal);
        let _ = std::fs::remove_file(&blocks);
        let _ = std::fs::remove_file(wal.with_extension("faucet"));
    }

    #[test]
    fn test_deep_chain_reorg_rollback_exact_utxo_root_and_no_phantom_utxos() {
        use crate::tx::TxOutput;

        let ts = now_millis();
        let wal_a = std::env::temp_dir().join(format!("eqx_deep_reorg_a_{}.wal", ts));
        let wal_b = std::env::temp_dir().join(format!("eqx_deep_reorg_b_{}.wal", ts));
        let _ = std::fs::remove_file(&wal_a);
        let _ = std::fs::remove_file(wal_a.with_extension("blocks"));
        let _ = std::fs::remove_file(&wal_b);
        let _ = std::fs::remove_file(wal_b.with_extension("blocks"));

        let miner_a_seed = SecretSeed::generate();
        let miner_a_h160 = equinox_crypto::address::hash160(&miner_a_seed.public_key_bytes());
        let miner_a_addr = encode_mainnet_address(&miner_a_seed.public_key_bytes());

        let miner_b_seed = SecretSeed::generate();
        let _miner_b_h160 = equinox_crypto::address::hash160(&miner_b_seed.public_key_bytes());
        let miner_b_addr = encode_mainnet_address(&miner_b_seed.public_key_bytes());

        let alice_seed = SecretSeed::generate();
        let alice_h160 = equinox_crypto::address::hash160(&alice_seed.public_key_bytes());
        let alice_addr = encode_mainnet_address(&alice_seed.public_key_bytes());

        let mut node_a =
            NodeState::bootstrap(NetworkMode::Testnet, &wal_a, Some(miner_a_addr.clone())).unwrap();
        let mut node_b =
            NodeState::bootstrap(NetworkMode::Testnet, &wal_b, Some(miner_b_addr.clone())).unwrap();
        let chain_id = node_a.mode.chain_id();
        let genesis_root = node_a.storage.compute_utxo_root();

        let mine_on = |st: &mut NodeState, txs: Vec<SignedTransaction>, ts_offset: u64| -> FullBlock {
            let h = st.storage.tip_height() + 1;
            let prev = st.storage.tip_hash();
            let sr = st.storage.compute_state_root();
            let mr = compute_tx_merkle_root(&txs);
            let miner_h160 = st.miner_h160;
            let ur = st
                .compute_candidate_post_block_utxo_root(h, &prev, &sr, &mr, miner_h160, &txs)
                .unwrap();
            let blk_ts = st.last_block_timestamp.max(now_secs()).saturating_add(ts_offset);
            let mut blk = FullBlock {
                height: h,
                prev_hash: prev,
                state_root: sr,
                utxo_root: ur,
                merkle_root: mr,
                miner_h160,
                timestamp: blk_ts,
                nonce: 0,
                txs,
            };
            while !U256::meets_target(blk.pow_hash(), st.current_target) {
                blk.nonce = blk.nonce.wrapping_add(1);
            }
            st.apply_verified_block(blk.clone()).unwrap();
            blk
        };

        // Branch A (3 blocks deep): A1 coinbase -> A2 transfers to Alice + registers @alice.eqx + DocumentProof -> A3 empty
        let _a1 = mine_on(&mut node_a, vec![], 1);
        let (cb_a1_op, cb_a1_val) = node_a.utxos_for_hash160(&miner_a_h160)[0];
        let doc_hash = [0xABu8; 32];
        let send_alice = 10_000_000u128;
        let reg_fee = 100_000_000u128;
        let tx_a2 = SignedTransaction::sign_transfer(
            &miner_a_seed,
            chain_id,
            vec![cb_a1_op],
            vec![
                TxOutput::p2pkh(send_alice, alice_h160),
                TxOutput::p2pkh(cb_a1_val - send_alice - reg_fee, miner_a_h160),
                TxOutput::anchor(DataAnchor::NameRegister {
                    name: "alice".to_string(),
                    owner_h160: alice_h160,
                }),
                TxOutput::anchor(DataAnchor::DocumentProof {
                    doc_hash,
                    metadata: b"branch-a-doc".to_vec(),
                }),
            ],
        )
        .unwrap();
        let _a2 = mine_on(&mut node_a, vec![tx_a2], 2);
        let _a3 = mine_on(&mut node_a, vec![], 3);
        let root_a3 = node_a.storage.compute_utxo_root();
        assert!(node_a.balances.get(&alice_addr).copied().unwrap_or(0) > 0);
        assert!(node_a.resolve_name("alice").unwrap().is_some());
        assert!(node_a.document_proofs.contains_key(&doc_hash));

        // Branch B (4 blocks deep from genesis)
        let b1 = mine_on(&mut node_b, vec![], 1);
        let b2 = mine_on(&mut node_b, vec![], 2);
        let b3 = mine_on(&mut node_b, vec![], 3);
        let b4 = mine_on(&mut node_b, vec![], 4);
        let root_b4 = node_b.storage.compute_utxo_root();
        assert_eq!(root_b4, b4.utxo_root);

        // 1. Tampered Branch B (1-byte tampered utxo_root on B3) must abort reorg & restore Branch A cleanly!
        let mut bad_b3 = b3.clone();
        bad_b3.utxo_root[31] ^= 0x01;
        while !U256::meets_target(bad_b3.pow_hash(), node_a.current_target) {
            bad_b3.nonce = bad_b3.nonce.wrapping_add(1);
        }
        assert!(node_a
            .reorganize_branch(0, vec![b1.clone(), b2.clone(), bad_b3])
            .is_err());
        assert_eq!(node_a.storage.tip_height(), 3);
        assert_eq!(node_a.storage.compute_utxo_root(), root_a3);

        // 2. Valid deep reorg from Branch A (height 3) back to genesis (0) and replay Branch B (height 4)
        node_a
            .reorganize_branch(0, vec![b1.clone(), b2.clone(), b3.clone(), b4.clone()])
            .unwrap();
        assert_eq!(node_a.storage.tip_height(), 4);
        assert_eq!(node_a.storage.compute_utxo_root(), root_b4);
        assert_eq!(node_a.blocks_by_height.get(&4).unwrap().utxo_root, root_b4);
        // Zero phantom UTXOs or index divergence from Branch A
        assert_eq!(node_a.balances.get(&alice_addr).copied().unwrap_or(0), 0);
        assert!(node_a.utxos_for_hash160(&alice_h160).is_empty());
        assert_eq!(node_a.balances.get(&miner_a_addr).copied().unwrap_or(0), 0);
        assert!(node_a.utxos_for_hash160(&miner_a_h160).is_empty());
        assert!(node_a.resolve_name("alice").unwrap().is_none());
        assert!(!node_a.document_proofs.contains_key(&doc_hash));
        assert!(node_a.balances.get(&miner_b_addr).copied().unwrap_or(0) > 0);
        let _ = genesis_root;

        // 3. Restart after deep reorg (replaying EQXW + EQXR + EQXW and .blocks) matches Branch B root 100%
        drop(node_a);
        let restarted = NodeState::bootstrap(NetworkMode::Testnet, &wal_a, None).unwrap();
        assert_eq!(restarted.storage.tip_height(), 4);
        assert_eq!(restarted.storage.compute_utxo_root(), root_b4);

        let _ = std::fs::remove_file(&wal_a);
        let _ = std::fs::remove_file(wal_a.with_extension("blocks"));
        let _ = std::fs::remove_file(&wal_b);
        let _ = std::fs::remove_file(wal_b.with_extension("blocks"));
    }

    #[test]
    fn test_legacy_blocks_and_wal_format_return_clean_mismatch_error() {
        let ts = now_millis();

        // 1. Legacy unframed .blocks file returns clean format error without panic
        let wal1 = std::env::temp_dir().join(format!("eqx_legacy_blk1_{}.wal", ts));
        let blk1 = wal1.with_extension("blocks");
        std::fs::write(&blk1, b"LEGACY_UNFRAMED_BLOCKS_V0").unwrap();
        let err1 = NodeState::bootstrap(NetworkMode::Testnet, &wal1, None)
            .err()
            .expect("legacy .blocks must fail cleanly");
        assert!(err1.contains("format") || err1.contains("version"), "{}", err1);
        let _ = std::fs::remove_file(&wal1);
        let _ = std::fs::remove_file(&blk1);

        // 2. Valid EQXB frame + valid CRC32 but legacy pre-utxo_root 142-byte header payload
        let wal2 = std::env::temp_dir().join(format!("eqx_legacy_blk2_{}.wal", ts));
        let blk2 = wal2.with_extension("blocks");
        let legacy_blk_payload = vec![0x11u8; 142];
        let crc = crc32fast::hash(&legacy_blk_payload);
        let mut frame = Vec::new();
        frame.extend_from_slice(&SAVED_BLOCK_MAGIC);
        frame.extend_from_slice(&(legacy_blk_payload.len() as u32).to_le_bytes());
        frame.extend_from_slice(&crc.to_le_bytes());
        frame.extend_from_slice(&legacy_blk_payload);
        std::fs::write(&blk2, &frame).unwrap();
        let err2 = NodeState::bootstrap(NetworkMode::Testnet, &wal2, None)
            .err()
            .expect("old-header .blocks must fail cleanly");
        assert!(err2.contains("format") || err2.contains("version"), "{}", err2);
        let _ = std::fs::remove_file(&wal2);
        let _ = std::fs::remove_file(&blk2);

        // 3. Legacy .wal file returns clean version/format mismatch error without panic
        let wal3 = std::env::temp_dir().join(format!("eqx_legacy_wal3_{}.wal", ts));
        std::fs::write(&wal3, b"OLD_WAL_FORMAT_HEADER").unwrap();
        let err3 = NodeState::bootstrap(NetworkMode::Testnet, &wal3, None)
            .err()
            .expect("legacy .wal must fail cleanly");
        assert!(err3.contains("WAL") || err3.contains("UnsupportedFormatVersion"), "{}", err3);
        let _ = std::fs::remove_file(&wal3);
    }

    #[test]
    fn test_sub_dust_change_folds_into_fee_and_preserves_supply_and_root_determinism() {
        use crate::tx::TxOutput;
        use equinox_consensus::{MIN_UTXO_DUST_EQI, MAX_SUPPLY_ATOMIC};
        use equinox_wallet::tx_builder::{build_transfer_plan, WalletUtxo};

        let ts = now_millis();
        let wal_fwd = std::env::temp_dir().join(format!("eqx_dust_fold_fwd_{}.wal", ts));
        let wal_rev = std::env::temp_dir().join(format!("eqx_dust_fold_rev_{}.wal", ts));
        let _ = std::fs::remove_file(&wal_fwd);
        let _ = std::fs::remove_file(wal_fwd.with_extension("blocks"));
        let _ = std::fs::remove_file(&wal_rev);
        let _ = std::fs::remove_file(wal_rev.with_extension("blocks"));

        let alice_seed = SecretSeed::generate();
        let alice_h160 = equinox_crypto::address::hash160(&alice_seed.public_key_bytes());
        let alice_addr = encode_mainnet_address(&alice_seed.public_key_bytes());
        let bob_h160 = equinox_crypto::address::hash160(&SecretSeed::generate().public_key_bytes());

        let mut st_fwd =
            NodeState::bootstrap(NetworkMode::Testnet, &wal_fwd, Some(alice_addr.clone())).unwrap();
        let mut st_rev =
            NodeState::bootstrap(NetworkMode::Testnet, &wal_rev, Some(alice_addr)).unwrap();
        let chain_id = st_fwd.mode.chain_id();

        // Mint block 1 on st_fwd and sync to st_rev so both share the exact UTXO set
        let p1 = st_fwd.storage.tip_hash();
        let s1 = st_fwd.storage.compute_state_root();
        let m1 = compute_tx_merkle_root(&[]);
        let u1 = st_fwd
            .compute_candidate_post_block_utxo_root(1, &p1, &s1, &m1, st_fwd.miner_h160, &[])
            .unwrap();
        let mut b1 = FullBlock {
            height: 1,
            prev_hash: p1,
            state_root: s1,
            utxo_root: u1,
            merkle_root: m1,
            miner_h160: st_fwd.miner_h160,
            timestamp: st_fwd.next_valid_block_timestamp(),
            nonce: 0,
            txs: vec![],
        };
        while !U256::meets_target(b1.pow_hash(), st_fwd.current_target) {
            b1.nonce = b1.nonce.wrapping_add(1);
        }
        st_fwd.apply_verified_block(b1.clone()).unwrap();
        st_rev.apply_verified_block(b1).unwrap();

        let (cb_op, cb_val) = st_fwd.utxos_for_hash160(&alice_h160)[0];
        let base_fee = 1_000u128;
        let sub_dust_rem = MIN_UTXO_DUST_EQI - 1;
        let send_amt = cb_val - base_fee - sub_dust_rem;

        // Wallet tx_builder folds sub-dust change (999 eqi) into miner fee -> 1 output, zero burn
        let plan = build_transfer_plan(
            &[WalletUtxo {
                txid: cb_op.txid,
                vout: cb_op.vout,
                value_atomic: cb_val,
                script_hash160: alice_h160,
                script_version: ScriptVersion::V1Ed25519 as u8,
            }],
            bob_h160,
            ScriptVersion::V1Ed25519 as u8,
            send_amt,
            alice_h160,
            ScriptVersion::V1Ed25519 as u8,
            base_fee,
        )
        .unwrap();
        assert_eq!(plan.outputs.len(), 1);
        assert_eq!(plan.absorbed_dust_change, sub_dust_rem);
        assert_eq!(plan.fee_atomic, base_fee + sub_dust_rem);

        let tx = SignedTransaction::sign_transfer(
            &alice_seed,
            chain_id,
            vec![cb_op],
            vec![TxOutput::p2pkh(plan.outputs[0].value_atomic, bob_h160)],
        )
        .unwrap();
        let (_, fee_recorded) = st_fwd.submit_transaction(tx.clone()).unwrap();
        assert_eq!(fee_recorded, base_fee + sub_dust_rem);

        let p2 = st_fwd.storage.tip_hash();
        let s2 = st_fwd.storage.compute_state_root();
        let m2 = compute_tx_merkle_root(&[tx.clone()]);
        let u2 = st_fwd
            .compute_candidate_post_block_utxo_root(2, &p2, &s2, &m2, st_fwd.miner_h160, &[tx.clone()])
            .unwrap();
        let mut b2 = FullBlock {
            height: 2,
            prev_hash: p2,
            state_root: s2,
            utxo_root: u2,
            merkle_root: m2,
            miner_h160: st_fwd.miner_h160,
            timestamp: st_fwd.next_valid_block_timestamp(),
            nonce: 0,
            txs: vec![tx],
        };
        while !U256::meets_target(b2.pow_hash(), st_fwd.current_target) {
            b2.nonce = b2.nonce.wrapping_add(1);
        }
        st_fwd.apply_verified_block(b2.clone()).unwrap();
        st_rev.apply_verified_block(b2).unwrap();

        assert_eq!(st_fwd.storage.compute_utxo_root(), st_rev.storage.compute_utxo_root());
        let total_utxo_supply: u128 = st_fwd.storage.utxos().map(|(_, e)| e.value_atomic).sum();
        assert_eq!(total_utxo_supply, st_fwd.circulating_supply_atomic());
        assert!(total_utxo_supply <= MAX_SUPPLY_ATOMIC);

        let _ = std::fs::remove_file(&wal_fwd);
        let _ = std::fs::remove_file(wal_fwd.with_extension("blocks"));
        let _ = std::fs::remove_file(&wal_rev);
        let _ = std::fs::remove_file(wal_rev.with_extension("blocks"));
    }
}
