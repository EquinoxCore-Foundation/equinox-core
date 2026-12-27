#![allow(dead_code)]
// src/crypto/pq_shield.rs
// Equinox (EQX) L1 — Immortal-Grade Post-Quantum Hash-Based Signature & Vault Commitment Shield
// Architecture: Pure SHA-256d Lamport-Merkle 256-Bit Bitwise Hash Trapdoor (Shor's Algorithm Immune).
// Features: Zero Elliptic-Curve Dependency, Constant-Time Verification & Automatic RAM Zeroization.

use crate::crypto::hash::{constant_time_eq, sha256d, sha256d_tagged, Hash256};
use crate::crypto::keys::{verify_signature, KeyPair, PublicKeyBytes, SignatureBytes};
use crate::crypto::merkle::compute_merkle_root;
use fips204::ml_dsa_44;
use fips204::traits::{KeyGen, SerDes, Signer as PqSigner, Verifier as PqVerifier};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop};

pub const ML_DSA_44_PK_BYTES: usize = ml_dsa_44::PK_LEN;
pub const ML_DSA_44_SK_BYTES: usize = ml_dsa_44::SK_LEN;
pub const ML_DSA_44_SIG_BYTES: usize = ml_dsa_44::SIG_LEN;
const ML_DSA_TX_CTX: &[u8] = b"EQX_ML_DSA_44_V3";
const PQ_HYBRID_MSG_DOMAIN: &[u8] = b"EQX_MAINNET_9333_PQ_HYBRID_V3";

/// পোস্ট-কোয়ান্টাম সিক্রেট সিড ডেরিভেশন ট্যাগ
const PQ_SECRET_SCALAR_TAG: &[u8] = b"EQX_PQ_LAMPORT_SECRET_SCALAR_V1";

/// পোস্ট-কোয়ান্টাম পাবলিক কমিটমেন্ট লিফ ট্যাগ
const PQ_PUBLIC_LEAF_TAG: &[u8] = b"EQX_PQ_LAMPORT_PUBLIC_LEAF_V1";

/// পোস্ট-কোয়ান্টাম মেসেজ ডাইজেস্ট বাইন্ডিং ট্যাগ
const PQ_MESSAGE_BIND_TAG: &[u8] = b"EQX_PQ_LAMPORT_MSG_DIGEST_V1";

/// কোয়ান্টাম-প্রতিরোধী প্রাইভেট কি (RAM-এ কাজ শেষে স্বয়ংক্রিয়ভাবে মুছে যাবে)
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct PostQuantumKeyPair {
    master_seed: Hash256,
    pub public_root: Hash256,
}

/// ২৫৬-বিট মেসেজের জন্য কোয়ান্টাম-প্রতিরোধী হ্যাশ সিগনেচার ও পাবলিক পেয়ার প্রুফ
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostQuantumSignature {
    /// মেসেজের প্রতিটি বিটের (`0` বা `1`) জন্য উদ্ঘাটিত ২৫৬টি প্রি-ইমেজ হ্যাশ
    pub revealed_preimages: Vec<Hash256>,
    /// অপর বিটের ২৫৬টি পাবলিক হ্যাশ (যাতে ভেরিফায়ার সম্পূর্ণ Merkle Root পুনর্গঠন করতে পারে)
    pub sibling_public_hashes: Vec<Hash256>,
}

impl PostQuantumKeyPair {
    /// ৩২-বাইট মাস্টার সিড থেকে ডিটারমিনিস্টিক পোস্ট-কোয়ান্টাম কি-পেয়ার ও Merkle Root পাবলিক কি তৈরি করে
    pub fn from_seed(seed: Hash256) -> Result<Self, String> {
        if seed.iter().all(|&b| b == 0) {
            return Err("পোস্ট-কোয়ান্টাম সিড শূন্য (All-Zero) হতে পারবে না".to_string());
        }

        let mut leaf_commitments = Vec::with_capacity(256);
        for bit_idx in 0..256u16 {
            let mut sk0 = Self::derive_secret_preimage(&seed, bit_idx, 0);
            let mut sk1 = Self::derive_secret_preimage(&seed, bit_idx, 1);

            let pk0 = sha256d_tagged(PQ_PUBLIC_LEAF_TAG, &sk0);
            let pk1 = sha256d_tagged(PQ_PUBLIC_LEAF_TAG, &sk1);

            sk0.zeroize();
            sk1.zeroize();

            leaf_commitments.push(Self::combine_bit_pair_hash(&pk0, &pk1, bit_idx));
        }

        let public_root = compute_merkle_root(&leaf_commitments);
        Ok(Self {
            master_seed: seed,
            public_root,
        })
    }

