#![forbid(unsafe_code)]

use std::collections::HashSet;

use argon2::{Algorithm, Argon2, Params, Version};
use sha2::{Digest, Sha256};

use crate::tx::SignedTransaction;

pub const MAX_BLOCK_TXS: usize = 500;
/// Canonical maximum encoded block size (60,000 bytes), matching `MAX_SYNC_PAYLOAD_BYTES`.
pub const MAX_BLOCK_BYTES: usize = equinox_network::protocol::MAX_BLOCK_BYTES;
/// Maximum size of a single transaction (58,000 bytes) so header + coinbase + tx never exceeds `MAX_BLOCK_BYTES`.
pub const MAX_SINGLE_TX_BYTES: usize = 58_000;
/// Fixed binary header size of an encoded `FullBlock` (before per-transaction records).
pub const BLOCK_HEADER_OVERHEAD_BYTES: usize = 174;
const MERKLE_INTERNAL_NODE_TAG: u8 = 0x01;

#[inline]
fn sha256d(data: &[u8]) -> [u8; 32] {
    let first = Sha256::digest(data);
    Sha256::digest(&first).into()
}

#[inline]
fn hash_merkle_pair(left: &[u8; 32], right: &[u8; 32]) -> [u8; 32] {
    let mut combined = [0u8; 65];
    combined[0] = MERKLE_INTERNAL_NODE_TAG;
    combined[1..33].copy_from_slice(left);
    combined[33..65].copy_from_slice(right);
    sha256d(&combined)
}

/// Returns `true` if two or more transactions in `txs` share the same `txid` (CVE-2012-2459 guard).
pub fn has_duplicate_txs(txs: &[SignedTransaction]) -> bool {
    let mut seen = HashSet::with_capacity(txs.len());
    for tx in txs {
        if !seen.insert(tx.txid()) {
            return true;
        }
    }
    false
}

/// Computes the canonical domain-separated double-SHA256 Merkle root of block transactions,
/// matching `src/primitives/block.rs` (`compute_merkle_root`).
pub fn compute_tx_merkle_root(txs: &[SignedTransaction]) -> [u8; 32] {
    if txs.is_empty() {
        return [0u8; 32];
    }
    let tx_hashes: Vec<[u8; 32]> = txs.iter().map(|tx| tx.txid()).collect();
    let mut seen = HashSet::with_capacity(tx_hashes.len());
    for h in &tx_hashes {
        if !seen.insert(*h) {
            return [0u8; 32];
        }
    }
    if tx_hashes.len() == 1 {
        return tx_hashes[0];
    }

    let mut current_level = tx_hashes;
    while current_level.len() > 1 {
        if current_level.len() % 2 != 0 {
            let last = *current_level.last().unwrap();
            current_level.push(last);
        }
        current_level = current_level
            .chunks(2)
            .map(|pair| hash_merkle_pair(&pair[0], &pair[1]))
            .collect();
    }
    current_level[0]
}

/// Memory-hard ASIC-resistant PoW parameters:
/// - Live Testnet/Mainnet: 16 MiB RAM per hash (blocks SHA-256 ASICs completely)
/// - Debug unit tests: 256 KiB RAM per hash (same Argon2id algorithm, fast CI execution)
#[cfg(not(test))]
pub const POW_MEMORY_KIB: u32 = 16_384;
#[cfg(test)]
pub const POW_MEMORY_KIB: u32 = 256;

pub const POW_TIME_COST: u32 = 1;
pub const POW_LANES: u32 = 1;

/// Computes deterministic Memory-Hard Argon2id PoW header hash shared by Miner and P2P Sync Verifier.
pub fn compute_header_pow_hash(
    height: u64,
    prev_hash: &[u8; 32],
    state_root: &[u8; 32],
    utxo_root: &[u8; 32],
    merkle_root: &[u8; 32],
    miner_h160: &[u8; 20],
    timestamp: u64,
    nonce: u64,
) -> [u8; 32] {
    let mut header_bytes = Vec::with_capacity(191);
    header_bytes.extend_from_slice(b"EQX_ARGON2ID_POW_V2");
    header_bytes.extend_from_slice(&height.to_le_bytes());
    header_bytes.extend_from_slice(prev_hash);
    header_bytes.extend_from_slice(state_root);
    header_bytes.extend_from_slice(utxo_root);
    header_bytes.extend_from_slice(merkle_root);
    header_bytes.extend_from_slice(miner_h160);
    header_bytes.extend_from_slice(&timestamp.to_le_bytes());
    header_bytes.extend_from_slice(&nonce.to_le_bytes());

    let params = Params::new(POW_MEMORY_KIB, POW_TIME_COST, POW_LANES, Some(32))
        .expect("Valid Argon2id PoW parameters");
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);

    let mut out = [0u8; 32];
    argon2
        .hash_password_into(&header_bytes, prev_hash, &mut out)
        .expect("Argon2id PoW hashing failed");
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FullBlock {
    pub height: u64,
    pub prev_hash: [u8; 32],
    pub state_root: [u8; 32],
    pub utxo_root: [u8; 32],
    pub merkle_root: [u8; 32],
    pub miner_h160: [u8; 20],
    pub timestamp: u64,
    pub nonce: u64,
    pub txs: Vec<SignedTransaction>,
}

