#![allow(dead_code)]
// src/state/utxo_set.rs
// Equinox (EQX) L1 — Audit-Grade In-Memory UTXO Ledger, Deterministic State Merkle Root,
// 21M Hard-Cap Supply Auditor & Cryptographic Ownership Spend Guard.

use crate::config::{MAX_SUPPLY, MIN_UTXO_DUST_EQI};
use crate::crypto::hash::Hash256;
use crate::crypto::keys::PublicKeyBytes;
use crate::primitives::transaction::{ScriptVersion, TxOutput};
use crate::state::outpoint::OutPoint;
use crate::wallet::address::{is_valid_address, verify_address_ownership};
use std::collections::{BTreeMap, HashMap};

/// Canonical BLAKE3 domain separation tags for deterministic UTXO state root commitments.
const UTXO_EMPTY_DOMAIN_V1: &[u8] = b"EQX_UTXO_EMPTY_V1";
const UTXO_LEAF_DOMAIN_V1: &[u8] = b"EQX_UTXO_LEAF_V1";
const UTXO_NODE_DOMAIN_V1: &[u8] = b"EQX_UTXO_NODE_V1";

#[inline]
pub fn encode_outpoint_canonical(outpoint: &OutPoint) -> [u8; 36] {
    let mut out = [0u8; 36];
    out[..32].copy_from_slice(&outpoint.txid);
    out[32..36].copy_from_slice(&outpoint.vout.to_be_bytes());
    out
}

/// Computes a 100% deterministic 32-byte UTXO commitment root completely independent
/// of HashMap iteration order, sorting entries canonically by `(txid, vout_be_bytes)`.
pub fn compute_utxo_root(utxo_set: &UtxoSet) -> Hash256 {
    if utxo_set.utxos.is_empty() {
        return *blake3::hash(UTXO_EMPTY_DOMAIN_V1).as_bytes();
    }

    let mut ordered: BTreeMap<([u8; 32], [u8; 4]), (&OutPoint, &TxOutput)> = BTreeMap::new();
    for (op, out) in &utxo_set.utxos {
        ordered.insert((op.txid, op.vout.to_be_bytes()), (op, out));
    }

    let mut level: Vec<Hash256> = ordered
        .into_values()
        .map(|(op, out)| {
            let mut hasher = blake3::Hasher::new();
            hasher.update(UTXO_LEAF_DOMAIN_V1);
            hasher.update(&encode_outpoint_canonical(op));
            hasher.update(&out.canonical_bytes());
            *hasher.finalize().as_bytes()
        })
        .collect();

    while level.len() > 1 {
        let mut next = Vec::with_capacity(level.len().div_ceil(2));
        for pair in level.chunks(2) {
            let left = pair[0];
            let right = if pair.len() == 2 { pair[1] } else { pair[0] };
            let mut hasher = blake3::Hasher::new();
            hasher.update(UTXO_NODE_DOMAIN_V1);
            hasher.update(&left);
            hasher.update(&right);
            next.push(*hasher.finalize().as_bytes());
        }
        level = next;
    }

    level[0]
}

/// ইন-মেমোরি UTXO সেট ম্যানেজার
#[derive(Clone, Debug, Default)]
pub struct UtxoSet {
    pub utxos: HashMap<OutPoint, TxOutput>,
}

impl UtxoSet {
    pub fn new() -> Self {
        Self {
            utxos: HashMap::new(),
        }
    }

    /// নতুন UTXO লেজারে যুক্ত করে
    #[inline]
    pub fn add_utxo(&mut self, outpoint: OutPoint, output: TxOutput) {
        self.utxos.insert(outpoint, output);
    }

