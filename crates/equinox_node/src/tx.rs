#![forbid(unsafe_code)]

use std::collections::HashSet;

use equinox_consensus::{ScriptVersion, MAX_SUPPLY_ATOMIC, MIN_UTXO_DUST_EQI};
use equinox_crypto::address::hash160;
use equinox_crypto::pq::{
    compute_hybrid_hash160, verify_hybrid_signatures_for_script, verify_mldsa44_for_script,
    HybridKeyPair, MlDsa44KeyPair, DOMAIN_PQ_HYBRID_TX_V3, ML_DSA_44_PK_BYTES,
    ML_DSA_44_SIG_BYTES,
};
use equinox_crypto::session::{SessionKeyGrant, SESSION_GRANT_ENCODED_LEN};
use equinox_crypto::signer::{verify_canonical_for_script, SecretSeed, DOMAIN_TX_MAINNET};
use equinox_storage::types::OutPoint;
use sha2::{Digest, Sha256};

use crate::script::{DataAnchor, LockCondition, MAX_MULTISIG_SIGNERS};

pub const TX_VERSION_V2: u8 = 2;
pub const TX_VERSION_V3: u8 = 3;
pub const MAX_TX_IO: usize = 64;
pub const MAX_ANCHORS_PER_TX: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnlockProof {
    P2PKH {
        pubkey: [u8; 32],
        signature: [u8; 64],
    },
    MultiSig {
        condition: LockCondition,
        signatures: Vec<([u8; 32], [u8; 64])>,
    },
    Timelock {
        unlock_height: u64,
        pubkey: [u8; 32],
        signature: [u8; 64],
    },
    EscrowRelease {
        condition: LockCondition,
        signatures: Vec<([u8; 32], [u8; 64])>,
    },
    EscrowRefund {
        condition: LockCondition,
        pubkey: [u8; 32],
        signature: [u8; 64],
    },
    /// v3 Post-Quantum Hybrid Spend: verifies BOTH Ed25519 AND pure-Rust NIST ML-DSA-44.
    HybridP2PKH {
        ed25519_pubkey: [u8; 32],
        ed25519_signature: [u8; 64],
        mldsa44_pubkey: Vec<u8>,
        mldsa44_signature: Vec<u8>,
    },
    /// v3 Deterministic AI Agent Session Spend: enforces owner grant + Ed25519 + ML-DSA-44.
    SessionSpend {
        grant: SessionKeyGrant,
        agent_signature: [u8; 64],
        mldsa44_pubkey: Vec<u8>,
        mldsa44_signature: Vec<u8>,
    },
}

impl UnlockProof {
    pub fn encode_bytes(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(128);
        match self {
            UnlockProof::P2PKH { pubkey, signature } => {
                buf.push(0x01);
                buf.extend_from_slice(pubkey);
                buf.extend_from_slice(signature);
            }
            UnlockProof::MultiSig {
                condition,
                signatures,
            } => {
                buf.push(0x02);
                buf.extend_from_slice(&condition.encode_bytes());
                buf.push(signatures.len() as u8);
                for (pk, sig) in signatures {
                    buf.extend_from_slice(pk);
                    buf.extend_from_slice(sig);
                }
            }
            UnlockProof::Timelock {
                unlock_height,
                pubkey,
                signature,
            } => {
                buf.push(0x03);
                buf.extend_from_slice(&unlock_height.to_le_bytes());
                buf.extend_from_slice(pubkey);
                buf.extend_from_slice(signature);
            }
            UnlockProof::EscrowRelease {
                condition,
                signatures,
            } => {
                buf.push(0x04);
                buf.extend_from_slice(&condition.encode_bytes());
                buf.push(signatures.len() as u8);
                for (pk, sig) in signatures {
                    buf.extend_from_slice(pk);
                    buf.extend_from_slice(sig);
                }
            }
            UnlockProof::EscrowRefund {
                condition,
                pubkey,
                signature,
            } => {
                buf.push(0x05);
                buf.extend_from_slice(&condition.encode_bytes());
                buf.extend_from_slice(pubkey);
                buf.extend_from_slice(signature);
            }
            UnlockProof::HybridP2PKH {
                ed25519_pubkey,
                ed25519_signature,
                mldsa44_pubkey,
                mldsa44_signature,
            } => {
                buf.push(0x06);
                buf.extend_from_slice(ed25519_pubkey);
                buf.extend_from_slice(ed25519_signature);
                buf.extend_from_slice(mldsa44_pubkey);
                buf.extend_from_slice(mldsa44_signature);
            }
            UnlockProof::SessionSpend {
                grant,
                agent_signature,
                mldsa44_pubkey,
                mldsa44_signature,
            } => {
                buf.push(0x07);
                buf.extend_from_slice(&grant.encode_bytes());
                buf.extend_from_slice(agent_signature);
                buf.extend_from_slice(mldsa44_pubkey);
                buf.extend_from_slice(mldsa44_signature);
            }
        }
        buf
    }

