#![forbid(unsafe_code)]

use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

use equinox_consensus::{compute_utxo_root as consensus_compute_utxo_root, ScriptVersion};
use sha2::{Digest, Sha256};

use crate::cache::BoundedUtxoCache;
use crate::types::{OutPoint, RollbackBatch, UtxoEntry, WriteBatch, UTXO_RECORD_BYTES};
use crate::wal::{WalFile, WalRecord};
use crate::StorageError;

pub const SNAPSHOT_MAGIC: [u8; 4] = *b"EQXS";

pub struct UtxoStorageEngine {
    wal: WalFile,
    utxo_set: HashMap<OutPoint, UtxoEntry>,
    hot_cache: BoundedUtxoCache,
    tip_height: u64,
    tip_hash: [u8; 32],
    next_expected_height: u64,
    sync_on_commit: bool,
    healed_tail_on_open: bool,
}

impl UtxoStorageEngine {
    pub fn open(
        wal_path: impl AsRef<Path>,
        cache_capacity: usize,
        sync_on_commit: bool,
    ) -> Result<Self, StorageError> {
        Self::open_with_seed_utxos(wal_path, cache_capacity, sync_on_commit, &[])
    }

    pub fn open_with_seed_utxos(
        wal_path: impl AsRef<Path>,
        cache_capacity: usize,
        sync_on_commit: bool,
        seed_utxos: &[(OutPoint, UtxoEntry)],
    ) -> Result<Self, StorageError> {
        let (wal, recovered_records, healed) = WalFile::open(wal_path)?;
        let mut engine = Self {
            wal,
            utxo_set: HashMap::new(),
            hot_cache: BoundedUtxoCache::new(cache_capacity),
            tip_height: 0,
            tip_hash: [0u8; 32],
            next_expected_height: 0,
            sync_on_commit,
            healed_tail_on_open: healed,
        };

        // Pre-seed non-Mainnet (Testnet faucet) UTXOs prior to WAL replay so blocks
        // spending faucet UTXOs validate cleanly on crash recovery/restart.
        if !sync_on_commit {
            for (op, entry) in seed_utxos {
                engine.utxo_set.insert(*op, *entry);
                engine.hot_cache.put(*op, *entry);
            }
        }

        for record in recovered_records {
            match record {
                WalRecord::Block(batch) => {
                    engine.validate_batch_in_memory(&batch)?;
                    engine.apply_validated_in_memory(&batch);
                }
                WalRecord::DexDelta(delta) => {
                    engine.apply_dex_delta_in_memory(&delta.spends, &delta.creates)?;
                }
                WalRecord::Rollback(rb) => {
                    engine.validate_rollback_in_memory(&rb)?;
                    engine.apply_rollback_in_memory(&rb);
                }
            }
        }
        Ok(engine)
    }

    pub fn utxos(&self) -> impl Iterator<Item = (&OutPoint, &UtxoEntry)> {
        self.utxo_set.iter()
    }

    pub fn wal_path(&self) -> &Path {
        self.wal.path()
    }

    pub fn healed_tail_on_open(&self) -> bool {
        self.healed_tail_on_open
    }

    pub fn tip_height(&self) -> u64 {
        self.tip_height
    }

    pub fn tip_hash(&self) -> [u8; 32] {
        self.tip_hash
    }

    pub fn utxo_count(&self) -> usize {
        self.utxo_set.len()
    }

    pub fn cache_len(&self) -> usize {
        self.hot_cache.len()
    }

    pub fn get_utxo(&mut self, op: &OutPoint) -> Option<UtxoEntry> {
        if let Some(hit) = self.hot_cache.get(op) {
            return Some(hit);
        }
        if let Some(entry) = self.utxo_set.get(op).copied() {
            self.hot_cache.put(*op, entry);
            return Some(entry);
        }
        None
    }

    /// Inserts a non-Mainnet (Testnet faucet) UTXO directly into the UTXO ledger without advancing block height.
    pub fn insert_testnet_faucet_utxo(
        &mut self,
        op: OutPoint,
        entry: UtxoEntry,
    ) -> Result<(), StorageError> {
        if self.sync_on_commit {
            return Err(StorageError::CorruptSnapshot);
        }
        if self.utxo_set.contains_key(&op) {
            return Err(StorageError::DuplicateOutput(op));
        }
        self.utxo_set.insert(op, entry);
        self.hot_cache.put(op, entry);
        Ok(())
    }