    /// সুনির্দিষ্ট ভ্যালিডেশনসহ নতুন UTXO যুক্ত করে (ডাস্ট অ্যামাউন্ট, অবৈধ ScriptVersion বা অবৈধ অ্যাড্রেস ব্লক করে)
    pub fn add_utxo_checked(&mut self, outpoint: OutPoint, output: TxOutput) -> Result<(), String> {
        if outpoint.is_null() {
            return Err("নাল (Null) OutPoint লেজারে যুক্ত করা যাবে না".to_string());
        }
        ScriptVersion::from_u8(output.script_version).map_err(|_| {
            format!(
                "অসমর্থিত TxOutput script_version: {} (fail-closed reject)",
                output.script_version
            )
        })?;
        if (output.amount as u128) < MIN_UTXO_DUST_EQI || output.amount > MAX_SUPPLY {
            return Err(format!(
                "অবৈধ UTXO কয়েন পরিমাণ: {} (সীমা: MIN_UTXO_DUST_EQI {}..={})",
                output.amount, MIN_UTXO_DUST_EQI, MAX_SUPPLY
            ));
        }
        if !is_valid_address(&output.recipient_address) {
            return Err(format!(
                "অবৈধ প্রাপকের ওয়ালেট অ্যাড্রেস: {}",
                output.recipient_address
            ));
        }
        if self.utxos.contains_key(&outpoint) {
            return Err("Duplicate OutPoint cannot be inserted into the UTXO set".to_string());
        }
        self.utxos.insert(outpoint, output);
        Ok(())
    }

    /// খরচ হওয়া UTXO লেজার থেকে মুছে ফেলে এবং রিটার্ন করে
    #[inline]
    pub fn remove_utxo(&mut self, outpoint: &OutPoint) -> Option<TxOutput> {
        self.utxos.remove(outpoint)
    }

    /// নির্দিষ্ট OutPoint থেকে আউটপুট রেফারেন্স রিটার্ন করে
    #[inline]
    pub fn get_utxo(&self, outpoint: &OutPoint) -> Option<&TxOutput> {
        self.utxos.get(outpoint)
    }

    /// কোনো UTXO খরচ করার আগে তার অস্তিত্ব, টাইম-লক মেয়াদ, ScriptVersion এবং পাবলিক কি-এর মালিকানা কঠোরভাবে যাচাই করে
    pub fn verify_utxo_spendable(
        &self,
        outpoint: &OutPoint,
        spender_pubkey: &PublicKeyBytes,
        current_block_height: u64,
    ) -> Result<&TxOutput, String> {
        let utxo = self
            .utxos
            .get(outpoint)
            .ok_or_else(|| "UTXO খুঁজে পাওয়া যায়নি অথবা ইতোমধ্যে খরচ (Spent) হয়ে গেছে".to_string())?;

        ScriptVersion::from_u8(utxo.script_version).map_err(|_| {
            format!(
                "অসমর্থিত UTXO script_version {} (fail-closed reject)",
                utxo.script_version
            )
        })?;

        if !utxo.is_spendable_at(current_block_height) {
            return Err(format!(
                "টাইম-লক সক্রিয়: এই কয়েনটি ব্লক #{} না আসা পর্যন্ত খরচ করা যাবে না (বর্তমান ব্লক: #{})",
                utxo.unlock_height, current_block_height
            ));
        }

        if !verify_address_ownership(&utxo.recipient_address, spender_pubkey).unwrap_or(false) {
            return Err("UTXO ক্রিপ্টোগ্রাফিক মালিকানা যাচাই ব্যর্থ!".to_string());
        }

        Ok(utxo)
    }

    /// Strict script-version-scoped spend check preventing V1 proofs from spending V2 PQC outputs and vice versa.
    pub fn verify_utxo_spendable_for_script(
        &self,
        outpoint: &OutPoint,
        spender_pubkey: &PublicKeyBytes,
        current_block_height: u64,
        expected_script_version: ScriptVersion,
    ) -> Result<&TxOutput, String> {
        let utxo = self.verify_utxo_spendable(outpoint, spender_pubkey, current_block_height)?;
        if utxo.script_version != expected_script_version.as_u8() {
            return Err(format!(
                "ScriptVersion mismatch: UTXO requires v{}, spender presented v{}",
                utxo.script_version,
                expected_script_version.as_u8()
            ));
        }
        Ok(utxo)
    }

    /// নির্দিষ্ট অ্যাড্রেসের বর্তমান মোট ব্যালেন্স হিসাব করে `(spendable, locked)`
    pub fn get_balance(&self, address: &str, current_block_height: u64) -> (u64, u64) {
        let mut spendable = 0u64;
        let mut locked = 0u64;

        for output in self.utxos.values() {
            if output.recipient_address == address {
                if output.is_spendable_at(current_block_height) {
                    spendable = spendable.saturating_add(output.amount);
                } else {
                    locked = locked.saturating_add(output.amount);
                }
            }
        }
        (spendable, locked)
    }