impl FullBlock {
    pub fn pow_hash(&self) -> [u8; 32] {
        compute_header_pow_hash(
            self.height,
            &self.prev_hash,
            &self.state_root,
            &self.utxo_root,
            &self.merkle_root,
            &self.miner_h160,
            self.timestamp,
            self.nonce,
        )
    }

    pub fn encode_bytes(&self) -> Vec<u8> {
        let mut buf = Vec::with_capacity(BLOCK_HEADER_OVERHEAD_BYTES + self.txs.len() * 220);
        buf.extend_from_slice(&self.height.to_le_bytes());
        buf.extend_from_slice(&self.prev_hash);
        buf.extend_from_slice(&self.state_root);
        buf.extend_from_slice(&self.utxo_root);
        buf.extend_from_slice(&self.merkle_root);
        buf.extend_from_slice(&self.miner_h160);
        buf.extend_from_slice(&self.timestamp.to_le_bytes());
        buf.extend_from_slice(&self.nonce.to_le_bytes());
        buf.extend_from_slice(&(self.txs.len() as u16).to_le_bytes());
        for tx in &self.txs {
            let raw = tx.encode_bytes();
            buf.extend_from_slice(&(raw.len() as u32).to_le_bytes());
            buf.extend_from_slice(&raw);
        }
        buf
    }

    pub fn decode_bytes(raw: &[u8]) -> Result<Self, String> {
        if raw.len() < BLOCK_HEADER_OVERHEAD_BYTES {
            return Err("Block payload too short".to_string());
        }
        if raw.len() > MAX_BLOCK_BYTES {
            return Err(format!(
                "Block payload size {} bytes exceeds MAX_BLOCK_BYTES ({})",
                raw.len(),
                MAX_BLOCK_BYTES
            ));
        }
        let height = u64::from_le_bytes(raw[0..8].try_into().unwrap());
        let prev_hash: [u8; 32] = raw[8..40].try_into().unwrap();
        let state_root: [u8; 32] = raw[40..72].try_into().unwrap();
        let utxo_root: [u8; 32] = raw[72..104].try_into().unwrap();
        let merkle_root: [u8; 32] = raw[104..136].try_into().unwrap();
        let miner_h160: [u8; 20] = raw[136..156].try_into().unwrap();
        let timestamp = u64::from_le_bytes(raw[156..164].try_into().unwrap());
        let nonce = u64::from_le_bytes(raw[164..172].try_into().unwrap());
        let tx_count = u16::from_le_bytes([raw[172], raw[173]]) as usize;
        if tx_count > MAX_BLOCK_TXS {
            return Err("Block transaction count exceeds limit".to_string());
        }

        let mut offset = BLOCK_HEADER_OVERHEAD_BYTES;
        let mut txs = Vec::with_capacity(tx_count);
        for _ in 0..tx_count {
            let next_hdr = offset
                .checked_add(4)
                .ok_or_else(|| "Block tx offset overflow".to_string())?;
            if raw.len() < next_hdr {
                return Err("Truncated block transaction length".to_string());
            }
            let tx_len = u32::from_le_bytes(raw[offset..next_hdr].try_into().unwrap()) as usize;
            offset = next_hdr;
            let tx_end = offset
                .checked_add(tx_len)
                .ok_or_else(|| "Block tx end overflow".to_string())?;
            if tx_len == 0 || tx_len > MAX_SINGLE_TX_BYTES || raw.len() < tx_end {
                return Err("Invalid or truncated block transaction bytes".to_string());
            }
            let tx = SignedTransaction::decode_bytes(&raw[offset..tx_end])?;
            txs.push(tx);
            offset = tx_end;
        }
        if offset != raw.len() {
            return Err("Trailing bytes in block payload".to_string());
        }

        Ok(Self {
            height,
            prev_hash,
            state_root,
            utxo_root,
            merkle_root,
            miner_h160,
            timestamp,
            nonce,
            txs,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_argon2id_pow_determinism_and_avalanche() {
        let prev = [0x11u8; 32];
        let root = [0x22u8; 32];
        let utxo_root = [0x66u8; 32];
        let merkle = [0x44u8; 32];
        let merkle_alt = [0x55u8; 32];
        let miner = [0x33u8; 20];

        let h1 = compute_header_pow_hash(1, &prev, &root, &utxo_root, &merkle, &miner, 1_795_000_015, 42);
        let h2 = compute_header_pow_hash(1, &prev, &root, &utxo_root, &merkle, &miner, 1_795_000_015, 42);
        let h3 = compute_header_pow_hash(1, &prev, &root, &utxo_root, &merkle, &miner, 1_795_000_015, 43);
        let h4 = compute_header_pow_hash(1, &prev, &root, &utxo_root, &merkle_alt, &miner, 1_795_000_015, 42);

        assert_eq!(h1, h2);
        assert_ne!(h1, h3);
        assert_ne!(h1, h4);
    }
}