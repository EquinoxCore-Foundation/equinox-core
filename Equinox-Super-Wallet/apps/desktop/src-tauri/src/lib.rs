#![forbid(unsafe_code)]

#[path = "../../../../crates/tauri-wallet-core/src/lib.rs"]
mod wallet_core;

pub use wallet_core::*;

pub mod ipc {
    use equinox_key_vault::{
        CipherSuite, MultiChainAccountAddresses, ProductionVaultSessionManager,
        SessionSigningChain, SessionTicket,
    };
    use equinox_payment_ledger::{
        BtcTransaction, ChainId, DepositStatus, EvmTransactionReceipt, MultiChainReceiptVerifier,
        SolanaTransactionMeta, SqliteAcidPaymentLedger, VerifiedDepositEvent,
    };
    use eqx_rpc_client::EqxRpcClient;
    use equinox_signing_dex_mpc::{
        ChainTransactionSigner, EqxUnsignedTx, EvmUnsignedTx, OnChainDexRouter,
        OnChainSwapQuoteAndCalldata, PreSignSimulationPreview, SignedRawTransaction,
        UserApprovalToken,
    };
    use serde::{Deserialize, Serialize};
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// Exact command allowlist matching `apps/desktop/src/js/tauri-bridge.js`.
    pub const ALLOWED_BRIDGE_COMMANDS: &[&str] = &[
        "unlock_vault_with_totp",
        "lock_vault_session",
        "get_verified_balances",
        "simulate_transaction_preview",
        "approve_and_sign_transaction",
        "verify_onchain_deposit_receipt",
        "build_onchain_dex_swap",
    ];

    fn current_unix_secs() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    #[cfg(not(test))]
    fn resolve_trusted_unix(_req_unix: Option<u64>) -> u64 {
        current_unix_secs()
    }

    #[cfg(test)]
    fn resolve_trusted_unix(req_unix: Option<u64>) -> u64 {
        req_unix.unwrap_or_else(current_unix_secs)
    }

    fn decode_digest_32(hex_str: &str) -> Result<[u8; 32], String> {
        let trimmed = hex_str.trim();
        let clean = trimmed.strip_prefix("0x").unwrap_or(trimmed);
        let bytes = hex::decode(clean).map_err(|e| format!("Invalid digest hex: {e}"))?;
        if bytes.len() != 32 {
            return Err(format!(
                "Invalid digest byte length: expected 32, got {}",
                bytes.len()
            ));
        }
        let mut out = [0u8; 32];
        out.copy_from_slice(&bytes);
        Ok(out)
    }

    fn decode_address_20(hex_str: &str) -> Result<[u8; 20], String> {
        let trimmed = hex_str.trim();
        let clean = trimmed.strip_prefix("0x").unwrap_or(trimmed);
        let bytes = hex::decode(clean).map_err(|e| format!("Invalid 20-byte address hex: {e}"))?;
        if bytes.len() != 20 {
            return Err(format!(
                "Invalid address byte length: expected 20, got {}",
                bytes.len()
            ));
        }
        let mut out = [0u8; 20];
        out.copy_from_slice(&bytes);
        Ok(out)
    }

    #[derive(Clone, Debug)]
    enum PendingTxPayload {
        Eqx(EqxUnsignedTx),
        Evm(EvmUnsignedTx),
    }

    #[derive(Clone, Debug)]
    struct PendingSimulation {
        preview: PreSignSimulationPreview,
        tx: PendingTxPayload,
        account_index: u32,
    }

    pub struct WalletIpcRuntime {
        vault: Option<ProductionVaultSessionManager>,
        ledger: SqliteAcidPaymentLedger,
        receipt_verifier: MultiChainReceiptVerifier,
        pending_simulations: HashMap<(String, [u8; 32]), PendingSimulation>,
    }

    /// Thread-safe backend state for Tauri IPC commands (`tauri::State<TauriWalletState>`).
    pub struct TauriWalletState {
        inner: Mutex<WalletIpcRuntime>,
    }

    impl TauriWalletState {
        pub fn new_empty() -> Result<Self, String> {
            let ledger = SqliteAcidPaymentLedger::open_in_memory()
                .map_err(|e| format!("Failed to initialize payment ledger: {e}"))?;
            Ok(Self {
                inner: Mutex::new(WalletIpcRuntime {
                    vault: None,
                    ledger,
                    receipt_verifier: MultiChainReceiptVerifier::new_with_official_usdt_whitelist(),
                    pending_simulations: HashMap::new(),
                }),
            })
        }

        pub fn from_vault_manager(vault: ProductionVaultSessionManager) -> Result<Self, String> {
            let state = Self::new_empty()?;
            state
                .inner
                .lock()
                .map_err(|_| "IPC state mutex poisoned".to_string())?
                .vault = Some(vault);
            Ok(state)
        }

        pub fn initialize_vault(
            &self,
            mnemonic_phrase: &str,
            password: &str,
            cipher: CipherSuite,
        ) -> Result<(Vec<String>, [u8; 32]), String> {
            let (mgr, recovery_codes, totp_secret) =
                ProductionVaultSessionManager::create_new_vault(mnemonic_phrase, password, cipher)
                    .map_err(|e| e.to_string())?;
            let mut guard = self
                .inner
                .lock()
                .map_err(|_| "IPC state mutex poisoned".to_string())?;
            guard.vault = Some(mgr);
            guard.pending_simulations.clear();
            Ok((recovery_codes, totp_secret))
        }
    }