    #[inline]
    fn derive_secret_preimage(seed: &Hash256, bit_index: u16, branch: u8) -> Hash256 {
        let mut buf = [0u8; 35];
        buf[..32].copy_from_slice(seed);
        buf[32..34].copy_from_slice(&bit_index.to_le_bytes());
        buf[34] = branch;
        sha256d_tagged(PQ_SECRET_SCALAR_TAG, &buf)
    }

    #[inline]
    fn combine_bit_pair_hash(pk0: &Hash256, pk1: &Hash256, bit_index: u16) -> Hash256 {
        let mut buf = [0u8; 66];
        buf[..32].copy_from_slice(pk0);
        buf[32..64].copy_from_slice(pk1);
        buf[64..66].copy_from_slice(&bit_index.to_le_bytes());
        sha256d(&buf)
    }

    /// যেকোনো মেসেজকে কোয়ান্টাম-প্রতিরোধী `SHA-256d` ট্র্যাপডোর দিয়ে সাইন করে
    pub fn sign_quantum_safe(&self, message: &[u8]) -> PostQuantumSignature {
        let msg_digest = sha256d_tagged(PQ_MESSAGE_BIND_TAG, message);

        let mut revealed_preimages = Vec::with_capacity(256);
        let mut sibling_public_hashes = Vec::with_capacity(256);

        for bit_idx in 0..256u16 {
            let byte_pos = (bit_idx / 8) as usize;
            let bit_offset = (bit_idx % 8) as u8;
            let bit_val = (msg_digest[byte_pos] >> bit_offset) & 1;

            let mut sk0 = Self::derive_secret_preimage(&self.master_seed, bit_idx, 0);
            let mut sk1 = Self::derive_secret_preimage(&self.master_seed, bit_idx, 1);

            if bit_val == 0 {
                let pk1 = sha256d_tagged(PQ_PUBLIC_LEAF_TAG, &sk1);
                revealed_preimages.push(sk0);
                sibling_public_hashes.push(pk1);
            } else {
                let pk0 = sha256d_tagged(PQ_PUBLIC_LEAF_TAG, &sk0);
                revealed_preimages.push(sk1);
                sibling_public_hashes.push(pk0);
            }

            sk0.zeroize();
            sk1.zeroize();
        }

        PostQuantumSignature {
            revealed_preimages,
            sibling_public_hashes,
        }
    }

    /// কোয়ান্টাম-প্রতিরোধী সিগনেচার কনস্ট্যান্ট-টাইমে যাচাই করে (১০০% ইলিপটিক-কার্ভমুক্ত)
    pub fn verify_quantum_safe(
        expected_public_root: &Hash256,
        message: &[u8],
        signature: &PostQuantumSignature,
    ) -> bool {
        if signature.revealed_preimages.len() != 256
            || signature.sibling_public_hashes.len() != 256
        {
            return false;
        }

        let msg_digest = sha256d_tagged(PQ_MESSAGE_BIND_TAG, message);
        let mut reconstructed_leaves = Vec::with_capacity(256);

        for bit_idx in 0..256u16 {
            let idx = bit_idx as usize;
            let byte_pos = (bit_idx / 8) as usize;
            let bit_offset = (bit_idx % 8) as u8;
            let bit_val = (msg_digest[byte_pos] >> bit_offset) & 1;

            let hashed_revealed =
                sha256d_tagged(PQ_PUBLIC_LEAF_TAG, &signature.revealed_preimages[idx]);
            let sibling_pub = &signature.sibling_public_hashes[idx];

            let leaf = if bit_val == 0 {
                Self::combine_bit_pair_hash(&hashed_revealed, sibling_pub, bit_idx)
            } else {
                Self::combine_bit_pair_hash(sibling_pub, &hashed_revealed, bit_idx)
            };

            reconstructed_leaves.push(leaf);
        }

        let actual_root = compute_merkle_root(&reconstructed_leaves);
        constant_time_eq(&actual_root, expected_public_root)
    }
}

