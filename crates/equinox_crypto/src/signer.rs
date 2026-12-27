#![forbid(unsafe_code)]

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use rand_core::{OsRng, RngCore};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zeroize::{Zeroize, ZeroizeOnDrop};

use crate::CryptoError;
pub use equinox_consensus::ScriptVersion;

pub const DOMAIN_TX_MAINNET: &[u8] = b"EQX_MAINNET_9333_TX_V1";
pub const DOMAIN_BFT_VOTE_MAINNET: &[u8] = b"EQX_MAINNET_9333_BFT_V1";
const DOMAIN_SCRIPT_PREFIX: &[u8] = b"EQX_SCRIPT_VER_V1";

/// Constant-time byte-slice comparison for bearer tokens and authentication secrets.
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

/// Double-SHA256 with explicit domain tag and length prefix to block cross-chain replay attacks.
pub fn domain_hash(domain: &[u8], payload: &[u8]) -> [u8; 32] {
    let mut h1 = Sha256::new();
    h1.update(domain);
    h1.update(&(payload.len() as u64).to_le_bytes());
    h1.update(payload);
    let first = h1.finalize();

    let mut h2 = Sha256::new();
    h2.update(first);
    h2.finalize().into()
}

/// Double-SHA256 with explicit `ScriptVersion` byte embedded in the signing pre-image,
/// making V1 signatures cryptographically unreplayable on V2 outputs and vice versa.
pub fn domain_hash_with_script_version(
    domain: &[u8],
    script_version: ScriptVersion,
    payload: &[u8],
) -> [u8; 32] {
    let mut h1 = Sha256::new();
    h1.update(DOMAIN_SCRIPT_PREFIX);
    h1.update(&[script_version.as_u8()]);
    h1.update(domain);
    h1.update(&(payload.len() as u64).to_le_bytes());
    h1.update(payload);
    let first = h1.finalize();

    let mut h2 = Sha256::new();
    h2.update(first);
    h2.finalize().into()
}

/// 32-byte Ed25519 secret seed automatically wiped from RAM on drop.
#[derive(Zeroize, ZeroizeOnDrop)]
pub struct SecretSeed([u8; 32]);

impl SecretSeed {
    pub fn generate() -> Self {
        let mut bytes = [0u8; 32];
        OsRng.fill_bytes(&mut bytes);
        Self(bytes)
    }

    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }

    pub fn public_key_bytes(&self) -> [u8; 32] {
        let sk = SigningKey::from_bytes(&self.0);
        sk.verifying_key().to_bytes()
    }

    pub fn sign_domain(&self, domain: &[u8], payload: &[u8]) -> [u8; 64] {
        let sk = SigningKey::from_bytes(&self.0);
        let digest = domain_hash(domain, payload);
        sk.sign(&digest).to_bytes()
    }

    pub fn sign_domain_for_script(
        &self,
        domain: &[u8],
        script_version: ScriptVersion,
        payload: &[u8],
    ) -> [u8; 64] {
        let sk = SigningKey::from_bytes(&self.0);
        let digest = domain_hash_with_script_version(domain, script_version, payload);
        sk.sign(&digest).to_bytes()
    }
}

/// Strict canonical Ed25519 verification rejecting malleable signatures and small-order points.
pub fn verify_canonical(
    public_key: &[u8; 32],
    domain: &[u8],
    payload: &[u8],
    signature_bytes: &[u8; 64],
) -> Result<(), CryptoError> {
    let vk = VerifyingKey::from_bytes(public_key).map_err(|_| CryptoError::InvalidPublicKey)?;
    let sig = Signature::from_bytes(signature_bytes);
    let digest = domain_hash(domain, payload);
    vk.verify_strict(&digest, &sig)
        .map_err(|_| CryptoError::InvalidSignature)
}

/// Canonical Ed25519 verification bound strictly to a consensus `ScriptVersion`.
pub fn verify_canonical_for_script(
    public_key: &[u8; 32],
    domain: &[u8],
    script_version: ScriptVersion,
    payload: &[u8],
    signature_bytes: &[u8; 64],
) -> Result<(), CryptoError> {
    let vk = VerifyingKey::from_bytes(public_key).map_err(|_| CryptoError::InvalidPublicKey)?;
    let sig = Signature::from_bytes(signature_bytes);
    let digest = domain_hash_with_script_version(domain, script_version, payload);
    vk.verify_strict(&digest, &sig)
        .map_err(|_| CryptoError::InvalidSignature)
}
