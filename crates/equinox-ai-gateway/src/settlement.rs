use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use thiserror::Error;
use tracing::{error, info, warn};
use uuid::Uuid;

use crate::config::{GatewayConfig, MIN_UTXO_DUST_EQI};
use crate::db::{Database, DbError, SettlementBatchRecord};

#[derive(Debug, Error)]
pub enum ChainError {
    #[error("http client error: {0}")]
    Http(#[from] reqwest::Error),
    #[error("json-rpc error ({code}): {message}")]
    Rpc { code: i64, message: String },
    #[error("invalid rpc response: {0}")]
    InvalidResponse(String),
}

#[derive(Debug, Error)]
pub enum SettlementError {
    #[error("database error: {0}")]
    Db(#[from] DbError),
    #[error("chain error: {0}")]
    Chain(#[from] ChainError),
    #[error("dust limit violation: amount {0} <= MIN_UTXO_DUST_EQI {MIN_UTXO_DUST_EQI}")]
    DustLimitViolation(u64),
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerifiedOutput {
    pub chain_id: u64,
    pub txid: String,
    pub vout: u32,
    pub recipient: String,
    pub amount_eqi: u64,
    pub confirmed_height: u64,
    pub confirmations: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PayoutOutput {
    pub address: String,
    pub role: String,
    pub amount_eqi: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettlementBatchPayload {
    pub batch_id: String,
    pub chain_id: u64,
    pub total_eqi: u64,
    pub outputs: Vec<PayoutOutput>,
}

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

pub trait ChainClient: Send + Sync {
    fn verify_output<'a>(
        &'a self,
        chain_id: u64,
        txid: &'a str,
        vout: u32,
    ) -> BoxFuture<'a, Result<VerifiedOutput, ChainError>>;

    fn submit_payout_batch<'a>(
        &'a self,
        payload: &'a SettlementBatchPayload,
    ) -> BoxFuture<'a, Result<String, ChainError>>;
}

pub struct JsonRpcChainClient {
    http: reqwest::Client,
    rpc_url: String,
    bearer_token: Option<String>,
}

impl JsonRpcChainClient {
    pub fn new(
        rpc_url: impl Into<String>,
        bearer_token: Option<String>,
        timeout: Duration,
    ) -> Result<Self, ChainError> {
        let http = reqwest::Client::builder().timeout(timeout).build()?;
        Ok(Self {
            http,
            rpc_url: rpc_url.into(),
            bearer_token,
        })
    }

    async fn call_rpc<P: Serialize, R: for<'de> Deserialize<'de>>(
        &self,
        method: &str,
        params: P,
    ) -> Result<R, ChainError> {
        #[derive(Serialize)]
        struct RpcReq<'a, T> {
            jsonrpc: &'static str,
            id: u64,
            method: &'a str,
            params: T,
        }

        #[derive(Deserialize)]
        struct RpcErrObj {
            code: i64,
            message: String,
        }

        #[derive(Deserialize)]
        struct RpcResp<T> {
            result: Option<T>,
            error: Option<RpcErrObj>,
        }

        let body = RpcReq {
            jsonrpc: "2.0",
            id: 1,
            method,
            params,
        };

        let mut req = self.http.post(&self.rpc_url).json(&body);
        if let Some(ref token) = self.bearer_token {
            req = req.bearer_auth(token);
        }

        let resp = req.send().await?.error_for_status()?;
        let parsed: RpcResp<R> = resp.json().await?;

        if let Some(err) = parsed.error {
            return Err(ChainError::Rpc {
                code: err.code,
                message: err.message,
            });
        }

        parsed
            .result
            .ok_or_else(|| ChainError::InvalidResponse("missing result field".to_string()))
    }
}

impl ChainClient for JsonRpcChainClient {
    fn verify_output<'a>(
        &'a self,
        chain_id: u64,
        txid: &'a str,
        vout: u32,
    ) -> BoxFuture<'a, Result<VerifiedOutput, ChainError>> {
        Box::pin(async move {
            #[derive(Serialize)]
            struct Params<'b> {
                chain_id: u64,
                txid: &'b str,
                vout: u32,
            }

            #[derive(Deserialize)]
            struct RawOutput {
                chain_id: Option<u64>,
                txid: Option<String>,
                vout: Option<u32>,
                recipient: Option<String>,
                address: Option<String>,
                amount_eqi: Option<u64>,
                value_eqi: Option<u64>,
                value: Option<u64>,
                confirmed_height: Option<u64>,
                confirmations: Option<u64>,
            }

            let raw: RawOutput = self
                .call_rpc(
                    "eqx_verifyOutput",
                    Params {
                        chain_id,
                        txid,
                        vout,
                    },
                )
                .await?;

            let recipient = raw
                .recipient
                .or(raw.address)
                .ok_or_else(|| {
                    ChainError::InvalidResponse("missing recipient/address".to_string())
                })?;

            let amount_eqi = raw
                .amount_eqi
                .or(raw.value_eqi)
                .or(raw.value)
                .ok_or_else(|| ChainError::InvalidResponse("missing amount_eqi".to_string()))?;

            let confirmed_height = raw.confirmed_height.unwrap_or(0);
            let confirmations = raw
                .confirmations
                .unwrap_or(if confirmed_height > 0 { 1 } else { 0 });

            Ok(VerifiedOutput {
                chain_id: raw.chain_id.unwrap_or(chain_id),
                txid: raw.txid.unwrap_or_else(|| txid.to_string()),
                vout: raw.vout.unwrap_or(vout),
                recipient,
                amount_eqi,
                confirmed_height,
                confirmations,
            })
        })
    }

