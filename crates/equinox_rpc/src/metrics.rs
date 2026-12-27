#![forbid(unsafe_code)]

use equinox_consensus::{compute_utxo_root, ScriptVersion, MIN_UTXO_DUST_EQI};
use serde::{Deserialize, Serialize};

fn bytes_to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{:02x}", b));
    }
    out
}

/// Standardized Explorer & Analytics metrics payload (compatible with block explorers & indexers).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExplorerMetrics {
    pub chain_id: u64,
    pub block_height: u64,
    pub total_txns: u64,
    pub pending_txns: u64,
    pub total_addresses: u64,
    pub active_peers: u32,
    pub circulating_supply_atomic: u128,
    pub max_supply_atomic: u128,
    pub target_block_secs: u64,
    pub utxo_root: String,
    pub min_utxo_dust_eqi: u64,
    pub script_versions: Vec<u8>,
}

impl Default for ExplorerMetrics {
    fn default() -> Self {
        let empty_root = compute_utxo_root(core::iter::empty::<([u8; 32], u32, &[u8])>());
        Self {
            chain_id: 9333,
            block_height: 0,
            total_txns: 0,
            pending_txns: 0,
            total_addresses: 4,
            active_peers: 0,
            circulating_supply_atomic: 2_000_000 * 100_000_000,
            max_supply_atomic: 21_000_000 * 100_000_000,
            target_block_secs: 15,
            utxo_root: bytes_to_hex(&empty_root),
            min_utxo_dust_eqi: MIN_UTXO_DUST_EQI as u64,
            script_versions: vec![
                ScriptVersion::V1Ed25519.as_u8(),
                ScriptVersion::V2HybridPq.as_u8(),
            ],
        }
    }
}
