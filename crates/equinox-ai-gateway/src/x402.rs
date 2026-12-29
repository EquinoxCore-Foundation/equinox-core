use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use rand::rngs::OsRng;
use rand::RngCore;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use uuid::Uuid;

use crate::accounting::validate_equinox_address;
use crate::config::GatewayConfig;
use crate::db::{CreditDepositParams, Database, DbError};
use crate::settlement::{ChainClient, ChainError};

pub const X402_PROTOCOL_VERSION: &str = "equinox-x402-v1";
pub const X402_HEADER_NAME: &str = "X-Equinox-X402";
pub const X402_HEADER_VALUE: &str = "v1";

#[derive(Debug, Error)]
pub enum X402Error {
    #[error("invalid txid format (expected 64 hex chars)")]
    InvalidTxid,
    #[error("invalid owner_address format")]
    InvalidOwnerAddress,
    #[error("chain_id mismatch: expected {expected}, got {actual}")]
    ChainIdMismatch { expected: u64, actual: u64 },
    #[error("vault address mismatch")]
    VaultAddressMismatch,
    #[error("output is not confirmed on chain")]
    UnconfirmedOutput,
    #[error("deposit amount {amount} is below minimum {minimum}")]
    BelowMinimumDeposit { amount: u64, minimum: u64 },
    #[error("deposit already credited (replay rejected)")]
    DuplicateDeposit,
    #[error("on-chain verification error: {0}")]
    Chain(#[from] ChainError),
    #[error("database error: {0}")]
    Db(#[from] DbError),
}

#[derive(Debug, Serialize)]
pub struct X402ChallengeErrorDetail {
    pub message: String,
    #[serde(rename = "type")]
    pub err_type: String,
    pub code: String,
}

#[derive(Debug, Serialize)]
pub struct X402ChallengeBody {
    pub protocol: &'static str,
    pub chain_id: u64,
    pub asset: &'static str,
    pub deposit_address: String,
    pub min_deposit_eqi: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub required_eqi: Option<u64>,
    pub protocol_fee_bps: u16,
    pub verify_endpoint: &'static str,
    pub error: X402ChallengeErrorDetail,
}

pub fn build_x402_challenge_response(
    cfg: &GatewayConfig,
    reason: &str,
    required_eqi: Option<u64>,
) -> Response {
    let body = X402ChallengeBody {
        protocol: X402_PROTOCOL_VERSION,
        chain_id: cfg.equinox_chain_id,
        asset: cfg.asset_symbol(),
        deposit_address: cfg.ai_vault_address.clone(),
        min_deposit_eqi: cfg.min_deposit_eqi,
        required_eqi,
        protocol_fee_bps: cfg.protocol_fee_bps,
        verify_endpoint: "/v1/payments/verify",
        error: X402ChallengeErrorDetail {
            message: reason.to_string(),
            err_type: "payment_required".to_string(),
            code: "equinox_x402_payment_required".to_string(),
        },
    };

    let mut resp = (StatusCode::PAYMENT_REQUIRED, Json(body)).into_response();
    resp.headers_mut()
        .insert(X402_HEADER_NAME, HeaderValue::from_static(X402_HEADER_VALUE));
    resp
}

#[derive(Debug, Deserialize)]
pub struct VerifyPaymentRequest {
    pub txid: String,
    pub vout: u32,
    #[serde(default)]
    pub owner_address: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct VerifyPaymentResponse {
    pub verified: bool,
    pub protocol: &'static str,
    pub chain_id: u64,
    pub asset: &'static str,
    pub txid: String,
    pub vout: u32,
    pub account_id: String,
    pub credited_eqi: u64,
    pub balance_eqi: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
}

/// Parses `X-Equinox-Payment` header in either JSON (`{"txid":"...","vout":0}`)
/// or compact `txid:vout` / `txid=<hex>;vout=<n>` format.
pub fn parse_payment_header(headers: &HeaderMap) -> Option<VerifyPaymentRequest> {
    let raw = headers.get("X-Equinox-Payment")?.to_str().ok()?.trim();
    if raw.is_empty() {
        return None;
    }

    if raw.starts_with('{') {
        return serde_json::from_str::<VerifyPaymentRequest>(raw).ok();
    }

    if let Some((txid, vout_str)) = raw.split_once(':') {
        if let Ok(vout) = vout_str.trim().parse::<u32>() {
            return Some(VerifyPaymentRequest {
                txid: txid.trim().to_string(),
                vout,
                owner_address: None,
            });
        }
    }

    let mut txid_opt = None;
    let mut vout_opt = None;
    let mut owner_opt = None;
    for part in raw.split(';') {
        if let Some((k, v)) = part.split_once('=') {
            match k.trim().to_ascii_lowercase().as_str() {
                "txid" => txid_opt = Some(v.trim().to_string()),
                "vout" => vout_opt = v.trim().parse::<u32>().ok(),
                "owner_address" | "owner" => owner_opt = Some(v.trim().to_string()),
                _ => {}
            }
        }
    }

    match (txid_opt, vout_opt) {
        (Some(txid), Some(vout)) => Some(VerifyPaymentRequest {
            txid,
            vout,
            owner_address: owner_opt,
        }),
        _ => None,
    }
}

pub fn generate_api_key(prefix: &str) -> String {
    let mut bytes = [0u8; 24];
    OsRng.fill_bytes(&mut bytes);
    format!("{prefix}{}", hex::encode(bytes))
}

pub fn is_valid_txid(txid: &str) -> bool {
    txid.len() == 64 && txid.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Verifies an on-chain output against `equinox-node` JSON-RPC and atomically credits
/// the deposit into SQLite. Rejects duplicate `(chain_id, txid, vout)` replays.
pub async fn verify_and_credit_payment(
    db: &Database,
    cfg: &GatewayConfig,
    chain: &dyn ChainClient,
    req: VerifyPaymentRequest,
    existing_account_id: Option<String>,
) -> Result<VerifyPaymentResponse, X402Error> {
    let txid = req.txid.trim().to_ascii_lowercase();
    if !is_valid_txid(&txid) {
        return Err(X402Error::InvalidTxid);
    }

    if let Some(ref owner) = req.owner_address {
        if !validate_equinox_address(owner) {
            return Err(X402Error::InvalidOwnerAddress);
        }
    }

    let output = chain
        .verify_output(cfg.equinox_chain_id, &txid, req.vout)
        .await?;

    if output.chain_id != cfg.equinox_chain_id {
        return Err(X402Error::ChainIdMismatch {
            expected: cfg.equinox_chain_id,
            actual: output.chain_id,
        });
    }

    if output.recipient != cfg.ai_vault_address {
        return Err(X402Error::VaultAddressMismatch);
    }

    if output.confirmed_height == 0 || output.confirmations == 0 {
        return Err(X402Error::UnconfirmedOutput);
    }

    if output.amount_eqi < cfg.min_deposit_eqi {
        return Err(X402Error::BelowMinimumDeposit {
            amount: output.amount_eqi,
            minimum: cfg.min_deposit_eqi,
        });
    }

    let new_account_id = format!("acct_{}", Uuid::new_v4().simple());
    let issued_key = if existing_account_id.is_none() {
        Some(generate_api_key(cfg.api_key_prefix()))
    } else {
        None
    };

    let new_api_key_hash = issued_key
        .as_deref()
        .map(Database::hash_api_key)
        .unwrap_or_default();

    let owner_address = req
        .owner_address
        .unwrap_or_else(|| "x402_self_custody".to_string());

    let res = db
        .credit_deposit(CreditDepositParams {
            chain_id: cfg.equinox_chain_id,
            txid: txid.clone(),
            vout: req.vout,
            amount_eqi: output.amount_eqi,
            confirmed_height: output.confirmed_height,
            target_account_id: existing_account_id,
            new_account_id,
            new_api_key_hash,
            owner_address,
        })
        .map_err(|e| match e {
            DbError::DuplicateDeposit => X402Error::DuplicateDeposit,
            other => X402Error::Db(other),
        })?;

    Ok(VerifyPaymentResponse {
        verified: true,
        protocol: X402_PROTOCOL_VERSION,
        chain_id: cfg.equinox_chain_id,
        asset: cfg.asset_symbol(),
        txid,
        vout: req.vout,
        account_id: res.account_id,
        credited_eqi: output.amount_eqi,
        balance_eqi: res.balance_eqi,
        api_key: if res.created_new_account {
            issued_key
        } else {
            None
        },
    })
}