    fn submit_payout_batch<'a>(
        &'a self,
        payload: &'a SettlementBatchPayload,
    ) -> BoxFuture<'a, Result<String, ChainError>> {
        Box::pin(async move {
            #[derive(Deserialize)]
            #[serde(untagged)]
            enum SubmitResp {
                TxidString(String),
                TxidObject { txid: String },
            }

            let resp: SubmitResp = self.call_rpc("eqx_submitPayoutBatch", payload).await?;
            match resp {
                SubmitResp::TxidString(txid) => Ok(txid),
                SubmitResp::TxidObject { txid } => Ok(txid),
            }
        })
    }
}

/// Plans a settlement batch of all addresses whose `pending_eqi >= min_payout_eqi`
/// (strictly enforcing `min_payout_eqi > MIN_UTXO_DUST_EQI`).
pub fn plan_settlement_batch(
    db: &Database,
    cfg: &GatewayConfig,
) -> Result<Option<SettlementBatchPayload>, SettlementError> {
    if cfg.min_payout_eqi <= MIN_UTXO_DUST_EQI {
        return Err(SettlementError::DustLimitViolation(cfg.min_payout_eqi));
    }

    let eligible = db.get_eligible_payouts(cfg.min_payout_eqi)?;
    if eligible.is_empty() {
        return Ok(None);
    }

    let mut outputs = Vec::with_capacity(eligible.len());
    let mut total_eqi: u64 = 0;

    for row in eligible {
        if row.pending_eqi <= MIN_UTXO_DUST_EQI || row.pending_eqi < cfg.min_payout_eqi {
            continue;
        }
        total_eqi = total_eqi.saturating_add(row.pending_eqi);
        outputs.push(PayoutOutput {
            address: row.payout_address,
            role: row.role,
            amount_eqi: row.pending_eqi,
        });
    }

    if outputs.is_empty() || total_eqi == 0 {
        return Ok(None);
    }

    Ok(Some(SettlementBatchPayload {
        batch_id: format!("batch_{}", Uuid::new_v4().simple()),
        chain_id: cfg.equinox_chain_id,
        total_eqi,
        outputs,
    }))
}

/// Plans and executes (or dry-runs) a single batch settlement cycle.
pub async fn run_settlement_cycle(
    db: &Database,
    cfg: &GatewayConfig,
    chain: &dyn ChainClient,
) -> Result<Option<SettlementBatchRecord>, SettlementError> {
    let Some(payload) = plan_settlement_batch(db, cfg)? else {
        return Ok(None);
    };

    let outputs_json = serde_json::to_string(&payload.outputs)?;
    let recipient_count = payload.outputs.len() as u64;

    if cfg.settlement_dry_run {
        info!(
            batch_id = %payload.batch_id,
            chain_id = payload.chain_id,
            recipient_count,
            total_eqi = payload.total_eqi,
            "settlement dry-run batch planned (no on-chain tx broadcast)"
        );
        let rec = db.record_dry_run_batch(
            &payload.batch_id,
            &outputs_json,
            payload.total_eqi,
            recipient_count,
        )?;
        return Ok(Some(rec));
    }

    let deductions: Vec<(String, u64)> = payload
        .outputs
        .iter()
        .map(|o| (o.address.clone(), o.amount_eqi))
        .collect();

    let mut batch = db.begin_settlement_batch(
        &payload.batch_id,
        &deductions,
        &outputs_json,
        payload.total_eqi,
    )?;

    match chain.submit_payout_batch(&payload).await {
        Ok(txid) => {
            db.complete_settlement_batch(&payload.batch_id, &txid, &deductions)?;
            info!(
                batch_id = %payload.batch_id,
                txid = %txid,
                total_eqi = payload.total_eqi,
                recipient_count,
                "settlement batch submitted"
            );
            batch.txid = Some(txid);
            batch.status = "submitted".to_string();
            Ok(Some(batch))
        }
        Err(err) => {
            warn!(
                batch_id = %payload.batch_id,
                error = %err,
                "settlement batch RPC submission failed; restoring pending balances"
            );
            if let Err(rollback_err) = db.fail_settlement_batch(&payload.batch_id, &deductions) {
                error!(
                    batch_id = %payload.batch_id,
                    error = %rollback_err,
                    "failed to rollback settlement batch pending balances"
                );
            }
            Err(SettlementError::Chain(err))
        }
    }
}

pub fn spawn_settlement_loop(
    db: Database,
    cfg: GatewayConfig,
    chain: Arc<dyn ChainClient>,
) -> tokio::task::JoinHandle<()> {
    let interval_secs = cfg.settlement_interval_secs.max(5);
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(interval_secs));
        loop {
            ticker.tick().await;
            if let Err(err) = run_settlement_cycle(&db, &cfg, chain.as_ref()).await {
                warn!(error = %err, "settlement cycle failed");
            }
        }
    })
}