pub const BLOCKS_PER_DAY: u64 = 5_760;
const SESSION_GRANT_DOMAIN: &[u8] = b"EQX_X402_SESSION_GRANT_V1";
const X402_PAYMENT_DOMAIN: &[u8] = b"EQX_X402_MICROPAY_V1";

#[inline]
fn pq_domain_hash(domain: &[u8], payload: &[u8]) -> [u8; 32] {
    let mut buf = Vec::with_capacity(8 + payload.len());
    buf.extend_from_slice(&(payload.len() as u64).to_le_bytes());
    buf.extend_from_slice(payload);
    sha256d_tagged(domain, &buf)
}

/// Pure-Rust NIST FIPS 204 ML-DSA-44 keypair for v3 Post-Quantum Hybrid signatures.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct MlDsa44KeyPair {
    sk_bytes: Vec<u8>,
    #[zeroize(skip)]
    pk_bytes: Vec<u8>,
}

impl MlDsa44KeyPair {
    pub fn generate() -> Result<Self, String> {
        let (pk, sk) =
            ml_dsa_44::try_keygen().map_err(|e| format!("ML-DSA-44 keygen failed: {}", e))?;
        Ok(Self {
            sk_bytes: sk.into_bytes().to_vec(),
            pk_bytes: pk.into_bytes().to_vec(),
        })
    }

    pub fn from_seed(seed: Hash256) -> Result<Self, String> {
        if seed.iter().all(|&b| b == 0) {
            return Err("ML-DSA-44 seed cannot be all zeros".to_string());
        }
        let (pk, sk) = ml_dsa_44::KG::keygen_from_seed(&seed);
        Ok(Self {
            sk_bytes: sk.into_bytes().to_vec(),
            pk_bytes: pk.into_bytes().to_vec(),
        })
    }

    pub fn public_key_bytes(&self) -> &[u8] {
        &self.pk_bytes
    }

    pub fn sign_domain(&self, domain: &[u8], payload: &[u8]) -> Result<Vec<u8>, String> {
        let mut sk_arr: [u8; ML_DSA_44_SK_BYTES] = self
            .sk_bytes
            .as_slice()
            .try_into()
            .map_err(|_| "Corrupt ML-DSA-44 secret key length".to_string())?;
        let sk_res = ml_dsa_44::PrivateKey::try_from_bytes(sk_arr);
        sk_arr.zeroize();
        let sk = sk_res.map_err(|_| "Invalid ML-DSA-44 secret key".to_string())?;
        let digest = pq_domain_hash(domain, payload);
        let sig = sk
            .try_sign(&digest, ML_DSA_TX_CTX)
            .map_err(|e| format!("ML-DSA-44 sign failed: {}", e))?;
        Ok(sig.to_vec())
    }
}

pub fn verify_mldsa44(
    public_key_bytes: &[u8],
    domain: &[u8],
    payload: &[u8],
    signature_bytes: &[u8],
) -> bool {
    let Ok(pk_arr) = <[u8; ML_DSA_44_PK_BYTES]>::try_from(public_key_bytes) else {
        return false;
    };
    let Ok(sig_arr) = <[u8; ML_DSA_44_SIG_BYTES]>::try_from(signature_bytes) else {
        return false;
    };
    let Ok(pk) = ml_dsa_44::PublicKey::try_from_bytes(pk_arr) else {
        return false;
    };
    let digest = pq_domain_hash(domain, payload);
    pk.verify(&digest, &sig_arr, ML_DSA_TX_CTX)
}

