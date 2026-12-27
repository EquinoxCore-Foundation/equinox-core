#![forbid(unsafe_code)]

use fips204::ml_dsa_44;
use fips204::traits::{KeyGen, SerDes, Signer, Verifier};
use rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::address::hash160;
use crate::signer::{
    domain_hash, domain_hash_with_script_version, verify_canonical_for_script, ScriptVersion,
    SecretSeed,
};
use crate::CryptoError;

pub const ML_DSA_44_PK_BYTES: usize = ml_dsa_44::PK_LEN;
pub const ML_DSA_44_SK_BYTES: usize = ml_dsa_44::SK_LEN;
pub const ML_DSA_44_SIG_BYTES: usize = ml_dsa_44::SIG_LEN;

pub const DOMAIN_PQ_HYBRID_TX_V3: &[u8] = b"EQX_MAINNET_9333_PQ_HYBRID_V3";
pub const DOMAIN_SESSION_GRANT_V1: &[u8] = b"EQX_X402_SESSION_GRANT_V1";
pub const DOMAIN_X402_PAYMENT_V1: &[u8] = b"EQX_X402_MICROPAY_V1";
const ML_DSA_CONTEXT: &[u8] = b"EQX_ML_DSA_44_V3";

/// Computes canonical 20-byte UTXO script commitment for a hybrid (Ed25519 + ML-DSA-44) keypair.
pub fn compute_hybrid_hash160(ed25519_pubkey: &[u8; 32], mldsa44_pubkey: &[u8]) -> [u8; 20] {
    let mut h = Sha256::new();
    h.update(b"EQX_HYBRID_PQ_ADDR_V3");
    h.update(ed25519_pubkey);
    h.update(&(mldsa44_pubkey.len() as u32).to_le_bytes());
    h.update(mldsa44_pubkey);
    let digest: [u8; 32] = h.finalize().into();
    hash160(&digest)
}

/// Pure-Rust NIST FIPS 204 ML-DSA-44 signing keypair with automatic RAM zeroization.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct MlDsa44KeyPair {
    sk_bytes: Vec<u8>,
    #[zeroize(skip)]
    pk_bytes: Vec<u8>,
}

impl MlDsa44KeyPair {
    pub fn generate() -> Result<Self, CryptoError> {
        let mut seed = [0u8; 32];
        OsRng.fill_bytes(&mut seed);
        let kp = Self::from_seed(seed);
        seed.zeroize();
        kp
    }

    pub fn from_seed(seed: [u8; 32]) -> Result<Self, CryptoError> {
        if seed.iter().all(|&b| b == 0) {
            return Err(CryptoError::KeyGenFailed);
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

    pub fn sign_domain(&self, domain: &[u8], payload: &[u8]) -> Result<Vec<u8>, CryptoError> {
        let mut sk_arr: [u8; ML_DSA_44_SK_BYTES] = self
            .sk_bytes
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::SigningFailed)?;
        let sk_res = ml_dsa_44::PrivateKey::try_from_bytes(sk_arr);
        sk_arr.zeroize();
        let sk = sk_res.map_err(|_| CryptoError::SigningFailed)?;
        let digest = domain_hash(domain, payload);
        let sig = sk
            .try_sign(&digest, ML_DSA_CONTEXT)
            .map_err(|_| CryptoError::SigningFailed)?;
        Ok(sig.to_vec())
    }

    pub fn sign_domain_for_script(
        &self,
        domain: &[u8],
        script_version: ScriptVersion,
        payload: &[u8],
    ) -> Result<Vec<u8>, CryptoError> {
        let mut sk_arr: [u8; ML_DSA_44_SK_BYTES] = self
            .sk_bytes
            .as_slice()
            .try_into()
            .map_err(|_| CryptoError::SigningFailed)?;
        let sk_res = ml_dsa_44::PrivateKey::try_from_bytes(sk_arr);
        sk_arr.zeroize();
        let sk = sk_res.map_err(|_| CryptoError::SigningFailed)?;
        let digest = domain_hash_with_script_version(domain, script_version, payload);
        let sig = sk
            .try_sign(&digest, ML_DSA_CONTEXT)
            .map_err(|_| CryptoError::SigningFailed)?;
        Ok(sig.to_vec())
    }
}

/// Verifies a pure-Rust FIPS 204 ML-DSA-44 signature over domain-separated digest.
pub fn verify_mldsa44(
    public_key_bytes: &[u8],
    domain: &[u8],
    payload: &[u8],
    signature_bytes: &[u8],
) -> Result<(), CryptoError> {
    if public_key_bytes.len() != ML_DSA_44_PK_BYTES || signature_bytes.len() != ML_DSA_44_SIG_BYTES {
        return Err(CryptoError::InvalidSignature);
    }
    let pk_arr: [u8; ML_DSA_44_PK_BYTES] = public_key_bytes
        .try_into()
        .map_err(|_| CryptoError::InvalidPublicKey)?;
    let pk = ml_dsa_44::PublicKey::try_from_bytes(pk_arr)
        .map_err(|_| CryptoError::InvalidPublicKey)?;
    let sig_arr: [u8; ML_DSA_44_SIG_BYTES] = signature_bytes
        .try_into()
        .map_err(|_| CryptoError::InvalidSignature)?;
    let digest = domain_hash(domain, payload);
    if pk.verify(&digest, &sig_arr, ML_DSA_CONTEXT) {
        Ok(())
    } else {
        Err(CryptoError::InvalidSignature)
    }
}

/// Verifies a pure-Rust FIPS 204 ML-DSA-44 signature bound to a consensus `ScriptVersion`.
pub fn verify_mldsa44_for_script(
    public_key_bytes: &[u8],
    domain: &[u8],
    script_version: ScriptVersion,
    payload: &[u8],
    signature_bytes: &[u8],
) -> Result<(), CryptoError> {
    if public_key_bytes.len() != ML_DSA_44_PK_BYTES || signature_bytes.len() != ML_DSA_44_SIG_BYTES {
        return Err(CryptoError::InvalidSignature);
    }
    let pk_arr: [u8; ML_DSA_44_PK_BYTES] = public_key_bytes
        .try_into()
        .map_err(|_| CryptoError::InvalidPublicKey)?;
    let pk = ml_dsa_44::PublicKey::try_from_bytes(pk_arr)
        .map_err(|_| CryptoError::InvalidPublicKey)?;
    let sig_arr: [u8; ML_DSA_44_SIG_BYTES] = signature_bytes
        .try_into()
        .map_err(|_| CryptoError::InvalidSignature)?;
    let digest = domain_hash_with_script_version(domain, script_version, payload);
    if pk.verify(&digest, &sig_arr, ML_DSA_CONTEXT) {
        Ok(())
    } else {
        Err(CryptoError::InvalidSignature)
    }
}

/// Hybrid classical Ed25519 + NIST ML-DSA-44 keypair for v3 post-quantum transactions.
pub struct HybridKeyPair {
    pub ed25519: SecretSeed,
    pub mldsa44: MlDsa44KeyPair,
}

impl HybridKeyPair {
    pub fn generate() -> Result<Self, CryptoError> {
        let ed25519 = SecretSeed::generate();
        let mldsa44 = MlDsa44KeyPair::generate()?;
        Ok(Self { ed25519, mldsa44 })
    }

