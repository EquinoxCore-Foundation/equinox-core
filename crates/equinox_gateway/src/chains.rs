#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChainId {
    Equinox,
    Bitcoin,
    Ethereum,
    Solana,
    Arbitrum,
}

impl ChainId {
    pub const ALL: [ChainId; 5] = [
        ChainId::Equinox,
        ChainId::Bitcoin,
        ChainId::Ethereum,
        ChainId::Solana,
        ChainId::Arbitrum,
    ];

    pub fn as_str(&self) -> &'static str {
        match self {
            ChainId::Equinox => "equinox",
            ChainId::Bitcoin => "bitcoin",
            ChainId::Ethereum => "ethereum",
            ChainId::Solana => "solana",
            ChainId::Arbitrum => "arbitrum",
        }
    }

    pub fn spec(&self) -> ChainSpec {
        match self {
            ChainId::Equinox => ChainSpec {
                id: ChainId::Equinox,
                display_name: "Equinox L1",
                symbol: "EQX",
                decimals: 8,
                evm_chain_id: Some(equinox_consensus::CHAIN_ID_MAINNET),
                required_confirmations: 10,
                target_block_time_ms: 15_000,
                health_method: "eqx_getChainInfo",
            },
            ChainId::Bitcoin => ChainSpec {
                id: ChainId::Bitcoin,
                display_name: "Bitcoin Mainnet",
                symbol: "BTC",
                decimals: 8,
                evm_chain_id: None,
                required_confirmations: 3,
                target_block_time_ms: 600_000,
                health_method: "getblockcount",
            },
            ChainId::Ethereum => ChainSpec {
                id: ChainId::Ethereum,
                display_name: "Ethereum Mainnet",
                symbol: "ETH",
                decimals: 18,
                evm_chain_id: Some(1),
                required_confirmations: 12,
                target_block_time_ms: 12_000,
                health_method: "eth_blockNumber",
            },
            ChainId::Solana => ChainSpec {
                id: ChainId::Solana,
                display_name: "Solana Mainnet-Beta",
                symbol: "SOL",
                decimals: 9,
                evm_chain_id: None,
                required_confirmations: 32,
                target_block_time_ms: 400,
                health_method: "getSlot",
            },
            ChainId::Arbitrum => ChainSpec {
                id: ChainId::Arbitrum,
                display_name: "Arbitrum One",
                symbol: "ETH",
                decimals: 18,
                evm_chain_id: Some(42_161),
                required_confirmations: 15,
                target_block_time_ms: 250,
                health_method: "eth_blockNumber",
            },
        }
    }
}

impl fmt::Display for ChainId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ChainId {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "equinox" | "eqx" => Ok(ChainId::Equinox),
            "bitcoin" | "btc" => Ok(ChainId::Bitcoin),
            "ethereum" | "eth" => Ok(ChainId::Ethereum),
            "solana" | "sol" => Ok(ChainId::Solana),
            "arbitrum" | "arb" | "arbitrum-one" => Ok(ChainId::Arbitrum),
            other => Err(format!("Unsupported chain identifier: '{other}'")),
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ChainSpec {
    pub id: ChainId,
    pub display_name: &'static str,
    pub symbol: &'static str,
    pub decimals: u8,
    pub evm_chain_id: Option<u64>,
    pub required_confirmations: u64,
    pub target_block_time_ms: u64,
    pub health_method: &'static str,
}

fn is_base58_char(c: char) -> bool {
    matches!(
        c,
        '1'..='9' | 'A'..='H' | 'J'..='N' | 'P'..='Z' | 'a'..='k' | 'm'..='z'
    )
}

fn is_hex_str(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_hexdigit())
}