    #[derive(Clone, Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct UnlockVaultWithTotpRequest {
        pub password: String,
        #[serde(alias = "totp_code")]
        pub totp_code: String,
        #[serde(default, alias = "current_unix")]
        pub current_unix: Option<u64>,
    }

    #[derive(Clone, Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct SessionIdRequest {
        #[serde(alias = "session_id")]
        pub session_id: String,
        #[serde(default, alias = "current_unix")]
        pub current_unix: Option<u64>,
    }

    #[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
    #[serde(rename_all = "camelCase")]
    pub struct LockVaultResponse {
        pub locked: bool,
    }

    #[derive(Clone, Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct GetVerifiedBalancesRequest {
        #[serde(alias = "session_id")]
        pub session_id: String,
        #[serde(default, alias = "rpc_endpoint")]
        pub rpc_endpoint: Option<String>,
        #[serde(default, alias = "current_unix")]
        pub current_unix: Option<u64>,
    }

    #[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
    #[serde(rename_all = "camelCase")]
    pub struct AssetBalanceEntry {
        pub chain: ChainId,
        pub asset_symbol: String,
        pub finalized_atomic: String,
        pub formatted: String,
    }

    #[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
    #[serde(rename_all = "camelCase")]
    pub struct VerifiedBalancesResponse {
        pub session_id_hex: String,
        pub addresses: MultiChainAccountAddresses,
        pub validated_rpc_endpoint: String,
        pub balances: Vec<AssetBalanceEntry>,
    }

    #[derive(Clone, Debug, Deserialize)]
    #[serde(tag = "kind", rename_all = "camelCase")]
    pub enum UnsignedTxRequest {
        Eqx(EqxUnsignedTx),
        Evm(EvmUnsignedTx),
    }

    #[derive(Clone, Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct SimulateTransactionPreviewRequest {
        #[serde(alias = "session_id")]
        pub session_id: String,
        #[serde(alias = "tx_request")]
        pub tx_request: UnsignedTxRequest,
        #[serde(default, alias = "expected_evm_chain_id")]
        pub expected_evm_chain_id: Option<u64>,
        #[serde(default, alias = "account_index")]
        pub account_index: Option<u32>,
        #[serde(default, alias = "current_unix")]
        pub current_unix: Option<u64>,
    }

    #[derive(Clone, Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct ApproveAndSignTransactionRequest {
        #[serde(alias = "session_id")]
        pub session_id: String,
        #[serde(alias = "approved_digest_hex")]
        pub approved_digest_hex: String,
        #[serde(alias = "explicit_user_consent")]
        pub explicit_user_consent: bool,
        #[serde(default, alias = "current_unix")]
        pub current_unix: Option<u64>,
    }

    #[derive(Clone, Debug, Deserialize)]
    #[serde(tag = "chainKind", rename_all = "camelCase")]
    pub enum OnChainDepositPayload {
        #[serde(rename_all = "camelCase")]
        EvmErc20 {
            chain: ChainId,
            #[serde(alias = "asset_symbol")]
            asset_symbol: String,
            #[serde(alias = "expected_recipient")]
            expected_recipient: String,
            #[serde(alias = "reported_token_decimals")]
            reported_token_decimals: u8,
            receipt: EvmTransactionReceipt,
            #[serde(alias = "parent_block_hash")]
            parent_block_hash: String,
            #[serde(alias = "latest_chain_height")]
            latest_chain_height: u64,
        },
        #[serde(rename_all = "camelCase")]
        Bitcoin {
            #[serde(alias = "expected_deposit_address")]
            expected_deposit_address: String,
            #[serde(alias = "btc_tx")]
            btc_tx: BtcTransaction,
            #[serde(alias = "parent_block_hash")]
            parent_block_hash: String,
            #[serde(alias = "latest_btc_height")]
            latest_btc_height: u64,
        },
        #[serde(rename_all = "camelCase")]
        SolanaSpl {
            #[serde(alias = "asset_symbol")]
            asset_symbol: String,
            #[serde(alias = "expected_recipient_owner")]
            expected_recipient_owner: String,
            #[serde(alias = "provided_mint")]
            provided_mint: String,
            #[serde(alias = "sol_meta")]
            sol_meta: SolanaTransactionMeta,
        },
    }

    #[derive(Clone, Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct VerifyDepositReceiptRequest {
        #[serde(alias = "session_id")]
        pub session_id: String,
        pub deposit: OnChainDepositPayload,
        #[serde(default, alias = "current_unix")]
        pub current_unix: Option<u64>,
    }

    #[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
    #[serde(rename_all = "camelCase")]
    pub struct VerifiedDepositReceiptResponse {
        pub status: DepositStatus,
        pub event: VerifiedDepositEvent,
    }

    #[derive(Clone, Debug, Deserialize)]
    #[serde(rename_all = "camelCase")]
    pub struct BuildDexSwapRequest {
        #[serde(alias = "session_id")]
        pub session_id: String,
        #[serde(alias = "reserve_in")]
        pub reserve_in: u128,
        #[serde(alias = "reserve_out")]
        pub reserve_out: u128,
        #[serde(alias = "amount_in")]
        pub amount_in: u128,
        #[serde(alias = "min_amount_out")]
        pub min_amount_out: u128,
        #[serde(alias = "token_in_addr_hex")]
        pub token_in_addr_hex: String,
        #[serde(alias = "token_out_addr_hex")]
        pub token_out_addr_hex: String,
        #[serde(alias = "recipient_addr_hex")]
        pub recipient_addr_hex: String,
        #[serde(alias = "deadline_unix")]
        pub deadline_unix: u64,
        #[serde(alias = "max_price_impact_bps")]
        pub max_price_impact_bps: u64,
        #[serde(alias = "twap_oracle_price_scaled_1e6")]
        pub twap_oracle_price_scaled_1e6: u128,
        #[serde(alias = "max_oracle_deviation_bps")]
        pub max_oracle_deviation_bps: u64,
        #[serde(default, alias = "current_unix")]
        pub current_unix: Option<u64>,
    }

    /// Handler for `unlock_vault_with_totp` bound to `equinox_key_vault::ProductionVaultSessionManager`.
    pub fn unlock_vault_with_totp(
        state: &TauriWalletState,
        req: UnlockVaultWithTotpRequest,
    ) -> Result<SessionTicket, String> {
        let now = resolve_trusted_unix(req.current_unix);
        let mut guard = state
            .inner
            .lock()
            .map_err(|_| "IPC state mutex poisoned".to_string())?;
        let vault = guard
            .vault
            .as_mut()
            .ok_or_else(|| "Vault keystore is not initialized".to_string())?;
        vault
            .unlock_with_totp(&req.password, &req.totp_code, now)
            .map_err(|e| e.to_string())
    }

    /// Handler for `lock_vault_session`: wipes RAM seed and drops any cached simulations for the session.
    pub fn lock_vault_session(
        state: &TauriWalletState,
        req: SessionIdRequest,
    ) -> Result<LockVaultResponse, String> {
        let mut guard = state
            .inner
            .lock()
            .map_err(|_| "IPC state mutex poisoned".to_string())?;
        let session_id = req.session_id.trim().to_string();
        if session_id.is_empty() {
            return Err("Missing session_id: cannot lock vault without active session ID".to_string());
        }
        if let Some(vault) = guard.vault.as_mut() {
            if let Some(active) = vault.active_session() {
                if active.session_id_hex != session_id {
                    return Err("Session mismatch: cannot lock foreign session".to_string());
                }
            } else {
                return Err("Vault is already locked".to_string());
            }
            vault.lock_now();
        }
        guard
            .pending_simulations
            .retain(|(sid, _), _| sid != &session_id);
        Ok(LockVaultResponse { locked: true })
    }

    /// Handler for `get_verified_balances`: queries finalized balances from ACID ledger after session check.
    pub fn get_verified_balances(
        state: &TauriWalletState,
        req: GetVerifiedBalancesRequest,
    ) -> Result<VerifiedBalancesResponse, String> {
        let now = resolve_trusted_unix(req.current_unix);
        let endpoint_str = req
            .rpc_endpoint
            .as_deref()
            .unwrap_or("http://127.0.0.1:8545");
        let rpc_client = EqxRpcClient::with_endpoint(endpoint_str)?;
        EqxRpcClient::validate_readonly_method("eqx_getBalance")?;

        let mut guard = state
            .inner
            .lock()
            .map_err(|_| "IPC state mutex poisoned".to_string())?;
        let ticket = {
            let vault = guard
                .vault
                .as_mut()
                .ok_or_else(|| "Vault keystore is not initialized".to_string())?;
            vault
                .verify_active_session(&req.session_id, now)
                .map_err(|e| e.to_string())?
        };

        let user_id = ticket.addresses.eqx_native.clone();
        let mut balances = Vec::with_capacity(4);
        for (chain, symbol) in [
            (ChainId::EquinoxL1, "EQX"),
            (ChainId::EthereumMainnet, "USDT"),
            (ChainId::BitcoinMainnet, "BTC"),
            (ChainId::EthereumMainnet, "ETH"),
        ] {
            let finalized = guard
                .ledger
                .get_finalized_user_balance(&user_id, chain, symbol)
                .map_err(|e| e.to_string())?;
            let formatted = if symbol == "EQX" {
                let capped = u64::try_from(finalized).unwrap_or(u64::MAX);
                EqxRpcClient::format_atomic_to_eqx(capped)
            } else {
                finalized.to_string()
            };
            balances.push(AssetBalanceEntry {
                chain,
                asset_symbol: symbol.to_string(),
                finalized_atomic: finalized.to_string(),
                formatted,
            });
        }

        Ok(VerifiedBalancesResponse {
            session_id_hex: ticket.session_id_hex,
            addresses: ticket.addresses,
            validated_rpc_endpoint: rpc_client.endpoint,
            balances,
        })
    }

    /// Handler for `simulate_transaction_preview`: Step 1 pre-sign simulation bound to `signing-dex-mpc`.
    pub fn simulate_transaction_preview(
        state: &TauriWalletState,
        req: SimulateTransactionPreviewRequest,
    ) -> Result<PreSignSimulationPreview, String> {
        let now = resolve_trusted_unix(req.current_unix);
        let mut guard = state
            .inner
            .lock()
            .map_err(|_| "IPC state mutex poisoned".to_string())?;
        let ticket = {
            let vault = guard
                .vault
                .as_mut()
                .ok_or_else(|| "Vault keystore is not initialized".to_string())?;
            vault
                .verify_active_session(&req.session_id, now)
                .map_err(|e| e.to_string())?
        };

        let (preview, payload) = match req.tx_request {
            UnsignedTxRequest::Eqx(tx) => {
                let preview = ChainTransactionSigner::simulate_eqx_utxo_transaction(&tx)
                    .map_err(|e| e.to_string())?;
                (preview, PendingTxPayload::Eqx(tx))
            }
            UnsignedTxRequest::Evm(tx) => {
                let expected_chain_id = req.expected_evm_chain_id.unwrap_or(tx.chain_id);
                let preview = ChainTransactionSigner::simulate_evm_transaction(&tx, expected_chain_id)
                    .map_err(|e| e.to_string())?;
                (preview, PendingTxPayload::Evm(tx))
            }
        };

        let digest = preview.pre_image_signing_digest;
        guard.pending_simulations.insert(
            (ticket.session_id_hex, digest),
            PendingSimulation {
                preview: preview.clone(),
                tx: payload,
                account_index: req.account_index.unwrap_or(0),
            },
        );
        Ok(preview)
    }

    /// Handler for `approve_and_sign_transaction`: Step 2 user-consented signing strictly inside Rust Zeroizing RAM.
    pub fn approve_and_sign_transaction(
        state: &TauriWalletState,
        req: ApproveAndSignTransactionRequest,
    ) -> Result<SignedRawTransaction, String> {
        if !req.explicit_user_consent {
            return Err("Explicit user approval is mandatory before signing.".to_string());
        }
        let now = resolve_trusted_unix(req.current_unix);
        let approved_digest = decode_digest_32(&req.approved_digest_hex)?;

        let mut guard = state
            .inner
            .lock()
            .map_err(|_| "IPC state mutex poisoned".to_string())?;
        let session_id = {
            let vault = guard
                .vault
                .as_mut()
                .ok_or_else(|| "Vault keystore is not initialized".to_string())?;
            let ticket = vault
                .verify_active_session(&req.session_id, now)
                .map_err(|e| e.to_string())?;
            ticket.session_id_hex
        };

        let pending = guard
            .pending_simulations
            .remove(&(session_id.clone(), approved_digest))
            .ok_or_else(|| {
                "No pending simulated transaction matches this session and digest".to_string()
            })?;

        let approval = UserApprovalToken {
            approved_digest: pending.preview.pre_image_signing_digest,
            approved_at_unix: now,
            expires_at_unix: now.saturating_add(120),
            explicit_user_consent: true,
        };

        let vault = guard
            .vault
            .as_mut()
            .ok_or_else(|| "Vault keystore is not initialized".to_string())?;

        match pending.tx {
            PendingTxPayload::Eqx(tx) => {
                let secret = vault
                    .derive_signing_key_for_session(
                        &session_id,
                        SessionSigningChain::EqxNative,
                        pending.account_index,
                        now,
                    )
                    .map_err(|e| e.to_string())?;
                ChainTransactionSigner::sign_eqx_utxo_transaction(&tx, &approval, &secret, now)
                    .map_err(|e| e.to_string())
            }
            PendingTxPayload::Evm(tx) => {
                let secret = vault
                    .derive_signing_key_for_session(
                        &session_id,
                        SessionSigningChain::Evm,
                        pending.account_index,
                        now,
                    )
                    .map_err(|e| e.to_string())?;
                ChainTransactionSigner::sign_evm_transaction(&tx, &approval, &secret, now)
                    .map_err(|e| e.to_string())
            }
        }
    }

    /// Handler for `verify_onchain_deposit_receipt`: validates receipt proofs and records atomically in SQLite ledger.
    pub fn verify_onchain_deposit_receipt(
        state: &TauriWalletState,
        req: VerifyDepositReceiptRequest,
    ) -> Result<VerifiedDepositReceiptResponse, String> {
        let now = resolve_trusted_unix(req.current_unix);
        let mut guard = state
            .inner
            .lock()
            .map_err(|_| "IPC state mutex poisoned".to_string())?;
        let ticket = {
            let vault = guard
                .vault
                .as_mut()
                .ok_or_else(|| "Vault keystore is not initialized".to_string())?;
            vault
                .verify_active_session(&req.session_id, now)
                .map_err(|e| e.to_string())?
        };
        let user_id = ticket.addresses.eqx_native.clone();

        let event = match &req.deposit {
            OnChainDepositPayload::EvmErc20 {
                chain,
                asset_symbol,
                expected_recipient,
                reported_token_decimals,
                receipt,
                parent_block_hash,
                latest_chain_height,
            } => {
                if !expected_recipient
                    .trim()
                    .eq_ignore_ascii_case(ticket.addresses.eth_erc20.trim())
                {
                    return Err(
                        "EVM deposit recipient address does not match authenticated vault session"
                            .to_string(),
                    );
                }
                guard
                    .receipt_verifier
                    .verify_evm_erc20_receipt(
                        *chain,
                        &user_id,
                        asset_symbol,
                        expected_recipient,
                        *reported_token_decimals,
                        receipt,
                        parent_block_hash,
                        *latest_chain_height,
                        now,
                    )
                    .map_err(|e| e.to_string())?
            }
            OnChainDepositPayload::Bitcoin {
                expected_deposit_address,
                btc_tx,
                parent_block_hash,
                latest_btc_height,
            } => {
                if expected_deposit_address.trim() != ticket.addresses.btc_native_segwit.trim() {
                    return Err(
                        "Bitcoin deposit address does not match authenticated vault session"
                            .to_string(),
                    );
                }
                guard
                    .receipt_verifier
                    .verify_bitcoin_deposit(
                        &user_id,
                        expected_deposit_address,
                        btc_tx,
                        parent_block_hash,
                        *latest_btc_height,
                        now,
                    )
                    .map_err(|e| e.to_string())?
            }
            OnChainDepositPayload::SolanaSpl {
                asset_symbol,
                expected_recipient_owner,
                provided_mint,
                sol_meta,
            } => {
                if expected_recipient_owner.trim() != ticket.addresses.sol_mainnet.trim() {
                    return Err(
                        "Solana owner address does not match authenticated vault session"
                            .to_string(),
                    );
                }
                guard
                    .receipt_verifier
                    .verify_solana_spl_deposit(
                        &user_id,
                        asset_symbol,
                        expected_recipient_owner,
                        provided_mint,
                        sol_meta,
                        now,
                    )
                    .map_err(|e| e.to_string())?
            }
        };

        let status = guard
            .ledger
            .record_verified_deposit(&event)
            .map_err(|e| e.to_string())?;
        Ok(VerifiedDepositReceiptResponse { status, event })
    }

    /// Handler for `build_onchain_dex_swap`: computes AMM calldata with slippage, deadline, and TWAP oracle guards.
    pub fn build_onchain_dex_swap(
        state: &TauriWalletState,
        req: BuildDexSwapRequest,
    ) -> Result<OnChainSwapQuoteAndCalldata, String> {
        let now = resolve_trusted_unix(req.current_unix);
        let mut guard = state
            .inner
            .lock()
            .map_err(|_| "IPC state mutex poisoned".to_string())?;
        let vault = guard
            .vault
            .as_mut()
            .ok_or_else(|| "Vault keystore is not initialized".to_string())?;
        let _ = vault
            .verify_active_session(&req.session_id, now)
            .map_err(|e| e.to_string())?;

        let token_in = decode_address_20(&req.token_in_addr_hex)?;
        let token_out = decode_address_20(&req.token_out_addr_hex)?;
        let recipient = decode_address_20(&req.recipient_addr_hex)?;

        OnChainDexRouter::build_verified_amm_swap(
            req.reserve_in,
            req.reserve_out,
            req.amount_in,
            req.min_amount_out,
            token_in,
            token_out,
            recipient,
            req.deadline_unix,
            now,
            req.max_price_impact_bps,
            req.twap_oracle_price_scaled_1e6,
            req.max_oracle_deviation_bps,
        )
        .map_err(|e| e.to_string())
    }

    /// Dispatches JSON IPC payloads matching `window.__TAURI__.invoke(command, payload)` in `tauri-bridge.js`.
    pub fn dispatch_ipc_command(
        state: &TauriWalletState,
        command: &str,
        payload_json: &str,
    ) -> Result<serde_json::Value, String> {
        let cmd = command.trim();
        if !ALLOWED_BRIDGE_COMMANDS.contains(&cmd) {
            return Err(format!("Blocked unauthorized IPC command: {cmd}"));
        }
        match cmd {
            "unlock_vault_with_totp" => {
                let req: UnlockVaultWithTotpRequest =
                    serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                let res = unlock_vault_with_totp(state, req)?;
                serde_json::to_value(res).map_err(|e| e.to_string())
            }
            "lock_vault_session" => {
                let req: SessionIdRequest =
                    serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                let res = lock_vault_session(state, req)?;
                serde_json::to_value(res).map_err(|e| e.to_string())
            }
            "get_verified_balances" => {
                let req: GetVerifiedBalancesRequest =
                    serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                let res = get_verified_balances(state, req)?;
                serde_json::to_value(res).map_err(|e| e.to_string())
            }
            "simulate_transaction_preview" => {
                let req: SimulateTransactionPreviewRequest =
                    serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                let res = simulate_transaction_preview(state, req)?;
                serde_json::to_value(res).map_err(|e| e.to_string())
            }
            "approve_and_sign_transaction" => {
                let req: ApproveAndSignTransactionRequest =
                    serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                let res = approve_and_sign_transaction(state, req)?;
                serde_json::to_value(res).map_err(|e| e.to_string())
            }
            "verify_onchain_deposit_receipt" => {
                let req: VerifyDepositReceiptRequest =
                    serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                let res = verify_onchain_deposit_receipt(state, req)?;
                serde_json::to_value(res).map_err(|e| e.to_string())
            }
            "build_onchain_dex_swap" => {
                let req: BuildDexSwapRequest =
                    serde_json::from_str(payload_json).map_err(|e| e.to_string())?;
                let res = build_onchain_dex_swap(state, req)?;
                serde_json::to_value(res).map_err(|e| e.to_string())
            }
            _ => Err(format!("Blocked unauthorized IPC command: {cmd}")),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use ed25519_dalek::{Signature as Ed25519Signature, Verifier, VerifyingKey};
        use equinox_key_vault::TotpAuthenticator;
        use equinox_signing_dex_mpc::{
            EqxBincodeTransaction, EqxUtxoInput, EQX_TX_SIGNING_DOMAIN,
        };

        const TEST_PHRASE: &str =
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

        #[test]
        fn test_ipc_unlock_simulate_approve_sign_eqx_and_lock() {
            let state = TauriWalletState::new_empty().unwrap();
            let (_recovery_codes, totp_secret) = state
                .initialize_vault(TEST_PHRASE, "StrongVault#2026", CipherSuite::Aes256Gcm)
                .unwrap();

            let now = 1_750_000_000u64;
            let totp_code = format!(
                "{:06}",
                TotpAuthenticator::generate_totp_at(&totp_secret, now)
            );

            // 1. unlock_vault_with_totp (matching JS payload camelCase keys)
            let unlock_payload = serde_json::json!({
                "password": "StrongVault#2026",
                "totpCode": totp_code,
                "currentUnix": now
            })
            .to_string();
            let ticket_val =
                dispatch_ipc_command(&state, "unlock_vault_with_totp", &unlock_payload).unwrap();
            let ticket: SessionTicket = serde_json::from_value(ticket_val).unwrap();
            assert!(!ticket.session_id_hex.is_empty());

            // Derive sender pubkey to build realistic EqxUnsignedTx matching active session
            let eqx_secret = {
                let mut guard = state.inner.lock().unwrap();
                guard
                    .vault
                    .as_mut()
                    .unwrap()
                    .derive_signing_key_for_session(
                        &ticket.session_id_hex,
                        SessionSigningChain::EqxNative,
                        0,
                        now + 1,
                    )
                    .unwrap()
            };
            let signing_key = ed25519_dalek::SigningKey::from_bytes(&*eqx_secret);
            let sender_pubkey = signing_key.verifying_key().to_bytes();

            let tx_req = EqxUnsignedTx {
                chain_id: 9333,
                sender_public_key: sender_pubkey,
                inputs: vec![EqxUtxoInput {
                    prev_txid: [0x42; 32],
                    vout: 0,
                    amount_atomic: 1_000_000_000,
                }],
                recipient_address: ticket.addresses.eqx_native.clone(),
                change_address: ticket.addresses.eqx_native.clone(),
                send_amount_atomic: 250_000_000,
                fee_atomic: 100_000,
                timestamp: now + 2,
            };

            // 2. simulate_transaction_preview
            let sim_payload = serde_json::json!({
                "sessionId": ticket.session_id_hex,
                "txRequest": {
                    "kind": "eqx",
                    "chain_id": tx_req.chain_id,
                    "sender_public_key": tx_req.sender_public_key,
                    "inputs": tx_req.inputs,
                    "recipient_address": tx_req.recipient_address,
                    "change_address": tx_req.change_address,
                    "send_amount_atomic": tx_req.send_amount_atomic,
                    "fee_atomic": tx_req.fee_atomic,
                    "timestamp": tx_req.timestamp
                },
                "currentUnix": now + 2
            })
            .to_string();
            let sim_val =
                dispatch_ipc_command(&state, "simulate_transaction_preview", &sim_payload).unwrap();
            let preview: PreSignSimulationPreview = serde_json::from_value(sim_val).unwrap();
            let digest_hex = format!("0x{}", hex::encode(preview.pre_image_signing_digest));

            // Reject signing if explicitUserConsent is false
            let denied_payload = serde_json::json!({
                "sessionId": ticket.session_id_hex,
                "approvedDigestHex": digest_hex,
                "explicitUserConsent": false,
                "currentUnix": now + 3
            })
            .to_string();
            assert!(
                dispatch_ipc_command(&state, "approve_and_sign_transaction", &denied_payload)
                    .is_err()
            );

            // 3. approve_and_sign_transaction
            let approve_payload = serde_json::json!({
                "sessionId": ticket.session_id_hex,
                "approvedDigestHex": format!("0x{}", hex::encode(preview.pre_image_signing_digest)),
                "explicitUserConsent": true,
                "currentUnix": now + 4
            })
            .to_string();
            let signed_val =
                dispatch_ipc_command(&state, "approve_and_sign_transaction", &approve_payload)
                    .unwrap();
            let signed: SignedRawTransaction = serde_json::from_value(signed_val).unwrap();
            assert_eq!(signed.chain_id, 9333);

            // Verify raw bincode L1 tx and Ed25519 signature over EQX_MAINNET_TX_SIGNING_V2
            let raw_bytes = hex::decode(signed.raw_tx_hex.trim_start_matches("0x")).unwrap();
            let decoded: EqxBincodeTransaction = bincode::deserialize(&raw_bytes).unwrap();
            assert_eq!(EQX_TX_SIGNING_DOMAIN, b"EQX_MAINNET_TX_SIGNING_V2");
            let msg = decoded.signing_message_for_chain(9333);
            let vk = VerifyingKey::from_bytes(&decoded.inputs[0].public_key).unwrap();
            let sig = Ed25519Signature::from_bytes(&decoded.inputs[0].signature);
            assert!(vk.verify(&msg, &sig).is_ok());

            // 4. get_verified_balances + build_onchain_dex_swap + lock_vault_session
            let bal_payload = serde_json::json!({
                "sessionId": ticket.session_id_hex,
                "currentUnix": now + 5
            })
            .to_string();
            let bal_val =
                dispatch_ipc_command(&state, "get_verified_balances", &bal_payload).unwrap();
            let bal: VerifiedBalancesResponse = serde_json::from_value(bal_val).unwrap();
            assert_eq!(bal.balances.len(), 4);

            let swap_payload = serde_json::json!({
                "sessionId": ticket.session_id_hex,
                "reserveIn": 1_000_000_000u128,
                "reserveOut": 2_000_000_000u128,
                "amountIn": 10_000_000u128,
                "minAmountOut": 18_000_000u128,
                "tokenInAddrHex": "0x1111111111111111111111111111111111111111",
                "tokenOutAddrHex": "0x2222222222222222222222222222222222222222",
                "recipientAddrHex": "0x3333333333333333333333333333333333333333",
                "deadlineUnix": now + 300,
                "maxPriceImpactBps": 500u64,
                "twapOraclePriceScaled1e6": 2_000_000u128,
                "maxOracleDeviationBps": 200u64,
                "currentUnix": now + 6
            })
            .to_string();
            let swap_val =
                dispatch_ipc_command(&state, "build_onchain_dex_swap", &swap_payload).unwrap();
            let swap: OnChainSwapQuoteAndCalldata = serde_json::from_value(swap_val).unwrap();
            assert!(swap.router_calldata_hex.starts_with("0x38ed1739"));

            let lock_payload = serde_json::json!({
                "sessionId": ticket.session_id_hex
            })
            .to_string();
            let lock_val =
                dispatch_ipc_command(&state, "lock_vault_session", &lock_payload).unwrap();
            let lock_res: LockVaultResponse = serde_json::from_value(lock_val).unwrap();
            assert!(lock_res.locked);

            // Subsequent balance call must fail once session is locked
            assert!(dispatch_ipc_command(&state, "get_verified_balances", &bal_payload).is_err());
        }

        #[test]
        fn test_ipc_rejects_unauthorized_commands_and_records_verified_btc_deposit() {
            let state = TauriWalletState::new_empty().unwrap();
            let (_recovery_codes, totp_secret) = state
                .initialize_vault(TEST_PHRASE, "StrongVault#2026", CipherSuite::Aes256Gcm)
                .unwrap();

            assert!(dispatch_ipc_command(&state, "dump_private_key", "{}").is_err());

            let now = 1_750_000_100u64;
            let totp_code = format!(
                "{:06}",
                TotpAuthenticator::generate_totp_at(&totp_secret, now)
            );
            let ticket: SessionTicket = serde_json::from_value(
                dispatch_ipc_command(
                    &state,
                    "unlock_vault_with_totp",
                    &serde_json::json!({
                        "password": "StrongVault#2026",
                        "totpCode": totp_code,
                        "currentUnix": now
                    })
                    .to_string(),
                )
                .unwrap(),
            )
            .unwrap();

            let deposit_payload = serde_json::json!({
                "sessionId": ticket.session_id_hex,
                "currentUnix": now + 1,
                "deposit": {
                    "chainKind": "bitcoin",
                    "expectedDepositAddress": ticket.addresses.btc_native_segwit,
                    "parentBlockHash": "00000000000000000001parent",
                    "latestBtcHeight": 850005u64,
                    "btcTx": {
                        "txid": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
                        "vin": [{ "sequence": 4294967295u32 }],
                        "vout": [{
                            "value": 125000000u64,
                            "scriptpubkey_address": ticket.addresses.btc_native_segwit
                        }],
                        "block_height": 850000u64,
                        "block_hash": "00000000000000000002block"
                    }
                }
            })
            .to_string();

            let dep_val = dispatch_ipc_command(
                &state,
                "verify_onchain_deposit_receipt",
                &deposit_payload,
            )
            .unwrap();
            let dep_res: VerifiedDepositReceiptResponse =
                serde_json::from_value(dep_val).unwrap();
            assert_eq!(dep_res.status, DepositStatus::Finalized);
            assert_eq!(dep_res.event.amount_atomic, 125_000_000);

            let bal: VerifiedBalancesResponse = serde_json::from_value(
                dispatch_ipc_command(
                    &state,
                    "get_verified_balances",
                    &serde_json::json!({
                        "sessionId": ticket.session_id_hex,
                        "currentUnix": now + 2
                    })
                    .to_string(),
                )
                .unwrap(),
            )
            .unwrap();
            let btc_entry = bal
                .balances
                .iter()
                .find(|entry| entry.asset_symbol == "BTC")
                .unwrap();
            assert_eq!(btc_entry.finalized_atomic, "125000000");
        }
    }
}