    /// নির্দিষ্ট অ্যাড্রেসের ব্যালেন্স এবং মোট UTXO নোটের সংখ্যা একসাথে রিটার্ন করে `(spendable, locked, note_count)`
    pub fn get_balance_with_count(
        &self,
        address: &str,
        current_block_height: u64,
    ) -> (u64, u64, usize) {
        let mut spendable = 0u64;
        let mut locked = 0u64;
        let mut count = 0usize;

        for output in self.utxos.values() {
            if output.recipient_address == address {
                count += 1;
                if output.is_spendable_at(current_block_height) {
                    spendable = spendable.saturating_add(output.amount);
                } else {
                    locked = locked.saturating_add(output.amount);
                }
            }
        }
        (spendable, locked, count)
    }

    /// পুরো UTXO সেটে থাকা মোট কয়েনের পরিমাণ হিসাব করে এবং ২১ মিলিয়ন হার্ড-ক্যাপ অতিক্রম করেছে কি না তা যাচাই করে
    pub fn verify_supply_invariant(&self) -> Result<u64, String> {
        let mut total_atomic: u128 = 0;

        for output in self.utxos.values() {
            ScriptVersion::from_u8(output.script_version).map_err(|_| {
                format!(
                    "লেজারে অসমর্থিত script_version {} যুক্ত UTXO পাওয়া গেছে",
                    output.script_version
                )
            })?;
            if (output.amount as u128) < MIN_UTXO_DUST_EQI {
                return Err(format!(
                    "লেজারে ডাস্ট সীমার ({}) নিচে অবৈধ UTXO ({}) পাওয়া গেছে",
                    MIN_UTXO_DUST_EQI, output.amount
                ));
            }
            total_atomic = total_atomic
                .checked_add(output.amount as u128)
                .ok_or_else(|| "UTXO সাপ্লাই যোগফলে গাণিতিক ওভারফ্লো".to_string())?;
        }

        if total_atomic > (MAX_SUPPLY as u128) {
            return Err(format!(
                "২১ মিলিয়ন হার্ড-ক্যাপ লঙ্ঘন: UTXO সেটের মোট সাপ্লাই ({}) সর্বোচ্চ সীমা ({}) অতিক্রম করেছে!",
                total_atomic, MAX_SUPPLY
            ));
        }

        Ok(total_atomic as u64)
    }

