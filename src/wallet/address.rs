#![allow(dead_code)]
// src/wallet/address.rs
// Equinox (EQX) L1 — Audit-Grade Base58Check Address Generator, Strict 25-Byte Payload Validator,
// Network-Isolated Prefixes (`eqx` Mainnet / `teqx` Testnet), Deterministic Genesis Vault Address Generator
// & Public-Key Ownership Verifier.

use crate::config::{
    Network, NetworkConfig, ADDRESS_VERSION_BYTE, MAINNET_ADDRESS_PREFIX,
    MAINNET_ADDRESS_VERSION_BYTE, TESTNET_ADDRESS_PREFIX, TESTNET_ADDRESS_VERSION_BYTE,
};
use crate::crypto::hash::{constant_time_eq, hash160, sha256d, Hash160};
use crate::crypto::keys::PublicKeyBytes;

fn encode_base58check(version_byte: u8, pub_hash: &Hash160) -> String {
    let mut payload = [0u8; 21];
    payload[0] = version_byte;
    payload[1..21].copy_from_slice(pub_hash);

    let checksum = sha256d(&payload);
    let mut full_bytes = [0u8; 25];
    full_bytes[0..21].copy_from_slice(&payload);
    full_bytes[21..25].copy_from_slice(&checksum[..4]);

    bs58::encode(full_bytes).into_string()
}

fn decode_base58check(encoded: &str, expected_version: u8) -> Result<Hash160, String> {
    if encoded.len() < 26 || encoded.len() > 35 {
        return Err("Invalid Base58Check address length".to_string());
    }
    let decoded = bs58::decode(encoded)
        .into_vec()
        .map_err(|_| "Invalid Base58 encoding".to_string())?;
    if decoded.len() != 25 || decoded[0] != expected_version {
        return Err("Invalid address payload length or version byte".to_string());
    }

    let payload = &decoded[0..21];
    let expected_checksum = &decoded[21..25];
    let actual_checksum = sha256d(payload);
    if !constant_time_eq(&actual_checksum[..4], expected_checksum) {
        return Err("Address checksum mismatch".to_string());
    }

    let mut h160 = [0u8; 20];
    h160.copy_from_slice(&decoded[1..21]);
    Ok(h160)
}

/// Decodes any supported Equinox address (`eqx...`, `teqx...`, or standard `E...`)
/// into its `(Option<Network>, Hash160)` pair while strictly verifying the 4-byte checksum.
/// Explicit `eqx...` and `teqx...` prefixes bind to Mainnet and Testnet respectively;
/// standard unprefixed `E...` (0x21) addresses are valid on both networks.
fn decode_address_with_scope(address: &str) -> Result<(Option<Network>, Hash160), String> {
    let trimmed = address.trim();
    if trimmed.is_empty() {
        return Err("Empty address".to_string());
    }

    if let Some(body) = trimmed.strip_prefix(TESTNET_ADDRESS_PREFIX) {
        let h160 = decode_base58check(body, TESTNET_ADDRESS_VERSION_BYTE)?;
        return Ok((Some(Network::Testnet), h160));
    }

    if let Some(body) = trimmed.strip_prefix(MAINNET_ADDRESS_PREFIX) {
        let h160 = decode_base58check(body, MAINNET_ADDRESS_VERSION_BYTE)?;
        return Ok((Some(Network::Mainnet), h160));
    }

    let h160 = decode_base58check(trimmed, ADDRESS_VERSION_BYTE)?;
    Ok((None, h160))
}

/// Decodes any supported Equinox address (`eqx...`, `teqx...`, or legacy `E...`)
/// into its `(Network, Hash160)` pair while strictly verifying the 4-byte checksum.
pub fn decode_address_payload(address: &str) -> Result<(Network, Hash160), String> {
    let (scope, h160) = decode_address_with_scope(address)?;
    Ok((scope.unwrap_or(Network::Mainnet), h160))
}

/// পাবলিক কি থেকে Base58Check এনকোডেড Equinox ওয়ালেট অ্যাড্রেস তৈরি করে (সর্বদা 'E' দিয়ে শুরু হবে)
pub fn pubkey_to_address(pubkey: &PublicKeyBytes) -> String {
    let pub_hash: Hash160 = hash160(pubkey);
    hash160_to_address(&pub_hash)
}