    /// Atomically validates and applies a Testnet DeFi UTXO spend/create delta, persisting it
    /// to WAL (`EQXD` frame) so crash recovery / restarts never lose DeFi UTXO state.
    pub fn apply_testnet_dex_utxo_delta(
        &mut self,
        spends: &[OutPoint],
        creates: &[(OutPoint, UtxoEntry)],
    ) -> Result<(), StorageError> {
        if self.sync_on_commit {
            return Err(StorageError::CorruptSnapshot);
        }
        self.validate_dex_delta_in_memory(spends, creates)?;
        self.wal
            .append_dex_delta(spends, creates, self.sync_on_commit)?;
        self.commit_dex_delta_in_memory(spends, creates);
        Ok(())
    }

    fn apply_dex_delta_in_memory(
        &mut self,
        spends: &[OutPoint],
        creates: &[(OutPoint, UtxoEntry)],
    ) -> Result<(), StorageError> {
        self.validate_dex_delta_in_memory(spends, creates)?;
        self.commit_dex_delta_in_memory(spends, creates);
        Ok(())
    }

    fn validate_dex_delta_in_memory(
        &self,
        spends: &[OutPoint],
        creates: &[(OutPoint, UtxoEntry)],
    ) -> Result<(), StorageError> {
        let mut seen_spends = HashSet::with_capacity(spends.len());
        for sp in spends {
            if !seen_spends.insert(*sp) {
                return Err(StorageError::DoubleSpendInBlock(*sp));
            }
            if !self.utxo_set.contains_key(sp) {
                return Err(StorageError::MissingUtxo(*sp));
            }
        }
        let mut seen_creates = HashSet::with_capacity(creates.len());
        for (op, entry) in creates {
            if ScriptVersion::from_u8(entry.script_version).is_err() {
                return Err(StorageError::CorruptEncoding);
            }
            if !seen_creates.insert(*op) {
                return Err(StorageError::DuplicateOutput(*op));
            }
            if self.utxo_set.contains_key(op) && !seen_spends.contains(op) {
                return Err(StorageError::DuplicateOutput(*op));
            }
        }
        Ok(())
    }

    fn commit_dex_delta_in_memory(
        &mut self,
        spends: &[OutPoint],
        creates: &[(OutPoint, UtxoEntry)],
    ) {
        for sp in spends {
            self.utxo_set.remove(sp);
            self.hot_cache.remove(sp);
        }
        for (op, entry) in creates {
            self.utxo_set.insert(*op, *entry);
            self.hot_cache.put(*op, *entry);
        }
    }

    fn validate_batch_in_memory(&self, batch: &WriteBatch) -> Result<(), StorageError> {
        if batch.height != self.next_expected_height {
            return Err(StorageError::HeightMismatch {
                expected: self.next_expected_height,
                got: batch.height,
            });
        }
        let mut seen_spends = HashSet::with_capacity(batch.spends.len());
        for sp in &batch.spends {
            if !seen_spends.insert(*sp) {
                return Err(StorageError::DoubleSpendInBlock(*sp));
            }
            if !self.utxo_set.contains_key(sp) {
                return Err(StorageError::MissingUtxo(*sp));
            }
        }
        let mut seen_creates = HashSet::with_capacity(batch.creates.len());
        for (op, entry) in &batch.creates {
            if ScriptVersion::from_u8(entry.script_version).is_err() {
                return Err(StorageError::CorruptEncoding);
            }
            if !seen_creates.insert(*op) {
                return Err(StorageError::DuplicateOutput(*op));
            }
            if self.utxo_set.contains_key(op) && !seen_spends.contains(op) {
                return Err(StorageError::DuplicateOutput(*op));
            }
        }
        Ok(())
    }

    /// All-or-nothing atomic UTXO commit: validates entire block before writing WAL or mutating RAM.
    pub fn apply_block_batch(&mut self, batch: &WriteBatch) -> Result<(), StorageError> {
        self.validate_batch_in_memory(batch)?;

        // Phase 2: Durable WAL commit first
        self.wal.append_batch(batch, self.sync_on_commit)?;

        // Phase 3: Commit in-memory state + bounded LRU cache
        self.apply_validated_in_memory(batch);
        Ok(())
    }

    fn apply_validated_in_memory(&mut self, batch: &WriteBatch) {
        for sp in &batch.spends {
            self.utxo_set.remove(sp);
            self.hot_cache.remove(sp);
        }
        for (op, entry) in &batch.creates {
            self.utxo_set.insert(*op, *entry);
            self.hot_cache.put(*op, *entry);
        }
        self.tip_height = batch.height;
        self.tip_hash = batch.block_hash;
        self.next_expected_height = batch.height.saturating_add(1);
    }

