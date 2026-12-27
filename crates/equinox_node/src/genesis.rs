#![forbid(unsafe_code)]

use equinox_consensus::{
    compute_utxo_root, ScriptVersion, ATOMIC_UNITS_PER_EQX, CHAIN_ID_MAINNET,
    GENESIS_PREMINE_ATOMIC, TARGET_BLOCK_SPACING_SECS,
};
use equinox_crypto::address::{
    decode_and_verify_address_for_network, encode_from_hash160, AddressNetwork,
};
use equinox_storage::types::{OutPoint, UtxoEntry, WriteBatch};
use sha2::{Digest, Sha256};

use crate::script::LockCondition;

pub const FOUNDER_VAULT_ATOMIC: u128 = 1_200_000 * ATOMIC_UNITS_PER_EQX;
pub const LIQUIDITY_VAULT_ATOMIC: u128 = 400_000 * ATOMIC_UNITS_PER_EQX;
pub const DEVELOPER_VAULT_ATOMIC: u128 = 200_000 * ATOMIC_UNITS_PER_EQX;
pub const MARKETING_VAULT_ATOMIC: u128 = 200_000 * ATOMIC_UNITS_PER_EQX;
/// 5-year block-height time-lock on the 1.2M EQX Founder Vault (15s block target => 10,512,000 blocks).
pub const FOUNDER_TIMELOCK_5Y_BLOCKS: u64 =
    ((86_400 / TARGET_BLOCK_SPACING_SECS as u64) * 365) * 5;

/// Public-only Testnet genesis vault Hash160s (no mnemonic or private keys in production binary).
pub const TESTNET_FOUNDER_VAULT_H160: [u8; 20] = [
    0x91, 0x1a, 0x2b, 0x3c, 0x4d, 0x5e, 0x6f, 0x70, 0x81, 0x92,
    0xa3, 0xb4, 0xc5, 0xd6, 0xe7, 0xf8, 0x09, 0x1b, 0x2c, 0x3d,
];
pub const TESTNET_LIQUIDITY_VAULT_H160: [u8; 20] = [
    0x92, 0x2b, 0x3c, 0x4d, 0x5e, 0x6f, 0x70, 0x81, 0x92, 0xa3,
    0xb4, 0xc5, 0xd6, 0xe7, 0xf8, 0x09, 0x1a, 0x2c, 0x3d, 0x4e,
];
pub const TESTNET_DEVELOPER_VAULT_H160: [u8; 20] = [
    0x93, 0x3c, 0x4d, 0x5e, 0x6f, 0x70, 0x81, 0x92, 0xa3, 0xb4,
    0xc5, 0xd6, 0xe7, 0xf8, 0x09, 0x1a, 0x2b, 0x3d, 0x4e, 0x5f,
];
pub const TESTNET_MARKETING_VAULT_H160: [u8; 20] = [
    0x94, 0x4d, 0x5e, 0x6f, 0x70, 0x81, 0x92, 0xa3, 0xb4, 0xc5,
    0xd6, 0xe7, 0xf8, 0x09, 0x1a, 0x2b, 0x3c, 0x4e, 0x5f, 0x60,
];

pub fn public_testnet_genesis_vault_spec(timestamp_utc: u64) -> GenesisVaultSpec {
    GenesisVaultSpec {
        founder_address: encode_from_hash160(&TESTNET_FOUNDER_VAULT_H160),
        liquidity_address: encode_from_hash160(&TESTNET_LIQUIDITY_VAULT_H160),
        developer_address: encode_from_hash160(&TESTNET_DEVELOPER_VAULT_H160),
        marketing_address: encode_from_hash160(&TESTNET_MARKETING_VAULT_H160),
        timestamp_utc,
    }
}

#[derive(Debug, Clone)]
pub struct GenesisVaultSpec {
    pub founder_address: String,
    pub liquidity_address: String,
    pub developer_address: String,
    pub marketing_address: String,
    pub timestamp_utc: u64,
}

#[derive(Debug, Clone)]
pub struct GenesisAllocationResult {
    pub block_hash: [u8; 32],
    pub utxo_root: [u8; 32],
    pub write_batch: WriteBatch,
    pub total_premine_atomic: u128,
}