/// ২০-বাইট Hash160 পেলোড থেকে Base58Check অ্যাড্রেস তৈরি করে
pub fn hash160_to_address(pub_hash: &Hash160) -> String {
    encode_base58check(ADDRESS_VERSION_BYTE, pub_hash)
}

/// Derives a network-prefixed Equinox address (`eqx...` on Mainnet, `teqx...` on Testnet).
pub fn pubkey_to_address_for_network(pubkey: &PublicKeyBytes, config: &NetworkConfig) -> String {
    let pub_hash: Hash160 = hash160(pubkey);
    hash160_to_address_for_network(&pub_hash, config)
}

/// Encodes a 20-byte Hash160 payload into a network-prefixed Equinox address.
pub fn hash160_to_address_for_network(pub_hash: &Hash160, config: &NetworkConfig) -> String {
    let body = encode_base58check(config.address_version_byte, pub_hash);
    format!("{}{}", config.address_prefix, body)
}

/// টেস্ট-অনলি: প্রটোকলের জেনেসিস ভল্টের জন্য ডিটারমিনিস্টিক ক্রিপ্টোগ্রাফিক অ্যাড্রেস তৈরি করে
#[cfg(test)]
pub fn derive_deterministic_genesis_address(vault_role_tag: &str) -> String {
    use crate::crypto::hash::sha256d_tagged;
    use crate::crypto::keys::KeyPair;
    let seed = sha256d_tagged(b"EQX_OFFICIAL_GENESIS_VAULT_KEY_V1", vault_role_tag.as_bytes());
    let kp = KeyPair::from_secret_bytes(seed);
    pubkey_to_address(&kp.public_key())
}

/// টেস্ট-অনলি: নির্দিষ্ট `NetworkConfig`-এর জন্য ডিটারমিনিস্টিক জেনেসিস ভল্ট অ্যাড্রেস তৈরি করে
#[cfg(test)]
pub fn derive_deterministic_genesis_address_for_network(
    vault_role_tag: &str,
    config: &NetworkConfig,
) -> String {
    use crate::crypto::hash::sha256d_tagged;
    use crate::crypto::keys::KeyPair;
    let scoped_tag = format!("{}:{}", config.network.as_str(), vault_role_tag);
    let seed = sha256d_tagged(b"EQX_OFFICIAL_GENESIS_VAULT_KEY_V1", scoped_tag.as_bytes());
    let kp = KeyPair::from_secret_bytes(seed);
    pubkey_to_address_for_network(&kp.public_key(), config)
}

/// ওয়ালেট অ্যাড্রেস ফরম্যাট, ভার্সন বাইট ও ৪-বাইট চেকসাম কঠোরভাবে যাচাই করে
pub fn is_valid_address(address: &str) -> bool {
    decode_address_payload(address).is_ok()
}

/// Validates an address and ensures it belongs to the specified network (`Mainnet` vs `Testnet`).
/// Accepts `teqx...` on Testnet, `eqx...` on Mainnet, and standard unprefixed `E...` on both.
pub fn is_valid_address_for_network(address: &str, network: Network) -> bool {
    matches!(
        decode_address_with_scope(address),
        Ok((Some(addr_net), _)) if addr_net == network
    ) || matches!(decode_address_with_scope(address), Ok((None, _)))
}

/// কঠোর স্ট্রিং অ্যাড্রেস ভ্যালিডেশন
pub fn validate_address_strict(address: &str) -> Result<(), String> {
    if !is_valid_address(address) {
        return Err(format!("অবৈধ Equinox ওয়ালেট অ্যাড্রেস: {}", address));
    }
    Ok(())
}

/// Strict address validation scoped to a specific network.
pub fn validate_address_strict_for_network(address: &str, network: Network) -> Result<(), String> {
    if !is_valid_address_for_network(address, network) {
        return Err(format!(
            "Invalid Equinox {} address: {}",
            network.as_str(),
            address
        ));
    }
    Ok(())
}