pub mod tauri_commands {
    use super::ipc::{
        self, ApproveAndSignTransactionRequest, BuildDexSwapRequest, GetVerifiedBalancesRequest,
        LockVaultResponse, OnChainDepositPayload, SessionIdRequest,
        SimulateTransactionPreviewRequest, TauriWalletState, UnlockVaultWithTotpRequest,
        UnsignedTxRequest, VerifiedBalancesResponse, VerifiedDepositReceiptResponse,
    };
    use equinox_key_vault::SessionTicket;
    use equinox_signing_dex_mpc::{
        OnChainSwapQuoteAndCalldata, PreSignSimulationPreview, SignedRawTransaction,
    };

    #[tauri::command]
    pub fn unlock_vault_with_totp(
        state: tauri::State<'_, TauriWalletState>,
        password: String,
        totp_code: String,
        current_unix: Option<u64>,
    ) -> Result<SessionTicket, String> {
        ipc::unlock_vault_with_totp(
            &state,
            UnlockVaultWithTotpRequest {
                password,
                totp_code,
                current_unix,
            },
        )
    }

    #[tauri::command]
    pub fn lock_vault_session(
        state: tauri::State<'_, TauriWalletState>,
        session_id: String,
        current_unix: Option<u64>,
    ) -> Result<LockVaultResponse, String> {
        ipc::lock_vault_session(
            &state,
            SessionIdRequest {
                session_id,
                current_unix,
            },
        )
    }

