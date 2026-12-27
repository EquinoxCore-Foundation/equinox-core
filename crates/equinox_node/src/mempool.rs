#![forbid(unsafe_code)]

use std::collections::{HashMap, HashSet};

use equinox_crypto::session::{SessionKeyGrant, SessionSpendTracker};
use equinox_storage::engine::UtxoStorageEngine;
use equinox_storage::types::OutPoint;

use crate::block::{BLOCK_HEADER_OVERHEAD_BYTES, MAX_BLOCK_BYTES, MAX_SINGLE_TX_BYTES};
use crate::script::{DataAnchor, NameRecord, NAME_REGISTRATION_MIN_FEE_ATOMIC};
use crate::tx::{OutputPayload, SignedTransaction};

pub const DEFAULT_MIN_FEE_ATOMIC: u128 = 1_000; // 0.00001 EQX anti-spam fee floor
pub const DEFAULT_MIN_FEE_PER_BYTE_ATOMIC: u128 = 1;
pub const DEFAULT_MAX_MEMPOOL_TXS: usize = 5_000;
/// Safety reserve for block header + coinbase commitment overhead so encoded blocks stay <= MAX_BLOCK_BYTES.
pub const BLOCK_COINBASE_OVERHEAD_BYTES: usize = 256;
pub const BLOCK_TX_RECORD_PREFIX_BYTES: usize = 4;

#[derive(Debug, Clone)]
pub struct MempoolEntry {
    pub txid: [u8; 32],
    pub tx: SignedTransaction,
    pub encoded_bytes: usize,
    pub fee_atomic: u128,
    pub spends: Vec<OutPoint>,
    pub registered_names: Vec<String>,
    pub session_spend: Option<(SessionKeyGrant, u128)>,
}

pub struct Mempool {
    max_txs: usize,
    min_fee_atomic: u128,
    min_fee_per_byte_atomic: u128,
    pending: HashMap<[u8; 32], MempoolEntry>,
    spent_outpoints: HashSet<OutPoint>,
    pending_names: HashSet<String>,
}