/// ক্রিপ্টোগ্রাফিক মালিকানা যাচাই: প্রদত্ত পাবলিক কি আসলেই এই ওয়ালেট অ্যাড্রেসের মালিক কি না তা পরীক্ষা করে
pub fn verify_address_ownership(address: &str, pubkey: &PublicKeyBytes) -> Result<bool, String> {
    let (_net, decoded_h160) = decode_address_payload(address)
        .map_err(|_| format!("অবৈধ অ্যাড্রেস: {}", address))?;
    let expected_h160 = hash160(pubkey);
    Ok(constant_time_eq(&decoded_h160, &expected_h160))
}

/// Verifies address ownership and enforces that the address belongs to `network`.
pub fn verify_address_ownership_for_network(
    address: &str,
    pubkey: &PublicKeyBytes,
    network: Network,
) -> Result<bool, String> {
    let (scope, decoded_h160) = decode_address_with_scope(address)
        .map_err(|_| format!("অবৈধ অ্যাড্রেস: {}", address))?;
    if let Some(addr_net) = scope {
        if addr_net != network {
            return Err(format!(
                "Address network mismatch: expected {}",
                network.as_str()
            ));
        }
    }
    let expected_h160 = hash160(pubkey);
    Ok(constant_time_eq(&decoded_h160, &expected_h160))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::keys::KeyPair;

    #[test]
    fn test_address_generation_and_strict_validation() {
        let kp = KeyPair::generate();
        let addr = pubkey_to_address(&kp.public_key());

        assert!(addr.starts_with('E'));
        assert!(is_valid_address(&addr));
        assert!(validate_address_strict(&addr).is_ok());
        assert!(verify_address_ownership(&addr, &kp.public_key()).unwrap());
        assert!(!is_valid_address("EQXInvalidAddressStringWithBadChecksum"));
    }

    #[test]
    fn test_network_prefixed_addresses_and_isolation() {
        let kp = KeyPair::generate();
        let mainnet_cfg = NetworkConfig::mainnet();
        let testnet_cfg = NetworkConfig::testnet();

        let main_addr = pubkey_to_address_for_network(&kp.public_key(), &mainnet_cfg);
        let test_addr = pubkey_to_address_for_network(&kp.public_key(), &testnet_cfg);

        assert!(main_addr.starts_with("eqx"));
        assert!(test_addr.starts_with("teqx"));
        assert_ne!(main_addr, test_addr);

        assert!(is_valid_address(&main_addr));
        assert!(is_valid_address(&test_addr));

        assert!(is_valid_address_for_network(&main_addr, Network::Mainnet));
        assert!(!is_valid_address_for_network(&main_addr, Network::Testnet));
        assert!(is_valid_address_for_network(&test_addr, Network::Testnet));
        assert!(!is_valid_address_for_network(&test_addr, Network::Mainnet));
        let standard_e_addr = pubkey_to_address(&kp.public_key());
        assert!(is_valid_address_for_network(&standard_e_addr, Network::Testnet));
        assert!(is_valid_address_for_network(&standard_e_addr, Network::Mainnet));

        assert!(verify_address_ownership(&main_addr, &kp.public_key()).unwrap());
        assert!(verify_address_ownership(&test_addr, &kp.public_key()).unwrap());
        assert!(verify_address_ownership_for_network(
            &test_addr,
            &kp.public_key(),
            Network::Testnet
        )
        .unwrap());
        assert!(verify_address_ownership_for_network(
            &test_addr,
            &kp.public_key(),
            Network::Mainnet
        )
        .is_err());
    }

    #[test]
    fn test_genesis_addresses_and_tamper_rejection() {
        let genesis_owner = derive_deterministic_genesis_address("OWNER_TIMELOCK_VAULT");
        let genesis_liquidity = derive_deterministic_genesis_address("EXCHANGE_LIQUIDITY_VAULT");

        assert!(genesis_owner.starts_with('E'));
        assert!(is_valid_address(&genesis_owner));
        assert!(is_valid_address(&genesis_liquidity));
        assert_ne!(genesis_owner, genesis_liquidity);

        // ১টি অক্ষর পরিবর্তন করলেই চেকসাম গার্ড তা ধরে ফেলবে
        let mut tampered = genesis_owner.clone();
        tampered.pop();
        tampered.push(if genesis_owner.ends_with('1') { '2' } else { '1' });
        assert!(!is_valid_address(&tampered));
    }
}