    /// পুরো UTXO লেজারকে ডিটারমিনিস্টিক ক্যানোনিকাল অর্ডারে সাজিয়ে ৩২-বাইট BLAKE3 UTXO Root তৈরি করে
    pub fn compute_state_root(&self) -> Hash256 {
        compute_utxo_root(self)
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.utxos.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.utxos.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::COIN;
    use crate::crypto::keys::KeyPair;
    use crate::wallet::address::pubkey_to_address;

    #[test]
    fn test_utxo_ownership_timelock_and_deterministic_state_root() {
        let kp_owner = KeyPair::generate();
        let kp_hacker = KeyPair::generate();
        let owner_addr = pubkey_to_address(&kp_owner.public_key());

        let mut set_a = UtxoSet::new();
        let mut set_b = UtxoSet::new();

        let op1 = OutPoint::new([0x11u8; 32], 0);
        let op2 = OutPoint::new([0x22u8; 32], 1);

        let out1 = TxOutput::new_timelocked(100 * COIN, owner_addr.clone(), 50);
        let out2 = TxOutput::new(250 * COIN, owner_addr.clone());

        // ভিন্ন ক্রমে ইনসার্ট করা হলেও স্টেট মার্কেল রুট হুবহু এক হতে হবে
        set_a.add_utxo_checked(op1.clone(), out1.clone()).unwrap();
        set_a.add_utxo_checked(op2.clone(), out2.clone()).unwrap();

        set_b.add_utxo_checked(op2.clone(), out2).unwrap();
        set_b.add_utxo_checked(op1.clone(), out1).unwrap();

        assert_eq!(set_a.compute_state_root(), set_b.compute_state_root());
        assert_eq!(set_a.verify_supply_invariant().unwrap(), 350 * COIN);

        // ব্লক #১০-এ op1 লকড এবং op2 আনলকড থাকবে
        let (spendable, locked, count) = set_a.get_balance_with_count(&owner_addr, 10);
        assert_eq!(spendable, 250 * COIN);
        assert_eq!(locked, 100 * COIN);
        assert_eq!(count, 2);

        // হ্যাকারের পাবলিক কি দিয়ে op2 খরচ করার চেষ্টা করলে ব্লক হবে
        assert!(set_a
            .verify_utxo_spendable(&op2, &kp_hacker.public_key(), 10)
            .is_err());

        // আসল মালিক ব্লক #১০-এ টাইম-লকড op1 খরচ করতে গেলে ব্লক হবে, কিন্তু ব্লক #৫০-এ সফল হবে
        assert!(set_a
            .verify_utxo_spendable(&op1, &kp_owner.public_key(), 10)
            .is_err());
        assert!(set_a
            .verify_utxo_spendable(&op1, &kp_owner.public_key(), 50)
            .is_ok());
    }

    #[test]
    fn test_checked_insert_rejects_duplicate_outpoint_without_overwriting() {
        let kp = KeyPair::generate();
        let address = pubkey_to_address(&kp.public_key());
        let outpoint = OutPoint::new([0x33u8; 32], 0);
        let original = TxOutput::new(10 * COIN, address.clone());
        let replacement = TxOutput::new(20 * COIN, address);
        let mut set = UtxoSet::new();

        set.add_utxo_checked(outpoint.clone(), original.clone())
            .unwrap();
        assert!(set.add_utxo_checked(outpoint.clone(), replacement).is_err());
        assert_eq!(set.get_utxo(&outpoint), Some(&original));
    }

    #[test]
    fn test_compute_utxo_root_empty_odd_count_and_script_version_guard() {
        let empty = UtxoSet::new();
        assert_eq!(
            compute_utxo_root(&empty),
            *blake3::hash(UTXO_EMPTY_DOMAIN_V1).as_bytes()
        );

        let kp = KeyPair::generate();
        let addr = pubkey_to_address(&kp.public_key());
        let mut s1 = UtxoSet::new();
        let mut s2 = UtxoSet::new();
        let ops = [
            OutPoint::new([0x01; 32], 2),
            OutPoint::new([0x01; 32], 0),
            OutPoint::new([0xFF; 32], 1),
        ];
        let out_v1 = TxOutput::new(5 * COIN, addr.clone());
        let out_v2 = TxOutput::new_hybrid_pq(7 * COIN, addr.clone());
        s1.add_utxo_checked(ops[0].clone(), out_v1.clone()).unwrap();
        s1.add_utxo_checked(ops[1].clone(), out_v2.clone()).unwrap();
        s1.add_utxo_checked(ops[2].clone(), out_v1.clone()).unwrap();

        s2.add_utxo_checked(ops[2].clone(), out_v1.clone()).unwrap();
        s2.add_utxo_checked(ops[0].clone(), out_v1).unwrap();
        s2.add_utxo_checked(ops[1].clone(), out_v2).unwrap();

        // 3 leaves (odd count): order independent and changes if script_version mismatches
        assert_eq!(compute_utxo_root(&s1), compute_utxo_root(&s2));
        assert!(s1
            .verify_utxo_spendable_for_script(&ops[1], &kp.public_key(), 0, ScriptVersion::V1Ed25519)
            .is_err());
        assert!(s1
            .verify_utxo_spendable_for_script(&ops[1], &kp.public_key(), 0, ScriptVersion::V2HybridPq)
            .is_ok());

        // Dust or reserved script_version rejected
        assert!(s1
            .add_utxo_checked(
                OutPoint::new([0x55; 32], 0),
                TxOutput::new(MIN_UTXO_DUST_EQI as u64 - 1, addr.clone())
            )
            .is_err());
        assert!(s1
            .add_utxo_checked(
                OutPoint::new([0x56; 32], 0),
                TxOutput::new_with_script_version(COIN, addr, 0, 3)
            )
            .is_err());
    }
}
