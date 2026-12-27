#![allow(dead_code)]
// src/config.rs
// Equinox (EQX) L1 — Master Protocol Constants, Network Isolation (Mainnet & Testnet),
// 21M Hard-Cap, 5-Year Time-Lock & 120-Year Halving Engine

use serde::{Deserialize, Serialize};

pub const TOKEN_NAME: &str = "Equinox";
pub const SYMBOL: &str = "EQX";
pub const TOKEN_DECIMALS: u8 = 8;

pub const COIN: u64 = 100_000_000;
pub const EQI_PER_EQX: u128 = 100_000_000;
pub const MAX_SUPPLY: u64 = 21_000_000 * COIN;
pub const MAX_SUPPLY_EQI: u128 = 21_000_000 * EQI_PER_EQX;
/// Minimum spendable UTXO value (1,000 eqi = 0.00001000 EQX) to prevent state bloat.
pub const MIN_UTXO_DUST_EQI: u128 = 1_000;
pub const MIN_UTXO_DUST_ATOMIC: u64 = 1_000;
pub const PREMINE_SUPPLY: u64 = 2_000_000 * COIN;
pub const MINEABLE_SUPPLY: u64 = MAX_SUPPLY - PREMINE_SUPPLY;

pub const fn atomic_unit_symbol(is_testnet: bool) -> &'static str {
    if is_testnet {
        "teqi"
    } else {
        "eqi"
    }
}

pub fn format_eqi_as_eqx(eqi: u128) -> String {
    let whole = eqi / EQI_PER_EQX;
    let frac = eqi % EQI_PER_EQX;
    format!("{whole}.{frac:08}")
}

pub fn format_u128_with_commas(value: u128) -> String {
    let digits = value.to_string();
    let len = digits.len();
    let mut out = String::with_capacity(len + len / 3);
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

pub fn format_dual_eqx_eqi(eqi: u128, is_testnet: bool) -> String {
    let coin_sym = if is_testnet { "tEQX" } else { "EQX" };
    let unit_sym = atomic_unit_symbol(is_testnet);
    format!(
        "{} {} ({} {})",
        format_eqi_as_eqx(eqi),
        coin_sym,
        format_u128_with_commas(eqi),
        unit_sym
    )
}

pub fn parse_eqx_to_eqi(input: &str) -> Result<u128, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.starts_with('-') || trimmed.starts_with('+') {
        return Err("Amount must be an unsigned decimal".to_string());
    }
    let mut parts = trimmed.split('.');
    let whole_str = parts.next().unwrap_or("");
    let frac_str = parts.next();
    if parts.next().is_some() || whole_str.is_empty() || !whole_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Invalid EQX decimal format".to_string());
    }
    let whole: u128 = whole_str.parse().map_err(|_| "Whole EQX overflow".to_string())?;
    let frac: u128 = match frac_str {
        None => 0,
        Some(f) => {
            if f.is_empty() || f.len() > 8 || !f.bytes().all(|b| b.is_ascii_digit()) {
                return Err("Fractional EQX part must have 1..=8 digits".to_string());
            }
            let mut padded = [b'0'; 8];
            padded[..f.len()].copy_from_slice(f.as_bytes());
            let s = std::str::from_utf8(&padded).map_err(|_| "Invalid UTF-8".to_string())?;
            s.parse::<u128>().map_err(|_| "Fractional parse error".to_string())?
        }
    };
    whole
        .checked_mul(EQI_PER_EQX)
        .and_then(|w| w.checked_add(frac))
        .ok_or_else(|| "Total eqi amount overflows u128".to_string())
}

pub const PREMINE_EXCHANGE_LIQUIDITY: u64 = 300_000 * COIN;
pub const PREMINE_MARKETING_AND_DEV: u64 = 300_000 * COIN;
pub const PREMINE_ECOSYSTEM_RESERVE: u64 = 200_000 * COIN;
pub const PREMINE_OWNER_TOTAL: u64 = 1_200_000 * COIN;

pub const PROTOCOL_VERSION: u32 = 1;

// Mainnet isolated protocol parameters
pub const MAINNET_CHAIN_ID: u64 = 9333;
pub const MAINNET_MAGIC_BYTES: [u8; 4] = [0x45, 0x51, 0x58, 0x01];
pub const MAINNET_P2P_PORT: u16 = 9332;
pub const MAINNET_RPC_PORT: u16 = 9333;
pub const MAINNET_DATA_DIR: &str = "data/mainnet";
pub const MAINNET_ADDRESS_PREFIX: &str = "eqx";
pub const MAINNET_ADDRESS_VERSION_BYTE: u8 = 0x21;
pub const MAINNET_INITIAL_DIFFICULTY_BITS: u32 = 4;
pub const MAINNET_GENESIS_TIMESTAMP: u64 = 1_729_468_800;