pub fn build_mainnet_genesis_batch(spec: &GenesisVaultSpec) -> Result<GenesisAllocationResult, String> {
    build_genesis_batch_for_chain(spec, CHAIN_ID_MAINNET, AddressNetwork::Mainnet)
}

pub fn build_genesis_batch_for_chain(
    spec: &GenesisVaultSpec,
    chain_id: u64,
    address_network: AddressNetwork,
) -> Result<GenesisAllocationResult, String> {
    let total = FOUNDER_VAULT_ATOMIC
        .checked_add(LIQUIDITY_VAULT_ATOMIC)
        .and_then(|v| v.checked_add(DEVELOPER_VAULT_ATOMIC))
        .and_then(|v| v.checked_add(MARKETING_VAULT_ATOMIC))
        .ok_or_else(|| "Premine arithmetic overflow".to_string())?;

    if total != GENESIS_PREMINE_ATOMIC {
        return Err("Genesis premine total does not match 2,000,000 EQX hard rule".to_string());
    }

    let allocations = [
        (&spec.founder_address, FOUNDER_VAULT_ATOMIC, 0u32),
        (&spec.liquidity_address, LIQUIDITY_VAULT_ATOMIC, 1u32),
        (&spec.developer_address, DEVELOPER_VAULT_ATOMIC, 2u32),
        (&spec.marketing_address, MARKETING_VAULT_ATOMIC, 3u32),
    ];

    // Ensure all 4 vault addresses are valid Base58Check addresses for the active network and distinct
    let mut hashes = Vec::with_capacity(4);
    for (addr, _, _) in &allocations {
        let h160 = decode_and_verify_address_for_network(addr, address_network)
            .map_err(|_| format!("Invalid Base58Check EQX address: {}", addr))?;
        if hashes.contains(&h160) {
            return Err("All 4 genesis vaults must use distinct addresses".to_string());
        }
        hashes.push(h160);
    }

    // Enforce 5-year LockCondition::Timelock on the 1.2M EQX Founder Vault (vout 0)
    let founder_lock = LockCondition::Timelock {
        unlock_height: FOUNDER_TIMELOCK_5Y_BLOCKS,
        recipient: hashes[0],
    };
    founder_lock.validate()?;
    let script_hashes = [
        founder_lock.script_hash160(),
        hashes[1],
        hashes[2],
        hashes[3],
    ];

    // Deterministic Genesis TXID & Block #0 Hash
    let mut tx_hasher = Sha256::new();
    tx_hasher.update(b"EQX_MAINNET_GENESIS_TX_V2");
    tx_hasher.update(&chain_id.to_le_bytes());
    tx_hasher.update(&spec.timestamp_utc.to_le_bytes());
    tx_hasher.update(&founder_lock.encode_bytes());
    for (idx, (_, amount, _)) in allocations.iter().enumerate() {
        tx_hasher.update(&script_hashes[idx]);
        tx_hasher.update(&amount.to_le_bytes());
    }
    let genesis_txid: [u8; 32] = tx_hasher.finalize().into();

    let mut blk_hasher = Sha256::new();
    blk_hasher.update(b"EQX_MAINNET_BLOCK_0_V1");
    blk_hasher.update(&chain_id.to_le_bytes());
    blk_hasher.update(&spec.timestamp_utc.to_le_bytes());
    blk_hasher.update(&genesis_txid);
    let block_hash: [u8; 32] = blk_hasher.finalize().into();

    let mut creates = Vec::with_capacity(4);
    for (idx, (_, amount, vout)) in allocations.iter().enumerate() {
        creates.push((
            OutPoint {
                txid: genesis_txid,
                vout: *vout,
            },
            UtxoEntry {
                value_atomic: *amount,
                script_hash160: script_hashes[idx],
                height: 0,
                is_coinbase: true,
                script_version: ScriptVersion::V1Ed25519 as u8,
            },
        ));
    }

    let utxo_root = compute_utxo_root(
        creates
            .iter()
            .map(|(op, entry)| (op.txid, op.vout, entry.to_canonical_bytes())),
    );

    Ok(GenesisAllocationResult {
        block_hash,
        utxo_root,
        write_batch: WriteBatch {
            height: 0,
            block_hash,
            spends: Vec::new(),
            creates,
        },
        total_premine_atomic: total,
    })
}