    fn validate_rollback_in_memory(&self, rb: &RollbackBatch) -> Result<(), StorageError> {
        if rb.target_height >= self.tip_height && !(rb.target_height == 0 && self.tip_height == 0) {
            return Err(StorageError::HeightMismatch {
                expected: self.tip_height.saturating_sub(1),
                got: rb.target_height,
            });
        }
        let mut seen_removals = HashSet::with_capacity(rb.removals.len());
        for op in &rb.removals {
            if !seen_removals.insert(*op) {
                return Err(StorageError::DoubleSpendInBlock(*op));
            }
            if !self.utxo_set.contains_key(op) {
                return Err(StorageError::MissingUtxo(*op));
            }
        }
        let mut seen_restores = HashSet::with_capacity(rb.restores.len());
        for (op, entry) in &rb.restores {
            if ScriptVersion::from_u8(entry.script_version).is_err() {
                return Err(StorageError::CorruptEncoding);
            }
            if !seen_restores.insert(*op) {
                return Err(StorageError::DuplicateOutput(*op));
            }
            if self.utxo_set.contains_key(op) && !seen_removals.contains(op) {
                return Err(StorageError::DuplicateOutput(*op));
            }
        }
        Ok(())
    }

    fn apply_rollback_in_memory(&mut self, rb: &RollbackBatch) {
        for op in &rb.removals {
            self.utxo_set.remove(op);
            self.hot_cache.remove(op);
        }
        for (op, entry) in &rb.restores {
            self.utxo_set.insert(*op, *entry);
            self.hot_cache.put(*op, *entry);
        }
        self.tip_height = rb.target_height;
        self.tip_hash = rb.target_hash;
        self.next_expected_height = rb.target_height.saturating_add(1);
    }

    /// Atomically rolls back the UTXO ledger to `target_height` and `target_hash` via an `EQXR` WAL frame.
    pub fn rollback_to_tip(&mut self, rb: &RollbackBatch) -> Result<(), StorageError> {
        self.validate_rollback_in_memory(rb)?;
        self.wal.append_rollback(rb, self.sync_on_commit)?;
        self.apply_rollback_in_memory(rb);
        Ok(())
    }

    /// Computes the deterministic post-block BLAKE3 `utxo_root` for staged `spends` and `creates`
    /// without mutating `self.utxo_set`, `self.hot_cache`, or `self.wal`.
    pub fn preview_utxo_root(
        &self,
        spends: &[OutPoint],
        creates: &[(OutPoint, UtxoEntry)],
    ) -> Result<[u8; 32], StorageError> {
        let mut staged = self.utxo_set.clone();
        let mut seen_spends = HashSet::with_capacity(spends.len());
        for sp in spends {
            if !seen_spends.insert(*sp) {
                return Err(StorageError::DoubleSpendInBlock(*sp));
            }
            if staged.remove(sp).is_none() {
                return Err(StorageError::MissingUtxo(*sp));
            }
        }
        let mut seen_creates = HashSet::with_capacity(creates.len());
        for (op, entry) in creates {
            if ScriptVersion::from_u8(entry.script_version).is_err() {
                return Err(StorageError::CorruptEncoding);
            }
            if !seen_creates.insert(*op) {
                return Err(StorageError::DuplicateOutput(*op));
            }
            if staged.insert(*op, *entry).is_some() {
                return Err(StorageError::DuplicateOutput(*op));
            }
        }
        Ok(consensus_compute_utxo_root(
            staged
                .iter()
                .map(|(op, entry)| (op.txid, op.vout, entry.to_canonical_bytes())),
        ))
    }

    /// 100% deterministic BLAKE3 UTXO commitment root (`EQX_UTXO_LEAF_V1` / `EQX_UTXO_NODE_V1` / `EQX_UTXO_EMPTY_V1`).
    /// Never depends on `HashMap` iteration order: `compute_utxo_root` canonically sorts by `(txid, vout_be_bytes)`.
    pub fn compute_utxo_root(&self) -> [u8; 32] {
        consensus_compute_utxo_root(
            self.utxo_set
                .iter()
                .map(|(op, entry)| (op.txid, op.vout, entry.to_canonical_bytes())),
        )
    }