// Testnet isolated protocol parameters
pub const TESTNET_CHAIN_ID: u64 = 9333;
pub const TESTNET_MAGIC_BYTES: [u8; 4] = [0x45, 0x51, 0x58, 0x02];
pub const TESTNET_P2P_PORT: u16 = 19332;
pub const TESTNET_RPC_PORT: u16 = 19333;
pub const TESTNET_DATA_DIR: &str = "data/testnet";
pub const TESTNET_ADDRESS_PREFIX: &str = "teqx";
pub const TESTNET_ADDRESS_VERSION_BYTE: u8 = 0x6f;
pub const TESTNET_INITIAL_DIFFICULTY_BITS: u32 = 2;
pub const TESTNET_GENESIS_TIMESTAMP: u64 = 1_730_000_000;

// Backwards-compatible default aliases pointing to Mainnet parameters
pub const CHAIN_ID: u64 = MAINNET_CHAIN_ID;
pub const NETWORK_MAGIC: [u8; 4] = MAINNET_MAGIC_BYTES;
pub const ADDRESS_VERSION_BYTE: u8 = MAINNET_ADDRESS_VERSION_BYTE;
pub const DEFAULT_P2P_PORT: u16 = MAINNET_P2P_PORT;
pub const DEFAULT_RPC_PORT: u16 = MAINNET_RPC_PORT;

pub const TARGET_BLOCK_TIME_SECS: u64 = 15;
pub const BLOCKS_PER_DAY: u64 = 86_400 / TARGET_BLOCK_TIME_SECS;
pub const BLOCKS_PER_YEAR: u64 = BLOCKS_PER_DAY * 365;

pub const OWNER_TIER1_UNLOCKED_AMOUNT: u64 = 200_000 * COIN;
pub const OWNER_TIER1_UNLOCK_HEIGHT: u64 = 0;

pub const OWNER_TIER2_LOCKED_AMOUNT: u64 = 500_000 * COIN;
pub const OWNER_TIER2_UNLOCK_HEIGHT: u64 = BLOCKS_PER_YEAR * 2;

pub const OWNER_TIER3_YEAR4_AMOUNT: u64 = 250_000 * COIN;
pub const OWNER_TIER3_YEAR4_UNLOCK_HEIGHT: u64 = BLOCKS_PER_YEAR * 4;

pub const OWNER_TIER3_YEAR5_AMOUNT: u64 = 250_000 * COIN;
pub const OWNER_TIER3_YEAR5_UNLOCK_HEIGHT: u64 = BLOCKS_PER_YEAR * 5;

pub const HALVING_DURATION_YEARS: u64 = 120;
pub const INITIAL_BLOCK_REWARD: u64 = 40_640_000;
pub const TAIL_EMISSION_REWARD: u64 = 100_000;

pub const MAX_BLOCK_SIZE_BYTES: usize = 2 * 1024 * 1024;
pub const MIN_RELAY_TX_FEE: u64 = 10_000;
pub const DAA_AVERAGING_WINDOW: u64 = 60;
pub const DAA_MAX_ADJUSTMENT_FACTOR: u64 = 4;
pub const BFT_FINALITY_CHECKPOINT_INTERVAL: u64 = 10;
pub const MAX_ALLOWED_REORG_DEPTH: u64 = 10;
pub const PEER_BAN_SCORE_THRESHOLD: u32 = 100;
pub const PEER_BAN_DURATION_SECS: u64 = 86_400;

/// Supported Equinox blockchain networks within the unified binary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Network {
    Mainnet,
    Testnet,
}

impl Default for Network {
    /// Defaults to Testnet during development unless explicitly overridden via `--network mainnet`.
    fn default() -> Self {
        Self::Testnet
    }
}