    #[tauri::command]
    pub fn get_verified_balances(
        state: tauri::State<'_, TauriWalletState>,
        session_id: String,
        rpc_endpoint: Option<String>,
        current_unix: Option<u64>,
    ) -> Result<VerifiedBalancesResponse, String> {
        ipc::get_verified_balances(
            &state,
            GetVerifiedBalancesRequest {
                session_id,
                rpc_endpoint,
                current_unix,
            },
        )
    }

    #[tauri::command]
    pub fn simulate_transaction_preview(
        state: tauri::State<'_, TauriWalletState>,
        session_id: String,
        tx_request: UnsignedTxRequest,
        expected_evm_chain_id: Option<u64>,
        account_index: Option<u32>,
        current_unix: Option<u64>,
    ) -> Result<PreSignSimulationPreview, String> {
        ipc::simulate_transaction_preview(
            &state,
            SimulateTransactionPreviewRequest {
                session_id,
                tx_request,
                expected_evm_chain_id,
                account_index,
                current_unix,
            },
        )
    }

    #[tauri::command]
    pub fn approve_and_sign_transaction(
        state: tauri::State<'_, TauriWalletState>,
        session_id: String,
        approved_digest_hex: String,
        explicit_user_consent: bool,
        current_unix: Option<u64>,
    ) -> Result<SignedRawTransaction, String> {
        ipc::approve_and_sign_transaction(
            &state,
            ApproveAndSignTransactionRequest {
                session_id,
                approved_digest_hex,
                explicit_user_consent,
                current_unix,
            },
        )
    }