/// Hybrid classical Ed25519 + NIST ML-DSA-44 keypair for Transaction v3.
pub struct HybridKeyPair {
    pub ed25519: KeyPair,
    pub mldsa44: MlDsa44KeyPair,
}

impl HybridKeyPair {
    pub fn generate() -> Result<Self, String> {
        Ok(Self {
            ed25519: KeyPair::generate(),
            mldsa44: MlDsa44KeyPair::generate()?,
        })
    }

    #[inline]
    fn bind_script_version(script_version: u8, message: &[u8]) -> Vec<u8> {
        let mut buf = Vec::with_capacity(1 + message.len());
        buf.push(script_version);
        buf.extend_from_slice(message);
        buf
    }

    pub fn sign_hybrid(&self, message: &[u8]) -> Result<(SignatureBytes, Vec<u8>), String> {
        self.sign_hybrid_for_script(message, 2)
    }

    pub fn sign_hybrid_for_script(
        &self,
        message: &[u8],
        script_version: u8,
    ) -> Result<(SignatureBytes, Vec<u8>), String> {
        let scoped = Self::bind_script_version(script_version, message);
        let digest = pq_domain_hash(PQ_HYBRID_MSG_DOMAIN, &scoped);
        let ed_sig = self.ed25519.sign(&digest);
        let pq_sig = self.mldsa44.sign_domain(PQ_HYBRID_MSG_DOMAIN, &scoped)?;
        Ok((ed_sig, pq_sig))
    }
}

pub fn verify_hybrid_signatures(
    ed25519_pubkey: &PublicKeyBytes,
    ed25519_signature: &SignatureBytes,
    mldsa44_pubkey: &[u8],
    mldsa44_signature: &[u8],
    message: &[u8],
) -> bool {
    verify_hybrid_signatures_for_script(
        ed25519_pubkey,
        ed25519_signature,
        mldsa44_pubkey,
        mldsa44_signature,
        message,
        2,
    )
}