impl Network {
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::Mainnet => "mainnet",
            Self::Testnet => "testnet",
        }
    }

    pub fn from_str_name(value: &str) -> Result<Self, String> {
        match value.trim().to_ascii_lowercase().as_str() {
            "mainnet" | "main" => Ok(Self::Mainnet),
            "testnet" | "test" => Ok(Self::Testnet),
            other => Err(format!(
                "Invalid network '{}': expected 'mainnet' or 'testnet'",
                other
            )),
        }
    }

    /// Parses `--network mainnet` / `--network testnet` (or `--network=<val>`) from CLI args.
    /// Defaults to `Network::Testnet` when no flag is provided.
    pub fn from_cli_args(args: &[String]) -> Result<Self, String> {
        let mut selected: Option<Network> = None;
        let mut idx = 0usize;

        while idx < args.len() {
            let arg = args[idx].as_str();
            if arg == "--network" {
                let value = args.get(idx + 1).ok_or_else(|| {
                    "Missing value for '--network' flag: expected 'mainnet' or 'testnet'"
                        .to_string()
                })?;
                selected = Some(Self::from_str_name(value)?);
                idx += 2;
                continue;
            }
            if let Some(value) = arg.strip_prefix("--network=") {
                selected = Some(Self::from_str_name(value)?);
                idx += 1;
                continue;
            }
            if arg == "--mainnet" {
                selected = Some(Self::Mainnet);
            } else if arg == "--testnet" {
                selected = Some(Self::Testnet);
            }
            idx += 1;
        }

        Ok(selected.unwrap_or_default())
    }

    pub fn config(&self) -> NetworkConfig {
        NetworkConfig::for_network(*self)
    }
}

/// Public 20-byte Hash160 identifiers for the 4 protocol genesis vaults (no private keys).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GenesisVaultHashes {
    pub owner_hash160: [u8; 20],
    pub liquidity_hash160: [u8; 20],
    pub marketing_hash160: [u8; 20],
    pub reserve_hash160: [u8; 20],
}

pub const MAINNET_GENESIS_VAULT_HASHES: GenesisVaultHashes = GenesisVaultHashes {
    owner_hash160: [
        0x1a, 0x7b, 0x3c, 0x91, 0x42, 0x8e, 0x05, 0xd4, 0x6f, 0x20,
        0x99, 0xab, 0x11, 0x54, 0x73, 0xc8, 0x0e, 0x39, 0x84, 0x51,
    ],
    liquidity_hash160: [
        0x2b, 0x8c, 0x4d, 0xa2, 0x53, 0x9f, 0x16, 0xe5, 0x70, 0x31,
        0xaa, 0xbc, 0x22, 0x65, 0x84, 0xd9, 0x1f, 0x4a, 0x95, 0x62,
    ],
    marketing_hash160: [
        0x3c, 0x9d, 0x5e, 0xb3, 0x64, 0xa0, 0x27, 0xf6, 0x81, 0x42,
        0xbb, 0xcd, 0x33, 0x76, 0x95, 0xea, 0x20, 0x5b, 0xa6, 0x73,
    ],
    reserve_hash160: [
        0x4d, 0xae, 0x6f, 0xc4, 0x75, 0xb1, 0x38, 0x07, 0x92, 0x53,
        0xcc, 0xde, 0x44, 0x87, 0xa6, 0xfb, 0x31, 0x6c, 0xb7, 0x84,
    ],
};

pub const TESTNET_GENESIS_VAULT_HASHES: GenesisVaultHashes = GenesisVaultHashes {
    owner_hash160: [
        0x91, 0x1a, 0x2b, 0x3c, 0x4d, 0x5e, 0x6f, 0x70, 0x81, 0x92,
        0xa3, 0xb4, 0xc5, 0xd6, 0xe7, 0xf8, 0x09, 0x1b, 0x2c, 0x3d,
    ],
    liquidity_hash160: [
        0x92, 0x2b, 0x3c, 0x4d, 0x5e, 0x6f, 0x70, 0x81, 0x92, 0xa3,
        0xb4, 0xc5, 0xd6, 0xe7, 0xf8, 0x09, 0x1a, 0x2c, 0x3d, 0x4e,
    ],
    marketing_hash160: [
        0x93, 0x3c, 0x4d, 0x5e, 0x6f, 0x70, 0x81, 0x92, 0xa3, 0xb4,
        0xc5, 0xd6, 0xe7, 0xf8, 0x09, 0x1a, 0x2b, 0x3d, 0x4e, 0x5f,
    ],
    reserve_hash160: [
        0x94, 0x4d, 0x5e, 0x6f, 0x70, 0x81, 0x92, 0xa3, 0xb4, 0xc5,
        0xd6, 0xe7, 0xf8, 0x09, 0x1a, 0x2b, 0x3c, 0x4e, 0x5f, 0x60,
    ],
};

