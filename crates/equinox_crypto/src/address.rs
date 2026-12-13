#![forbid(unsafe_code)]

use ripemd::Ripemd160;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::CryptoError;

/// Version byte 0x21 (33) mathematically guarantees every 25-byte Base58Check address starts with 'E' (34 chars).
pub const ADDRESS_VERSION_MAINNET: u8 = 0x21;
pub const MAINNET_ADDRESS_PREFIX: &str = "eqx";
pub const MAINNET_ADDRESS_VERSION_BYTE: u8 = 0x21;
pub const TESTNET_ADDRESS_PREFIX: &str = "teqx";
pub const TESTNET_ADDRESS_VERSION_BYTE: u8 = 0x6f;

/// Supported Equinox address networks, matching `src/config.rs` (`eqx` Mainnet / `teqx` Testnet).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressNetwork {
    Mainnet,
    Testnet,
}

impl AddressNetwork {
    pub const fn prefix(self) -> &'static str {
        match self {
            AddressNetwork::Mainnet => MAINNET_ADDRESS_PREFIX,
            AddressNetwork::Testnet => TESTNET_ADDRESS_PREFIX,
        }
    }

    pub const fn version_byte(self) -> u8 {
        match self {
            AddressNetwork::Mainnet => MAINNET_ADDRESS_VERSION_BYTE,
            AddressNetwork::Testnet => TESTNET_ADDRESS_VERSION_BYTE,
        }
    }
}

pub fn hash160(pubkey: &[u8; 32]) -> [u8; 20] {
    let sha = Sha256::digest(pubkey);
    let ripe = Ripemd160::digest(sha);
    let mut out = [0u8; 20];
    out.copy_from_slice(&ripe);
    out
}

fn double_sha256_checksum(data: &[u8]) -> [u8; 4] {
    let first = Sha256::digest(data);
    let second = Sha256::digest(first);
    [second[0], second[1], second[2], second[3]]
}

fn encode_base58check(version_byte: u8, h160: &[u8; 20]) -> String {
    let mut payload = [0u8; 25];
    payload[0] = version_byte;
    payload[1..21].copy_from_slice(h160);
    let checksum = double_sha256_checksum(&payload[..21]);
    payload[21..25].copy_from_slice(&checksum);
    bs58::encode(payload).into_string()
}

fn decode_base58check(encoded: &str, expected_version: u8) -> Result<[u8; 20], CryptoError> {
    if encoded.len() < 26 || encoded.len() > 35 {
        return Err(CryptoError::InvalidAddressVersionOrLength);
    }
    let raw = bs58::decode(encoded)
        .into_vec()
        .map_err(|_| CryptoError::InvalidAddressEncoding)?;

    if raw.len() != 25 || raw[0] != expected_version {
        return Err(CryptoError::InvalidAddressVersionOrLength);
    }

    let expected = double_sha256_checksum(&raw[..21]);
    let provided = &raw[21..25];
    if !bool::from(provided.ct_eq(&expected)) {
        return Err(CryptoError::InvalidAddressChecksum);
    }

    let mut h160 = [0u8; 20];
    h160.copy_from_slice(&raw[1..21]);
    Ok(h160)
}

pub fn encode_mainnet_address(pubkey: &[u8; 32]) -> String {
    let h160 = hash160(pubkey);
    encode_from_hash160(&h160)
}

pub fn encode_from_hash160(h160: &[u8; 20]) -> String {
    encode_base58check(ADDRESS_VERSION_MAINNET, h160)
}

/// Encodes a public key into a network-prefixed Equinox address (`eqx...` on Mainnet, `teqx...` on Testnet).
pub fn encode_address_for_network(pubkey: &[u8; 32], network: AddressNetwork) -> String {
    let h160 = hash160(pubkey);
    encode_from_hash160_for_network(&h160, network)
}

/// Encodes a 20-byte Hash160 into a network-prefixed Equinox address (`eqx...` or `teqx...`).
pub fn encode_from_hash160_for_network(h160: &[u8; 20], network: AddressNetwork) -> String {
    let body = encode_base58check(network.version_byte(), h160);
    format!("{}{}", network.prefix(), body)
}

/// Decodes any supported Equinox address (`eqx...`, `teqx...`, or standard `E...`)
/// into its `(AddressNetwork, Hash160)` pair while strictly verifying the 4-byte checksum.
pub fn decode_address_payload(address: &str) -> Result<(AddressNetwork, [u8; 20]), CryptoError> {
    let trimmed = address.trim();
    if trimmed.is_empty() {
        return Err(CryptoError::InvalidAddressVersionOrLength);
    }

    if let Some(body) = trimmed.strip_prefix(TESTNET_ADDRESS_PREFIX) {
        let h160 = decode_base58check(body, TESTNET_ADDRESS_VERSION_BYTE)?;
        return Ok((AddressNetwork::Testnet, h160));
    }

    if let Some(body) = trimmed.strip_prefix(MAINNET_ADDRESS_PREFIX) {
        let h160 = decode_base58check(body, MAINNET_ADDRESS_VERSION_BYTE)?;
        return Ok((AddressNetwork::Mainnet, h160));
    }

    let h160 = decode_base58check(trimmed, MAINNET_ADDRESS_VERSION_BYTE)?;
    Ok((AddressNetwork::Mainnet, h160))
}

/// Validates and decodes an Equinox address for `network`.
/// Accepts explicit network-prefixed addresses (`eqx...` on Mainnet, `teqx...` on Testnet)
/// as well as standard unprefixed `E...` (0x21) wallet addresses on both networks,
/// while strictly rejecting cross-network prefixes (`eqx...` on Testnet, `teqx...` on Mainnet).
pub fn decode_and_verify_address_for_network(
    address: &str,
    network: AddressNetwork,
) -> Result<[u8; 20], CryptoError> {
    let trimmed = address.trim();
    if trimmed.is_empty() {
        return Err(CryptoError::InvalidAddressVersionOrLength);
    }

    if let Some(body) = trimmed.strip_prefix(TESTNET_ADDRESS_PREFIX) {
        if network != AddressNetwork::Testnet {
            return Err(CryptoError::InvalidAddressVersionOrLength);
        }
        return decode_base58check(body, TESTNET_ADDRESS_VERSION_BYTE);
    }

    if let Some(body) = trimmed.strip_prefix(MAINNET_ADDRESS_PREFIX) {
        if network != AddressNetwork::Mainnet {
            return Err(CryptoError::InvalidAddressVersionOrLength);
        }
        return decode_base58check(body, MAINNET_ADDRESS_VERSION_BYTE);
    }

    decode_base58check(trimmed, MAINNET_ADDRESS_VERSION_BYTE)
}

pub fn decode_and_verify_address(address: &str) -> Result<[u8; 20], CryptoError> {
    decode_and_verify_address_for_network(address, AddressNetwork::Mainnet)
}