    #[tauri::command]
    pub fn verify_onchain_deposit_receipt(
        state: tauri::State<'_, TauriWalletState>,
        session_id: String,
        deposit: OnChainDepositPayload,
        current_unix: Option<u64>,
    ) -> Result<VerifiedDepositReceiptResponse, String> {
        ipc::verify_onchain_deposit_receipt(
            &state,
            ipc::VerifyDepositReceiptRequest {
                session_id,
                deposit,
                current_unix,
            },
        )
    }

    #[tauri::command]
    #[allow(clippy::too_many_arguments)]
    pub fn build_onchain_dex_swap(
        state: tauri::State<'_, TauriWalletState>,
        session_id: String,
        reserve_in: u128,
        reserve_out: u128,
        amount_in: u128,
        min_amount_out: u128,
        token_in_addr_hex: String,
        token_out_addr_hex: String,
        recipient_addr_hex: String,
        deadline_unix: u64,
        max_price_impact_bps: u64,
        twap_oracle_price_scaled_1e6: u128,
        max_oracle_deviation_bps: u64,
        current_unix: Option<u64>,
    ) -> Result<OnChainSwapQuoteAndCalldata, String> {
        ipc::build_onchain_dex_swap(
            &state,
            BuildDexSwapRequest {
                session_id,
                reserve_in,
                reserve_out,
                amount_in,
                min_amount_out,
                token_in_addr_hex,
                token_out_addr_hex,
                recipient_addr_hex,
                deadline_unix,
                max_price_impact_bps,
                twap_oracle_price_scaled_1e6,
                max_oracle_deviation_bps,
                current_unix,
            },
        )
    }