/// Complete, isolated protocol and runtime configuration for a specific Equinox network.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkConfig {
    pub network: Network,
    pub chain_id: u64,
    pub magic_bytes: [u8; 4],
    pub p2p_port: u16,
    pub rpc_port: u16,
    pub data_dir: String,
    pub address_prefix: String,
    pub address_version_byte: u8,
    pub faucet_enabled: bool,
    pub initial_difficulty_bits: u32,
    pub genesis_timestamp: u64,
    pub max_supply: u64,
    pub premine_supply: u64,
    pub genesis_vaults: GenesisVaultHashes,
}

impl Default for NetworkConfig {
    fn default() -> Self {
        Self::testnet()
    }
}

impl NetworkConfig {
    pub fn mainnet() -> Self {
        Self {
            network: Network::Mainnet,
            chain_id: MAINNET_CHAIN_ID,
            magic_bytes: MAINNET_MAGIC_BYTES,
            p2p_port: MAINNET_P2P_PORT,
            rpc_port: MAINNET_RPC_PORT,
            data_dir: MAINNET_DATA_DIR.to_string(),
            address_prefix: MAINNET_ADDRESS_PREFIX.to_string(),
            address_version_byte: MAINNET_ADDRESS_VERSION_BYTE,
            faucet_enabled: false,
            initial_difficulty_bits: MAINNET_INITIAL_DIFFICULTY_BITS,
            genesis_timestamp: MAINNET_GENESIS_TIMESTAMP,
            max_supply: MAX_SUPPLY,
            premine_supply: PREMINE_SUPPLY,
            genesis_vaults: MAINNET_GENESIS_VAULT_HASHES,
        }
    }

    pub fn testnet() -> Self {
        Self {
            network: Network::Testnet,
            chain_id: TESTNET_CHAIN_ID,
            magic_bytes: TESTNET_MAGIC_BYTES,
            p2p_port: TESTNET_P2P_PORT,
            rpc_port: TESTNET_RPC_PORT,
            data_dir: TESTNET_DATA_DIR.to_string(),
            address_prefix: TESTNET_ADDRESS_PREFIX.to_string(),
            address_version_byte: TESTNET_ADDRESS_VERSION_BYTE,
            faucet_enabled: true,
            initial_difficulty_bits: TESTNET_INITIAL_DIFFICULTY_BITS,
            genesis_timestamp: TESTNET_GENESIS_TIMESTAMP,
            max_supply: MAX_SUPPLY,
            premine_supply: PREMINE_SUPPLY,
            genesis_vaults: TESTNET_GENESIS_VAULT_HASHES,
        }
    }

    pub fn for_network(network: Network) -> Self {
        match network {
            Network::Mainnet => Self::mainnet(),
            Network::Testnet => Self::testnet(),
        }
    }

    pub fn from_cli_args(args: &[String]) -> Result<Self, String> {
        Ok(Self::for_network(Network::from_cli_args(args)?))
    }

    /// Mainnet strictly forbids faucet functionality regardless of any field mutation.
    #[inline]
    pub const fn is_faucet_enabled(&self) -> bool {
        match self.network {
            Network::Mainnet => false,
            Network::Testnet => self.faucet_enabled,
        }
    }
}

pub fn calculate_block_reward(block_height: u64) -> u64 {
    if block_height == 0 {
        return PREMINE_SUPPLY;
    }
    let year_index = (block_height - 1) / BLOCKS_PER_YEAR;
    if year_index >= HALVING_DURATION_YEARS {
        return TAIL_EMISSION_REWARD;
    }

    let era = year_index / 4;
    let mut reward = INITIAL_BLOCK_REWARD as u128;
    for _ in 0..era {
        reward = (reward * 3) / 4;
    }

    let step_in_era = (year_index % 4) as u128;
    if step_in_era > 0 {
        let next_era_reward = (reward * 3) / 4;
        let diff = reward.saturating_sub(next_era_reward);
        reward = reward.saturating_sub((diff * step_in_era) / 4);
    }

    (reward as u64).max(TAIL_EMISSION_REWARD)
}

pub fn calculate_capped_block_reward(block_height: u64, current_total_supply: u64) -> u64 {
    if current_total_supply >= MAX_SUPPLY {
        return 0;
    }
    let remaining = MAX_SUPPLY - current_total_supply;
    calculate_block_reward(block_height).min(remaining)
}

