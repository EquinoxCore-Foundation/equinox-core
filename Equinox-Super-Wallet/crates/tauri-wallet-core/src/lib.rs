#![forbid(unsafe_code)]
#![allow(dead_code)]

use aes_gcm::aead::{Aead, Payload};
use aes_gcm::{Aes256Gcm, KeyInit, Nonce};
use equinox_key_vault::HdWalletEngine;
use rand::rngs::OsRng;
use rand::RngCore;
use sha2::Sha256;
use std::collections::{HashMap, HashSet};
use std::hint::black_box;
use std::sync::atomic::{compiler_fence, Ordering};
use zeroize::{Zeroize, Zeroizing};

pub const HD_COIN_TYPE_EQX: u32 = 9333;
pub const GAP_LIMIT: u32 = 20;
pub const MAX_FAILED_UNLOCK_ATTEMPTS: u32 = 10;
pub const LOCKOUT_DURATION_SECS: u64 = 3600;
pub const INACTIVITY_AUTO_LOCK_SECS: u64 = 300;
pub const PBKDF2_ITERATIONS: u32 = 210_000;

const VAULT_AAD: &[u8] = b"equinox-tauri-wallet-v1";

pub struct SecretSeedBuffer {
    pub bytes: Vec<u8>,
}

impl SecretSeedBuffer {
    pub fn from_slice(data: &[u8]) -> Self {
        Self {
            bytes: data.to_vec(),
        }
    }

    pub fn zeroize_now(&mut self) {
        self.bytes.zeroize();
        black_box(&mut self.bytes);
        compiler_fence(Ordering::SeqCst);
    }
}

