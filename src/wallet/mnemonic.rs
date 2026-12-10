#![allow(dead_code)]
// src/wallet/mnemonic.rs
// Equinox (EQX) L1 — BIP-39 Compatible 11-Bit (2048-Word) Cryptographic Mnemonic Engine
// Features: 128-Bit (12-Word) & 256-Bit (24-Word) CSPRNG Entropy, SHA-256 Checksum Bit-Packing,
// PBKDF2-HMAC-SHA512 Key Stretching, Constant-Time Checksum Verification & RAM Zeroization.

use super::bip39_english::BIP39_ENGLISH_WORDS;
use crate::crypto::hash::constant_time_eq;
use pbkdf2::pbkdf2_hmac;
use rand::{rngs::OsRng, RngCore};
use sha2::{Digest, Sha256, Sha512};
use zeroize::Zeroize;

/// PBKDF2-HMAC-SHA512 রাউন্ড সংখ্যা (BIP-39 স্ট্যান্ডার্ড অনুযায়ী ২,০৪৮ রাউন্ড)
pub const MNEMONIC_PBKDF2_ROUNDS: u32 = 2048;

/// ১২ শব্দের ফ্রেজের জন্য ১৬ বাইট (১২৮ বিট) এনট্রপি
pub const ENTROPY_BYTES_12_WORDS: usize = 16;

/// ২৪ শব্দের ফ্রেজের জন্য ৩২ বাইট (২৫৬ বিট) এনট্রপি
pub const ENTROPY_BYTES_24_WORDS: usize = 32;

/// কোনো শব্দ স্ট্যান্ডার্ড BIP-39 ইংরেজি তালিকায় থাকলে তার ১১-বিট ইন্ডেক্স (`0..2047`) রিটার্ন করে
#[inline]
fn word_to_index(word: &str) -> Option<usize> {
    BIP39_ENGLISH_WORDS.binary_search(&word).ok()
}

/// ইউজারের দেওয়া ম্নিমোনিক ফ্রেজের অতিরিক্ত স্পেস ও বড় হাতের অক্ষর পরিষ্কার (Canonicalize) করে
fn normalize_phrase(phrase: &str) -> String {
    phrase
        .split_whitespace()
        .map(|w| w.trim().to_ascii_lowercase())
        .collect::<Vec<String>>()
        .join(" ")
}

/// হার্ডওয়্যার CSPRNG (`OsRng`) ব্যবহার করে ১২৮-বিট এনট্রপি + ৪-বিট SHA-256 চেকসামসহ ১২ শব্দের ফ্রেজ তৈরি করে
pub fn generate_mnemonic() -> Result<String, String> {
    let mut entropy = [0u8; ENTROPY_BYTES_12_WORDS];
    OsRng.fill_bytes(&mut entropy);
    let result = entropy_to_mnemonic(&entropy);
    entropy.zeroize();
    result
}

/// হার্ডওয়্যার CSPRNG (`OsRng`) ব্যবহার করে ২৫৬-বিট এনট্রপি + ৮-বিট SHA-256 চেকসামসহ ২৪ শব্দের ফ্রেজ তৈরি করে
pub fn generate_mnemonic_24() -> Result<String, String> {
    let mut entropy = [0u8; ENTROPY_BYTES_24_WORDS];
    OsRng.fill_bytes(&mut entropy);
    let result = entropy_to_mnemonic(&entropy);
    entropy.zeroize();
    result
}

