// File: src/primitives/transaction.rs
#![forbid(unsafe_code)]

use crate::config::{
    calculate_block_reward, is_timelock_expired, Network, CHAIN_ID, MAX_SUPPLY, MIN_RELAY_TX_FEE,
    MIN_UTXO_DUST_EQI,
};
use crate::crypto::hash::{sha256d, sha256d_tagged, Hash256};
use crate::crypto::keys::{
    verify_batch_parallel, verify_signature, KeyPair, PublicKeyBytes, SignatureBytes,
    SignatureVerificationTask,
};
use crate::crypto::pq_shield::{
    verify_hybrid_signatures_for_script, verify_mldsa44, HybridKeyPair, MlDsa44KeyPair,
    SessionKeyGrant, ML_DSA_44_PK_BYTES, ML_DSA_44_SIG_BYTES,
};
use crate::state::outpoint::OutPoint;
use crate::wallet::address::{is_valid_address, is_valid_address_for_network};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

const TX_SIGNING_DOMAIN: &[u8] = b"EQX_MAINNET_TX_SIGNING_V2";
const KEY_IMAGE_DOMAIN: &[u8] = b"EQX_KEY_IMAGE_NULLIFIER_V2";

/// Crypto-agility versioning for transaction outputs and spend validation.
/// Versions `0` and `3..=255` are strictly reserved / rejected fail-closed.
#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Ord, PartialOrd, Serialize, Deserialize)]
pub enum ScriptVersion {
    /// Classical Ed25519 P2PKH / Multisig / Timelock
    V1Ed25519 = 1,
    /// Post-Quantum Hybrid Ed25519 + ML-DSA-44 (NIST FIPS 204)
    V2HybridPq = 2,
}

impl ScriptVersion {
    #[inline]
    pub const fn from_u8(raw: u8) -> Result<Self, &'static str> {
        match raw {
            1 => Ok(Self::V1Ed25519),
            2 => Ok(Self::V2HybridPq),
            _ => Err("Unsupported ScriptVersion: fail-closed reject (0 and 3..=255 disallowed)"),
        }
    }

    #[inline]
    pub const fn as_u8(self) -> u8 {
        self as u8
    }
}

