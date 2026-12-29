use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension, TransactionBehavior};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::accounting::{compute_revenue_split, AccountingError, RevenueSplit};

#[derive(Debug, Error)]
pub enum DbError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("accounting error: {0}")]
    Accounting(#[from] AccountingError),
    #[error("duplicate deposit (replay rejected)")]
    DuplicateDeposit,
    #[error("account not found")]
    AccountNotFound,
    #[error("insufficient balance")]
    InsufficientBalance,
    #[error("insufficient reserved balance")]
    InsufficientReserved,
    #[error("insufficient pending payout balance for {0}")]
    InsufficientPayout(String),
    #[error("internal lock error")]
    LockPoisoned,
    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountRecord {
    pub account_id: String,
    pub owner_address: String,
    pub balance_eqi: u64,
    pub reserved_eqi: u64,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderRecord {
    pub provider_id: String,
    pub name: String,
    pub base_url: String,
    pub payout_address: String,
    pub bond_txid: String,
    pub bond_eqi: u64,
    pub models_json: String,
    pub price_input_eqi_per_1m: u64,
    pub price_output_eqi_per_1m: u64,
    pub status: String,
    pub latency_ms: u64,
    pub last_checked_at: i64,
}

impl ProviderRecord {
    pub fn models(&self) -> Vec<String> {
        serde_json::from_str(&self.models_json).unwrap_or_default()
    }

    pub fn supports_model(&self, model: &str) -> bool {
        let models = self.models();
        models.iter().any(|m| m == model || m == "*")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageLedgerRecord {
    pub request_id: String,
    pub account_id: String,
    pub provider_id: String,
    pub model: String,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub total_cost_eqi: u64,
    pub provider_share_eqi: u64,
    pub app_address: Option<String>,
    pub app_share_eqi: u64,
    pub protocol_share_eqi: u64,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PayoutBalanceRecord {
    pub payout_address: String,
    pub role: String,
    pub pending_eqi: u64,
    pub total_settled_eqi: u64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettlementBatchRecord {
    pub batch_id: String,
    pub txid: Option<String>,
    pub total_eqi: u64,
    pub recipient_count: u64,
    pub outputs_json: String,
    pub status: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingSettlementSummary {
    pub pending_recipients: u64,
    pub total_pending_eqi: u64,
}

#[derive(Debug, Clone)]
pub struct CreditDepositParams {
    pub chain_id: u64,
    pub txid: String,
    pub vout: u32,
    pub amount_eqi: u64,
    pub confirmed_height: u64,
    pub target_account_id: Option<String>,
    pub new_account_id: String,
    pub new_api_key_hash: String,
    pub owner_address: String,
}

#[derive(Debug, Clone)]
pub struct CreditDepositResult {
    pub account_id: String,
    pub balance_eqi: u64,
    pub created_new_account: bool,
}

#[derive(Debug, Clone)]
pub struct FinalizeUsageParams {
    pub request_id: String,
    pub account_id: String,
    pub provider_id: String,
    pub provider_payout_address: String,
    pub model: String,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub reserved_amount_eqi: u64,
    pub total_cost_eqi: u64,
    pub protocol_fee_bps: u16,
    pub app_address: Option<String>,
    pub app_fee_bps: u16,
    pub treasury_address: String,
}

#[derive(Debug, Clone)]
pub struct FinalizeUsageResult {
    pub charged_eqi: u64,
    pub refunded_eqi: u64,
    pub split: RevenueSplit,
    pub balance_eqi: u64,
}

#[derive(Clone)]
pub struct Database {
    conn: Arc<Mutex<Connection>>,
}

impl Database {
    pub fn open(path: &str) -> Result<Self, DbError> {
        if path != ":memory:" {
            if let Some(parent) = Path::new(path).parent() {
                if !parent.as_os_str().is_empty() {
                    let _ = std::fs::create_dir_all(parent);
                }
            }
        }
        let conn = Connection::open(path)?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.init()?;
        Ok(db)
    }

    pub fn open_in_memory() -> Result<Self, DbError> {
        let conn = Connection::open_in_memory()?;
        let db = Self {
            conn: Arc::new(Mutex::new(conn)),
        };
        db.init()?;
        Ok(db)
    }

    fn init(&self) -> Result<(), DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA busy_timeout = 5000;
            PRAGMA foreign_keys = ON;

            CREATE TABLE IF NOT EXISTS accounts (
                account_id TEXT PRIMARY KEY,
                api_key_hash TEXT NOT NULL UNIQUE,
                owner_address TEXT NOT NULL,
                balance_eqi INTEGER NOT NULL CHECK (balance_eqi >= 0),
                reserved_eqi INTEGER NOT NULL DEFAULT 0 CHECK (reserved_eqi >= 0),
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS deposits (
                chain_id INTEGER NOT NULL,
                txid TEXT NOT NULL,
                vout INTEGER NOT NULL,
                account_id TEXT NOT NULL REFERENCES accounts(account_id),
                amount_eqi INTEGER NOT NULL CHECK (amount_eqi > 0),
                confirmed_height INTEGER NOT NULL,
                created_at INTEGER NOT NULL,
                PRIMARY KEY (chain_id, txid, vout)
            );

            CREATE TABLE IF NOT EXISTS providers (
                provider_id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                base_url TEXT NOT NULL,
                payout_address TEXT NOT NULL,
                bond_txid TEXT NOT NULL DEFAULT '',
                bond_eqi INTEGER NOT NULL DEFAULT 0,
                models_json TEXT NOT NULL,
                price_input_eqi_per_1m INTEGER NOT NULL CHECK (price_input_eqi_per_1m >= 0),
                price_output_eqi_per_1m INTEGER NOT NULL CHECK (price_output_eqi_per_1m >= 0),
                status TEXT NOT NULL CHECK (status IN ('active', 'degraded', 'banned')),
                latency_ms INTEGER NOT NULL DEFAULT 0,
                last_checked_at INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS usage_ledger (
                request_id TEXT PRIMARY KEY,
                account_id TEXT NOT NULL REFERENCES accounts(account_id),
                provider_id TEXT NOT NULL REFERENCES providers(provider_id),
                model TEXT NOT NULL,
                prompt_tokens INTEGER NOT NULL,
                completion_tokens INTEGER NOT NULL,
                total_cost_eqi INTEGER NOT NULL,
                provider_share_eqi INTEGER NOT NULL,
                app_address TEXT,
                app_share_eqi INTEGER NOT NULL DEFAULT 0,
                protocol_share_eqi INTEGER NOT NULL,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS payout_balances (
                payout_address TEXT PRIMARY KEY,
                role TEXT NOT NULL CHECK (role IN ('provider', 'app', 'treasury')),
                pending_eqi INTEGER NOT NULL DEFAULT 0 CHECK (pending_eqi >= 0),
                total_settled_eqi INTEGER NOT NULL DEFAULT 0 CHECK (total_settled_eqi >= 0),
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS settlement_batches (
                batch_id TEXT PRIMARY KEY,
                txid TEXT,
                total_eqi INTEGER NOT NULL CHECK (total_eqi > 0),
                recipient_count INTEGER NOT NULL,
                outputs_json TEXT NOT NULL,
                status TEXT NOT NULL CHECK (status IN ('planned', 'dry_run', 'submitted', 'confirmed', 'failed')),
                created_at INTEGER NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_usage_ledger_account ON usage_ledger(account_id);
            CREATE INDEX IF NOT EXISTS idx_usage_ledger_created ON usage_ledger(created_at);
            CREATE INDEX IF NOT EXISTS idx_payout_balances_pending ON payout_balances(pending_eqi);
            ",
        )?;
        Ok(())
    }

    /// SHA-256 hex digest of an API key. Plaintext keys are never persisted.
    pub fn hash_api_key(plaintext_key: &str) -> String {
        let mut hasher = Sha256::new();
        hasher.update(plaintext_key.as_bytes());
        hex::encode(hasher.finalize())
    }

    pub fn create_account(
        &self,
        account_id: &str,
        api_key_hash: &str,
        owner_address: &str,
        initial_balance_eqi: u64,
    ) -> Result<AccountRecord, DbError> {
        let now = unix_now();
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        conn.execute(
            "INSERT INTO accounts (account_id, api_key_hash, owner_address, balance_eqi, reserved_eqi, created_at)
             VALUES (?1, ?2, ?3, ?4, 0, ?5)",
            params![
                account_id,
                api_key_hash,
                owner_address,
                initial_balance_eqi as i64,
                now
            ],
        )?;
        Ok(AccountRecord {
            account_id: account_id.to_string(),
            owner_address: owner_address.to_string(),
            balance_eqi: initial_balance_eqi,
            reserved_eqi: 0,
            created_at: now,
        })
    }

    pub fn get_account_by_api_key(
        &self,
        plaintext_key: &str,
    ) -> Result<Option<AccountRecord>, DbError> {
        let key_hash = Self::hash_api_key(plaintext_key);
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        conn.query_row(
            "SELECT account_id, owner_address, balance_eqi, reserved_eqi, created_at
             FROM accounts WHERE api_key_hash = ?1",
            params![key_hash],
            |row| {
                Ok(AccountRecord {
                    account_id: row.get(0)?,
                    owner_address: row.get(1)?,
                    balance_eqi: row.get::<_, i64>(2)?.max(0) as u64,
                    reserved_eqi: row.get::<_, i64>(3)?.max(0) as u64,
                    created_at: row.get(4)?,
                })
            },
        )
        .optional()
        .map_err(DbError::from)
    }

    pub fn get_account_by_id(&self, account_id: &str) -> Result<Option<AccountRecord>, DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        conn.query_row(
            "SELECT account_id, owner_address, balance_eqi, reserved_eqi, created_at
             FROM accounts WHERE account_id = ?1",
            params![account_id],
            |row| {
                Ok(AccountRecord {
                    account_id: row.get(0)?,
                    owner_address: row.get(1)?,
                    balance_eqi: row.get::<_, i64>(2)?.max(0) as u64,
                    reserved_eqi: row.get::<_, i64>(3)?.max(0) as u64,
                    created_at: row.get(4)?,
                })
            },
        )
        .optional()
        .map_err(DbError::from)
    }

    /// Atomically verifies `(chain_id, txid, vout)` uniqueness via PRIMARY KEY and credits the account.
    pub fn credit_deposit(&self, p: CreditDepositParams) -> Result<CreditDepositResult, DbError> {
        let now = unix_now();
        let mut conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let (account_id, created_new_account) = match p.target_account_id {
            Some(ref id) => {
                let exists: Option<String> = tx
                    .query_row(
                        "SELECT account_id FROM accounts WHERE account_id = ?1",
                        params![id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if exists.is_none() {
                    return Err(DbError::AccountNotFound);
                }
                (id.clone(), false)
            }
            None => {
                tx.execute(
                    "INSERT INTO accounts (account_id, api_key_hash, owner_address, balance_eqi, reserved_eqi, created_at)
                     VALUES (?1, ?2, ?3, 0, 0, ?4)",
                    params![p.new_account_id, p.new_api_key_hash, p.owner_address, now],
                )?;
                (p.new_account_id.clone(), true)
            }
        };

        let insert_res = tx.execute(
            "INSERT INTO deposits (chain_id, txid, vout, account_id, amount_eqi, confirmed_height, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                p.chain_id as i64,
                p.txid,
                p.vout as i64,
                account_id,
                p.amount_eqi as i64,
                p.confirmed_height as i64,
                now
            ],
        );

        match insert_res {
            Ok(_) => {}
            Err(rusqlite::Error::SqliteFailure(err, _))
                if err.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                return Err(DbError::DuplicateDeposit);
            }
            Err(e) => return Err(DbError::Sqlite(e)),
        }

        tx.execute(
            "UPDATE accounts SET balance_eqi = balance_eqi + ?1 WHERE account_id = ?2",
            params![p.amount_eqi as i64, account_id],
        )?;

        let new_balance: i64 = tx.query_row(
            "SELECT balance_eqi FROM accounts WHERE account_id = ?1",
            params![account_id],
            |r| r.get(0),
        )?;

        tx.commit()?;

        Ok(CreditDepositResult {
            account_id,
            balance_eqi: new_balance.max(0) as u64,
            created_new_account,
        })
    }

    /// Atomically moves `amount_eqi` from `balance_eqi` into `reserved_eqi`.
    pub fn reserve_funds(&self, account_id: &str, amount_eqi: u64) -> Result<(), DbError> {
        let mut conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let updated = tx.execute(
            "UPDATE accounts
             SET balance_eqi = balance_eqi - ?1,
                 reserved_eqi = reserved_eqi + ?1
             WHERE account_id = ?2 AND balance_eqi >= ?1",
            params![amount_eqi as i64, account_id],
        )?;

        if updated == 0 {
            let exists: Option<i64> = tx
                .query_row(
                    "SELECT balance_eqi FROM accounts WHERE account_id = ?1",
                    params![account_id],
                    |r| r.get(0),
                )
                .optional()?;
            return Err(match exists {
                Some(_) => DbError::InsufficientBalance,
                None => DbError::AccountNotFound,
            });
        }

        tx.commit()?;
        Ok(())
    }

    /// Atomically refunds the full reservation back to `balance_eqi` (e.g. on upstream error).
    pub fn release_reservation(&self, account_id: &str, reserved_eqi: u64) -> Result<(), DbError> {
        if reserved_eqi == 0 {
            return Ok(());
        }
        let mut conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let updated = tx.execute(
            "UPDATE accounts
             SET reserved_eqi = reserved_eqi - ?1,
                 balance_eqi = balance_eqi + ?1
             WHERE account_id = ?2 AND reserved_eqi >= ?1",
            params![reserved_eqi as i64, account_id],
        )?;

        if updated == 0 {
            return Err(DbError::InsufficientReserved);
        }

        tx.commit()?;
        Ok(())
    }

    /// Atomically settles the actual cost from `reserved_eqi` (refunding excess), records the
    /// 3-way split in `usage_ledger`, and increments `payout_balances`.
    pub fn finalize_usage(&self, p: FinalizeUsageParams) -> Result<FinalizeUsageResult, DbError> {
        let now = unix_now();
        let mut conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let (current_balance, current_reserved): (i64, i64) = tx
            .query_row(
                "SELECT balance_eqi, reserved_eqi FROM accounts WHERE account_id = ?1",
                params![p.account_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
            .ok_or(DbError::AccountNotFound)?;

        let current_balance = current_balance.max(0) as u64;
        let current_reserved = current_reserved.max(0) as u64;

        if current_reserved < p.reserved_amount_eqi {
            return Err(DbError::InsufficientReserved);
        }

        let (charged_eqi, refunded_eqi, new_balance, new_reserved) =
            if p.total_cost_eqi <= p.reserved_amount_eqi {
                let refund = p.reserved_amount_eqi - p.total_cost_eqi;
                (
                    p.total_cost_eqi,
                    refund,
                    current_balance.saturating_add(refund),
                    current_reserved - p.reserved_amount_eqi,
                )
            } else {
                let extra = p.total_cost_eqi - p.reserved_amount_eqi;
                let extra_from_balance = extra.min(current_balance);
                let charged = p.reserved_amount_eqi.saturating_add(extra_from_balance);
                (
                    charged,
                    0,
                    current_balance - extra_from_balance,
                    current_reserved - p.reserved_amount_eqi,
                )
            };

        let effective_app_bps = if p.app_address.is_some() {
            p.app_fee_bps
        } else {
            0
        };
        let split = compute_revenue_split(charged_eqi, p.protocol_fee_bps, effective_app_bps)?;

        tx.execute(
            "UPDATE accounts SET balance_eqi = ?1, reserved_eqi = ?2 WHERE account_id = ?3",
            params![new_balance as i64, new_reserved as i64, p.account_id],
        )?;

        tx.execute(
            "INSERT INTO usage_ledger (
                request_id, account_id, provider_id, model,
                prompt_tokens, completion_tokens, total_cost_eqi,
                provider_share_eqi, app_address, app_share_eqi, protocol_share_eqi, created_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                p.request_id,
                p.account_id,
                p.provider_id,
                p.model,
                p.prompt_tokens as i64,
                p.completion_tokens as i64,
                split.total_eqi as i64,
                split.provider_share_eqi as i64,
                p.app_address,
                split.app_share_eqi as i64,
                split.protocol_share_eqi as i64,
                now
            ],
        )?;

        if split.provider_share_eqi > 0 {
            upsert_payout_balance(
                &tx,
                &p.provider_payout_address,
                "provider",
                split.provider_share_eqi,
                now,
            )?;
        }
        if split.app_share_eqi > 0 {
            if let Some(ref app_addr) = p.app_address {
                upsert_payout_balance(&tx, app_addr, "app", split.app_share_eqi, now)?;
            }
        }
        if split.protocol_share_eqi > 0 {
            upsert_payout_balance(
                &tx,
                &p.treasury_address,
                "treasury",
                split.protocol_share_eqi,
                now,
            )?;
        }

        tx.commit()?;

        Ok(FinalizeUsageResult {
            charged_eqi,
            refunded_eqi,
            split,
            balance_eqi: new_balance,
        })
    }

    pub fn upsert_provider(&self, provider: &ProviderRecord) -> Result<(), DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        conn.execute(
            "INSERT INTO providers (
                provider_id, name, base_url, payout_address, bond_txid, bond_eqi,
                models_json, price_input_eqi_per_1m, price_output_eqi_per_1m,
                status, latency_ms, last_checked_at
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT(provider_id) DO UPDATE SET
                name = excluded.name,
                base_url = excluded.base_url,
                payout_address = excluded.payout_address,
                bond_txid = excluded.bond_txid,
                bond_eqi = excluded.bond_eqi,
                models_json = excluded.models_json,
                price_input_eqi_per_1m = excluded.price_input_eqi_per_1m,
                price_output_eqi_per_1m = excluded.price_output_eqi_per_1m,
                status = CASE WHEN providers.status = 'banned' THEN 'banned' ELSE excluded.status END",
            params![
                provider.provider_id,
                provider.name,
                provider.base_url,
                provider.payout_address,
                provider.bond_txid,
                provider.bond_eqi as i64,
                provider.models_json,
                provider.price_input_eqi_per_1m as i64,
                provider.price_output_eqi_per_1m as i64,
                provider.status,
                provider.latency_ms as i64,
                provider.last_checked_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_providers(&self, active_only: bool) -> Result<Vec<ProviderRecord>, DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let sql = if active_only {
            "SELECT provider_id, name, base_url, payout_address, bond_txid, bond_eqi,
                    models_json, price_input_eqi_per_1m, price_output_eqi_per_1m,
                    status, latency_ms, last_checked_at
             FROM providers WHERE status = 'active'
             ORDER BY (price_input_eqi_per_1m + price_output_eqi_per_1m) ASC, latency_ms ASC"
        } else {
            "SELECT provider_id, name, base_url, payout_address, bond_txid, bond_eqi,
                    models_json, price_input_eqi_per_1m, price_output_eqi_per_1m,
                    status, latency_ms, last_checked_at
             FROM providers
             ORDER BY (price_input_eqi_per_1m + price_output_eqi_per_1m) ASC, latency_ms ASC"
        };

        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map([], |row| {
            Ok(ProviderRecord {
                provider_id: row.get(0)?,
                name: row.get(1)?,
                base_url: row.get(2)?,
                payout_address: row.get(3)?,
                bond_txid: row.get(4)?,
                bond_eqi: row.get::<_, i64>(5)?.max(0) as u64,
                models_json: row.get(6)?,
                price_input_eqi_per_1m: row.get::<_, i64>(7)?.max(0) as u64,
                price_output_eqi_per_1m: row.get::<_, i64>(8)?.max(0) as u64,
                status: row.get(9)?,
                latency_ms: row.get::<_, i64>(10)?.max(0) as u64,
                last_checked_at: row.get(11)?,
            })
        })?;

        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn update_provider_health(
        &self,
        provider_id: &str,
        status: &str,
        latency_ms: u64,
        checked_at: i64,
    ) -> Result<(), DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        conn.execute(
            "UPDATE providers
             SET status = CASE WHEN status = 'banned' THEN 'banned' ELSE ?1 END,
                 latency_ms = ?2,
                 last_checked_at = ?3
             WHERE provider_id = ?4",
            params![status, latency_ms as i64, checked_at, provider_id],
        )?;
        Ok(())
    }

    pub fn list_usage_by_account(
        &self,
        account_id: &str,
    ) -> Result<Vec<UsageLedgerRecord>, DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let mut stmt = conn.prepare(
            "SELECT request_id, account_id, provider_id, model,
                    prompt_tokens, completion_tokens, total_cost_eqi,
                    provider_share_eqi, app_address, app_share_eqi, protocol_share_eqi, created_at
             FROM usage_ledger WHERE account_id = ?1 ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![account_id], |row| {
            Ok(UsageLedgerRecord {
                request_id: row.get(0)?,
                account_id: row.get(1)?,
                provider_id: row.get(2)?,
                model: row.get(3)?,
                prompt_tokens: row.get::<_, i64>(4)?.max(0) as u64,
                completion_tokens: row.get::<_, i64>(5)?.max(0) as u64,
                total_cost_eqi: row.get::<_, i64>(6)?.max(0) as u64,
                provider_share_eqi: row.get::<_, i64>(7)?.max(0) as u64,
                app_address: row.get(8)?,
                app_share_eqi: row.get::<_, i64>(9)?.max(0) as u64,
                protocol_share_eqi: row.get::<_, i64>(10)?.max(0) as u64,
                created_at: row.get(11)?,
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn list_payout_balances(
        &self,
        address_filter: Option<&str>,
    ) -> Result<Vec<PayoutBalanceRecord>, DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let mut out = Vec::new();
        if let Some(addr) = address_filter {
            let mut stmt = conn.prepare(
                "SELECT payout_address, role, pending_eqi, total_settled_eqi, updated_at
                 FROM payout_balances WHERE payout_address = ?1",
            )?;
            let rows = stmt.query_map(params![addr], map_payout_row)?;
            for item in rows {
                out.push(item?);
            }
        } else {
            let mut stmt = conn.prepare(
                "SELECT payout_address, role, pending_eqi, total_settled_eqi, updated_at
                 FROM payout_balances ORDER BY pending_eqi DESC",
            )?;
            let rows = stmt.query_map([], map_payout_row)?;
            for item in rows {
                out.push(item?);
            }
        }
        Ok(out)
    }

    pub fn get_eligible_payouts(
        &self,
        min_payout_eqi: u64,
    ) -> Result<Vec<PayoutBalanceRecord>, DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let mut stmt = conn.prepare(
            "SELECT payout_address, role, pending_eqi, total_settled_eqi, updated_at
             FROM payout_balances
             WHERE pending_eqi >= ?1
             ORDER BY pending_eqi DESC",
        )?;
        let rows = stmt.query_map(params![min_payout_eqi as i64], map_payout_row)?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn add_pending_payout_for_test(
        &self,
        payout_address: &str,
        role: &str,
        amount_eqi: u64,
    ) -> Result<(), DbError> {
        let now = unix_now();
        let mut conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        upsert_payout_balance(&tx, payout_address, role, amount_eqi, now)?;
        tx.commit()?;
        Ok(())
    }

    pub fn record_dry_run_batch(
        &self,
        batch_id: &str,
        outputs_json: &str,
        total_eqi: u64,
        recipient_count: u64,
    ) -> Result<SettlementBatchRecord, DbError> {
        let now = unix_now();
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        conn.execute(
            "INSERT INTO settlement_batches (batch_id, txid, total_eqi, recipient_count, outputs_json, status, created_at)
             VALUES (?1, NULL, ?2, ?3, ?4, 'dry_run', ?5)",
            params![
                batch_id,
                total_eqi as i64,
                recipient_count as i64,
                outputs_json,
                now
            ],
        )?;
        Ok(SettlementBatchRecord {
            batch_id: batch_id.to_string(),
            txid: None,
            total_eqi,
            recipient_count,
            outputs_json: outputs_json.to_string(),
            status: "dry_run".to_string(),
            created_at: now,
        })
    }

    pub fn begin_settlement_batch(
        &self,
        batch_id: &str,
        outputs: &[(String, u64)],
        outputs_json: &str,
        total_eqi: u64,
    ) -> Result<SettlementBatchRecord, DbError> {
        let now = unix_now();
        let mut conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        for (addr, amount) in outputs {
            let updated = tx.execute(
                "UPDATE payout_balances
                 SET pending_eqi = pending_eqi - ?1, updated_at = ?2
                 WHERE payout_address = ?3 AND pending_eqi >= ?1",
                params![*amount as i64, now, addr],
            )?;
            if updated == 0 {
                return Err(DbError::InsufficientPayout(addr.clone()));
            }
        }

        tx.execute(
            "INSERT INTO settlement_batches (batch_id, txid, total_eqi, recipient_count, outputs_json, status, created_at)
             VALUES (?1, NULL, ?2, ?3, ?4, 'planned', ?5)",
            params![
                batch_id,
                total_eqi as i64,
                outputs.len() as i64,
                outputs_json,
                now
            ],
        )?;

        tx.commit()?;
        Ok(SettlementBatchRecord {
            batch_id: batch_id.to_string(),
            txid: None,
            total_eqi,
            recipient_count: outputs.len() as u64,
            outputs_json: outputs_json.to_string(),
            status: "planned".to_string(),
            created_at: now,
        })
    }

    pub fn complete_settlement_batch(
        &self,
        batch_id: &str,
        txid: &str,
        outputs: &[(String, u64)],
    ) -> Result<(), DbError> {
        let now = unix_now();
        let mut conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        for (addr, amount) in outputs {
            tx.execute(
                "UPDATE payout_balances
                 SET total_settled_eqi = total_settled_eqi + ?1, updated_at = ?2
                 WHERE payout_address = ?3",
                params![*amount as i64, now, addr],
            )?;
        }

        tx.execute(
            "UPDATE settlement_batches SET txid = ?1, status = 'submitted' WHERE batch_id = ?2",
            params![txid, batch_id],
        )?;

        tx.commit()?;
        Ok(())
    }

    pub fn fail_settlement_batch(
        &self,
        batch_id: &str,
        outputs: &[(String, u64)],
    ) -> Result<(), DbError> {
        let now = unix_now();
        let mut conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        for (addr, amount) in outputs {
            tx.execute(
                "UPDATE payout_balances
                 SET pending_eqi = pending_eqi + ?1, updated_at = ?2
                 WHERE payout_address = ?3",
                params![*amount as i64, now, addr],
            )?;
        }

        tx.execute(
            "UPDATE settlement_batches SET status = 'failed' WHERE batch_id = ?1",
            params![batch_id],
        )?;

        tx.commit()?;
        Ok(())
    }

    pub fn list_settlement_batches(
        &self,
        limit: usize,
    ) -> Result<Vec<SettlementBatchRecord>, DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let mut stmt = conn.prepare(
            "SELECT batch_id, txid, total_eqi, recipient_count, outputs_json, status, created_at
             FROM settlement_batches ORDER BY created_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            Ok(SettlementBatchRecord {
                batch_id: row.get(0)?,
                txid: row.get(1)?,
                total_eqi: row.get::<_, i64>(2)?.max(0) as u64,
                recipient_count: row.get::<_, i64>(3)?.max(0) as u64,
                outputs_json: row.get(4)?,
                status: row.get(5)?,
                created_at: row.get(6)?,
            })
        })?;
        let mut out = Vec::new();
        for item in rows {
            out.push(item?);
        }
        Ok(out)
    }

    pub fn get_pending_settlement_summary(&self) -> Result<PendingSettlementSummary, DbError> {
        let conn = self.conn.lock().map_err(|_| DbError::LockPoisoned)?;
        let (count, total): (i64, i64) = conn.query_row(
            "SELECT COUNT(*), COALESCE(SUM(pending_eqi), 0) FROM payout_balances WHERE pending_eqi > 0",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(PendingSettlementSummary {
            pending_recipients: count.max(0) as u64,
            total_pending_eqi: total.max(0) as u64,
        })
    }
}

fn upsert_payout_balance(
    tx: &rusqlite::Transaction<'_>,
    payout_address: &str,
    role: &str,
    delta_eqi: u64,
    now: i64,
) -> Result<(), DbError> {
    tx.execute(
        "INSERT INTO payout_balances (payout_address, role, pending_eqi, total_settled_eqi, updated_at)
         VALUES (?1, ?2, ?3, 0, ?4)
         ON CONFLICT(payout_address) DO UPDATE SET
            pending_eqi = payout_balances.pending_eqi + excluded.pending_eqi,
            updated_at = excluded.updated_at",
        params![payout_address, role, delta_eqi as i64, now],
    )?;
    Ok(())
}

fn map_payout_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<PayoutBalanceRecord> {
    Ok(PayoutBalanceRecord {
        payout_address: row.get(0)?,
        role: row.get(1)?,
        pending_eqi: row.get::<_, i64>(2)?.max(0) as u64,
        total_settled_eqi: row.get::<_, i64>(3)?.max(0) as u64,
        updated_at: row.get(4)?,
    })
}

pub fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