/// ১৬/২০/২৪/২৮/৩২-বাইট এনট্রপি থেকে স্ট্যান্ডার্ড BIP-39 (SHA-256 চেকসামসহ ১২/১৫/১৮/২১/২৪ শব্দ) ম্নিমোনিক তৈরি করে
pub fn entropy_to_mnemonic(entropy: &[u8]) -> Result<String, String> {
    let (word_count, checksum_bits) = match entropy.len() {
        16 => (12usize, 4usize),
        20 => (15usize, 5usize),
        24 => (18usize, 6usize),
        28 => (21usize, 7usize),
        32 => (24usize, 8usize),
        other => {
            return Err(format!(
                "অবৈধ এনট্রপি আকার: {} বাইট (হতে হবে ১৬, ২০, ২৪, ২৮ বা ৩২ বাইট)",
                other
            ))
        }
    };

    let checksum_mask = if checksum_bits == 8 {
        0xFFu8
    } else {
        !((1u8 << (8 - checksum_bits)) - 1)
    };

    // SHA-256 হ্যাশের প্রথম বাইট থেকে চেকসাম বিট সংগ্রহ
    let hash = Sha256::digest(entropy);
    let checksum_byte = hash[0] & checksum_mask;

    let mut bit_buffer = vec![0u8; entropy.len() + 1];
    bit_buffer[..entropy.len()].copy_from_slice(entropy);
    bit_buffer[entropy.len()] = checksum_byte;

    let mut selected_words = Vec::with_capacity(word_count);

    for w in 0..word_count {
        let mut idx: usize = 0;
        for b in 0..11 {
            let abs_bit = w * 11 + b;
            let byte_pos = abs_bit / 8;
            let bit_in_byte = 7 - (abs_bit % 8);
            let bit_val = (bit_buffer[byte_pos] >> bit_in_byte) & 1;
            idx = (idx << 1) | (bit_val as usize);
        }
        selected_words.push(BIP39_ENGLISH_WORDS[idx]);
    }

    bit_buffer.zeroize();
    Ok(selected_words.join(" "))
}

/// স্ট্যান্ডার্ড BIP-39 ম্নিমোনিক ফ্রেজের শব্দসংখ্যা, ইংরেজি অভিধানের বৈধতা এবং SHA-256 চেকসাম বিট যাচাই করে
pub fn validate_mnemonic(mnemonic_phrase: &str) -> Result<(), String> {
    let normalized = normalize_phrase(mnemonic_phrase);
    let words: Vec<&str> = normalized.split_whitespace().collect();

    let (entropy_len, checksum_bits) = match words.len() {
        12 => (16usize, 4usize),
        15 => (20usize, 5usize),
        18 => (24usize, 6usize),
        21 => (28usize, 7usize),
        24 => (32usize, 8usize),
        other => {
            return Err(format!(
                "স্ট্যান্ডার্ড BIP-39 ফ্রেজে ১২, ১৫, ১৮, ২১ বা ২৪টি শব্দ থাকতে হবে, পাওয়া গেছে: {}টি",
                other
            ))
        }
    };

    let mut indices = Vec::with_capacity(words.len());
    for (pos, &w) in words.iter().enumerate() {
        let idx = word_to_index(w).ok_or_else(|| {
            format!(
                "ফ্রেজের #{} নম্বর শব্দটি ('{}') স্ট্যান্ডার্ড BIP-39 ইংরেজি তালিকায় নেই বা বানান ভুল",
                pos + 1,
                w
            )
        })?;
        indices.push(idx);
    }

    let mut unpacked = vec![0u8; entropy_len + 1];
    for (w, &idx) in indices.iter().enumerate() {
        for b in 0..11 {
            let bit_val = ((idx >> (10 - b)) & 1) as u8;
            let abs_bit = w * 11 + b;
            let byte_pos = abs_bit / 8;
            let bit_in_byte = 7 - (abs_bit % 8);
            unpacked[byte_pos] |= bit_val << bit_in_byte;
        }
    }

    let extracted_entropy = &unpacked[..entropy_len];
    let expected_hash = Sha256::digest(extracted_entropy);
    let checksum_mask = if checksum_bits == 8 {
        0xFFu8
    } else {
        !((1u8 << (8 - checksum_bits)) - 1)
    };

    let actual_cs = [unpacked[entropy_len] & checksum_mask];
    let expected_cs = [expected_hash[0] & checksum_mask];
    let checksum_ok = constant_time_eq(&actual_cs, &expected_cs);

    unpacked.zeroize();

    if !checksum_ok {
        return Err(
            "রিকভারি ফ্রেজের BIP-39 SHA-256 চেকসাম মেলেনি! কোনো শব্দ ভুল বা ওলটপালট হয়েছে।"
                .to_string(),
        );
    }

    Ok(())
}