pub fn verify_hybrid_signatures_for_script(
    ed25519_pubkey: &PublicKeyBytes,
    ed25519_signature: &SignatureBytes,
    mldsa44_pubkey: &[u8],
    mldsa44_signature: &[u8],
    message: &[u8],
    script_version: u8,
) -> bool {
    let scoped = HybridKeyPair::bind_script_version(script_version, message);
    let digest = pq_domain_hash(PQ_HYBRID_MSG_DOMAIN, &scoped);
    verify_signature(ed25519_pubkey, &digest, ed25519_signature)
        && verify_mldsa44(mldsa44_pubkey, PQ_HYBRID_MSG_DOMAIN, &scoped, mldsa44_signature)
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionKeyGrant {
    pub owner_pubkey: PublicKeyBytes,
    pub agent_pubkey: PublicKeyBytes,
    pub max_spend_per_day: u64,
    pub total_spend_cap: u64,
    pub expires_at_height: u64,
    pub chain_id: u64,
    pub owner_signature: Vec<u8>,
}

impl SessionKeyGrant {
    pub fn signing_payload(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(128);
        buf.extend_from_slice(SESSION_GRANT_DOMAIN);
        buf.extend_from_slice(&self.chain_id.to_le_bytes());
        buf.extend_from_slice(&self.owner_pubkey);
        buf.extend_from_slice(&self.agent_pubkey);
        buf.extend_from_slice(&self.max_spend_per_day.to_le_bytes());
        buf.extend_from_slice(&self.total_spend_cap.to_le_bytes());
        buf.extend_from_slice(&self.expires_at_height.to_le_bytes());
        buf
    }

    pub fn sign_grant(
        owner_kp: &KeyPair,
        agent_pubkey: PublicKeyBytes,
        max_spend_per_day: u64,
        total_spend_cap: u64,
        expires_at_height: u64,
        chain_id: u64,
    ) -> Result<Self, String> {
        let mut grant = Self {
            owner_pubkey: owner_kp.public_key(),
            agent_pubkey,
            max_spend_per_day,
            total_spend_cap,
            expires_at_height,
            chain_id,
            owner_signature: Vec::new(),
        };
        grant.validate_bounds()?;
        let digest = pq_domain_hash(SESSION_GRANT_DOMAIN, &grant.signing_payload());
        grant.owner_signature = owner_kp.sign(&digest).to_vec();
        Ok(grant)
    }

    pub fn validate_bounds(&self) -> Result<(), String> {
        if self.owner_pubkey.iter().all(|&b| b == 0)
            || self.agent_pubkey.iter().all(|&b| b == 0)
        {
            return Err("SessionKeyGrant pubkeys cannot be zero".to_string());
        }
        if self.max_spend_per_day == 0 || self.total_spend_cap < self.max_spend_per_day {
            return Err("Invalid SessionKeyGrant spend caps".to_string());
        }
        if self.expires_at_height == 0 {
            return Err("SessionKeyGrant expires_at_height must be > 0".to_string());
        }
        Ok(())
    }

    pub fn verify_owner_authorization(&self, expected_chain_id: u64) -> Result<(), String> {
        if self.chain_id != expected_chain_id {
            return Err("SessionKeyGrant chain_id mismatch".to_string());
        }
        self.validate_bounds()?;
        let sig_arr: SignatureBytes = self
            .owner_signature
            .as_slice()
            .try_into()
            .map_err(|_| "Invalid SessionKeyGrant owner signature length".to_string())?;
        let digest = pq_domain_hash(SESSION_GRANT_DOMAIN, &self.signing_payload());
        if verify_signature(&self.owner_pubkey, &digest, &sig_arr) {
            Ok(())
        } else {
            Err("SessionKeyGrant owner signature verification failed".to_string())
        }
    }

    pub fn session_id(&self) -> Hash256 {
        let mut buf = self.signing_payload();
        buf.extend_from_slice(&self.owner_signature);
        sha256d_tagged(b"EQX_SESSION_ID_V1", &buf)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionKeyRecord {
    pub grant: SessionKeyGrant,
    pub spent_today: u64,
    pub current_day_index: u64,
    pub total_spent: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSpendTracker {
    pub grants: std::collections::BTreeMap<Hash256, SessionKeyRecord>,
}

impl SessionSpendTracker {
    pub fn register_grant(
        &mut self,
        grant: SessionKeyGrant,
        current_height: u64,
        expected_chain_id: u64,
    ) -> Result<Hash256, String> {
        grant.verify_owner_authorization(expected_chain_id)?;
        if current_height >= grant.expires_at_height {
            return Err("SessionKeyGrant already expired".to_string());
        }
        let sid = grant.session_id();
        self.grants.entry(sid).or_insert(SessionKeyRecord {
            grant,
            spent_today: 0,
            current_day_index: current_height / BLOCKS_PER_DAY,
            total_spent: 0,
        });
        Ok(sid)
    }

    pub fn record_spend(
        &mut self,
        grant: &SessionKeyGrant,
        spend_amount: u64,
        eval_height: u64,
        expected_chain_id: u64,
    ) -> Result<(u64, u64), String> {
        grant.verify_owner_authorization(expected_chain_id)?;
        let sid = grant.session_id();
        let day_idx = eval_height / BLOCKS_PER_DAY;
        let rec = self.grants.entry(sid).or_insert_with(|| SessionKeyRecord {
            grant: grant.clone(),
            spent_today: 0,
            current_day_index: day_idx,
            total_spent: 0,
        });
        if eval_height >= rec.grant.expires_at_height {
            return Err("Session key expired".to_string());
        }
        if day_idx < rec.current_day_index {
            return Err("Non-monotonic session eval_height regression rejected".to_string());
        }
        let day_spent = if rec.current_day_index == day_idx {
            rec.spent_today
        } else {
            0
        };
        let next_day = day_spent
            .checked_add(spend_amount)
            .ok_or_else(|| "Session daily spend overflow".to_string())?;
        if next_day > rec.grant.max_spend_per_day {
            return Err("Session key daily spend limit exceeded".to_string());
        }
        let next_total = rec
            .total_spent
            .checked_add(spend_amount)
            .ok_or_else(|| "Session total spend overflow".to_string())?;
        if next_total > rec.grant.total_spend_cap {
            return Err("Session key total spend cap exceeded".to_string());
        }
        rec.current_day_index = day_idx;
        rec.spent_today = next_day;
        rec.total_spent = next_total;
        Ok((
            rec.grant.max_spend_per_day - next_day,
            rec.grant.total_spend_cap - next_total,
        ))
    }

    pub fn record_spend_by_id(
        &mut self,
        session_id: &Hash256,
        spend_amount: u64,
        eval_height: u64,
    ) -> Result<(u64, u64), String> {
        let rec = self
            .grants
            .get_mut(session_id)
            .ok_or_else(|| "Unknown SessionKeyGrant".to_string())?;
        let grant_clone = rec.grant.clone();
        let chain_id = grant_clone.chain_id;
        self.record_spend(&grant_clone, spend_amount, eval_height, chain_id)
    }
}

pub fn x402_payment_payload(
    chain_id: u64,
    session_id: &Hash256,
    recipient: &str,
    amount_atomic: u64,
    nonce: &str,
    resource: &str,
) -> Vec<u8> {
    let mut buf = Vec::with_capacity(96 + recipient.len() + nonce.len() + resource.len());
    buf.extend_from_slice(X402_PAYMENT_DOMAIN);
    buf.extend_from_slice(&chain_id.to_le_bytes());
    buf.extend_from_slice(session_id);
    buf.extend_from_slice(&(recipient.len() as u32).to_le_bytes());
    buf.extend_from_slice(recipient.as_bytes());
    buf.extend_from_slice(&amount_atomic.to_le_bytes());
    buf.extend_from_slice(&(nonce.len() as u32).to_le_bytes());
    buf.extend_from_slice(nonce.as_bytes());
    buf.extend_from_slice(&(resource.len() as u32).to_le_bytes());
    buf.extend_from_slice(resource.as_bytes());
    buf
}

pub fn sign_x402_agent_payment(
    agent_kp: &KeyPair,
    chain_id: u64,
    session_id: &Hash256,
    recipient: &str,
    amount_atomic: u64,
    nonce: &str,
    resource: &str,
) -> SignatureBytes {
    let msg = x402_payment_payload(chain_id, session_id, recipient, amount_atomic, nonce, resource);
    let digest = pq_domain_hash(X402_PAYMENT_DOMAIN, &msg);
    agent_kp.sign(&digest)
}

pub fn verify_x402_agent_payment(
    agent_pubkey: &PublicKeyBytes,
    chain_id: u64,
    session_id: &Hash256,
    recipient: &str,
    amount_atomic: u64,
    nonce: &str,
    resource: &str,
    sig: &SignatureBytes,
) -> bool {
    let msg = x402_payment_payload(chain_id, session_id, recipient, amount_atomic, nonce, resource);
    let digest = pq_domain_hash(X402_PAYMENT_DOMAIN, &msg);
    verify_signature(agent_pubkey, &digest, sig)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_post_quantum_lamport_merkle_signature_roundtrip() {
        let seed = [0x77u8; 32];
        let pq_kp = PostQuantumKeyPair::from_seed(seed).unwrap();
        let message = b"Equinox L1 Immortal Genesis Vault Transfer 100000 EQX";

        let sig = pq_kp.sign_quantum_safe(message);
        assert!(PostQuantumKeyPair::verify_quantum_safe(
            &pq_kp.public_root,
            message,
            &sig
        ));

        // মেসেজের ১টি অক্ষর বদলালেও সিগনেচার সাথে সাথে ব্যর্থ হবে
        let tampered_msg = b"Equinox L1 Immortal Genesis Vault Transfer 900000 EQX";
        assert!(!PostQuantumKeyPair::verify_quantum_safe(
            &pq_kp.public_root,
            tampered_msg,
            &sig
        ));
    }
}