impl Mempool {
    pub fn new(max_txs: usize, min_fee_atomic: u128) -> Self {
        Self {
            max_txs,
            min_fee_atomic,
            min_fee_per_byte_atomic: DEFAULT_MIN_FEE_PER_BYTE_ATOMIC,
            pending: HashMap::new(),
            spent_outpoints: HashSet::new(),
            pending_names: HashSet::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.pending.len()
    }

    pub fn min_fee_atomic(&self) -> u128 {
        self.min_fee_atomic
    }

    pub fn get_transaction(&self, txid: &[u8; 32]) -> Option<&MempoolEntry> {
        self.pending.get(txid)
    }

    pub fn has_spent_outpoint(&self, op: &OutPoint) -> bool {
        self.spent_outpoints.contains(op)
    }

    pub fn validate_and_insert(
        &mut self,
        tx: SignedTransaction,
        storage: &mut UtxoStorageEngine,
        expected_chain_id: u64,
        next_height: u64,
        active_names: &HashMap<String, NameRecord>,
    ) -> Result<([u8; 32], u128), String> {
        self.validate_and_insert_with_sessions(
            tx,
            storage,
            expected_chain_id,
            next_height,
            active_names,
            &SessionSpendTracker::new(),
        )
    }

    pub fn validate_and_insert_with_sessions(
        &mut self,
        tx: SignedTransaction,
        storage: &mut UtxoStorageEngine,
        expected_chain_id: u64,
        next_height: u64,
        active_names: &HashMap<String, NameRecord>,
        session_tracker: &SessionSpendTracker,
    ) -> Result<([u8; 32], u128), String> {
        if tx.chain_id != expected_chain_id {
            return Err(format!(
                "Chain ID mismatch: expected {}, got {}",
                expected_chain_id, tx.chain_id
            ));
        }

        tx.verify_structure_and_outputs()?;

        let encoded_bytes = tx.encode_bytes().len();
        if encoded_bytes > MAX_SINGLE_TX_BYTES {
            return Err(format!(
                "Transaction size {} bytes exceeds MAX_SINGLE_TX_BYTES ({})",
                encoded_bytes, MAX_SINGLE_TX_BYTES
            ));
        }

        let txid = tx.txid();
        if self.pending.contains_key(&txid) {
            return Err("Transaction already in mempool".to_string());
        }

        let mut seen_in_tx = HashSet::with_capacity(tx.inputs.len());
        let mut total_in: u128 = 0;
        let mut spends = Vec::with_capacity(tx.inputs.len());
        let mut input_values = Vec::with_capacity(tx.inputs.len());
        let mut input_scripts = Vec::with_capacity(tx.inputs.len());

        for inp in &tx.inputs {
            let op = inp.outpoint();
            if !seen_in_tx.insert(op) {
                return Err("Duplicate input inside transaction".to_string());
            }
            if self.spent_outpoints.contains(&op) {
                return Err("Double-spend detected in mempool".to_string());
            }

            let utxo = storage
                .get_utxo(&op)
                .ok_or_else(|| "Referenced UTXO does not exist or already spent".to_string())?;
            if equinox_consensus::ScriptVersion::from_u8(utxo.script_version).is_err() {
                return Err(format!(
                    "Unsupported UTXO script_version {} in mempool",
                    utxo.script_version
                ));
            }

            total_in = total_in
                .checked_add(utxo.value_atomic)
                .ok_or_else(|| "Input value overflow".to_string())?;
            spends.push(op);
            input_values.push(utxo.value_atomic);
            input_scripts.push((utxo.script_hash160, utxo.script_version));
        }

        let mut total_out: u128 = 0;
        let mut required_fee = self
            .min_fee_atomic
            .max((encoded_bytes as u128).saturating_mul(self.min_fee_per_byte_atomic));
        let mut registered_names = Vec::new();
        let mut seen_names_in_tx = HashSet::new();

        for out in &tx.outputs {
            match &out.payload {
                OutputPayload::Lock(_) => {
                    total_out = total_out
                        .checked_add(out.value_atomic)
                        .ok_or_else(|| "Output value overflow".to_string())?;
                }
                OutputPayload::Anchor(anchor) => {
                    if let DataAnchor::NameRegister { name, owner_h160 } = anchor {
                        if !seen_names_in_tx.insert(name.clone()) {
                            return Err("Duplicate @name.eqx registration in transaction".to_string());
                        }
                        if self.pending_names.contains(name) {
                            return Err(format!(
                                "Name @{}.eqx already pending in mempool",
                                name
                            ));
                        }
                        if let Some(existing) = active_names.get(name) {
                            if existing.expires_height > next_height {
                                let is_owner_renewal = existing.owner_h160 == *owner_h160
                                    && tx.has_signer_hash160(&existing.owner_h160);
                                if !is_owner_renewal {
                                    return Err(format!(
                                        "Name @{}.eqx is already registered and active",
                                        name
                                    ));
                                }
                            }
                        }
                        required_fee = required_fee.max(NAME_REGISTRATION_MIN_FEE_ATOMIC);
                        registered_names.push(name.clone());
                    }
                }
            }
        }

        if total_in < total_out {
            return Err("Insufficient input funds (outputs exceed inputs)".to_string());
        }
        let fee_atomic = total_in - total_out;
        if fee_atomic < required_fee {
            return Err(format!(
                "Transaction fee {} below minimum {}",
                fee_atomic, required_fee
            ));
        }

        // Verify cryptographic proofs only after cheap structural, UTXO, and fee checks pass.
        let sighash = tx.sighash();
        for (idx, &(script_h160, script_ver)) in input_scripts.iter().enumerate() {
            tx.verify_input_proof(idx, &sighash, script_h160, script_ver, next_height)?;
        }

        let session_spend = tx.session_spend_request(&input_values);
        if let Some((ref grant, net_spend)) = session_spend {
            let sid = grant.session_id();
            let mut staged_sessions = session_tracker.clone();
            for existing in self.pending.values() {
                if let Some((ref pending_grant, pending_amt)) = existing.session_spend {
                    if pending_grant.session_id() == sid {
                        staged_sessions.record_spend(
                            pending_grant,
                            pending_amt,
                            next_height,
                            expected_chain_id,
                        )?;
                    }
                }
            }
            staged_sessions.record_spend(grant, net_spend, next_height, expected_chain_id)?;
        }

        if self.pending.len() >= self.max_txs {
            let lowest = self
                .pending
                .values()
                .min_by(|a, b| {
                    let cmp = a
                        .fee_atomic
                        .saturating_mul(b.encoded_bytes.max(1) as u128)
                        .cmp(&b.fee_atomic.saturating_mul(a.encoded_bytes.max(1) as u128));
                    cmp.then_with(|| a.fee_atomic.cmp(&b.fee_atomic))
                        .then_with(|| b.txid.cmp(&a.txid))
                })
                .map(|e| (e.txid, e.fee_atomic, e.encoded_bytes.max(1)));
            let Some((evict_txid, evict_fee, evict_bytes)) = lowest else {
                return Err("Mempool is full".to_string());
            };
            let new_beats_lowest = fee_atomic.saturating_mul(evict_bytes as u128)
                > evict_fee.saturating_mul(encoded_bytes.max(1) as u128);
            if !new_beats_lowest {
                return Err("Mempool is full (fee rate too low to evict lowest entry)".to_string());
            }
            self.remove_confirmed(&[evict_txid]);
        }

        for &op in &spends {
            self.spent_outpoints.insert(op);
        }
        for name in &registered_names {
            self.pending_names.insert(name.clone());
        }
        self.pending.insert(
            txid,
            MempoolEntry {
                txid,
                tx,
                encoded_bytes,
                fee_atomic,
                spends,
                registered_names,
                session_spend,
            },
        );
        Ok((txid, fee_atomic))
    }

    pub fn select_for_block(&self, max_count: usize) -> Vec<MempoolEntry> {
        let mut list: Vec<MempoolEntry> = self
            .pending
            .values()
            .filter(|entry| {
                entry.encoded_bytes <= MAX_SINGLE_TX_BYTES
                    && entry.fee_atomic
                        >= (entry.encoded_bytes as u128).saturating_mul(self.min_fee_per_byte_atomic)
            })
            .cloned()
            .collect();

        // Rank by fee-per-byte descending (exact cross-multiplication avoids integer truncation)
        list.sort_by(|a, b| {
            let a_rate = b.fee_atomic.saturating_mul(a.encoded_bytes.max(1) as u128);
            let b_rate = a.fee_atomic.saturating_mul(b.encoded_bytes.max(1) as u128);
            a_rate
                .cmp(&b_rate)
                .then_with(|| b.fee_atomic.cmp(&a.fee_atomic))
                .then_with(|| a.txid.cmp(&b.txid))
        });

        let max_tx_payload_bytes =
            MAX_BLOCK_BYTES.saturating_sub(BLOCK_HEADER_OVERHEAD_BYTES + BLOCK_COINBASE_OVERHEAD_BYTES);
        let mut used_bytes = 0usize;
        let mut selected = Vec::with_capacity(max_count.min(list.len()));

        for entry in list {
            if selected.len() >= max_count {
                break;
            }
            let record_bytes = BLOCK_TX_RECORD_PREFIX_BYTES + entry.encoded_bytes;
            if used_bytes.saturating_add(record_bytes) > max_tx_payload_bytes {
                continue;
            }
            used_bytes += record_bytes;
            selected.push(entry);
        }
        selected
    }

    pub fn all_transactions(&self, max_count: usize) -> Vec<SignedTransaction> {
        self.select_for_block(max_count)
            .into_iter()
            .map(|e| e.tx)
            .collect()
    }

    pub fn remove_confirmed(&mut self, confirmed_txids: &[[u8; 32]]) {
        for txid in confirmed_txids {
            if let Some(entry) = self.pending.remove(txid) {
                for op in entry.spends {
                    self.spent_outpoints.remove(&op);
                }
                for name in entry.registered_names {
                    self.pending_names.remove(&name);
                }
            }
        }
    }

    pub fn prune_spent_outpoints(&mut self, newly_spent: &[OutPoint]) {
        if newly_spent.is_empty() {
            return;
        }
        let spent_set: HashSet<OutPoint> = newly_spent.iter().copied().collect();
        let to_remove: Vec<[u8; 32]> = self
            .pending
            .iter()
            .filter(|(_, entry)| entry.spends.iter().any(|op| spent_set.contains(op)))
            .map(|(txid, _)| *txid)
            .collect();
        self.remove_confirmed(&to_remove);
    }

    pub fn prune_registered_names(&mut self, newly_registered: &[String]) {
        if newly_registered.is_empty() {
            return;
        }
        let name_set: HashSet<&str> = newly_registered.iter().map(|s| s.as_str()).collect();
        let to_remove: Vec<[u8; 32]> = self
            .pending
            .iter()
            .filter(|(_, entry)| {
                entry
                    .registered_names
                    .iter()
                    .any(|n| name_set.contains(n.as_str()))
            })
            .map(|(txid, _)| *txid)
            .collect();
        self.remove_confirmed(&to_remove);
    }

    /// Drains all pending entries in fee-rate priority order for revalidation.
    pub fn drain_entries(&mut self) -> Vec<MempoolEntry> {
        let mut list: Vec<MempoolEntry> = self.pending.drain().map(|(_, entry)| entry).collect();
        self.spent_outpoints.clear();
        self.pending_names.clear();
        list.sort_by(|a, b| {
            let a_rate = b.fee_atomic.saturating_mul(a.encoded_bytes.max(1) as u128);
            let b_rate = a.fee_atomic.saturating_mul(b.encoded_bytes.max(1) as u128);
            a_rate
                .cmp(&b_rate)
                .then_with(|| b.fee_atomic.cmp(&a.fee_atomic))
                .then_with(|| a.txid.cmp(&b.txid))
        });
        list
    }

    /// Computes `(unconfirmed_incoming, unconfirmed_outgoing)` atomic amounts in the mempool for `h160`.
    pub fn pending_balance_delta(
        &self,
        h160: &[u8; 20],
        storage: &mut UtxoStorageEngine,
    ) -> (u128, u128) {
        let mut incoming: u128 = 0;
        let mut outgoing: u128 = 0;

        for entry in self.pending.values() {
            let mut spent_by_addr: u128 = 0;
            for op in &entry.spends {
                if let Some(utxo) = storage.get_utxo(op) {
                    if &utxo.script_hash160 == h160 {
                        spent_by_addr = spent_by_addr.saturating_add(utxo.value_atomic);
                    }
                }
            }

            let mut received_by_addr: u128 = 0;
            for out in &entry.tx.outputs {
                if let OutputPayload::Lock(cond) = &out.payload {
                    if &cond.script_hash160() == h160 {
                        received_by_addr = received_by_addr.saturating_add(out.value_atomic);
                    }
                }
            }

            if spent_by_addr >= received_by_addr {
                outgoing = outgoing.saturating_add(spent_by_addr - received_by_addr);
            } else {
                incoming = incoming.saturating_add(received_by_addr - spent_by_addr);
            }
        }

        (incoming, outgoing)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::script::{DataAnchor, LockCondition};
    use crate::tx::TxOutput;
    use equinox_consensus::CHAIN_ID_MAINNET;
    use equinox_crypto::address::hash160;
    use equinox_crypto::signer::SecretSeed;
    use equinox_storage::types::{UtxoEntry, WriteBatch};

    #[test]
    fn test_mempool_rejects_59897_byte_tx_and_select_for_block_respects_max_block_bytes() {
        let dir_wal = std::env::temp_dir().join(format!(
            "eqx_mempool_size_cap_{}.wal",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = std::fs::remove_file(&dir_wal);
        let mut storage = UtxoStorageEngine::open(&dir_wal, 1_024, false).unwrap();

        let signers: Vec<SecretSeed> = (0..7).map(|_| SecretSeed::generate()).collect();
        let signer_refs: Vec<&SecretSeed> = signers.iter().collect();
        let signer_hashes: Vec<[u8; 20]> = signers
            .iter()
            .map(|s| hash160(&s.public_key_bytes()))
            .collect();
        let ms_cond = LockCondition::MultiSig {
            threshold: 7,
            signers: signer_hashes.clone(),
        };
        let ms_h160 = ms_cond.script_hash160();

        let single_owner = &signers[0];
        let single_h160 = signer_hashes[0];

        // Fund 64 MultiSig UTXOs (for exact 59,897-byte tx) and 8 medium MultiSig UTXOs
        let mut creates = Vec::new();
        for vout in 0..64u32 {
            creates.push((
                OutPoint {
                    txid: [0x11u8; 32],
                    vout,
                },
                UtxoEntry {
                    value_atomic: 1_000_000,
                    script_hash160: ms_h160,
                    height: 0,
                    is_coinbase: false,
                    script_version: 1,
                },
            ));
        }
        for vout in 0..8u32 {
            creates.push((
                OutPoint {
                    txid: [0x22u8; 32],
                    vout,
                },
                UtxoEntry {
                    value_atomic: 100_000_000,
                    script_hash160: ms_h160,
                    height: 0,
                    is_coinbase: false,
                    script_version: 1,
                },
            ));
        }
        storage
            .apply_block_batch(&WriteBatch {
                height: 0,
                block_hash: [0x99u8; 32],
                spends: Vec::new(),
                creates,
            })
            .unwrap();

        let mut mempool = Mempool::new(DEFAULT_MAX_MEMPOOL_TXS, DEFAULT_MIN_FEE_ATOMIC);
        let names = HashMap::new();

        // 1. Build an exact 59,897-byte valid transaction (> MAX_SINGLE_TX_BYTES = 58,000)
        let big_inputs: Vec<OutPoint> = (0..64u32)
            .map(|vout| OutPoint {
                txid: [0x11u8; 32],
                vout,
            })
            .collect();
        let mut big_outputs: Vec<TxOutput> = (0..32)
            .map(|_| TxOutput::locked(1_000_000, ms_cond.clone()))
            .collect();
        big_outputs.push(TxOutput::p2pkh(31_800_000, single_h160));
        big_outputs.push(TxOutput::anchor(DataAnchor::RawData(vec![0xAB; 115])));

        let oversized_tx = SignedTransaction::sign_multisig_spend(
            &signer_refs,
            ms_cond.clone(),
            CHAIN_ID_MAINNET,
            big_inputs,
            big_outputs,
        )
        .unwrap();
        assert!(oversized_tx.encode_bytes().len() > MAX_SINGLE_TX_BYTES);

        let err = mempool
            .validate_and_insert(oversized_tx, &mut storage, CHAIN_ID_MAINNET, 2, &names)
            .unwrap_err();
        assert!(err.contains("MAX_SINGLE_TX_BYTES"), "{}", err);

        // 1b. A 10 KB transaction paying only 1,000 atomic (< 1 atomic/byte) must fail fee-per-byte check
        let low_fee_outs: Vec<TxOutput> = (0..60)
            .map(|_| TxOutput::locked(1_000_000, ms_cond.clone()))
            .collect();
        let mut low_fee_outs = low_fee_outs;
        low_fee_outs.push(TxOutput::p2pkh(39_999_000, single_h160));
        let low_fee_tx = SignedTransaction::sign_multisig_spend(
            &signer_refs,
            ms_cond.clone(),
            CHAIN_ID_MAINNET,
            vec![OutPoint {
                txid: [0x22u8; 32],
                vout: 0,
            }],
            low_fee_outs,
        )
        .unwrap();
        let low_fee_err = mempool
            .validate_and_insert(low_fee_tx, &mut storage, CHAIN_ID_MAINNET, 2, &names)
            .unwrap_err();
        assert!(low_fee_err.contains("below minimum"), "{}", low_fee_err);

        // 2. Insert 8 medium (~10 KB each) valid transactions so their sum (>80 KB) exceeds MAX_BLOCK_BYTES
        for idx in 0..8u32 {
            let op = OutPoint {
                txid: [0x22u8; 32],
                vout: idx,
            };
            let mut med_outputs: Vec<TxOutput> = (0..60)
                .map(|_| TxOutput::locked(1_000_000, ms_cond.clone()))
                .collect();
            med_outputs.push(TxOutput::p2pkh(39_900_000, single_h160));
            let med_tx = SignedTransaction::sign_multisig_spend(
                &signer_refs,
                ms_cond.clone(),
                CHAIN_ID_MAINNET,
                vec![op],
                med_outputs,
            )
            .unwrap();
            let med_len = med_tx.encode_bytes().len();
            assert!(med_len > 9_000 && med_len < 12_000, "unexpected size {}", med_len);
            mempool
                .validate_and_insert(med_tx, &mut storage, CHAIN_ID_MAINNET, 2, &names)
                .unwrap();
        }
        assert_eq!(mempool.len(), 8);

        // select_for_block must pack a subset whose total FullBlock wire size <= MAX_BLOCK_BYTES (60,000)
        let selected = mempool.select_for_block(50);
        assert!(selected.len() >= 5 && selected.len() < 8);
        let total_encoded_block_bytes = BLOCK_HEADER_OVERHEAD_BYTES
            + selected
                .iter()
                .map(|e| BLOCK_TX_RECORD_PREFIX_BYTES + e.encoded_bytes)
                .sum::<usize>();
        assert!(
            total_encoded_block_bytes <= MAX_BLOCK_BYTES,
            "selected block {} bytes exceeds MAX_BLOCK_BYTES {}",
            total_encoded_block_bytes,
            MAX_BLOCK_BYTES
        );
        let _ = single_owner;
        let _ = std::fs::remove_file(&dir_wal);
    }
}