pub fn validate_address(chain: ChainId, addr: &str) -> bool {
    let a = addr.trim();
    match chain {
        ChainId::Equinox => {
            if let Some(body) = a.strip_prefix("teqx") {
                (26..=40).contains(&body.len()) && body.chars().all(|c| c.is_ascii_alphanumeric())
            } else if let Some(body) = a.strip_prefix("eqx") {
                (26..=40).contains(&body.len()) && body.chars().all(|c| c.is_ascii_alphanumeric())
            } else if let Some(hex_part) = a.strip_prefix("0x").or_else(|| a.strip_prefix("0X")) {
                hex_part.len() == 40 && is_hex_str(hex_part)
            } else {
                a.starts_with('E')
                    && (26..=36).contains(&a.len())
                    && a.chars().all(is_base58_char)
            }
        }
        ChainId::Bitcoin => {
            let lower = a.to_ascii_lowercase();
            if lower.starts_with("bc1") || lower.starts_with("tb1") {
                (14..=74).contains(&a.len()) && lower.chars().all(|c| c.is_ascii_alphanumeric())
            } else {
                (a.starts_with('1')
                    || a.starts_with('3')
                    || a.starts_with('m')
                    || a.starts_with('n')
                    || a.starts_with('2'))
                    && (26..=35).contains(&a.len())
                    && a.chars().all(is_base58_char)
            }
        }
        ChainId::Ethereum | ChainId::Arbitrum => {
            if let Some(hex_part) = a.strip_prefix("0x").or_else(|| a.strip_prefix("0X")) {
                hex_part.len() == 40 && is_hex_str(hex_part)
            } else {
                false
            }
        }
        ChainId::Solana => (32..=44).contains(&a.len()) && a.chars().all(is_base58_char),
    }
}

pub fn validate_tx_hash(chain: ChainId, tx_hash: &str) -> bool {
    let h = tx_hash.trim();
    match chain {
        ChainId::Equinox => {
            let clean = h
                .strip_prefix("0x")
                .or_else(|| h.strip_prefix("0X"))
                .unwrap_or(h);
            clean.len() == 64 && is_hex_str(clean)
        }
        ChainId::Bitcoin => h.len() == 64 && is_hex_str(h),
        ChainId::Ethereum | ChainId::Arbitrum => {
            if let Some(clean) = h.strip_prefix("0x").or_else(|| h.strip_prefix("0X")) {
                clean.len() == 64 && is_hex_str(clean)
            } else {
                false
            }
        }
        ChainId::Solana => (64..=90).contains(&h.len()) && h.chars().all(is_base58_char),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_address_validation_across_all_networks() {
        assert!(validate_address(
            ChainId::Equinox,
            "Ebt19oYiFwJM8DeP1H5eGNNVskFpYs7Fmx"
        ));
        assert!(validate_address(
            ChainId::Equinox,
            "eqx1qqqqqqqqqqqqqqqqqqqqqqqqqqqqqq"
        ));
        assert!(validate_address(
            ChainId::Bitcoin,
            "bc1qar0srrr7xfkvy5l643lydnw9re59gtzzwf5mdq"
        ));
        assert!(validate_address(
            ChainId::Ethereum,
            "0x71C7656EC7ab88b098defB751B7401B5f6d8976F"
        ));
        assert!(validate_address(
            ChainId::Arbitrum,
            "0x3f5CE5FBFe3E9af3971dD833D26bA9b5C936f0bE"
        ));
        assert!(validate_address(
            ChainId::Solana,
            "Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB"
        ));

        assert!(!validate_address(ChainId::Bitcoin, "0x1234"));
        assert!(!validate_address(ChainId::Ethereum, "bc1qinvalid"));
        assert!(!validate_address(ChainId::Solana, "0xshort"));
    }

    #[test]
    fn test_tx_hash_validation_across_all_networks() {
        let hex64 = "a".repeat(64);
        assert!(validate_tx_hash(ChainId::Bitcoin, &hex64));
        assert!(validate_tx_hash(ChainId::Equinox, &format!("0x{hex64}")));
        assert!(validate_tx_hash(ChainId::Ethereum, &format!("0x{hex64}")));
        assert!(!validate_tx_hash(ChainId::Ethereum, &hex64));
        assert!(validate_tx_hash(
            ChainId::Solana,
            "5So1Sig22222222222222222222222222222222222222222222222222222222222222222222222222"
        ));
    }
}
