#![forbid(unsafe_code)]

use pbkdf2::pbkdf2_hmac;
use sha2::{Digest, Sha256, Sha512};
use zeroize::{Zeroize, Zeroizing};

use crate::bip39_english::BIP39_ENGLISH_WORDS;
use crate::WalletError;

pub const BIP39_PBKDF2_ROUNDS: u32 = 2_048;

#[inline]
fn word_to_index(word: &str) -> Option<usize> {
    BIP39_ENGLISH_WORDS.binary_search(&word).ok()
}

/// Encodes 128/160/192/224/256-bit entropy into a standard 2048-word English BIP-39 mnemonic with SHA-256 checksum.
pub fn entropy_to_mnemonic(entropy: &[u8]) -> Result<Zeroizing<String>, WalletError> {
    let (word_count, checksum_bits) = match entropy.len() {
        16 => (12usize, 4usize),
        20 => (15usize, 5usize),
        24 => (18usize, 6usize),
        28 => (21usize, 7usize),
        32 => (24usize, 8usize),
        _ => return Err(WalletError::InvalidMnemonicLength),
    };

    let checksum_mask = if checksum_bits == 8 {
        0xFFu8
    } else {
        !((1u8 << (8 - checksum_bits)) - 1)
    };

    let hash = Sha256::digest(entropy);
    let mut bit_buffer = Zeroizing::new(vec![0u8; entropy.len() + 1]);
    bit_buffer[..entropy.len()].copy_from_slice(entropy);
    bit_buffer[entropy.len()] = hash[0] & checksum_mask;

    let mut words = Vec::with_capacity(word_count);
    for w in 0..word_count {
        let mut idx: usize = 0;
        for b in 0..11 {
            let abs_bit = w * 11 + b;
            let byte_pos = abs_bit / 8;
            let bit_in_byte = 7 - (abs_bit % 8);
            let bit_val = (bit_buffer[byte_pos] >> bit_in_byte) & 1;
            idx = (idx << 1) | (bit_val as usize);
        }
        words.push(BIP39_ENGLISH_WORDS[idx]);
    }

    Ok(Zeroizing::new(words.join(" ")))
}

/// Validates standard 2048-word English BIP-39 mnemonic (word count, wordlist membership, and SHA-256 checksum).
pub fn validate_mnemonic(phrase: &str) -> Result<Vec<String>, WalletError> {
    let words: Vec<String> = phrase
        .split_whitespace()
        .map(|w| w.trim().to_ascii_lowercase())
        .collect();

    let (entropy_len, checksum_bits) = match words.len() {
        12 => (16usize, 4usize),
        15 => (20usize, 5usize),
        18 => (24usize, 6usize),
        21 => (28usize, 7usize),
        24 => (32usize, 8usize),
        _ => return Err(WalletError::InvalidMnemonicLength),
    };

    let mut indices = Vec::with_capacity(words.len());
    for w in &words {
        if w.is_empty() || !w.bytes().all(|b| b.is_ascii_lowercase()) {
            return Err(WalletError::InvalidMnemonicFormat);
        }
        let idx = word_to_index(w).ok_or(WalletError::InvalidMnemonicFormat)?;
        indices.push(idx);
    }

    let mut unpacked = Zeroizing::new(vec![0u8; entropy_len + 1]);
    for (w, &idx) in indices.iter().enumerate() {
        for b in 0..11 {
            let bit_val = ((idx >> (10 - b)) & 1) as u8;
            let abs_bit = w * 11 + b;
            let byte_pos = abs_bit / 8;
            let bit_in_byte = 7 - (abs_bit % 8);
            unpacked[byte_pos] |= bit_val << bit_in_byte;
        }
    }

    let expected_hash = Sha256::digest(&unpacked[..entropy_len]);
    let checksum_mask = if checksum_bits == 8 {
        0xFFu8
    } else {
        !((1u8 << (8 - checksum_bits)) - 1)
    };
    let diff = (unpacked[entropy_len] ^ expected_hash[0]) & checksum_mask;
    indices.zeroize();

    if diff != 0 {
        return Err(WalletError::InvalidMnemonicFormat);
    }
    Ok(words)
}

/// Backward-compatible alias enforcing full standard BIP-39 wordlist and SHA-256 checksum validation.
pub fn validate_mnemonic_format(phrase: &str) -> Result<Vec<String>, WalletError> {
    validate_mnemonic(phrase)
}

/// Standard BIP-39 PBKDF2-HMAC-SHA512 seed derivation (64-byte zeroizing seed).
pub fn mnemonic_to_seed(phrase: &str, passphrase: &str) -> Result<Zeroizing<[u8; 64]>, WalletError> {
    let mut words = validate_mnemonic(phrase)?;
    let normalized = Zeroizing::new(words.join(" "));
    for w in &mut words {
        w.zeroize();
    }
    let salt = Zeroizing::new(format!("mnemonic{}", passphrase));

    let mut seed = Zeroizing::new([0u8; 64]);
    pbkdf2_hmac::<Sha512>(
        normalized.as_bytes(),
        salt.as_bytes(),
        BIP39_PBKDF2_ROUNDS,
        &mut *seed,
    );
    Ok(seed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_standard_bip39_wordlist_checksum_and_official_vectors() {
        assert_eq!(BIP39_ENGLISH_WORDS.len(), 2048);
        assert_eq!(BIP39_ENGLISH_WORDS[0], "abandon");
        assert_eq!(BIP39_ENGLISH_WORDS[2047], "zoo");

        let phrase_12 = entropy_to_mnemonic(&[0u8; 16]).unwrap();
        assert_eq!(
            &*phrase_12,
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
        );
        assert!(validate_mnemonic(&phrase_12).is_ok());

        // Official BIP-39 vector seed check with "TREZOR" passphrase
        let seed_trezor = mnemonic_to_seed(&phrase_12, "TREZOR").unwrap();
        assert_eq!(
            seed_trezor.as_ref(),
            &[
                0xc5, 0x52, 0x57, 0xc3, 0x60, 0xc0, 0x7c, 0x72,
                0x02, 0x9a, 0xeb, 0xc1, 0xb5, 0x3c, 0x05, 0xed,
                0x03, 0x62, 0xad, 0xa3, 0x8e, 0xad, 0x3e, 0x3e,
                0x9e, 0xfa, 0x37, 0x08, 0xe5, 0x34, 0x95, 0x53,
                0x1f, 0x09, 0xa6, 0x98, 0x75, 0x99, 0xd1, 0x82,
                0x64, 0xc1, 0xe1, 0xc9, 0x2f, 0x2c, 0xf1, 0x41,
                0x63, 0x0c, 0x7a, 0x3c, 0x4a, 0xb7, 0xc8, 0x1b,
                0x2f, 0x00, 0x16, 0x98, 0xe7, 0x46, 0x3b, 0x04,
            ]
        );

        // Tampered checksum word must be rejected (even though "abandon" is in wordlist)
        let bad_checksum =
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon";
        assert_eq!(
            validate_mnemonic(bad_checksum),
            Err(WalletError::InvalidMnemonicFormat)
        );
        assert!(mnemonic_to_seed(bad_checksum, "").is_err());

        // Non-BIP39 synthetic word must be rejected
        let synthetic =
            "abandonapex abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";
        assert_eq!(
            validate_mnemonic(synthetic),
            Err(WalletError::InvalidMnemonicFormat)
        );
    }
}
