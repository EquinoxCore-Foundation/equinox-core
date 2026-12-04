#![allow(dead_code)]

use bip39::{Language, Mnemonic};

pub const MAX_FAILED_LOGIN_ATTEMPTS: u8 = 5;

pub struct AuthSessionManager {
    pub failed_attempts: u8,
    pub is_locked_out: bool,
    pub active_account_address: Option<String>,
}

impl AuthSessionManager {
    pub fn new() -> Self {
        Self {
            failed_attempts: 0,
            is_locked_out: false,
            active_account_address: None,
        }
    }

    pub fn login_with_password_and_2fa(
        &mut self,
        _password: &str,
        _totp_code: &str,
        _expected_address: &str,
    ) -> Result<String, String> {
        self.record_failed_login()
    }

    pub fn login_with_mnemonic_seed(
        &mut self,
        seed_phrase: &str,
        _derived_address: &str,
    ) -> Result<String, String> {
        let normalized = seed_phrase
            .split_whitespace()
            .map(str::to_lowercase)
            .collect::<Vec<_>>()
            .join(" ");
        if normalized.split_whitespace().count() != 12
            || Mnemonic::parse_in_normalized(Language::English, &normalized).is_err()
        {
            return Err("Invalid 12-word BIP-39 recovery phrase".to_string());
        }
        self.record_failed_login()
    }

    fn record_failed_login(&mut self) -> Result<String, String> {
        if self.is_locked_out {
            return Err(
                "Account temporarily locked due to repeated failed login attempts.".to_string(),
            );
        }
        self.failed_attempts = self.failed_attempts.saturating_add(1);
        if self.failed_attempts >= MAX_FAILED_LOGIN_ATTEMPTS {
            self.is_locked_out = true;
        }
        self.active_account_address = None;
        Err("Login denied: no encrypted wallet vault verifier is configured.".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unconfigured_auth_engine_never_accepts_arbitrary_credentials() {
        let mut auth = AuthSessionManager::new();
        for _ in 0..MAX_FAILED_LOGIN_ATTEMPTS {
            assert!(auth
                .login_with_password_and_2fa(
                    "any-password-here",
                    "123456",
                    "0x0000000000000000000000000000000000000000"
                )
                .is_err());
        }
        assert!(auth.is_locked_out);
        assert!(auth.active_account_address.is_none());
    }

    #[test]
    fn mnemonic_login_rejects_invalid_phrases_and_fails_closed_without_a_vault() {
        let mut auth = AuthSessionManager::new();
        assert_eq!(
            auth.login_with_mnemonic_seed(
                "horizon vertex zephyr solstice abandon ability able about above absent absorb abstract",
                "0x0000000000000000000000000000000000000000"
            ),
            Err("Invalid 12-word BIP-39 recovery phrase".to_string())
        );
        assert!(auth
            .login_with_mnemonic_seed(
                "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about",
                "0x0000000000000000000000000000000000000000"
            )
            .unwrap_err()
            .contains("no encrypted wallet vault verifier"));
        assert!(auth.active_account_address.is_none());
    }
}
