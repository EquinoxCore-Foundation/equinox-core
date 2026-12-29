use std::env;
use std::net::SocketAddr;
use thiserror::Error;

pub const DEFAULT_AI_GATEWAY_BIND: &str = "0.0.0.0:8090";
pub const DEFAULT_EQUINOX_RPC_URL: &str = "http://127.0.0.1:18545";
pub const DEFAULT_CHAIN_ID: u64 = 9333;
pub const DEFAULT_PROTOCOL_FEE_BPS: u16 = 250;
pub const MAX_PROTOCOL_FEE_BPS: u16 = 300;
pub const DEFAULT_MIN_DEPOSIT_EQI: u64 = 10_000_000;
pub const MIN_UTXO_DUST_EQI: u64 = 10_000;
pub const DEFAULT_MIN_PAYOUT_EQI: u64 = 1_000_000;
pub const DEFAULT_DATABASE_PATH: &str = "./data/ai_gateway.db";
pub const DEFAULT_PROVIDER_CONFIG_PATH: &str = "./config/ai_providers.example.json";
pub const DEFAULT_MAX_BODY_BYTES: usize = 1_048_576;
pub const DEFAULT_RATE_LIMIT_RPM: u32 = 120;
pub const DEFAULT_HEALTH_CHECK_INTERVAL_SECS: u64 = 30;
pub const DEFAULT_SETTLEMENT_INTERVAL_SECS: u64 = 60;
pub const DEFAULT_MAX_TOKENS: u64 = 1024;
pub const DEFAULT_UPSTREAM_TIMEOUT_SECS: u64 = 60;

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("missing required environment variable: {0}")]
    MissingEnv(&'static str),
    #[error("invalid value for {0}: {1}")]
    InvalidEnv(&'static str, String),
    #[error("configuration validation error: {0}")]
    Validation(String),
}

#[derive(Debug, Clone)]
pub struct GatewayConfig {
    pub bind_addr: String,
    pub equinox_rpc_url: String,
    pub equinox_rpc_bearer_token: Option<String>,
    pub equinox_chain_id: u64,
    pub ai_vault_address: String,
    pub ai_treasury_address: String,
    pub protocol_fee_bps: u16,
    pub min_deposit_eqi: u64,
    pub min_payout_eqi: u64,
    pub database_path: String,
    pub provider_config_path: String,
    pub max_body_bytes: usize,
    pub rate_limit_rpm: u32,
    pub allowed_origins: Vec<String>,
    pub allow_local_providers: bool,
    pub allowed_local_hosts: Vec<String>,
    pub health_check_interval_secs: u64,
    pub settlement_interval_secs: u64,
    pub settlement_dry_run: bool,
    pub default_max_tokens: u64,
    pub upstream_timeout_secs: u64,
}

impl GatewayConfig {
    pub fn from_env() -> Result<Self, ConfigError> {
        let bind_addr =
            env_or_default("AI_GATEWAY_BIND", DEFAULT_AI_GATEWAY_BIND);
        let equinox_rpc_url =
            env_or_default("EQUINOX_RPC_URL", DEFAULT_EQUINOX_RPC_URL);
        let equinox_rpc_bearer_token = env::var("EQX_RPC_BEARER_TOKEN")
            .ok()
            .or_else(|| env::var("EQUINOX_RPC_BEARER_TOKEN").ok())
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());

        let equinox_chain_id = parse_env_or_default("EQUINOX_CHAIN_ID", DEFAULT_CHAIN_ID)?;

        let ai_vault_address = env::var("AI_VAULT_ADDRESS")
            .map_err(|_| ConfigError::MissingEnv("AI_VAULT_ADDRESS"))?
            .trim()
            .to_string();

        let ai_treasury_address = env::var("AI_TREASURY_ADDRESS")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| ai_vault_address.clone());

        let protocol_fee_bps =
            parse_env_or_default("PROTOCOL_FEE_BPS", DEFAULT_PROTOCOL_FEE_BPS)?;
        let min_deposit_eqi =
            parse_env_or_default("MIN_DEPOSIT_EQI", DEFAULT_MIN_DEPOSIT_EQI)?;
        let min_payout_eqi =
            parse_env_or_default("MIN_PAYOUT_EQI", DEFAULT_MIN_PAYOUT_EQI)?;

        let database_path = env_or_default("DATABASE_PATH", DEFAULT_DATABASE_PATH);
        let provider_config_path =
            env_or_default("PROVIDER_CONFIG_PATH", DEFAULT_PROVIDER_CONFIG_PATH);

        let max_body_bytes =
            parse_env_or_default("MAX_BODY_BYTES", DEFAULT_MAX_BODY_BYTES)?;
        let rate_limit_rpm =
            parse_env_or_default("RATE_LIMIT_RPM", DEFAULT_RATE_LIMIT_RPM)?;

        let allowed_origins = parse_csv_env("ALLOWED_ORIGINS")
            .into_iter()
            .chain(parse_csv_env("GATEWAY_ALLOWED_ORIGINS"))
            .collect();

        let allow_local_providers = parse_bool_env("ALLOW_LOCAL_PROVIDERS", false)?;
        let allowed_local_hosts = parse_csv_env("ALLOWED_LOCAL_HOSTS");

        let health_check_interval_secs = parse_env_or_default(
            "HEALTH_CHECK_INTERVAL_SECS",
            DEFAULT_HEALTH_CHECK_INTERVAL_SECS,
        )?;
        let settlement_interval_secs = parse_env_or_default(
            "SETTLEMENT_INTERVAL_SECS",
            DEFAULT_SETTLEMENT_INTERVAL_SECS,
        )?;
        let settlement_dry_run = parse_bool_env("SETTLEMENT_DRY_RUN", true)?;
        let default_max_tokens =
            parse_env_or_default("DEFAULT_MAX_TOKENS", DEFAULT_MAX_TOKENS)?;
        let upstream_timeout_secs =
            parse_env_or_default("UPSTREAM_TIMEOUT_SECS", DEFAULT_UPSTREAM_TIMEOUT_SECS)?;

        let cfg = Self {
            bind_addr,
            equinox_rpc_url,
            equinox_rpc_bearer_token,
            equinox_chain_id,
            ai_vault_address,
            ai_treasury_address,
            protocol_fee_bps,
            min_deposit_eqi,
            min_payout_eqi,
            database_path,
            provider_config_path,
            max_body_bytes,
            rate_limit_rpm,
            allowed_origins,
            allow_local_providers,
            allowed_local_hosts,
            health_check_interval_secs,
            settlement_interval_secs,
            settlement_dry_run,
            default_max_tokens,
            upstream_timeout_secs,
        };
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        self.bind_addr
            .parse::<SocketAddr>()
            .map_err(|e| ConfigError::Validation(format!("invalid AI_GATEWAY_BIND: {e}")))?;

        if self.ai_vault_address.trim().is_empty() {
            return Err(ConfigError::Validation(
                "AI_VAULT_ADDRESS must not be empty".to_string(),
            ));
        }

        if self.ai_treasury_address.trim().is_empty() {
            return Err(ConfigError::Validation(
                "AI_TREASURY_ADDRESS must not be empty".to_string(),
            ));
        }

        if self.protocol_fee_bps > MAX_PROTOCOL_FEE_BPS {
            return Err(ConfigError::Validation(format!(
                "PROTOCOL_FEE_BPS ({}) exceeds maximum allowed ({MAX_PROTOCOL_FEE_BPS})",
                self.protocol_fee_bps
            )));
        }

        if self.min_payout_eqi <= MIN_UTXO_DUST_EQI {
            return Err(ConfigError::Validation(format!(
                "MIN_PAYOUT_EQI ({}) must be strictly greater than MIN_UTXO_DUST_EQI ({MIN_UTXO_DUST_EQI})",
                self.min_payout_eqi
            )));
        }

        if self.min_deposit_eqi == 0 {
            return Err(ConfigError::Validation(
                "MIN_DEPOSIT_EQI must be greater than 0".to_string(),
            ));
        }

        if self.max_body_bytes == 0 {
            return Err(ConfigError::Validation(
                "MAX_BODY_BYTES must be greater than 0".to_string(),
            ));
        }

        if self.rate_limit_rpm == 0 {
            return Err(ConfigError::Validation(
                "RATE_LIMIT_RPM must be greater than 0".to_string(),
            ));
        }

        if self.default_max_tokens == 0 {
            return Err(ConfigError::Validation(
                "DEFAULT_MAX_TOKENS must be greater than 0".to_string(),
            ));
        }

        Ok(())
    }

    /// Returns the asset ticker for the configured Equinox chain ID.
    pub fn asset_symbol(&self) -> &'static str {
        if self.equinox_chain_id == DEFAULT_CHAIN_ID {
            "tEQX"
        } else {
            "EQX"
        }
    }

    /// Returns the API key prefix for the configured network.
    pub fn api_key_prefix(&self) -> &'static str {
        if self.equinox_chain_id == DEFAULT_CHAIN_ID {
            "eqx_test_"
        } else {
            "eqx_live_"
        }
    }
}