pub fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push_str(&format!("{:02x}", b));
    }
    out
}

pub fn from_hex(hex: &str) -> Result<Vec<u8>, String> {
    let trimmed = hex.trim();
    let clean = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if clean.len() % 2 != 0 {
        return Err("Hex string must have even length".to_string());
    }
    let mut out = Vec::with_capacity(clean.len() / 2);
    let bytes = clean.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let pair = std::str::from_utf8(&bytes[i..i + 2]).map_err(|_| "Invalid UTF-8 hex".to_string())?;
        let val = u8::from_str_radix(pair, 16).map_err(|_| "Invalid hex character".to_string())?;
        out.push(val);
        i += 2;
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tx::{SignedTransaction, TxOutput};
    use equinox_crypto::address::{encode_mainnet_address, hash160};
    use equinox_crypto::signer::SecretSeed;

    #[test]
    fn test_founder_vault_has_5_year_timelock_and_blocks_early_spend() {
        let founder = SecretSeed::generate();
        let liq = SecretSeed::generate();
        let dev = SecretSeed::generate();
        let mkt = SecretSeed::generate();

        let founder_h160 = hash160(&founder.public_key_bytes());
        let spec = GenesisVaultSpec {
            founder_address: encode_mainnet_address(&founder.public_key_bytes()),
            liquidity_address: encode_mainnet_address(&liq.public_key_bytes()),
            developer_address: encode_mainnet_address(&dev.public_key_bytes()),
            marketing_address: encode_mainnet_address(&mkt.public_key_bytes()),
            timestamp_utc: 1_795_000_000,
        };

        let gen = build_mainnet_genesis_batch(&spec).unwrap();
        let (founder_op, founder_entry) = &gen.write_batch.creates[0];
        assert_eq!(founder_entry.value_atomic, FOUNDER_VAULT_ATOMIC);

        let expected_lock = LockCondition::Timelock {
            unlock_height: FOUNDER_TIMELOCK_5Y_BLOCKS,
            recipient: founder_h160,
        };
        assert_eq!(founder_entry.script_hash160, expected_lock.script_hash160());
        assert_ne!(founder_entry.script_hash160, founder_h160);

        // 1. Plain P2PKH spend attempt must be rejected
        let p2pkh_tx = SignedTransaction::sign_transfer(
            &founder,
            CHAIN_ID_MAINNET,
            vec![*founder_op],
            vec![TxOutput::p2pkh(1_000_000, founder_h160)],
        )
        .unwrap();
        assert!(p2pkh_tx
            .verify_input_proof(
                0,
                &p2pkh_tx.sighash(),
                founder_entry.script_hash160,
                founder_entry.script_version,
                FOUNDER_TIMELOCK_5Y_BLOCKS,
            )
            .is_err());

        // 2. Timelock spend before 5-year height must be rejected
        let tl_tx = SignedTransaction::sign_timelock_spend(
            &founder,
            FOUNDER_TIMELOCK_5Y_BLOCKS,
            CHAIN_ID_MAINNET,
            vec![*founder_op],
            vec![TxOutput::p2pkh(1_000_000, founder_h160)],
        )
        .unwrap();
        let early_err = tl_tx
            .verify_input_proof(
                0,
                &tl_tx.sighash(),
                founder_entry.script_hash160,
                founder_entry.script_version,
                FOUNDER_TIMELOCK_5Y_BLOCKS - 1,
            )
            .unwrap_err();
        assert!(early_err.contains("not yet matured"), "{}", early_err);

        // 3. Timelock spend at or after 5-year height succeeds
        assert!(tl_tx
            .verify_input_proof(
                0,
                &tl_tx.sighash(),
                founder_entry.script_hash160,
                founder_entry.script_version,
                FOUNDER_TIMELOCK_5Y_BLOCKS,
            )
            .is_ok());
    }
}