pub fn get_unlocked_owner_allocation(current_block_height: u64) -> u64 {
    let mut unlocked = OWNER_TIER1_UNLOCKED_AMOUNT;
    if current_block_height >= OWNER_TIER2_UNLOCK_HEIGHT {
        unlocked = unlocked.saturating_add(OWNER_TIER2_LOCKED_AMOUNT);
    }
    if current_block_height >= OWNER_TIER3_YEAR4_UNLOCK_HEIGHT {
        unlocked = unlocked.saturating_add(OWNER_TIER3_YEAR4_AMOUNT);
    }
    if current_block_height >= OWNER_TIER3_YEAR5_UNLOCK_HEIGHT {
        unlocked = unlocked.saturating_add(OWNER_TIER3_YEAR5_AMOUNT);
    }
    unlocked.min(PREMINE_OWNER_TOTAL)
}

#[inline]
pub const fn is_timelock_expired(unlock_height: u64, current_block_height: u64) -> bool {
    current_block_height >= unlock_height
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_network_config_isolation_and_mainnet_faucet_disabled() {
        let mainnet = NetworkConfig::mainnet();
        assert_eq!(mainnet.network, Network::Mainnet);
        assert_eq!(mainnet.chain_id, 9333);
        assert_eq!(mainnet.magic_bytes, [0x45, 0x51, 0x58, 0x01]);
        assert_eq!(mainnet.p2p_port, 9332);
        assert_eq!(mainnet.rpc_port, 9333);
        assert_eq!(mainnet.data_dir, "data/mainnet");
        assert_eq!(mainnet.address_prefix, "eqx");
        assert!(!mainnet.faucet_enabled);
        assert!(!mainnet.is_faucet_enabled());
        assert_eq!(mainnet.max_supply, 21_000_000 * COIN);
        assert_eq!(mainnet.premine_supply, 2_000_000 * COIN);

        let testnet = NetworkConfig::testnet();
        assert_eq!(testnet.network, Network::Testnet);
        assert_eq!(testnet.chain_id, 9333);
        assert_eq!(testnet.magic_bytes, [0x45, 0x51, 0x58, 0x02]);
        assert_eq!(testnet.p2p_port, 19332);
        assert_eq!(testnet.rpc_port, 19333);
        assert_eq!(testnet.data_dir, "data/testnet");
        assert_eq!(testnet.address_prefix, "teqx");
        assert!(testnet.faucet_enabled);
        assert!(testnet.is_faucet_enabled());
        assert!(testnet.initial_difficulty_bits < mainnet.initial_difficulty_bits);

        // Even if mutated in memory, Mainnet strictly reports faucet disabled.
        let mut tampered_mainnet = NetworkConfig::mainnet();
        tampered_mainnet.faucet_enabled = true;
        assert!(!tampered_mainnet.is_faucet_enabled());
    }

    #[test]
    fn test_network_cli_flag_parsing_defaults_to_testnet() {
        let no_flags = vec!["equinox-core".to_string()];
        assert_eq!(Network::from_cli_args(&no_flags).unwrap(), Network::Testnet);

        let mainnet_flag = vec![
            "equinox-core".to_string(),
            "--network".to_string(),
            "mainnet".to_string(),
        ];
        assert_eq!(
            Network::from_cli_args(&mainnet_flag).unwrap(),
            Network::Mainnet
        );

        let testnet_eq = vec![
            "equinox-core".to_string(),
            "--network=testnet".to_string(),
        ];
        assert_eq!(
            Network::from_cli_args(&testnet_eq).unwrap(),
            Network::Testnet
        );

        let invalid = vec![
            "equinox-core".to_string(),
            "--network".to_string(),
            "devnet".to_string(),
        ];
        assert!(Network::from_cli_args(&invalid).is_err());
    }

    #[test]
    fn test_eqi_constants_and_dual_formatting() {
        assert_eq!(EQI_PER_EQX, 100_000_000);
        assert_eq!(MAX_SUPPLY_EQI, 2_100_000_000_000_000);
        assert_eq!(atomic_unit_symbol(false), "eqi");
        assert_eq!(atomic_unit_symbol(true), "teqi");
        assert_eq!(
            format_dual_eqx_eqi(1_000, true),
            "0.00001000 tEQX (1,000 teqi)"
        );
        assert_eq!(
            format_dual_eqx_eqi(EQI_PER_EQX, false),
            "1.00000000 EQX (100,000,000 eqi)"
        );
        assert_eq!(parse_eqx_to_eqi("0.00001000").unwrap(), 1_000);
        assert_eq!(parse_eqx_to_eqi("21000000").unwrap(), MAX_SUPPLY_EQI);
    }
}