    /// Deterministic SHA-256 commitment over the complete sorted UTXO set for fast-sync snapshots.
    pub fn compute_state_root(&self) -> [u8; 32] {
        let mut items: Vec<(OutPoint, UtxoEntry)> =
            self.utxo_set.iter().map(|(k, v)| (*k, *v)).collect();
        items.sort_unstable_by_key(|(op, _)| *op);

        let mut hasher = Sha256::new();
        hasher.update(b"EQX_UTXO_STATE_ROOT_V1");
        hasher.update(&self.tip_height.to_le_bytes());
        hasher.update(&self.tip_hash);
        hasher.update(&(items.len() as u64).to_le_bytes());

        let mut scratch = Vec::with_capacity(UTXO_RECORD_BYTES);
        for (op, entry) in items {
            scratch.clear();
            op.encode(&mut scratch);
            entry.encode(&mut scratch);
            hasher.update(&scratch);
        }
        hasher.finalize().into()
    }

    /// Exports an atomic, checksum-verified UTXO snapshot file for new mainnet nodes.
    pub fn export_snapshot(&self, snapshot_path: impl AsRef<Path>) -> Result<[u8; 32], StorageError> {
        let state_root = self.compute_state_root();
        let mut items: Vec<(OutPoint, UtxoEntry)> =
            self.utxo_set.iter().map(|(k, v)| (*k, *v)).collect();
        items.sort_unstable_by_key(|(op, _)| *op);

        let mut payload = Vec::with_capacity(84 + items.len().saturating_mul(UTXO_RECORD_BYTES));
        payload.extend_from_slice(&SNAPSHOT_MAGIC);
        payload.extend_from_slice(&self.tip_height.to_le_bytes());
        payload.extend_from_slice(&self.tip_hash);
        payload.extend_from_slice(&state_root);
        payload.extend_from_slice(&(items.len() as u64).to_le_bytes());
        for (op, entry) in items {
            op.encode(&mut payload);
            entry.encode(&mut payload);
        }

        let crc = crc32fast::hash(&payload);
        let tmp_path = snapshot_path.as_ref().with_extension("tmp");
        {
            let mut f = File::create(&tmp_path)?;
            f.write_all(&payload)?;
            f.write_all(&crc.to_le_bytes())?;
            f.sync_data()?;
        }
        fs::rename(tmp_path, snapshot_path)?;
        Ok(state_root)
    }

    /// Verifies a snapshot file's CRC32 and recomputes its SHA-256 state root independently.
    pub fn verify_snapshot(snapshot_path: impl AsRef<Path>) -> Result<([u8; 32], u64, usize), StorageError> {
        let raw = fs::read(snapshot_path)?;
        if raw.len() < 88 {
            return Err(StorageError::CorruptSnapshot);
        }
        let body = &raw[..raw.len() - 4];
        let stored_crc = u32::from_le_bytes([
            raw[raw.len() - 4],
            raw[raw.len() - 3],
            raw[raw.len() - 2],
            raw[raw.len() - 1],
        ]);
        if crc32fast::hash(body) != stored_crc || body[0..4] != SNAPSHOT_MAGIC {
            return Err(StorageError::CorruptSnapshot);
        }

        let mut h_b = [0u8; 8];
        h_b.copy_from_slice(&body[4..12]);
        let tip_height = u64::from_le_bytes(h_b);

        let mut tip_hash = [0u8; 32];
        tip_hash.copy_from_slice(&body[12..44]);

        let mut claimed_root = [0u8; 32];
        claimed_root.copy_from_slice(&body[44..76]);

        let mut count_b = [0u8; 8];
        count_b.copy_from_slice(&body[76..84]);
        let count = u64::from_le_bytes(count_b) as usize;

        let mut rest = &body[84..];
        let expected_len = count
            .checked_mul(UTXO_RECORD_BYTES)
            .ok_or(StorageError::CorruptSnapshot)?;
        if rest.len() != expected_len {
            return Err(StorageError::CorruptSnapshot);
        }

        let mut hasher = Sha256::new();
        hasher.update(b"EQX_UTXO_STATE_ROOT_V1");
        hasher.update(&tip_height.to_le_bytes());
        hasher.update(&tip_hash);
        hasher.update(&(count as u64).to_le_bytes());
        hasher.update(rest);

        // Validate every single record decodes cleanly
        for _ in 0..count {
            let (_, n1) = OutPoint::decode(rest)?;
            let (_, n2) = UtxoEntry::decode(n1)?;
            rest = n2;
        }

        let recomputed: [u8; 32] = hasher.finalize().into();
        if recomputed != claimed_root {
            return Err(StorageError::CorruptSnapshot);
        }
        Ok((recomputed, tip_height, count))
    }
}