mod sig64_serde {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S>(sig: &[u8; 64], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut r_part = [0u8; 32];
        let mut s_part = [0u8; 32];
        r_part.copy_from_slice(&sig[0..32]);
        s_part.copy_from_slice(&sig[32..64]);
        (r_part, s_part).serialize(serializer)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<[u8; 64], D::Error>
    where
        D: Deserializer<'de>,
    {
        let (r_part, s_part): ([u8; 32], [u8; 32]) = Deserialize::deserialize(deserializer)?;
        let mut sig = [0u8; 64];
        sig[0..32].copy_from_slice(&r_part);
        sig[32..64].copy_from_slice(&s_part);
        Ok(sig)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TxInput {
    pub prev_out: OutPoint,
    pub public_key: PublicKeyBytes,
    #[serde(with = "sig64_serde")]
    pub signature: SignatureBytes,
}

impl TxInput {
    #[inline]
    pub const fn new(prev_out: OutPoint, public_key: PublicKeyBytes) -> Self {
        Self {
            prev_out,
            public_key,
            signature: [0u8; 64],
        }
    }

    pub fn key_image(&self) -> Hash256 {
        let mut buf = Vec::with_capacity(68);
        buf.extend_from_slice(&self.prev_out.txid);
        buf.extend_from_slice(&self.prev_out.vout.to_le_bytes());
        buf.extend_from_slice(&self.public_key);
        sha256d_tagged(KEY_IMAGE_DOMAIN, &buf)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TxOutput {
    pub amount: u64,
    pub recipient_address: String,
    pub unlock_height: u64,
    pub script_version: u8,
}

impl TxOutput {
    #[inline]
    pub const fn new(amount: u64, recipient_address: String) -> Self {
        Self {
            amount,
            recipient_address,
            unlock_height: 0,
            script_version: ScriptVersion::V1Ed25519.as_u8(),
        }
    }

    #[inline]
    pub const fn new_timelocked(
        amount: u64,
        recipient_address: String,
        unlock_height: u64,
    ) -> Self {
        Self {
            amount,
            recipient_address,
            unlock_height,
            script_version: ScriptVersion::V1Ed25519.as_u8(),
        }
    }

    #[inline]
    pub const fn new_hybrid_pq(amount: u64, recipient_address: String) -> Self {
        Self {
            amount,
            recipient_address,
            unlock_height: 0,
            script_version: ScriptVersion::V2HybridPq.as_u8(),
        }
    }

    #[inline]
    pub const fn new_with_script_version(
        amount: u64,
        recipient_address: String,
        unlock_height: u64,
        script_version: u8,
    ) -> Self {
        Self {
            amount,
            recipient_address,
            unlock_height,
            script_version,
        }
    }

    /// Canonical byte serialization for deterministic UTXO state commitment.
    pub fn canonical_bytes(&self) -> Vec<u8> {
        let addr_bytes = self.recipient_address.as_bytes();
        let mut buf = Vec::with_capacity(21 + addr_bytes.len());
        buf.extend_from_slice(&self.amount.to_le_bytes());
        buf.extend_from_slice(&self.unlock_height.to_le_bytes());
        buf.push(self.script_version);
        buf.extend_from_slice(&(addr_bytes.len() as u32).to_le_bytes());
        buf.extend_from_slice(addr_bytes);
        buf
    }

    #[inline]
    pub fn is_spendable_at(&self, current_block_height: u64) -> bool {
        is_timelock_expired(self.unlock_height, current_block_height)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transaction {
    pub version: u32,
    pub chain_id: u64,
    pub block_height: Option<u64>,
    pub inputs: Vec<TxInput>,
    pub outputs: Vec<TxOutput>,
    pub timestamp: u64,
    pub fee: u64,
}

impl Transaction {
    pub fn new(
        inputs: Vec<TxInput>,
        outputs: Vec<TxOutput>,
        timestamp: u64,
        fee: u64,
    ) -> Self {
        Self::new_for_chain(inputs, outputs, timestamp, fee, CHAIN_ID)
    }

    pub fn new_for_chain(
        inputs: Vec<TxInput>,
        outputs: Vec<TxOutput>,
        timestamp: u64,
        fee: u64,
        chain_id: u64,
    ) -> Self {
        Self {
            version: 1,
            chain_id,
            block_height: None,
            inputs,
            outputs,
            timestamp,
            fee,
        }
    }

    pub fn new_coinbase(
        block_height: u64,
        miner_address: String,
        collected_fees: u64,
        timestamp: u64,
    ) -> Self {
        Self::new_coinbase_for_chain(block_height, miner_address, collected_fees, timestamp, CHAIN_ID)
    }

    pub fn new_coinbase_for_chain(
        block_height: u64,
        miner_address: String,
        collected_fees: u64,
        timestamp: u64,
        chain_id: u64,
    ) -> Self {
        let base_reward = calculate_block_reward(block_height);
        let total_reward = base_reward
            .checked_add(collected_fees)
            .unwrap_or(MAX_SUPPLY)
            .min(MAX_SUPPLY);

        Self {
            version: 1,
            chain_id,
            block_height: Some(block_height),
            inputs: Vec::new(),
            outputs: vec![TxOutput::new(total_reward, miner_address)],
            timestamp,
            fee: 0,
        }
    }

    #[inline]
    pub fn is_coinbase(&self) -> bool {
        self.inputs.is_empty()
    }

    /// CHAIN_ID এবং দৈর্ঘ্য-প্রিফিক্সসহ ক্যানোনিকাল সাইনিং মেসেজ (Replay ও Boundary Shifting প্রতিরোধী)
    pub fn signing_message(&self) -> Vec<u8> {
        self.signing_message_for_chain(self.chain_id)
    }

    /// Canonical signing message parameterized by `chain_id` for cross-network replay protection.
    pub fn signing_message_for_chain(&self, chain_id: u64) -> Vec<u8> {
        let mut buf = Vec::with_capacity(280);
        buf.extend_from_slice(TX_SIGNING_DOMAIN);
        buf.push(ScriptVersion::V1Ed25519.as_u8());
        buf.extend_from_slice(&chain_id.to_le_bytes());
        buf.extend_from_slice(&self.version.to_le_bytes());
        match self.block_height {
            Some(h) => {
                buf.push(1);
                buf.extend_from_slice(&h.to_le_bytes());
            }
            None => {
                buf.push(0);
            }
        }
        buf.extend_from_slice(&self.timestamp.to_le_bytes());
        buf.extend_from_slice(&self.fee.to_le_bytes());

        buf.extend_from_slice(&(self.inputs.len() as u32).to_le_bytes());
        for inp in &self.inputs {
            buf.extend_from_slice(&inp.prev_out.txid);
            buf.extend_from_slice(&inp.prev_out.vout.to_le_bytes());
            buf.extend_from_slice(&inp.public_key);
        }

        buf.extend_from_slice(&(self.outputs.len() as u32).to_le_bytes());
        for out in &self.outputs {
            buf.extend_from_slice(&out.amount.to_le_bytes());
            buf.extend_from_slice(&out.unlock_height.to_le_bytes());
            buf.push(out.script_version);
            let addr_bytes = out.recipient_address.as_bytes();
            buf.extend_from_slice(&(addr_bytes.len() as u32).to_le_bytes());
            buf.extend_from_slice(addr_bytes);
        }

        buf
    }

    pub fn txid(&self) -> Hash256 {
        let mut buf = self.signing_message();
        for inp in &self.inputs {
            buf.extend_from_slice(&inp.signature);
        }
        sha256d(&buf)
    }

    pub fn sign_input(&mut self, input_index: usize, keypair: &KeyPair) -> Result<(), String> {
        self.sign_input_for_chain(input_index, keypair, self.chain_id)
    }

    /// Sets `self.chain_id = chain_id` and signs `input_index` with `chain_id` domain separation.
    pub fn sign_input_for_chain(
        &mut self,
        input_index: usize,
        keypair: &KeyPair,
        chain_id: u64,
    ) -> Result<(), String> {
        if input_index >= self.inputs.len() {
            return Err(format!("Input index #{} out of bounds", input_index));
        }
        self.chain_id = chain_id;
        self.inputs[input_index].public_key = keypair.public_key();
        let msg = self.signing_message_for_chain(chain_id);
        let sig = keypair.sign(&msg);
        self.inputs[input_index].signature = sig;
        Ok(())
    }

    pub fn verify_signatures(&self) -> bool {
        self.verify_signatures_for_chain(self.chain_id)
    }

    /// Verifies that `self.chain_id == expected_chain_id` and all input signatures are valid for `expected_chain_id`.
    pub fn verify_signatures_for_chain(&self, expected_chain_id: u64) -> bool {
        if self.chain_id != expected_chain_id {
            return false;
        }
        if self.is_coinbase() {
            return true;
        }
        // Reject duplicate OutPoints or Key-Images inside the same transaction
        let mut seen_outpoints = HashSet::with_capacity(self.inputs.len());
        let mut seen_key_images = HashSet::with_capacity(self.inputs.len());
        for inp in &self.inputs {
            if inp.prev_out.is_null()
                || !seen_outpoints.insert(inp.prev_out.clone())
                || !seen_key_images.insert(inp.key_image())
            {
                return false;
            }
        }

        let msg = self.signing_message_for_chain(expected_chain_id);
        if self.inputs.len() == 1 {
            let inp = &self.inputs[0];
            return verify_signature(&inp.public_key, &msg, &inp.signature);
        }

        let tasks: Vec<SignatureVerificationTask> = self
            .inputs
            .iter()
            .map(|inp| SignatureVerificationTask {
                public_key: inp.public_key,
                message: msg.clone(),
                signature: inp.signature,
            })
            .collect();

        verify_batch_parallel(&tasks)
    }

    pub fn total_output_amount(&self) -> Result<u64, String> {
        self.total_output_amount_for_network(None)
    }

    pub fn total_output_amount_for_network(&self, network: Option<Network>) -> Result<u64, String> {
        if self.outputs.is_empty() {
            return Err("Transaction must contain at least 1 output".to_string());
        }

        let mut total: u64 = 0;
        for out in &self.outputs {
            ScriptVersion::from_u8(out.script_version).map_err(|_| {
                format!(
                    "Unsupported TxOutput script_version {} (fail-closed reject)",
                    out.script_version
                )
            })?;
            if (out.amount as u128) < MIN_UTXO_DUST_EQI || out.amount > MAX_SUPPLY {
                return Err(format!(
                    "Invalid output amount: {} (must be within MIN_UTXO_DUST_EQI {}..={})",
                    out.amount, MIN_UTXO_DUST_EQI, MAX_SUPPLY
                ));
            }
            let addr_ok = match network {
                Some(net) => is_valid_address_for_network(&out.recipient_address, net),
                None => is_valid_address(&out.recipient_address),
            };
            if !addr_ok {
                return Err(format!(
                    "Invalid recipient wallet address: {}",
                    out.recipient_address
                ));
            }
            total = total
                .checked_add(out.amount)
                .ok_or_else(|| "Output amount addition overflow".to_string())?;
        }

        if total > MAX_SUPPLY {
            return Err("Total output sum exceeds 21M MAX_SUPPLY cap".to_string());
        }

        if !self.is_coinbase() && self.fee < MIN_RELAY_TX_FEE {
            return Err(format!(
                "Transaction fee ({}) is below MIN_RELAY_TX_FEE ({})",
                self.fee, MIN_RELAY_TX_FEE
            ));
        }

        Ok(total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::COIN;
    use crate::wallet::address::pubkey_to_address;

    #[test]
    fn test_transaction_chain_id_signing_and_duplicate_input_rejection() {
        let kp = KeyPair::generate();
        let recipient = pubkey_to_address(&kp.public_key());
        let op = OutPoint::new([0x55u8; 32], 0);

        let mut tx = Transaction::new(
            vec![TxInput::new(op.clone(), kp.public_key())],
            vec![TxOutput::new(10 * COIN, recipient.clone())],
            1_729_468_815,
            10_000,
        );

        assert!(!tx.verify_signatures());
        tx.sign_input(0, &kp).unwrap();
        assert!(tx.verify_signatures());

        // Duplicate input inside same transaction must fail signature verification
        let mut dup_tx = Transaction::new(
            vec![
                TxInput::new(op.clone(), kp.public_key()),
                TxInput::new(op, kp.public_key()),
            ],
            vec![TxOutput::new(10 * COIN, recipient)],
            1_729_468_815,
            10_000,
        );
        dup_tx.sign_input(0, &kp).unwrap();
        dup_tx.sign_input(1, &kp).unwrap();
        assert!(!dup_tx.verify_signatures());
    }

    #[test]
    fn test_cross_network_transaction_replay_protection() {
        use crate::config::{NetworkConfig, MAINNET_CHAIN_ID};
        use crate::wallet::address::pubkey_to_address_for_network;

        let mainnet_cfg = NetworkConfig::mainnet();
        let testnet_cfg = NetworkConfig::testnet();
        let kp = KeyPair::generate();
        let recipient = pubkey_to_address_for_network(&kp.public_key(), &testnet_cfg);
        let op = OutPoint::new([0x77u8; 32], 0);

        const FOREIGN_CHAIN_ID: u64 = 19333;
        let mut tx = Transaction::new_for_chain(
            vec![TxInput::new(op, kp.public_key())],
            vec![TxOutput::new(5 * COIN, recipient)],
            1_730_000_015,
            10_000,
            FOREIGN_CHAIN_ID,
        );
        tx.sign_input_for_chain(0, &kp, FOREIGN_CHAIN_ID).unwrap();

        // Valid on foreign chain (19333), rejected on Mainnet/Public Testnet (9333)
        assert!(tx.verify_signatures_for_chain(FOREIGN_CHAIN_ID));
        assert!(!tx.verify_signatures_for_chain(MAINNET_CHAIN_ID));

        // Even if an attacker mutates tx.chain_id to Mainnet's 9333, signature verification fails
        tx.chain_id = mainnet_cfg.chain_id;
        assert!(!tx.verify_signatures_for_chain(MAINNET_CHAIN_ID));
    }

    #[test]
    fn test_coinbase_block_height_commitment_in_signing_message_and_txid() {
        let kp = KeyPair::generate();
        let addr = pubkey_to_address(&kp.public_key());

        let cb_h1 = Transaction::new_coinbase(1, addr.clone(), 0, 1_729_468_815);
        let cb_h2 = Transaction::new_coinbase(2, addr, 0, 1_729_468_815);

        assert_eq!(cb_h1.block_height, Some(1));
        assert_eq!(cb_h2.block_height, Some(2));
        assert_ne!(cb_h1.signing_message(), cb_h2.signing_message());
        assert_ne!(cb_h1.txid(), cb_h2.txid());
    }

    #[test]
    fn test_script_version_fail_closed_and_dust_limit_enforced() {
        let kp = KeyPair::generate();
        let addr = pubkey_to_address(&kp.public_key());
        let op = OutPoint::new([0x88u8; 32], 0);

        assert_eq!(ScriptVersion::from_u8(1), Ok(ScriptVersion::V1Ed25519));
        assert_eq!(ScriptVersion::from_u8(2), Ok(ScriptVersion::V2HybridPq));
        assert!(ScriptVersion::from_u8(0).is_err());
        assert!(ScriptVersion::from_u8(3).is_err());
        assert!(ScriptVersion::from_u8(255).is_err());

        // Sub-dust output (< MIN_UTXO_DUST_EQI) must be rejected
        let dust_tx = Transaction::new(
            vec![TxInput::new(op.clone(), kp.public_key())],
            vec![TxOutput::new((MIN_UTXO_DUST_EQI - 1) as u64, addr.clone())],
            1_729_468_815,
            10_000,
        );
        assert!(dust_tx.total_output_amount().is_err());

        // Unknown script_version (0 and >= 3) must fail closed
        for bad_ver in [0u8, 3u8, 255u8] {
            let bad_tx = Transaction::new(
                vec![TxInput::new(op.clone(), kp.public_key())],
                vec![TxOutput::new_with_script_version(10 * COIN, addr.clone(), 0, bad_ver)],
                1_729_468_815,
                10_000,
            );
            assert!(bad_tx.total_output_amount().is_err());
        }
    }
}

pub const TX_VERSION_V3: u32 = 3;
const TX_V3_SIGNING_DOMAIN: &[u8] = b"EQX_MAINNET_TX_SIGNING_V3";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HybridProofV3 {
    PqHybrid {
        ed25519_pubkey: PublicKeyBytes,
        #[serde(with = "sig64_serde")]
        ed25519_signature: SignatureBytes,
        mldsa44_pubkey: Vec<u8>,
        mldsa44_signature: Vec<u8>,
    },
    SessionSpend {
        grant: SessionKeyGrant,
        #[serde(with = "sig64_serde")]
        agent_signature: SignatureBytes,
        mldsa44_pubkey: Vec<u8>,
        mldsa44_signature: Vec<u8>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HybridInputV3 {
    pub prev_out: OutPoint,
    pub proof: HybridProofV3,
}

impl HybridInputV3 {
    pub fn key_image(&self) -> Hash256 {
        let pk_bytes = match &self.proof {
            HybridProofV3::PqHybrid { ed25519_pubkey, .. } => *ed25519_pubkey,
            HybridProofV3::SessionSpend { grant, .. } => grant.owner_pubkey,
        };
        let mut buf = Vec::with_capacity(68);
        buf.extend_from_slice(&self.prev_out.txid);
        buf.extend_from_slice(&self.prev_out.vout.to_le_bytes());
        buf.extend_from_slice(&pk_bytes);
        sha256d_tagged(KEY_IMAGE_DOMAIN, &buf)
    }

    pub fn owner_ed25519_pubkey(&self) -> PublicKeyBytes {
        match &self.proof {
            HybridProofV3::PqHybrid { ed25519_pubkey, .. } => *ed25519_pubkey,
            HybridProofV3::SessionSpend { grant, .. } => grant.owner_pubkey,
        }
    }
}

/// Post-Quantum Hybrid Transaction v3 combining Ed25519 + pure-Rust NIST ML-DSA-44 (`fips204`)
/// and optional deterministic AI agent `SessionKeyGrant` delegation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HybridTransactionV3 {
    pub version: u32,
    pub chain_id: u64,
    pub inputs: Vec<HybridInputV3>,
    pub outputs: Vec<TxOutput>,
    pub timestamp: u64,
    pub fee: u64,
}

impl HybridTransactionV3 {
    pub fn signing_message_from_parts(
        chain_id: u64,
        outpoints: &[OutPoint],
        outputs: &[TxOutput],
        timestamp: u64,
        fee: u64,
    ) -> Vec<u8> {
        let mut buf = Vec::with_capacity(256);
        buf.extend_from_slice(TX_V3_SIGNING_DOMAIN);
        buf.push(ScriptVersion::V2HybridPq.as_u8());
        buf.extend_from_slice(&chain_id.to_le_bytes());
        buf.extend_from_slice(&TX_VERSION_V3.to_le_bytes());
        buf.extend_from_slice(&timestamp.to_le_bytes());
        buf.extend_from_slice(&fee.to_le_bytes());
        buf.extend_from_slice(&(outpoints.len() as u32).to_le_bytes());
        for op in outpoints {
            buf.extend_from_slice(&op.txid);
            buf.extend_from_slice(&op.vout.to_le_bytes());
        }
        buf.extend_from_slice(&(outputs.len() as u32).to_le_bytes());
        for out in outputs {
            buf.extend_from_slice(&out.amount.to_le_bytes());
            buf.extend_from_slice(&out.unlock_height.to_le_bytes());
            buf.push(out.script_version);
            let addr = out.recipient_address.as_bytes();
            buf.extend_from_slice(&(addr.len() as u32).to_le_bytes());
            buf.extend_from_slice(addr);
        }
        buf
    }

    pub fn signing_message(&self) -> Vec<u8> {
        let ops: Vec<OutPoint> = self.inputs.iter().map(|i| i.prev_out.clone()).collect();
        Self::signing_message_from_parts(
            self.chain_id,
            &ops,
            &self.outputs,
            self.timestamp,
            self.fee,
        )
    }

    pub fn txid(&self) -> Hash256 {
        sha256d_tagged(TX_V3_SIGNING_DOMAIN, &self.signing_message())
    }

    pub fn session_spend_binding_payload(msg: &[u8], mldsa44_pubkey: &[u8]) -> Vec<u8> {
        let mut buf = Vec::with_capacity(32 + msg.len() + mldsa44_pubkey.len());
        buf.extend_from_slice(b"EQX_V3_SESSION_PQ_BIND_V1");
        buf.extend_from_slice(&(msg.len() as u32).to_le_bytes());
        buf.extend_from_slice(msg);
        buf.extend_from_slice(&(mldsa44_pubkey.len() as u32).to_le_bytes());
        buf.extend_from_slice(mldsa44_pubkey);
        buf
    }

    pub fn sign_hybrid(
        hybrid_kp: &HybridKeyPair,
        chain_id: u64,
        outpoints: Vec<OutPoint>,
        outputs: Vec<TxOutput>,
        timestamp: u64,
        fee: u64,
    ) -> Result<Self, String> {
        if outpoints.is_empty() || outputs.is_empty() {
            return Err("v3 transaction requires inputs and outputs".to_string());
        }
        let msg =
            Self::signing_message_from_parts(chain_id, &outpoints, &outputs, timestamp, fee);
        let (ed_sig, pq_sig) = hybrid_kp.sign_hybrid(&msg)?;
        let ed_pk = hybrid_kp.ed25519.public_key();
        let pq_pk = hybrid_kp.mldsa44.public_key_bytes().to_vec();
        let inputs = outpoints
            .into_iter()
            .map(|prev_out| HybridInputV3 {
                prev_out,
                proof: HybridProofV3::PqHybrid {
                    ed25519_pubkey: ed_pk,
                    ed25519_signature: ed_sig,
                    mldsa44_pubkey: pq_pk.clone(),
                    mldsa44_signature: pq_sig.clone(),
                },
            })
            .collect();
        Ok(Self {
            version: TX_VERSION_V3,
            chain_id,
            inputs,
            outputs,
            timestamp,
            fee,
        })
    }

    pub fn sign_session(
        grant: SessionKeyGrant,
        agent_kp: &KeyPair,
        agent_pq_kp: &MlDsa44KeyPair,
        chain_id: u64,
        outpoints: Vec<OutPoint>,
        outputs: Vec<TxOutput>,
        timestamp: u64,
        fee: u64,
    ) -> Result<Self, String> {
        if outpoints.is_empty() || outputs.is_empty() {
            return Err("v3 transaction requires inputs and outputs".to_string());
        }
        if agent_kp.public_key() != grant.agent_pubkey {
            return Err("Agent Ed25519 key does not match SessionKeyGrant agent_pubkey".to_string());
        }
        grant.verify_owner_authorization(chain_id)?;
        let msg =
            Self::signing_message_from_parts(chain_id, &outpoints, &outputs, timestamp, fee);
        let pq_pk = agent_pq_kp.public_key_bytes().to_vec();
        let bound_msg = Self::session_spend_binding_payload(&msg, &pq_pk);
        let digest = sha256d_tagged(TX_V3_SIGNING_DOMAIN, &bound_msg);
        let agent_signature = agent_kp.sign(&digest);
        let pq_sig = agent_pq_kp.sign_domain(TX_V3_SIGNING_DOMAIN, &bound_msg)?;
        let inputs = outpoints
            .into_iter()
            .map(|prev_out| HybridInputV3 {
                prev_out,
                proof: HybridProofV3::SessionSpend {
                    grant: grant.clone(),
                    agent_signature,
                    mldsa44_pubkey: pq_pk.clone(),
                    mldsa44_signature: pq_sig.clone(),
                },
            })
            .collect();
        Ok(Self {
            version: TX_VERSION_V3,
            chain_id,
            inputs,
            outputs,
            timestamp,
            fee,
        })
    }

    pub fn verify_signatures_for_chain(&self, expected_chain_id: u64) -> Result<(), String> {
        if self.version != TX_VERSION_V3 {
            return Err(format!("Expected v3 transaction, got v{}", self.version));
        }
        if self.chain_id != expected_chain_id {
            return Err("v3 transaction chain_id mismatch".to_string());
        }
        if self.inputs.is_empty() {
            return Err("v3 transaction cannot be empty".to_string());
        }

        let mut seen_outpoints = HashSet::with_capacity(self.inputs.len());
        let mut seen_key_images = HashSet::with_capacity(self.inputs.len());
        let msg = self.signing_message();

        for inp in &self.inputs {
            if inp.prev_out.is_null()
                || !seen_outpoints.insert(inp.prev_out.clone())
                || !seen_key_images.insert(inp.key_image())
            {
                return Err("Duplicate or null OutPoint/KeyImage in v3 transaction".to_string());
            }

            match &inp.proof {
                HybridProofV3::PqHybrid {
                    ed25519_pubkey,
                    ed25519_signature,
                    mldsa44_pubkey,
                    mldsa44_signature,
                } => {
                    if mldsa44_pubkey.len() != ML_DSA_44_PK_BYTES
                        || mldsa44_signature.len() != ML_DSA_44_SIG_BYTES
                    {
                        return Err("Invalid ML-DSA-44 key or signature size".to_string());
                    }
                    if !verify_hybrid_signatures_for_script(
                        ed25519_pubkey,
                        ed25519_signature,
                        mldsa44_pubkey,
                        mldsa44_signature,
                        &msg,
                        ScriptVersion::V2HybridPq.as_u8(),
                    ) {
                        return Err(
                            "Post-Quantum Hybrid signature verification failed (Ed25519 + ML-DSA-44 required)"
                                .to_string(),
                        );
                    }
                }
                HybridProofV3::SessionSpend {
                    grant,
                    agent_signature,
                    mldsa44_pubkey,
                    mldsa44_signature,
                } => {
                    grant.verify_owner_authorization(expected_chain_id)?;
                    let bound_msg = Self::session_spend_binding_payload(&msg, mldsa44_pubkey);
                    let bound_digest = sha256d_tagged(TX_V3_SIGNING_DOMAIN, &bound_msg);
                    if !verify_signature(&grant.agent_pubkey, &bound_digest, agent_signature) {
                        return Err("Invalid SessionSpend agent Ed25519 signature".to_string());
                    }
                    if !verify_mldsa44(
                        mldsa44_pubkey,
                        TX_V3_SIGNING_DOMAIN,
                        &bound_msg,
                        mldsa44_signature,
                    ) {
                        return Err("Invalid SessionSpend ML-DSA-44 signature".to_string());
                    }
                }
            }
        }
        Ok(())
    }

    pub fn total_output_amount_for_network(&self, network: Option<Network>) -> Result<u64, String> {
        if self.outputs.is_empty() {
            return Err("v3 transaction must contain at least 1 output".to_string());
        }
        let mut total: u64 = 0;
        for out in &self.outputs {
            ScriptVersion::from_u8(out.script_version).map_err(|_| {
                format!(
                    "Unsupported v3 TxOutput script_version {} (fail-closed reject)",
                    out.script_version
                )
            })?;
            if (out.amount as u128) < MIN_UTXO_DUST_EQI || out.amount > MAX_SUPPLY {
                return Err(format!(
                    "Invalid v3 output amount: {} (must be within MIN_UTXO_DUST_EQI {}..={})",
                    out.amount, MIN_UTXO_DUST_EQI, MAX_SUPPLY
                ));
            }
            let addr_ok = match network {
                Some(net) => is_valid_address_for_network(&out.recipient_address, net),
                None => is_valid_address(&out.recipient_address),
            };
            if !addr_ok {
                return Err(format!("Invalid recipient address: {}", out.recipient_address));
            }
            total = total
                .checked_add(out.amount)
                .ok_or_else(|| "Output amount overflow".to_string())?;
        }
        if total > MAX_SUPPLY {
            return Err("Output sum exceeds 21M MAX_SUPPLY cap".to_string());
        }
        if self.fee < MIN_RELAY_TX_FEE {
            return Err(format!(
                "v3 transaction fee ({}) below MIN_RELAY_TX_FEE ({})",
                self.fee, MIN_RELAY_TX_FEE
            ));
        }
        Ok(total)
    }
}