    pub fn from_master_seed(master_seed: [u8; 32]) -> Result<Self, CryptoError> {
        if master_seed.iter().all(|&b| b == 0) {
            return Err(CryptoError::KeyGenFailed);
        }
        let mut h_ed = Sha256::new();
        h_ed.update(b"EQX_HYBRID_ED25519_SEED_V3");
        h_ed.update(&master_seed);
        let mut ed_seed: [u8; 32] = h_ed.finalize().into();

        let mut h_pq = Sha256::new();
        h_pq.update(b"EQX_HYBRID_MLDSA44_SEED_V3");
        h_pq.update(&master_seed);
        let mut pq_seed: [u8; 32] = h_pq.finalize().into();

        let ed25519 = SecretSeed::from_bytes(ed_seed);
        let mldsa44 = MlDsa44KeyPair::from_seed(pq_seed)?;
        ed_seed.zeroize();
        pq_seed.zeroize();
        Ok(Self { ed25519, mldsa44 })
    }

    pub fn ed25519_public_key(&self) -> [u8; 32] {
        self.ed25519.public_key_bytes()
    }

    pub fn mldsa44_public_key(&self) -> &[u8] {
        self.mldsa44.public_key_bytes()
    }

    pub fn hybrid_script_hash160(&self) -> [u8; 20] {
        compute_hybrid_hash160(&self.ed25519_public_key(), self.mldsa44_public_key())
    }

    pub fn sign_hybrid_tx(&self, sighash: &[u8; 32]) -> Result<([u8; 64], Vec<u8>), CryptoError> {
        let ed_sig = self.ed25519.sign_domain_for_script(
            DOMAIN_PQ_HYBRID_TX_V3,
            ScriptVersion::V2HybridPq,
            sighash,
        );
        let pq_sig = self.mldsa44.sign_domain_for_script(
            DOMAIN_PQ_HYBRID_TX_V3,
            ScriptVersion::V2HybridPq,
            sighash,
        )?;
        Ok((ed_sig, pq_sig))
    }
}

/// Verifies BOTH classical Ed25519 AND NIST ML-DSA-44 signatures simultaneously;
/// rejects the payload if either verification fails. Both signatures commit to `ScriptVersion::V2HybridPq`.
pub fn verify_hybrid_signatures(
    ed25519_pubkey: &[u8; 32],
    ed25519_signature: &[u8; 64],
    mldsa44_pubkey: &[u8],
    mldsa44_signature: &[u8],
    sighash: &[u8; 32],
) -> Result<(), CryptoError> {
    verify_canonical_for_script(
        ed25519_pubkey,
        DOMAIN_PQ_HYBRID_TX_V3,
        ScriptVersion::V2HybridPq,
        sighash,
        ed25519_signature,
    )?;
    verify_mldsa44_for_script(
        mldsa44_pubkey,
        DOMAIN_PQ_HYBRID_TX_V3,
        ScriptVersion::V2HybridPq,
        sighash,
        mldsa44_signature,
    )?;
    Ok(())
}

/// Verifies hybrid signatures with caller-supplied `script_version` (e.g. strict rejection of V1).
pub fn verify_hybrid_signatures_for_script(
    ed25519_pubkey: &[u8; 32],
    ed25519_signature: &[u8; 64],
    mldsa44_pubkey: &[u8],
    mldsa44_signature: &[u8],
    script_version: ScriptVersion,
    sighash: &[u8; 32],
) -> Result<(), CryptoError> {
    if script_version != ScriptVersion::V2HybridPq {
        return Err(CryptoError::InvalidSignature);
    }
    verify_hybrid_signatures(
        ed25519_pubkey,
        ed25519_signature,
        mldsa44_pubkey,
        mldsa44_signature,
        sighash,
    )
}