impl Drop for SecretSeedBuffer {
    fn drop(&mut self) {
        self.zeroize_now();
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MnemonicChallenge {
    pub positions_one_based: [usize; 3],
    pub expected_words: [String; 3],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EncryptedKeystore {
    pub version: u8,
    pub kdf_name: String,
    pub salt: [u8; 16],
    pub nonce: [u8; 12],
    pub ciphertext: Vec<u8>,
    pub gcm_auth_tag: [u8; 16],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DerivedHdAccount {
    pub index: u32,
    pub derivation_path: String,
    pub label: String,
    pub eqx_address: String,
    pub btc_bip84_address: String,
    pub evm_bip44_address: String,
}

pub struct RustWalletCore {
    pub keystore: Option<EncryptedKeystore>,
    pub unlocked_seed_ram: Option<SecretSeedBuffer>,
    pub active_account_index: u32,
    pub account_labels: HashMap<u32, String>,
    pub failed_attempts: u32,
    pub next_allowed_unlock_unix: u64,
    pub locked_until_unix: u64,
    pub last_activity_unix: u64,
    pub allowed_tauri_commands: HashSet<String>,
}

impl RustWalletCore {
    pub fn new() -> Self {
        let allowed_tauri_commands = [
            "create_wallet",
            "verify_seed_challenge",
            "unlock_wallet",
            "lock_wallet",
            "recover_wallet",
            "switch_account",
            "sign_tx",
            "create_invoice",
            "poll_invoice_status",
        ]
        .into_iter()
        .map(str::to_string)
        .collect();

        Self {
            keystore: None,
            unlocked_seed_ram: None,
            active_account_index: 0,
            account_labels: HashMap::new(),
            failed_attempts: 0,
            next_allowed_unlock_unix: 0,
            locked_until_unix: 0,
            last_activity_unix: 0,
            allowed_tauri_commands,
        }
    }

    pub fn os_csprng_bytes(len: usize) -> Vec<u8> {
        let mut bytes = vec![0u8; len];
        OsRng.fill_bytes(&mut bytes);
        bytes
    }

    pub fn generate_unique_12_word_mnemonic() -> Result<(String, MnemonicChallenge), String> {
        let phrase =
            HdWalletEngine::generate_bip39_mnemonic_12().map_err(|error| error.to_string())?;
        let words: Vec<String> = phrase.split_whitespace().map(str::to_string).collect();
        let random = Self::os_csprng_bytes(3);
        let mut positions = (0..12).collect::<Vec<usize>>();
        for i in 0..3 {
            let swap_with = i + random[i] as usize % (12 - i);
            positions.swap(i, swap_with);
        }
        let positions = [positions[0], positions[1], positions[2]];
        let challenge = MnemonicChallenge {
            positions_one_based: [positions[0] + 1, positions[1] + 1, positions[2] + 1],
            expected_words: [
                words[positions[0]].clone(),
                words[positions[1]].clone(),
                words[positions[2]].clone(),
            ],
        };
        Ok((phrase.to_string(), challenge))
    }

    pub fn verify_mnemonic_challenge(
        challenge: &MnemonicChallenge,
        w1: &str,
        w2: &str,
        w3: &str,
    ) -> bool {
        challenge.expected_words[0] == w1.trim().to_lowercase()
            && challenge.expected_words[1] == w2.trim().to_lowercase()
            && challenge.expected_words[2] == w3.trim().to_lowercase()
    }

    pub fn check_password_strength(password: &str) -> Result<u8, String> {
        if password.chars().count() < 8 {
            return Err("Password must be at least 8 characters long".to_string());
        }
        let score = password.chars().any(|c| c.is_ascii_uppercase()) as u8
            + password.chars().any(|c| c.is_ascii_lowercase()) as u8
            + password.chars().any(|c| c.is_ascii_digit()) as u8
            + password.chars().any(|c| !c.is_ascii_alphanumeric()) as u8;
        Ok(score)
    }

    pub fn derive_pbkdf2_key(password: &str, salt: &[u8; 16]) -> Result<[u8; 32], String> {
        Self::check_password_strength(password)?;
        let mut key = [0u8; 32];
        pbkdf2::pbkdf2_hmac::<Sha256>(password.as_bytes(), salt, PBKDF2_ITERATIONS, &mut key);
        Ok(key)
    }

    pub fn register_and_encrypt_keystore(
        &mut self,
        mnemonic_phrase: &str,
        password: &str,
        current_unix: u64,
    ) -> Result<DerivedHdAccount, String> {
        let normalized_phrase = mnemonic_phrase
            .split_whitespace()
            .map(str::to_lowercase)
            .collect::<Vec<_>>()
            .join(" ");
        if normalized_phrase.split_whitespace().count() != 12 {
            return Err("Invalid 12-word BIP-39 recovery phrase".to_string());
        }
        let seed_buf = SecretSeedBuffer::from_slice(normalized_phrase.as_bytes());
        let first_account = Self::derive_hd_account(&seed_buf.bytes, 0, "Main Portfolio")?;
        Self::check_password_strength(password)?;

        let mut salt = [0u8; 16];
        let mut nonce = [0u8; 12];
        OsRng.fill_bytes(&mut salt);
        OsRng.fill_bytes(&mut nonce);
        let mut key = Zeroizing::new(Self::derive_pbkdf2_key(password, &salt)?);
        let cipher = Aes256Gcm::new_from_slice(&*key).map_err(|_| "Invalid vault key")?;
        let encrypted = cipher
            .encrypt(
                Nonce::from_slice(&nonce),
                Payload {
                    msg: &seed_buf.bytes,
                    aad: VAULT_AAD,
                },
            )
            .map_err(|_| "Unable to encrypt wallet vault")?;
        if encrypted.len() < 16 {
            return Err("Encrypted wallet vault is invalid".to_string());
        }
        let split_at = encrypted.len() - 16;
        let mut ciphertext = encrypted;
        let tag_bytes = ciphertext.split_off(split_at);
        let mut gcm_auth_tag = [0u8; 16];
        gcm_auth_tag.copy_from_slice(&tag_bytes);
        key.zeroize();

        self.keystore = Some(EncryptedKeystore {
            version: 1,
            kdf_name: format!("PBKDF2-HMAC-SHA256-{}", PBKDF2_ITERATIONS),
            salt,
            nonce,
            ciphertext,
            gcm_auth_tag,
        });
        self.account_labels.insert(0, "Main Portfolio".to_string());
        self.active_account_index = 0;
        self.last_activity_unix = current_unix;
        self.unlocked_seed_ram = Some(seed_buf);
        Ok(first_account)
    }

    pub fn unlock_wallet(
        &mut self,
        password: &str,
        current_unix: u64,
    ) -> Result<DerivedHdAccount, String> {
        if current_unix < self.locked_until_unix {
            return Err(format!(
                "Account locked after repeated failed attempts. Wait {}s",
                self.locked_until_unix - current_unix
            ));
        }
        if current_unix < self.next_allowed_unlock_unix {
            return Err(format!(
                "Exponential backoff active: Wait {}s before next attempt",
                self.next_allowed_unlock_unix - current_unix
            ));
        }

        let decrypt_result = (|| {
            let keystore = self.keystore.as_ref().ok_or("No keystore found")?;
            if keystore.version != 1
                || keystore.kdf_name != format!("PBKDF2-HMAC-SHA256-{}", PBKDF2_ITERATIONS)
            {
                return Err("Unsupported encrypted wallet vault".to_string());
            }
            let mut key = Zeroizing::new(Self::derive_pbkdf2_key(password, &keystore.salt)?);
            let cipher =
                Aes256Gcm::new_from_slice(&*key).map_err(|_| "Invalid encrypted wallet vault")?;
            let mut combined = keystore.ciphertext.clone();
            combined.extend_from_slice(&keystore.gcm_auth_tag);
            let result = cipher
                .decrypt(
                    Nonce::from_slice(&keystore.nonce),
                    Payload {
                        msg: &combined,
                        aad: VAULT_AAD,
                    },
                )
                .map(Zeroizing::new)
                .map_err(|_| "Incorrect password".to_string());
            key.zeroize();
            result
        })();

        let plain = match decrypt_result {
            Ok(plain) => plain,
            Err(error) if error == "Incorrect password" => {
                self.failed_attempts += 1;
                if self.failed_attempts >= MAX_FAILED_UNLOCK_ATTEMPTS {
                    self.locked_until_unix = current_unix.saturating_add(LOCKOUT_DURATION_SECS);
                    return Err("Incorrect password".to_string());
                }
                let delay_secs = 1u64 << (self.failed_attempts - 1).min(10);
                self.next_allowed_unlock_unix = current_unix.saturating_add(delay_secs);
                return Err("Incorrect password".to_string());
            }
            Err(error) => return Err(error),
        };

        self.failed_attempts = 0;
        self.next_allowed_unlock_unix = 0;
        self.locked_until_unix = 0;
        self.last_activity_unix = current_unix;
        let label = self
            .account_labels
            .get(&self.active_account_index)
            .cloned()
            .unwrap_or_else(|| format!("Account #{}", self.active_account_index));
        let account = Self::derive_hd_account(&plain, self.active_account_index, &label)?;
        self.unlocked_seed_ram = Some(SecretSeedBuffer::from_slice(&plain));
        Ok(account)
    }

    pub fn check_inactivity_and_auto_lock(&mut self, current_unix: u64) -> bool {
        if self.unlocked_seed_ram.is_some()
            && current_unix
                >= self
                    .last_activity_unix
                    .saturating_add(INACTIVITY_AUTO_LOCK_SECS)
        {
            self.lock_and_zeroize_ram();
            return true;
        }
        false
    }

    pub fn lock_and_zeroize_ram(&mut self) {
        if let Some(mut buffer) = self.unlocked_seed_ram.take() {
            buffer.zeroize_now();
        }
    }

    pub fn derive_hd_account(
        seed_bytes: &[u8],
        index: u32,
        label: &str,
    ) -> Result<DerivedHdAccount, String> {
        let phrase =
            std::str::from_utf8(seed_bytes).map_err(|_| "Invalid BIP-39 recovery phrase")?;
        let seed = HdWalletEngine::mnemonic_to_master_seed(phrase, "")
            .map_err(|_| "Invalid 12-word BIP-39 recovery phrase")?;
        let addresses = HdWalletEngine::derive_all_chain_addresses(&seed, index)
            .map_err(|error| error.to_string())?;
        Ok(DerivedHdAccount {
            index,
            derivation_path: format!("m/44'/60'/0'/0/{index}"),
            label: label.to_string(),
            eqx_address: addresses.eqx_native,
            btc_bip84_address: addresses.btc_native_segwit,
            evm_bip44_address: addresses.eth_erc20,
        })
    }

    pub fn scan_hd_gap_limit_accounts(
        seed_bytes: &[u8],
        on_chain_used_addresses: &HashSet<String>,
    ) -> Result<Vec<DerivedHdAccount>, String> {
        let mut discovered = Vec::new();
        let mut consecutive_unused = 0u32;
        let mut index = 0u32;
        while consecutive_unused < GAP_LIMIT {
            let account = Self::derive_hd_account(seed_bytes, index, &format!("Account #{index}"))?;
            if on_chain_used_addresses.contains(&account.eqx_address) || index == 0 {
                discovered.push(account);
                if index > 0 {
                    consecutive_unused = 0;
                }
            } else {
                consecutive_unused += 1;
            }
            index += 1;
        }
        Ok(discovered)
    }

    pub fn verify_tauri_invoke_command(&self, command_name: &str) -> Result<(), String> {
        if !self.allowed_tauri_commands.contains(command_name.trim()) {
            return Err(format!(
                "Tauri Security Policy Block: Command '{}' is not in the invoke allowlist!",
                command_name
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEST_PHRASE: &str =
        "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

    #[test]
    fn generates_and_validates_real_12_word_bip39_phrases() {
        for _ in 0..4 {
            let (phrase, _) = RustWalletCore::generate_unique_12_word_mnemonic().unwrap();
            assert_eq!(phrase.split_whitespace().count(), 12);
            assert!(HdWalletEngine::mnemonic_to_master_seed(&phrase, "").is_ok());
        }
        assert!(RustWalletCore::derive_hd_account(
            b"horizon vertex zephyr solstice abandon ability able about above absent absorb abstract",
            0,
            "invalid"
        )
        .is_err());
    }

    #[test]
    fn derives_the_standard_metamask_first_account() {
        let account =
            RustWalletCore::derive_hd_account(TEST_PHRASE.as_bytes(), 0, "vector").unwrap();
        assert_eq!(account.derivation_path, "m/44'/60'/0'/0/0");
        assert_eq!(
            account.evm_bip44_address,
            "0x9858EfFD232B4033E47d90003D41EC34EcaEda94"
        );
    }

    #[test]
    fn authenticated_vault_rejects_wrong_password() {
        let mut core = RustWalletCore::new();
        let account = core
            .register_and_encrypt_keystore(TEST_PHRASE, "Correct-Horse-123", 1_700_000_000)
            .unwrap();
        assert!(core
            .unlock_wallet("Wrong-Horse-123", 1_700_000_010)
            .unwrap_err()
            .contains("Incorrect password"));
        let unlocked = core
            .unlock_wallet("Correct-Horse-123", 1_700_000_012)
            .unwrap();
        assert_eq!(unlocked.evm_bip44_address, account.evm_bip44_address);
    }

    #[test]
    fn invalid_mnemonics_and_short_passwords_are_rejected() {
        let mut core = RustWalletCore::new();
        assert!(core
            .register_and_encrypt_keystore(
                "horizon vertex zephyr solstice abandon ability able about above absent absorb abstract",
                "Correct-Horse-123",
                1
            )
            .is_err());
        assert!(core
            .register_and_encrypt_keystore(TEST_PHRASE, "short", 1)
            .is_err());
    }
}