/// ১২ বা ২৪ শব্দের ফ্রেজ যাচাই করে BIP-39 স্ট্যান্ডার্ড (PBKDF2-HMAC-SHA512, 2048 rounds) অনুযায়ী ৬৪-বাইট মাস্টার সিড তৈরি করে
pub fn mnemonic_to_seed(
    mnemonic_phrase: &str,
    password_opt: Option<&str>,
) -> Result<[u8; 64], String> {
    // ১. প্রথমেই ফ্রেজের শব্দ ও ক্রিপ্টোগ্রাফিক চেকসাম যাচাই করা হয়
    validate_mnemonic(mnemonic_phrase)?;

    let mut normalized = normalize_phrase(mnemonic_phrase);
    let mut salt = format!("mnemonic{}", password_opt.unwrap_or(""));

    let mut seed = [0u8; 64];
    pbkdf2_hmac::<Sha512>(
        normalized.as_bytes(),
        salt.as_bytes(),
        MNEMONIC_PBKDF2_ROUNDS,
        &mut seed,
    );

    // ২. র‍্যাম থেকে সেন্সিটিভ স্ট্রিং মুছে ফেলা
    normalized.zeroize();
    salt.zeroize();

    Ok(seed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn test_all_2048_words_are_strictly_unique_and_lowercase() {
        assert_eq!(BIP39_ENGLISH_WORDS.len(), 2048);

        let unique_set: HashSet<&str> = BIP39_ENGLISH_WORDS.iter().copied().collect();
        assert_eq!(unique_set.len(), 2048, "Every single word in BIP-39 English list must be unique");

        for w in BIP39_ENGLISH_WORDS {
            assert!(!w.is_empty());
            assert!(w.chars().all(|c| c.is_ascii_lowercase()));
        }

        // Verify official BIP-39 English standard vectors (not synthetic words)
        assert_eq!(BIP39_ENGLISH_WORDS[0], "abandon");
        assert_eq!(BIP39_ENGLISH_WORDS[2047], "zoo");
        assert!(word_to_index("abandonapex").is_none());

        let zero_12 = entropy_to_mnemonic(&[0u8; 16]).unwrap();
        assert_eq!(
            zero_12,
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about"
        );
        let zero_24 = entropy_to_mnemonic(&[0u8; 32]).unwrap();
        assert_eq!(
            zero_24,
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon art"
        );

        // Official BIP-39 vector seed check with "TREZOR" passphrase
        let seed_trezor = mnemonic_to_seed(&zero_12, Some("TREZOR")).unwrap();
        assert_eq!(
            hex::encode(seed_trezor),
            "c55257c360c07c72029aebc1b53c05ed0362ada38ead3e3e9efa3708e53495531f09a6987599d18264c1e1c92f2cf141630c7a3c4ab7c81b2f001698e7463b04"
        );
    }

    #[test]
    fn test_12_and_24_word_generation_and_checksum_verification() {
        let phrase_12 = generate_mnemonic().expect("12-word generation failed");
        assert_eq!(phrase_12.split_whitespace().count(), 12);
        assert!(validate_mnemonic(&phrase_12).is_ok());

        let seed_1 = mnemonic_to_seed(&phrase_12, Some("MyPassphrase")).unwrap();
        let seed_2 = mnemonic_to_seed(&phrase_12, Some("MyPassphrase")).unwrap();
        let seed_no_pass = mnemonic_to_seed(&phrase_12, None).unwrap();
        assert_eq!(seed_1, seed_2);
        assert_ne!(seed_1, seed_no_pass);

        let phrase_24 = generate_mnemonic_24().expect("24-word generation failed");
        assert_eq!(phrase_24.split_whitespace().count(), 24);
        assert!(validate_mnemonic(&phrase_24).is_ok());
    }

    #[test]
    fn test_tampered_mnemonic_rejected_by_sha256_checksum() {
        let entropy = [0x42u8; ENTROPY_BYTES_12_WORDS];
        let valid_phrase = entropy_to_mnemonic(&entropy).unwrap();
        assert!(validate_mnemonic(&valid_phrase).is_ok());

        // শেষের শব্দটি বদলে দিলে চেকসাম ফেইল করতে বাধ্য
        let mut words: Vec<&str> = valid_phrase.split_whitespace().collect();
        words[11] = if words[11] == "abandon" { "ability" } else { "abandon" };
        let tampered_phrase = words.join(" ");

        assert!(
            mnemonic_to_seed(&tampered_phrase, None).is_err(),
            "Tampered mnemonic phrase must be rejected by SHA-256 checksum!"
        );
    }
}