fn env_or_default(key: &str, default: &str) -> String {
    env::var(key)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| default.to_string())
}

fn parse_env_or_default<T>(key: &'static str, default: T) -> Result<T, ConfigError>
where
    T: std::str::FromStr,
    T::Err: std::fmt::Display,
{
    match env::var(key) {
        Ok(raw) => {
            let trimmed = raw.trim();
            if trimmed.is_empty() {
                Ok(default)
            } else {
                trimmed
                    .parse::<T>()
                    .map_err(|e| ConfigError::InvalidEnv(key, format!("{e}")))
            }
        }
        Err(_) => Ok(default),
    }
}

fn parse_bool_env(key: &'static str, default: bool) -> Result<bool, ConfigError> {
    match env::var(key) {
        Ok(raw) => {
            let trimmed = raw.trim().to_ascii_lowercase();
            if trimmed.is_empty() {
                return Ok(default);
            }
            match trimmed.as_str() {
                "true" | "1" | "yes" => Ok(true),
                "false" | "0" | "no" => Ok(false),
                _ => Err(ConfigError::InvalidEnv(
                    key,
                    "expected boolean (true/false/1/0)".to_string(),
                )),
            }
        }
        Err(_) => Ok(default),
    }
}

fn parse_csv_env(key: &str) -> Vec<String> {
    env::var(key)
        .ok()
        .map(|raw| {
            raw.split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}