    pub fn decode_bytes(raw: &[u8]) -> Result<(Self, usize), String> {
        if raw.is_empty() {
            return Err("Empty UnlockProof bytes".to_string());
        }
        match raw[0] {
            0x01 => {
                if raw.len() < 97 {
                    return Err("Truncated P2PKH UnlockProof".to_string());
                }
                let pubkey: [u8; 32] = raw[1..33].try_into().unwrap();
                let signature: [u8; 64] = raw[33..97].try_into().unwrap();
                Ok((UnlockProof::P2PKH { pubkey, signature }, 97))
            }
            0x02 | 0x04 => {
                let tag = raw[0];
                let (condition, consumed) = LockCondition::decode_bytes(&raw[1..])?;
                let mut offset = 1 + consumed;
                if raw.len() < offset + 1 {
                    return Err("Truncated MultiSig/Escrow sig count".to_string());
                }
                let sig_count = raw[offset] as usize;
                offset += 1;
                if sig_count == 0 || sig_count > MAX_MULTISIG_SIGNERS {
                    return Err("Invalid MultiSig/Escrow signature count".to_string());
                }
                if raw.len() < offset + sig_count * 96 {
                    return Err("Truncated MultiSig/Escrow signatures".to_string());
                }
                let mut signatures = Vec::with_capacity(sig_count);
                for _ in 0..sig_count {
                    let pk: [u8; 32] = raw[offset..offset + 32].try_into().unwrap();
                    let sig: [u8; 64] = raw[offset + 32..offset + 96].try_into().unwrap();
                    signatures.push((pk, sig));
                    offset += 96;
                }
                let proof = if tag == 0x02 {
                    UnlockProof::MultiSig {
                        condition,
                        signatures,
                    }
                } else {
                    UnlockProof::EscrowRelease {
                        condition,
                        signatures,
                    }
                };
                Ok((proof, offset))
            }
            0x03 => {
                if raw.len() < 105 {
                    return Err("Truncated Timelock UnlockProof".to_string());
                }
                let unlock_height = u64::from_le_bytes(raw[1..9].try_into().unwrap());
                let pubkey: [u8; 32] = raw[9..41].try_into().unwrap();
                let signature: [u8; 64] = raw[41..105].try_into().unwrap();
                Ok((
                    UnlockProof::Timelock {
                        unlock_height,
                        pubkey,
                        signature,
                    },
                    105,
                ))
            }
            0x05 => {
                let (condition, consumed) = LockCondition::decode_bytes(&raw[1..])?;
                let offset = 1 + consumed;
                if raw.len() < offset + 96 {
                    return Err("Truncated EscrowRefund UnlockProof".to_string());
                }
                let pubkey: [u8; 32] = raw[offset..offset + 32].try_into().unwrap();
                let signature: [u8; 64] = raw[offset + 32..offset + 96].try_into().unwrap();
                Ok((
                    UnlockProof::EscrowRefund {
                        condition,
                        pubkey,
                        signature,
                    },
                    offset + 96,
                ))
            }
            0x06 => {
                let needed = 1 + 32 + 64 + ML_DSA_44_PK_BYTES + ML_DSA_44_SIG_BYTES;
                if raw.len() < needed {
                    return Err("Truncated HybridP2PKH UnlockProof".to_string());
                }
                let ed25519_pubkey: [u8; 32] = raw[1..33].try_into().unwrap();
                let ed25519_signature: [u8; 64] = raw[33..97].try_into().unwrap();
                let pk_start = 97;
                let sig_start = pk_start + ML_DSA_44_PK_BYTES;
                let mldsa44_pubkey = raw[pk_start..sig_start].to_vec();
                let mldsa44_signature = raw[sig_start..needed].to_vec();
                Ok((
                    UnlockProof::HybridP2PKH {
                        ed25519_pubkey,
                        ed25519_signature,
                        mldsa44_pubkey,
                        mldsa44_signature,
                    },
                    needed,
                ))
            }
            0x07 => {
                let needed = 1
                    + SESSION_GRANT_ENCODED_LEN
                    + 64
                    + ML_DSA_44_PK_BYTES
                    + ML_DSA_44_SIG_BYTES;
                if raw.len() < needed {
                    return Err("Truncated SessionSpend UnlockProof".to_string());
                }
                let (grant, grant_len) = SessionKeyGrant::decode_bytes(&raw[1..])?;
                let mut offset = 1 + grant_len;
                let agent_signature: [u8; 64] = raw[offset..offset + 64].try_into().unwrap();
                offset += 64;
                let mldsa44_pubkey = raw[offset..offset + ML_DSA_44_PK_BYTES].to_vec();
                offset += ML_DSA_44_PK_BYTES;
                let mldsa44_signature = raw[offset..offset + ML_DSA_44_SIG_BYTES].to_vec();
                offset += ML_DSA_44_SIG_BYTES;
                Ok((
                    UnlockProof::SessionSpend {
                        grant,
                        agent_signature,
                        mldsa44_pubkey,
                        mldsa44_signature,
                    },
                    offset,
                ))
            }
            _ => Err("Unknown UnlockProof tag".to_string()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxInput {
    pub prev_txid: [u8; 32],
    pub prev_vout: u32,
    pub proof: UnlockProof,
}

impl TxInput {
    pub fn outpoint(&self) -> OutPoint {
        OutPoint {
            txid: self.prev_txid,
            vout: self.prev_vout,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutputPayload {
    Lock(LockCondition),
    Anchor(DataAnchor),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxOutput {
    pub value_atomic: u128,
    pub script_version: u8,
    pub payload: OutputPayload,
}

impl TxOutput {
    pub fn p2pkh(value_atomic: u128, script_hash160: [u8; 20]) -> Self {
        Self {
            value_atomic,
            script_version: ScriptVersion::V1Ed25519 as u8,
            payload: OutputPayload::Lock(LockCondition::P2PKH(script_hash160)),
        }
    }

    pub fn hybrid_p2pkh(value_atomic: u128, hybrid_script_hash160: [u8; 20]) -> Self {
        Self {
            value_atomic,
            script_version: ScriptVersion::V2HybridPq as u8,
            payload: OutputPayload::Lock(LockCondition::HybridP2PKH(hybrid_script_hash160)),
        }
    }

    pub fn locked(value_atomic: u128, condition: LockCondition) -> Self {
        let script_version = match &condition {
            LockCondition::HybridP2PKH(_) => ScriptVersion::V2HybridPq as u8,
            _ => ScriptVersion::V1Ed25519 as u8,
        };
        Self {
            value_atomic,
            script_version,
            payload: OutputPayload::Lock(condition),
        }
    }

    pub fn anchor(data: DataAnchor) -> Self {
        Self {
            value_atomic: 0,
            script_version: ScriptVersion::V1Ed25519 as u8,
            payload: OutputPayload::Anchor(data),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedTransaction {
    pub version: u8,
    pub chain_id: u64,
    pub inputs: Vec<TxInput>,
    pub outputs: Vec<TxOutput>,
}

fn verify_multisig_signatures(
    threshold: u8,
    authorized_signers: &[[u8; 20]],
    signatures: &[([u8; 32], [u8; 64])],
    sighash: &[u8; 32],
) -> Result<(), String> {
    if signatures.len() < (threshold as usize) {
        return Err(format!(
            "Insufficient signatures: need {}, got {}",
            threshold,
            signatures.len()
        ));
    }
    if signatures.len() > authorized_signers.len() {
        return Err("Too many signatures provided for MultiSig/Escrow".to_string());
    }
    let mut used_signers = HashSet::with_capacity(signatures.len());
    for (pk, sig) in signatures {
        let signer_h160 = hash160(pk);
        if !authorized_signers.contains(&signer_h160) {
            return Err("Signer public key is not authorized for this MultiSig/Escrow".to_string());
        }
        if !used_signers.insert(signer_h160) {
            return Err("Duplicate signature from the same signer rejected".to_string());
        }
        verify_canonical_for_script(
            pk,
            DOMAIN_TX_MAINNET,
            ScriptVersion::V1Ed25519,
            sighash,
            sig,
        )
        .map_err(|_| "Invalid Ed25519 signature in MultiSig/Escrow".to_string())?;
    }
    Ok(())
}

impl SignedTransaction {
    /// Computes deterministic witness-free sighash so multi-party signers sign the exact same digest.
    pub fn sighash_from_parts(
        version: u8,
        chain_id: u64,
        outpoints: &[OutPoint],
        outputs: &[TxOutput],
    ) -> [u8; 32] {
        let mut h = Sha256::new();
        if version == TX_VERSION_V3 {
            h.update(b"EQX_TX_SIGHASH_V3");
        } else {
            h.update(b"EQX_TX_SIGHASH_V2");
        }
        h.update([version]);
        h.update(&chain_id.to_le_bytes());
        h.update(&(outpoints.len() as u16).to_le_bytes());
        for op in outpoints {
            h.update(&op.txid);
            h.update(&op.vout.to_le_bytes());
        }
        h.update(&(outputs.len() as u16).to_le_bytes());
        for out in outputs {
            h.update(&out.value_atomic.to_le_bytes());
            h.update([out.script_version]);
            match &out.payload {
                OutputPayload::Lock(cond) => {
                    h.update([0x01]);
                    h.update(&cond.encode_bytes());
                }
                OutputPayload::Anchor(anchor) => {
                    h.update([0x02]);
                    h.update(&anchor.encode_bytes());
                }
            }
        }
        h.finalize().into()
    }

    pub fn sighash(&self) -> [u8; 32] {
        let ops: Vec<OutPoint> = self.inputs.iter().map(|i| i.outpoint()).collect();
        Self::sighash_from_parts(self.version, self.chain_id, &ops, &self.outputs)
    }

    /// Computes deterministic witness-free transaction ID (immune to MultiSig/PQ witness malleability).
    pub fn txid(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        if self.version == TX_VERSION_V3 {
            h.update(b"EQX_TXID_V3");
        } else {
            h.update(b"EQX_TXID_V2");
        }
        h.update([self.version]);
        h.update(&self.chain_id.to_le_bytes());
        h.update(&(self.inputs.len() as u16).to_le_bytes());
        for inp in &self.inputs {
            h.update(&inp.prev_txid);
            h.update(&inp.prev_vout.to_le_bytes());
        }
        h.update(&(self.outputs.len() as u16).to_le_bytes());
        for out in &self.outputs {
            h.update(&out.value_atomic.to_le_bytes());
            h.update([out.script_version]);
            match &out.payload {
                OutputPayload::Lock(cond) => {
                    h.update([0x01]);
                    h.update(&cond.encode_bytes());
                }
                OutputPayload::Anchor(anchor) => {
                    h.update([0x02]);
                    h.update(&anchor.encode_bytes());
                }
            }
        }
        h.finalize().into()
    }

    pub fn session_spend_signing_digest(sighash: &[u8; 32], mldsa44_pubkey: &[u8]) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(b"EQX_SESSION_SPEND_PQ_BIND_V1");
        h.update(sighash);
        h.update(&(mldsa44_pubkey.len() as u32).to_le_bytes());
        h.update(mldsa44_pubkey);
        h.finalize().into()
    }

    pub fn sign_transfer(
        seed: &SecretSeed,
        chain_id: u64,
        inputs: Vec<OutPoint>,
        outputs: Vec<TxOutput>,
    ) -> Result<Self, String> {
        if inputs.is_empty() || outputs.is_empty() {
            return Err("Transaction requires at least 1 input and 1 output".to_string());
        }
        let sighash = Self::sighash_from_parts(TX_VERSION_V2, chain_id, &inputs, &outputs);
        let pubkey = seed.public_key_bytes();
        let signature =
            seed.sign_domain_for_script(DOMAIN_TX_MAINNET, ScriptVersion::V1Ed25519, &sighash);

        let signed_inputs = inputs
            .into_iter()
            .map(|op| TxInput {
                prev_txid: op.txid,
                prev_vout: op.vout,
                proof: UnlockProof::P2PKH { pubkey, signature },
            })
            .collect();

        let tx = Self {
            version: TX_VERSION_V2,
            chain_id,
            inputs: signed_inputs,
            outputs,
        };
        tx.verify_structure_and_outputs()?;
        Ok(tx)
    }

    pub fn sign_multisig_spend(
        seeds: &[&SecretSeed],
        condition: LockCondition,
        chain_id: u64,
        inputs: Vec<OutPoint>,
        outputs: Vec<TxOutput>,
    ) -> Result<Self, String> {
        if inputs.is_empty() || outputs.is_empty() {
            return Err("Transaction requires at least 1 input and 1 output".to_string());
        }
        condition.validate()?;
        let is_escrow = matches!(condition, LockCondition::Escrow { .. });
        let is_multisig = matches!(condition, LockCondition::MultiSig { .. });
        if !is_escrow && !is_multisig {
            return Err("Expected MultiSig or Escrow LockCondition".to_string());
        }

        let sighash = Self::sighash_from_parts(TX_VERSION_V2, chain_id, &inputs, &outputs);
        let signatures: Vec<([u8; 32], [u8; 64])> = seeds
            .iter()
            .map(|s| {
                (
                    s.public_key_bytes(),
                    s.sign_domain_for_script(
                        DOMAIN_TX_MAINNET,
                        ScriptVersion::V1Ed25519,
                        &sighash,
                    ),
                )
            })
            .collect();

        let signed_inputs = inputs
            .into_iter()
            .map(|op| TxInput {
                prev_txid: op.txid,
                prev_vout: op.vout,
                proof: if is_escrow {
                    UnlockProof::EscrowRelease {
                        condition: condition.clone(),
                        signatures: signatures.clone(),
                    }
                } else {
                    UnlockProof::MultiSig {
                        condition: condition.clone(),
                        signatures: signatures.clone(),
                    }
                },
            })
            .collect();

        let tx = Self {
            version: TX_VERSION_V2,
            chain_id,
            inputs: signed_inputs,
            outputs,
        };
        tx.verify_structure_and_outputs()?;
        Ok(tx)
    }

    pub fn sign_timelock_spend(
        seed: &SecretSeed,
        unlock_height: u64,
        chain_id: u64,
        inputs: Vec<OutPoint>,
        outputs: Vec<TxOutput>,
    ) -> Result<Self, String> {
        if inputs.is_empty() || outputs.is_empty() {
            return Err("Transaction requires at least 1 input and 1 output".to_string());
        }
        let sighash = Self::sighash_from_parts(TX_VERSION_V2, chain_id, &inputs, &outputs);
        let pubkey = seed.public_key_bytes();
        let signature =
            seed.sign_domain_for_script(DOMAIN_TX_MAINNET, ScriptVersion::V1Ed25519, &sighash);

        let signed_inputs = inputs
            .into_iter()
            .map(|op| TxInput {
                prev_txid: op.txid,
                prev_vout: op.vout,
                proof: UnlockProof::Timelock {
                    unlock_height,
                    pubkey,
                    signature,
                },
            })
            .collect();

        let tx = Self {
            version: TX_VERSION_V2,
            chain_id,
            inputs: signed_inputs,
            outputs,
        };
        tx.verify_structure_and_outputs()?;
        Ok(tx)
    }

    pub fn sign_escrow_refund(
        seed: &SecretSeed,
        condition: LockCondition,
        chain_id: u64,
        inputs: Vec<OutPoint>,
        outputs: Vec<TxOutput>,
    ) -> Result<Self, String> {
        if inputs.is_empty() || outputs.is_empty() {
            return Err("Transaction requires at least 1 input and 1 output".to_string());
        }
        if !matches!(condition, LockCondition::Escrow { .. }) {
            return Err("Expected Escrow LockCondition for refund".to_string());
        }
        condition.validate()?;

        let sighash = Self::sighash_from_parts(TX_VERSION_V2, chain_id, &inputs, &outputs);
        let pubkey = seed.public_key_bytes();
        let signature =
            seed.sign_domain_for_script(DOMAIN_TX_MAINNET, ScriptVersion::V1Ed25519, &sighash);

        let signed_inputs = inputs
            .into_iter()
            .map(|op| TxInput {
                prev_txid: op.txid,
                prev_vout: op.vout,
                proof: UnlockProof::EscrowRefund {
                    condition: condition.clone(),
                    pubkey,
                    signature,
                },
            })
            .collect();

        let tx = Self {
            version: TX_VERSION_V2,
            chain_id,
            inputs: signed_inputs,
            outputs,
        };
        tx.verify_structure_and_outputs()?;
        Ok(tx)
    }

    /// Signs a v3 Post-Quantum Hybrid transaction verifying both Ed25519 and FIPS 204 ML-DSA-44.
    pub fn sign_hybrid_v3_transfer(
        hybrid_kp: &HybridKeyPair,
        chain_id: u64,
        inputs: Vec<OutPoint>,
        outputs: Vec<TxOutput>,
    ) -> Result<Self, String> {
        if inputs.is_empty() || outputs.is_empty() {
            return Err("Transaction requires at least 1 input and 1 output".to_string());
        }
        let sighash = Self::sighash_from_parts(TX_VERSION_V3, chain_id, &inputs, &outputs);
        let ed25519_pubkey = hybrid_kp.ed25519_public_key();
        let mldsa44_pubkey = hybrid_kp.mldsa44_public_key().to_vec();
        let (ed25519_signature, mldsa44_signature) = hybrid_kp
            .sign_hybrid_tx(&sighash)
            .map_err(|_| "Failed to generate hybrid ML-DSA-44 signature".to_string())?;

        let signed_inputs = inputs
            .into_iter()
            .map(|op| TxInput {
                prev_txid: op.txid,
                prev_vout: op.vout,
                proof: UnlockProof::HybridP2PKH {
                    ed25519_pubkey,
                    ed25519_signature,
                    mldsa44_pubkey: mldsa44_pubkey.clone(),
                    mldsa44_signature: mldsa44_signature.clone(),
                },
            })
            .collect();

        let tx = Self {
            version: TX_VERSION_V3,
            chain_id,
            inputs: signed_inputs,
            outputs,
        };
        tx.verify_structure_and_outputs()?;
        Ok(tx)
    }

    /// Signs a v3 Deterministic AI Agent SessionSpend transaction with hybrid Ed25519 + ML-DSA-44 proofs.
    pub fn sign_session_v3_transfer(
        grant: SessionKeyGrant,
        agent_ed_seed: &SecretSeed,
        agent_pq_kp: &MlDsa44KeyPair,
        chain_id: u64,
        inputs: Vec<OutPoint>,
        outputs: Vec<TxOutput>,
    ) -> Result<Self, String> {
        if inputs.is_empty() || outputs.is_empty() {
            return Err("Transaction requires at least 1 input and 1 output".to_string());
        }
        if agent_ed_seed.public_key_bytes() != grant.agent_pubkey {
            return Err("Agent Ed25519 seed does not match SessionKeyGrant agent_pubkey".to_string());
        }
        grant.verify_owner_authorization(chain_id)?;

        let sighash = Self::sighash_from_parts(TX_VERSION_V3, chain_id, &inputs, &outputs);
        let mldsa44_pubkey = agent_pq_kp.public_key_bytes().to_vec();
        let bound_digest = Self::session_spend_signing_digest(&sighash, &mldsa44_pubkey);
        let agent_signature = agent_ed_seed.sign_domain_for_script(
            DOMAIN_PQ_HYBRID_TX_V3,
            ScriptVersion::V2HybridPq,
            &bound_digest,
        );
        let mldsa44_signature = agent_pq_kp
            .sign_domain_for_script(
                DOMAIN_PQ_HYBRID_TX_V3,
                ScriptVersion::V2HybridPq,
                &bound_digest,
            )
            .map_err(|_| "Failed to generate session ML-DSA-44 signature".to_string())?;

        let signed_inputs = inputs
            .into_iter()
            .map(|op| TxInput {
                prev_txid: op.txid,
                prev_vout: op.vout,
                proof: UnlockProof::SessionSpend {
                    grant: grant.clone(),
                    agent_signature,
                    mldsa44_pubkey: mldsa44_pubkey.clone(),
                    mldsa44_signature: mldsa44_signature.clone(),
                },
            })
            .collect();

        let tx = Self {
            version: TX_VERSION_V3,
            chain_id,
            inputs: signed_inputs,
            outputs,
        };
        tx.verify_structure_and_outputs()?;
        Ok(tx)
    }

    pub fn verify_structure_and_outputs(&self) -> Result<(), String> {
        if self.version != TX_VERSION_V2 && self.version != TX_VERSION_V3 {
            return Err(format!("Unsupported transaction version {}", self.version));
        }
        if self.inputs.is_empty() || self.inputs.len() > MAX_TX_IO {
            return Err("Invalid transaction input count".to_string());
        }
        if self.outputs.is_empty() || self.outputs.len() > MAX_TX_IO {
            return Err("Invalid transaction output count".to_string());
        }

        let mut active_session_id: Option<[u8; 32]> = None;
        for inp in &self.inputs {
            match &inp.proof {
                UnlockProof::HybridP2PKH {
                    mldsa44_pubkey,
                    mldsa44_signature,
                    ..
                } => {
                    if self.version != TX_VERSION_V3 {
                        return Err("HybridP2PKH proof requires v3 transaction".to_string());
                    }
                    if mldsa44_pubkey.len() != ML_DSA_44_PK_BYTES
                        || mldsa44_signature.len() != ML_DSA_44_SIG_BYTES
                    {
                        return Err("Invalid ML-DSA-44 key or signature length".to_string());
                    }
                }
                UnlockProof::SessionSpend {
                    grant,
                    mldsa44_pubkey,
                    mldsa44_signature,
                    ..
                } => {
                    if self.version != TX_VERSION_V3 {
                        return Err("SessionSpend proof requires v3 transaction".to_string());
                    }
                    if mldsa44_pubkey.len() != ML_DSA_44_PK_BYTES
                        || mldsa44_signature.len() != ML_DSA_44_SIG_BYTES
                    {
                        return Err("Invalid ML-DSA-44 key or signature length".to_string());
                    }
                    let sid = grant.session_id();
                    if let Some(prev) = active_session_id {
                        if prev != sid {
                            return Err(
                                "Multiple distinct SessionKeyGrants in one tx are not permitted"
                                    .to_string(),
                            );
                        }
                    } else {
                        active_session_id = Some(sid);
                    }
                }
                _ => {
                    if self.version == TX_VERSION_V3 {
                        return Err(
                            "v3 Post-Quantum transactions require HybridP2PKH or SessionSpend proofs on all inputs"
                                .to_string(),
                        );
                    }
                }
            }
        }

        let mut anchor_count = 0usize;
        let mut total_out: u128 = 0;
        for out in &self.outputs {
            let sv = ScriptVersion::from_u8(out.script_version).map_err(|_| {
                format!(
                    "Unsupported output script_version {} (fail-closed reject)",
                    out.script_version
                )
            })?;
            match &out.payload {
                OutputPayload::Lock(cond) => {
                    if out.value_atomic < MIN_UTXO_DUST_EQI {
                        return Err(format!(
                            "Output value {} below MIN_UTXO_DUST_EQI ({})",
                            out.value_atomic, MIN_UTXO_DUST_EQI
                        ));
                    }
                    if out.value_atomic > MAX_SUPPLY_ATOMIC {
                        return Err("Output value exceeds 21,000,000 EQX hard supply cap".to_string());
                    }
                    total_out = total_out
                        .checked_add(out.value_atomic)
                        .ok_or_else(|| "Transaction output sum overflow".to_string())?;
                    if total_out > MAX_SUPPLY_ATOMIC {
                        return Err("Total transaction output exceeds 21,000,000 EQX hard supply cap".to_string());
                    }
                    match cond {
                        LockCondition::HybridP2PKH(_) => {
                            if sv != ScriptVersion::V2HybridPq {
                                return Err(
                                    "HybridP2PKH output requires script_version = 2 (V2HybridPq)"
                                        .to_string(),
                                );
                            }
                        }
                        LockCondition::P2PKH(_)
                        | LockCondition::MultiSig { .. }
                        | LockCondition::Timelock { .. }
                        | LockCondition::Escrow { .. } => {
                            if sv != ScriptVersion::V1Ed25519 {
                                return Err(
                                    "Classical Ed25519 output requires script_version = 1 (V1Ed25519)"
                                        .to_string(),
                                );
                            }
                        }
                    }
                    cond.validate()?;
                }
                OutputPayload::Anchor(anchor) => {
                    if out.value_atomic != 0 {
                        return Err("DataAnchor (OP_RETURN) output must have 0 value".to_string());
                    }
                    anchor.validate()?;
                    anchor_count += 1;
                    if anchor_count > MAX_ANCHORS_PER_TX {
                        return Err("Exceeded max DataAnchor outputs per transaction".to_string());
                    }
                }
            }
        }
        Ok(())
    }

    /// Cryptographically verifies an input's UnlockProof against the UTXO commitment, `ScriptVersion`, & block height.
    pub fn verify_input_proof(
        &self,
        input_idx: usize,
        sighash: &[u8; 32],
        utxo_script_hash160: [u8; 20],
        utxo_script_version: u8,
        eval_height: u64,
    ) -> Result<(), String> {
        let utxo_sv = ScriptVersion::from_u8(utxo_script_version).map_err(|_| {
            format!(
                "Unsupported UTXO script_version {} (fail-closed reject)",
                utxo_script_version
            )
        })?;
        let inp = self
            .inputs
            .get(input_idx)
            .ok_or_else(|| "Input index out of bounds".to_string())?;

        match &inp.proof {
            UnlockProof::P2PKH { pubkey, signature } => {
                if utxo_sv != ScriptVersion::V1Ed25519 {
                    return Err("V1 P2PKH proof cannot spend non-V1 UTXO".to_string());
                }
                if hash160(pubkey) != utxo_script_hash160 {
                    return Err("Input pubkey does not match P2PKH UTXO owner".to_string());
                }
                verify_canonical_for_script(
                    pubkey,
                    DOMAIN_TX_MAINNET,
                    ScriptVersion::V1Ed25519,
                    sighash,
                    signature,
                )
                .map_err(|_| "Invalid P2PKH Ed25519 signature".to_string())
            }
            UnlockProof::MultiSig {
                condition,
                signatures,
            } => {
                if utxo_sv != ScriptVersion::V1Ed25519 {
                    return Err("V1 MultiSig proof cannot spend non-V1 UTXO".to_string());
                }
                condition.validate()?;
                let LockCondition::MultiSig { threshold, signers } = condition else {
                    return Err("MultiSig proof requires MultiSig LockCondition".to_string());
                };
                if condition.script_hash160() != utxo_script_hash160 {
                    return Err("MultiSig condition hash does not match UTXO lock".to_string());
                }
                verify_multisig_signatures(*threshold, signers, signatures, sighash)
            }
            UnlockProof::Timelock {
                unlock_height,
                pubkey,
                signature,
            } => {
                if utxo_sv != ScriptVersion::V1Ed25519 {
                    return Err("V1 Timelock proof cannot spend non-V1 UTXO".to_string());
                }
                if eval_height < *unlock_height {
                    return Err(format!(
                        "Timelock not yet matured: current height {} < unlock height {}",
                        eval_height, unlock_height
                    ));
                }
                let cond = LockCondition::Timelock {
                    unlock_height: *unlock_height,
                    recipient: hash160(pubkey),
                };
                cond.validate()?;
                if cond.script_hash160() != utxo_script_hash160 {
                    return Err("Timelock condition hash does not match UTXO lock".to_string());
                }
                verify_canonical_for_script(
                    pubkey,
                    DOMAIN_TX_MAINNET,
                    ScriptVersion::V1Ed25519,
                    sighash,
                    signature,
                )
                .map_err(|_| "Invalid Timelock Ed25519 signature".to_string())
            }
            UnlockProof::EscrowRelease {
                condition,
                signatures,
            } => {
                if utxo_sv != ScriptVersion::V1Ed25519 {
                    return Err("V1 EscrowRelease proof cannot spend non-V1 UTXO".to_string());
                }
                condition.validate()?;
                let LockCondition::Escrow {
                    threshold, signers, ..
                } = condition
                else {
                    return Err("EscrowRelease proof requires Escrow LockCondition".to_string());
                };
                if condition.script_hash160() != utxo_script_hash160 {
                    return Err("Escrow condition hash does not match UTXO lock".to_string());
                }
                verify_multisig_signatures(*threshold, signers, signatures, sighash)
            }
            UnlockProof::EscrowRefund {
                condition,
                pubkey,
                signature,
            } => {
                if utxo_sv != ScriptVersion::V1Ed25519 {
                    return Err("V1 EscrowRefund proof cannot spend non-V1 UTXO".to_string());
                }
                condition.validate()?;
                let LockCondition::Escrow {
                    refund_height,
                    refund_recipient,
                    ..
                } = condition
                else {
                    return Err("EscrowRefund proof requires Escrow LockCondition".to_string());
                };
                if eval_height < *refund_height {
                    return Err(format!(
                        "Escrow refund not yet matured: current height {} < refund height {}",
                        eval_height, refund_height
                    ));
                }
                if condition.script_hash160() != utxo_script_hash160 {
                    return Err("Escrow condition hash does not match UTXO lock".to_string());
                }
                if hash160(pubkey) != *refund_recipient {
                    return Err("Refund signer does not match Escrow refund_recipient".to_string());
                }
                verify_canonical_for_script(
                    pubkey,
                    DOMAIN_TX_MAINNET,
                    ScriptVersion::V1Ed25519,
                    sighash,
                    signature,
                )
                .map_err(|_| "Invalid EscrowRefund Ed25519 signature".to_string())
            }
            UnlockProof::HybridP2PKH {
                ed25519_pubkey,
                ed25519_signature,
                mldsa44_pubkey,
                mldsa44_signature,
            } => {
                let hybrid_h160 = compute_hybrid_hash160(ed25519_pubkey, mldsa44_pubkey);
                let legacy_h160 = hash160(ed25519_pubkey);
                let hash_ok = match utxo_sv {
                    ScriptVersion::V2HybridPq => utxo_script_hash160 == hybrid_h160,
                    ScriptVersion::V1Ed25519 => {
                        utxo_script_hash160 == hybrid_h160 || utxo_script_hash160 == legacy_h160
                    }
                };
                if !hash_ok {
                    return Err(
                        "HybridP2PKH public keys do not match UTXO owner commitment".to_string(),
                    );
                }
                verify_hybrid_signatures_for_script(
                    ed25519_pubkey,
                    ed25519_signature,
                    mldsa44_pubkey,
                    mldsa44_signature,
                    ScriptVersion::V2HybridPq,
                    sighash,
                )
                .map_err(|_| {
                    "Post-Quantum Hybrid signature verification failed (Ed25519 + ML-DSA-44 required)"
                        .to_string()
                })
            }
            UnlockProof::SessionSpend {
                grant,
                agent_signature,
                mldsa44_pubkey,
                mldsa44_signature,
            } => {
                grant.verify_owner_authorization(self.chain_id)?;
                if eval_height >= grant.expires_at_height {
                    return Err(format!(
                        "Session key expired at height {} (expires_at_height: {})",
                        eval_height, grant.expires_at_height
                    ));
                }
                if grant.owner_hash160() != utxo_script_hash160 {
                    return Err(
                        "SessionSpend UTXO owner does not match SessionKeyGrant owner_pubkey"
                            .to_string(),
                    );
                }
                let bound_digest = Self::session_spend_signing_digest(sighash, mldsa44_pubkey);
                verify_canonical_for_script(
                    &grant.agent_pubkey,
                    DOMAIN_PQ_HYBRID_TX_V3,
                    ScriptVersion::V2HybridPq,
                    &bound_digest,
                    agent_signature,
                )
                .map_err(|_| "Invalid SessionSpend agent Ed25519 signature".to_string())?;
                verify_mldsa44_for_script(
                    mldsa44_pubkey,
                    DOMAIN_PQ_HYBRID_TX_V3,
                    ScriptVersion::V2HybridPq,
                    &bound_digest,
                    mldsa44_signature,
                )
                .map_err(|_| "Invalid SessionSpend ML-DSA-44 signature".to_string())
            }
        }
    }

    /// Computes `(grant, net_spend_atomic)` if any input uses `SessionSpend`.
    /// Net spend equals total session-locked input value minus change returned to `grant.owner_hash160()`.
    pub fn session_spend_request(&self, input_values: &[u128]) -> Option<(SessionKeyGrant, u128)> {
        let mut active_grant: Option<SessionKeyGrant> = None;
        let mut session_input_sum: u128 = 0;

        for (inp, &val) in self.inputs.iter().zip(input_values.iter()) {
            if let UnlockProof::SessionSpend { grant, .. } = &inp.proof {
                if active_grant.is_none() {
                    active_grant = Some(grant.clone());
                }
                session_input_sum = session_input_sum.saturating_add(val);
            }
        }

        let grant = active_grant?;
        let owner_h160 = grant.owner_hash160();
        let owner_change: u128 = self
            .outputs
            .iter()
            .filter_map(|out| match &out.payload {
                OutputPayload::Lock(cond) if cond.script_hash160() == owner_h160 => {
                    Some(out.value_atomic)
                }
                _ => None,
            })
            .fold(0u128, |acc, v| acc.saturating_add(v));

        Some((grant, session_input_sum.saturating_sub(owner_change)))
    }

    /// Call only after all inputs have been verified with `verify_input_proof`.
    pub fn has_signer_hash160(&self, target: &[u8; 20]) -> bool {
        for inp in &self.inputs {
            match &inp.proof {
                UnlockProof::P2PKH { pubkey, .. }
                | UnlockProof::Timelock { pubkey, .. }
                | UnlockProof::EscrowRefund { pubkey, .. } => {
                    if &hash160(pubkey) == target {
                        return true;
                    }
                }
                UnlockProof::MultiSig { signatures, .. }
                | UnlockProof::EscrowRelease { signatures, .. } => {
                    if signatures.iter().any(|(pk, _)| &hash160(pk) == target) {
                        return true;
                    }
                }
                UnlockProof::HybridP2PKH {
                    ed25519_pubkey,
                    mldsa44_pubkey,
                    ..
                } => {
                    if &compute_hybrid_hash160(ed25519_pubkey, mldsa44_pubkey) == target
                        || &hash160(ed25519_pubkey) == target
                    {
                        return true;
                    }
                }
                UnlockProof::SessionSpend { grant, .. } => {
                    if &grant.owner_hash160() == target {
                        return true;
                    }
                }
            }
        }
        false
    }

    pub fn encode_bytes(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(256);
        buf.push(self.version);
        buf.extend_from_slice(&self.chain_id.to_le_bytes());
        buf.extend_from_slice(&(self.inputs.len() as u16).to_le_bytes());
        for inp in &self.inputs {
            buf.extend_from_slice(&inp.prev_txid);
            buf.extend_from_slice(&inp.prev_vout.to_le_bytes());
            buf.extend_from_slice(&inp.proof.encode_bytes());
        }
        buf.extend_from_slice(&(self.outputs.len() as u16).to_le_bytes());
        for out in &self.outputs {
            buf.extend_from_slice(&out.value_atomic.to_le_bytes());
            buf.push(out.script_version);
            match &out.payload {
                OutputPayload::Lock(cond) => {
                    buf.push(0x01);
                    buf.extend_from_slice(&cond.encode_bytes());
                }
                OutputPayload::Anchor(anchor) => {
                    buf.push(0x02);
                    buf.extend_from_slice(&anchor.encode_bytes());
                }
            }
        }
        buf
    }

    pub fn decode_bytes(raw: &[u8]) -> Result<Self, String> {
        if raw.len() < 13 {
            return Err("Transaction payload too short".to_string());
        }
        let version = raw[0];
        if version != TX_VERSION_V2 && version != TX_VERSION_V3 {
            return Err(format!("Unsupported transaction version {}", version));
        }
        let chain_id = u64::from_le_bytes(raw[1..9].try_into().unwrap());
        let in_count = u16::from_le_bytes([raw[9], raw[10]]) as usize;
        if in_count == 0 || in_count > MAX_TX_IO {
            return Err("Invalid input count in encoded transaction".to_string());
        }

        let mut offset = 11usize;
        let mut inputs = Vec::with_capacity(in_count);
        for _ in 0..in_count {
            if raw.len() < offset + 36 {
                return Err("Truncated transaction input".to_string());
            }
            let prev_txid: [u8; 32] = raw[offset..offset + 32].try_into().unwrap();
            let prev_vout = u32::from_le_bytes(raw[offset + 32..offset + 36].try_into().unwrap());
            offset += 36;
            let (proof, consumed) = UnlockProof::decode_bytes(&raw[offset..])?;
            offset += consumed;
            inputs.push(TxInput {
                prev_txid,
                prev_vout,
                proof,
            });
        }

        if raw.len() < offset + 2 {
            return Err("Truncated transaction output count".to_string());
        }
        let out_count = u16::from_le_bytes([raw[offset], raw[offset + 1]]) as usize;
        offset += 2;
        if out_count == 0 || out_count > MAX_TX_IO {
            return Err("Invalid output count in encoded transaction".to_string());
        }

        let mut outputs = Vec::with_capacity(out_count);
        for _ in 0..out_count {
            let need_end = offset
                .checked_add(18)
                .ok_or_else(|| "Output offset overflow".to_string())?;
            if raw.len() < need_end {
                return Err("Truncated transaction output".to_string());
            }
            let value_atomic =
                u128::from_le_bytes(raw[offset..offset + 16].try_into().unwrap());
            let script_version = raw[offset + 16];
            if ScriptVersion::from_u8(script_version).is_err() {
                return Err(format!(
                    "Unsupported output script_version {} in decode (fail-closed)",
                    script_version
                ));
            }
            let payload_tag = raw[offset + 17];
            offset = need_end;
            let payload = match payload_tag {
                0x01 => {
                    let (cond, consumed) = LockCondition::decode_bytes(&raw[offset..])?;
                    offset = offset
                        .checked_add(consumed)
                        .ok_or_else(|| "Output payload offset overflow".to_string())?;
                    OutputPayload::Lock(cond)
                }
                0x02 => {
                    let (anchor, consumed) = DataAnchor::decode_bytes(&raw[offset..])?;
                    offset = offset
                        .checked_add(consumed)
                        .ok_or_else(|| "Output anchor offset overflow".to_string())?;
                    OutputPayload::Anchor(anchor)
                }
                _ => return Err("Unknown output payload tag".to_string()),
            };
            outputs.push(TxOutput {
                value_atomic,
                script_version,
                payload,
            });
        }

        if offset != raw.len() {
            return Err("Trailing garbage bytes in transaction".to_string());
        }

        let tx = Self {
            version,
            chain_id,
            inputs,
            outputs,
        };
        tx.verify_structure_and_outputs()?;
        Ok(tx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_adversarial_supply_cap_overflow_and_zero_value_spam_rejected() {
        let seed = SecretSeed::generate();
        let owner_h160 = hash160(&seed.public_key_bytes());
        let dummy_op = OutPoint {
            txid: [0x11u8; 32],
            vout: 0,
        };

        // 1. Single output exceeding MAX_SUPPLY_ATOMIC must fail structure & decode checks
        let over_max_tx = SignedTransaction {
            version: TX_VERSION_V2,
            chain_id: 9333,
            inputs: vec![TxInput {
                prev_txid: dummy_op.txid,
                prev_vout: dummy_op.vout,
                proof: UnlockProof::P2PKH {
                    pubkey: seed.public_key_bytes(),
                    signature: [0u8; 64],
                },
            }],
            outputs: vec![TxOutput::p2pkh(MAX_SUPPLY_ATOMIC + 1, owner_h160)],
        };
        assert!(over_max_tx.verify_structure_and_outputs().is_err());
        let raw_over = over_max_tx.encode_bytes();
        assert!(SignedTransaction::decode_bytes(&raw_over).is_err());

        // 2. Two individually valid outputs whose sum exceeds MAX_SUPPLY_ATOMIC must be rejected
        let half_plus = (MAX_SUPPLY_ATOMIC / 2) + 1;
        let sum_overflow_tx = SignedTransaction {
            version: TX_VERSION_V2,
            chain_id: 9333,
            inputs: vec![TxInput {
                prev_txid: dummy_op.txid,
                prev_vout: dummy_op.vout,
                proof: UnlockProof::P2PKH {
                    pubkey: seed.public_key_bytes(),
                    signature: [0u8; 64],
                },
            }],
            outputs: vec![
                TxOutput::p2pkh(half_plus, owner_h160),
                TxOutput::p2pkh(half_plus, owner_h160),
            ],
        };
        assert!(sum_overflow_tx.verify_structure_and_outputs().is_err());
        let raw_sum = sum_overflow_tx.encode_bytes();
        assert!(SignedTransaction::decode_bytes(&raw_sum).is_err());

        // 3. u128::MAX addition overflow attack must fail cleanly without panicking
        let u128_overflow_tx = SignedTransaction {
            version: TX_VERSION_V2,
            chain_id: 9333,
            inputs: vec![TxInput {
                prev_txid: dummy_op.txid,
                prev_vout: dummy_op.vout,
                proof: UnlockProof::P2PKH {
                    pubkey: seed.public_key_bytes(),
                    signature: [0u8; 64],
                },
            }],
            outputs: vec![
                TxOutput::p2pkh(u128::MAX, owner_h160),
                TxOutput::p2pkh(1, owner_h160),
            ],
        };
        assert!(u128_overflow_tx.verify_structure_and_outputs().is_err());

        // 4. Zero-value and sub-dust spendable Lock output spam must be rejected
        let zero_lock_tx = SignedTransaction {
            version: TX_VERSION_V2,
            chain_id: 9333,
            inputs: vec![TxInput {
                prev_txid: dummy_op.txid,
                prev_vout: dummy_op.vout,
                proof: UnlockProof::P2PKH {
                    pubkey: seed.public_key_bytes(),
                    signature: [0u8; 64],
                },
            }],
            outputs: vec![TxOutput::p2pkh(0, owner_h160)],
        };
        assert!(zero_lock_tx.verify_structure_and_outputs().is_err());

        let dust_lock_tx = SignedTransaction {
            version: TX_VERSION_V2,
            chain_id: 9333,
            inputs: vec![TxInput {
                prev_txid: dummy_op.txid,
                prev_vout: dummy_op.vout,
                proof: UnlockProof::P2PKH {
                    pubkey: seed.public_key_bytes(),
                    signature: [0u8; 64],
                },
            }],
            outputs: vec![TxOutput::p2pkh(MIN_UTXO_DUST_EQI - 1, owner_h160)],
        };
        assert!(dust_lock_tx.verify_structure_and_outputs().is_err());

        // 5. Unsupported script_version (0 or 3) MUST fail-closed
        for bad_ver in [0u8, 3u8, 255u8] {
            let mut bad_ver_tx = dust_lock_tx.clone();
            bad_ver_tx.outputs[0] = TxOutput {
                value_atomic: MIN_UTXO_DUST_EQI,
                script_version: bad_ver,
                payload: OutputPayload::Lock(LockCondition::P2PKH(owner_h160)),
            };
            assert!(bad_ver_tx.verify_structure_and_outputs().is_err());
            let raw = bad_ver_tx.encode_bytes();
            assert!(SignedTransaction::decode_bytes(&raw).is_err());
        }
    }
}
