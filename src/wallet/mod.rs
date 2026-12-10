#![allow(dead_code)]
// src/wallet/mod.rs
// Equinox (EQX) L1 — এইচডি ওয়ালেট, ম্নিমোনিক, কি-স্টোর এবং অফলাইন ট্রানজ্যাকশন সাইনার মডিউল।

pub mod address;
mod bip39_english;
pub mod cipher;
pub mod hd_derivation;
pub mod keystore;
pub mod manager;
pub mod mnemonic;
pub mod signer;

pub use address::{
    decode_address_payload, hash160_to_address, hash160_to_address_for_network, is_valid_address,
    is_valid_address_for_network, pubkey_to_address, pubkey_to_address_for_network,
    validate_address_strict, validate_address_strict_for_network, verify_address_ownership,
    verify_address_ownership_for_network,
};
#[cfg(test)]
pub use address::{
    derive_deterministic_genesis_address, derive_deterministic_genesis_address_for_network,
};
pub use cipher::{decrypt_data, encrypt_data};
pub use hd_derivation::{DerivationPath, HDWallet, BIP44_PURPOSE, EQUINOX_COIN_TYPE, HARDENED_BIT};
pub use keystore::WalletKeystore;
pub use manager::WalletManager;
pub use signer::OfflineSigner;