    /// Registers all 7 frontend-allowlisted `#[tauri::command]` handlers on any Tauri Builder.
    pub fn register_tauri_ipc_handlers<R: tauri::Runtime>(
        builder: tauri::Builder<R>,
    ) -> tauri::Builder<R> {
        builder.invoke_handler(tauri::generate_handler![
            unlock_vault_with_totp,
            lock_vault_session,
            get_verified_balances,
            simulate_transaction_preview,
            approve_and_sign_transaction,
            verify_onchain_deposit_receipt,
            build_onchain_dex_swap,
        ])
    }

    /// Creates a pre-configured `tauri::Builder<R>` managing `TauriWalletState` with all IPC handlers registered.
    pub fn build_managed_tauri_builder<R: tauri::Runtime>(
        builder: tauri::Builder<R>,
    ) -> Result<tauri::Builder<R>, String> {
        let state = TauriWalletState::new_empty()?;
        Ok(register_tauri_ipc_handlers(builder.manage(state)))
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use equinox_key_vault::{CipherSuite, TotpAuthenticator};
        use tauri::Manager;

        const TEST_PHRASE: &str =
            "abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon abandon about";

        #[test]
        fn test_real_tauri_invoke_handler_routes_camel_case_ipc_commands() {
            let state = TauriWalletState::new_empty().unwrap();
            let (_recovery, totp_secret) = state
                .initialize_vault(TEST_PHRASE, "StrongVault#2026", CipherSuite::Aes256Gcm)
                .unwrap();

            let app = register_tauri_ipc_handlers(tauri::test::mock_builder().manage(state))
                .build(tauri::test::mock_context(tauri::test::noop_assets()))
                .expect("build mock tauri app");
            let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
                .build()
                .expect("build mock webview");

            let now = 1_750_000_200u64;
            let totp_code = format!(
                "{:06}",
                TotpAuthenticator::generate_totp_at(&totp_secret, now)
            );
            let url: tauri::Url = "http://tauri.localhost".parse().unwrap();

            let invoke_unlock = tauri::webview::InvokeRequest {
                cmd: "unlock_vault_with_totp".into(),
                callback: tauri::ipc::CallbackFn(0),
                error: tauri::ipc::CallbackFn(1),
                url: url.clone(),
                body: tauri::ipc::InvokeBody::Json(serde_json::json!({
                    "password": "StrongVault#2026",
                    "totpCode": totp_code,
                    "currentUnix": now
                })),
                headers: Default::default(),
                invoke_key: tauri::test::INVOKE_KEY.to_string(),
            };
            let ticket: SessionTicket = tauri::test::get_ipc_response(&webview, invoke_unlock)
                .expect("unlock_vault_with_totp IPC")
                .deserialize()
                .expect("deserialize SessionTicket");
            assert!(!ticket.session_id_hex.is_empty());

            // Verify managed state can also lock via real registered command
            let invoke_lock = tauri::webview::InvokeRequest {
                cmd: "lock_vault_session".into(),
                callback: tauri::ipc::CallbackFn(2),
                error: tauri::ipc::CallbackFn(3),
                url,
                body: tauri::ipc::InvokeBody::Json(serde_json::json!({
                    "sessionId": ticket.session_id_hex
                })),
                headers: Default::default(),
                invoke_key: tauri::test::INVOKE_KEY.to_string(),
            };
            let lock_res: LockVaultResponse = tauri::test::get_ipc_response(&webview, invoke_lock)
                .expect("lock_vault_session IPC")
                .deserialize()
                .expect("deserialize LockVaultResponse");
            assert!(lock_res.locked);
            assert!(app.state::<TauriWalletState>().initialize_vault(TEST_PHRASE, "StrongVault#2026", CipherSuite::Aes256Gcm).is_ok());
        }

        #[test]
        fn test_ipc_lock_requires_session_id_and_deposit_rejects_foreign_recipient() {
            use crate::ipc::dispatch_ipc_command;
            let state = TauriWalletState::new_empty().unwrap();
            let (_recovery, totp_secret) = state
                .initialize_vault(TEST_PHRASE, "StrongVault#2026", CipherSuite::Aes256Gcm)
                .unwrap();
            let now = 1_750_000_300u64;
            let totp_code = format!(
                "{:06}",
                TotpAuthenticator::generate_totp_at(&totp_secret, now)
            );
            let ticket: SessionTicket = serde_json::from_value(
                dispatch_ipc_command(
                    &state,
                    "unlock_vault_with_totp",
                    &serde_json::json!({
                        "password": "StrongVault#2026",
                        "totpCode": totp_code,
                        "currentUnix": now
                    })
                    .to_string(),
                )
                .unwrap(),
            )
            .unwrap();

            // Empty sessionId must NOT bypass session ownership lock check
            assert!(dispatch_ipc_command(&state, "lock_vault_session", r#"{"sessionId":""}"#).is_err());

            // Deposit claiming a foreign recipient address (not ticket.addresses) must be rejected
            let foreign_btc = serde_json::json!({
                "sessionId": ticket.session_id_hex,
                "currentUnix": now + 1,
                "deposit": {
                    "chainKind": "bitcoin",
                    "expectedDepositAddress": "bc1qforeignvictimaddress000000000000000",
                    "parentBlockHash": "00000000000000000001parent",
                    "latestBtcHeight": 850005u64,
                    "btcTx": {
                        "txid": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb",
                        "vin": [{ "sequence": 4294967295u32 }],
                        "vout": [{
                            "value": 50000000u64,
                            "scriptpubkey_address": "bc1qforeignvictimaddress000000000000000"
                        }],
                        "block_height": 850000u64,
                        "block_hash": "00000000000000000002block"
                    }
                }
            })
            .to_string();
            assert!(dispatch_ipc_command(&state, "verify_onchain_deposit_receipt", &foreign_btc).is_err());
        }
    }
}
