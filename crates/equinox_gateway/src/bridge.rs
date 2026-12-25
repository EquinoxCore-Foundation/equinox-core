#![forbid(unsafe_code)]

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;

use crate::chains::{validate_address, validate_tx_hash, ChainId};
use crate::config::BridgeConfig;
use crate::ratelimit::GatewaySecurityGuard;
use crate::ws_engine::{WsPushHub, WsTopic};

const DOMAIN_BRIDGE_INTENT_V1: &[u8] = b"EQX_BRIDGE_INTENT_V1";
const DOMAIN_BRIDGE_ATTEST_V1: &[u8] = b"EQX_BRIDGE_ATTEST_V1";
const BPS_DENOMINATOR: u128 = 10_000;
const ONE_HOUR_MS: u64 = 3_600_000;

#[derive(Debug, Clone, Serialize)]
pub struct ChainBridgeProfile {
    pub chain: ChainId,
    pub chain_numeric_id: u64,
    pub adapter_profile: &'static str,
    pub finality_policy: &'static str,
    pub min_confirmations: u64,
    pub high_value_confirmations: u64,
    pub requires_finalized_commitment: bool,
    pub vault_address: &'static str,
}

pub fn chain_bridge_profile(chain: ChainId) -> ChainBridgeProfile {
    match chain {
        ChainId::Bitcoin => ChainBridgeProfile {
            chain,
            chain_numeric_id: 0,
            adapter_profile: "UTXO TSS/HTLC",
            finality_policy: "3-6 confirmations (3 standard, 6 high-value)",
            min_confirmations: 3,
            high_value_confirmations: 6,
            requires_finalized_commitment: false,
            vault_address: "bc1qar0srrr7xfkvy5l643lydnw9re59gtzzwf5mdq",
        },
        ChainId::Ethereum => ChainBridgeProfile {
            chain,
            chain_numeric_id: 1,
            adapter_profile: "L1 Smart Escrow",
            finality_policy: "finalized epoch (2 epochs / >=64 slots)",
            min_confirmations: 64,
            high_value_confirmations: 64,
            requires_finalized_commitment: true,
            vault_address: "0xc2Cb7e63e8fB0bE3Db84EB1f74eEe4905d70bf69",
        },
        ChainId::Solana => ChainBridgeProfile {
            chain,
            chain_numeric_id: 101,
            adapter_profile: "PDA Guardian",
            finality_policy: "finalized commitment (>=32 slots)",
            min_confirmations: 32,
            high_value_confirmations: 32,
            requires_finalized_commitment: true,
            vault_address: "Es9vMFrzaCERmJfrF4H2FYD4KCoNkY11McCe8BenwNYB",
        },
        ChainId::Arbitrum => ChainBridgeProfile {
            chain,
            chain_numeric_id: 42_161,
            adapter_profile: "L2 Rollup/Intent Fast-Exit",
            finality_policy: "L2 soft finality + fast-exit intent guard (15 blocks)",
            min_confirmations: 15,
            high_value_confirmations: 64,
            requires_finalized_commitment: false,
            vault_address: "0x3f5CE5FBFe3E9af3971dD833D26bA9b5C936f0bE",
        },
        ChainId::Equinox => ChainBridgeProfile {
            chain,
            chain_numeric_id: equinox_consensus::CHAIN_ID_MAINNET,
            adapter_profile: "L1 UTXO",
            finality_policy: "10-block confirmation depth finality checkpoint",
            min_confirmations: 10,
            high_value_confirmations: 10,
            requires_finalized_commitment: false,
            vault_address: "Ebt19oYiFwJM8DeP1H5eGNNVskFpYs7Fmx",
        },
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct BridgeRoute {
    pub route_id: String,
    pub source_chain: ChainId,
    pub dest_chain: ChainId,
    pub source_chain_id: u64,
    pub dest_chain_id: u64,
    pub source_adapter: &'static str,
    pub dest_adapter: &'static str,
    pub finality_policy: &'static str,
    pub fee_bps: u64,
    pub gas_abstraction_fee_bps: u64,
    pub min_amount_atomic: u128,
    pub max_amount_atomic: u128,
    pub required_source_confirmations: u64,
    pub eta_secs: u64,
    pub vault_address: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum BridgeIntentStatus {
    Registered,
    SourcePending,
    FinalityConfirmed,
    Settled,
    Rejected,
    Expired,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeQuote {
    pub route_id: String,
    pub source_chain: ChainId,
    pub dest_chain: ChainId,
    pub source_chain_id: u64,
    pub dest_chain_id: u64,
    pub source_adapter: &'static str,
    pub dest_adapter: &'static str,
    pub finality_policy: &'static str,
    pub source_amount_atomic: String,
    pub bridge_fee_atomic: String,
    pub gas_abstraction_fee_atomic: String,
    pub total_fee_atomic: String,
    pub atomic_unit: &'static str,
    pub fee_eqi: String,
    pub net_source_atomic: String,
    pub dest_amount_atomic: String,
    pub required_source_confirmations: u64,
    pub eta_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ed25519Attestation {
    pub validator_pubkey_hex: String,
    pub signature_hex: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BridgeIntent {
    pub intent_id: String,
    pub route_id: String,
    pub source_chain: ChainId,
    pub dest_chain: ChainId,
    pub source_chain_id: u64,
    pub dest_chain_id: u64,
    pub nonce: u64,
    pub expiry_secs: u64,
    pub source_address: String,
    pub dest_address: String,
    pub source_amount_atomic: u128,
    pub bridge_fee_atomic: u128,
    pub gas_abstraction_fee_atomic: u128,
    pub dest_amount_atomic: u128,
    pub commitment_digest: String,
    pub user_pubkey_hex: Option<String>,
    pub user_signature_verified: bool,
    pub status: BridgeIntentStatus,
    pub source_tx_hash: Option<String>,
    pub observed_confirmations: u64,
    pub required_confirmations: u64,
    pub finality_tag: Option<String>,
    pub attested_validators: Vec<String>,
    pub release_proof_hash: Option<String>,
    pub created_at_ms: u64,
    pub updated_at_ms: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct BridgeSecurityStatus {
    pub paused: bool,
    pub pause_reason: Option<String>,
    pub required_validator_quorum: usize,
    pub total_validators: usize,
    pub total_inflow_source_atomic: String,
    pub total_outflow_source_eq_atomic: String,
    pub hourly_outflow_used_atomic: String,
    pub hourly_outflow_limit_atomic: String,
    pub total_intents: usize,
    pub active_intents: usize,
    pub settled_intents: u64,
    pub replay_guards_count: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BridgeQuoteRequest {
    pub source_chain: ChainId,
    pub dest_chain: ChainId,
    pub amount_atomic: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateBridgeIntentRequest {
    pub source_chain: ChainId,
    pub dest_chain: ChainId,
    pub source_address: String,
    pub dest_address: String,
    pub amount_atomic: String,
    pub nonce: u64,
    pub expiry_secs: u64,
    #[serde(default)]
    pub user_pubkey_hex: Option<String>,
    #[serde(default)]
    pub user_signature_hex: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct AttestBridgeIntentRequest {
    pub intent_id: String,
    pub source_tx_hash: String,
    pub confirmations: u64,
    #[serde(default)]
    pub finality_tag: Option<String>,
    /// Optional explicit verified deposit amount; defaults to intent's `source_amount_atomic`.
    /// If less than expected net outflow requirement, trips the Accounting Invariant Circuit Breaker!
    #[serde(default)]
    pub verified_inflow_atomic: Option<String>,
    /// Optional explicit payout override (in source-equivalent atomic units) to enforce invariant check.
    #[serde(default)]
    pub requested_outflow_source_eq_atomic: Option<String>,
    pub attestations: Vec<Ed25519Attestation>,
}

struct OutflowEntry {
    timestamp_ms: u64,
    amount_atomic: u128,
}

struct BridgeState {
    next_seq: u64,
    intents: HashMap<String, BridgeIntent>,
    intent_fifo: VecDeque<String>,
    replay_keys: HashSet<String>,
    claimed_tx_hashes: HashSet<String>,
    hourly_outflow_window: VecDeque<OutflowEntry>,
    total_inflow_source_atomic: u128,
    total_outflow_source_eq_atomic: u128,
    settled_intents: u64,
    paused: bool,
    pause_reason: Option<String>,
}

pub struct BridgeHub {
    config: BridgeConfig,
    routes: Vec<BridgeRoute>,
    trusted_validators: Vec<(String, VerifyingKey)>,
    state: RwLock<BridgeState>,
    ws_hub: Arc<WsPushHub>,
}

impl BridgeHub {
    pub fn new(config: BridgeConfig, ws_hub: Arc<WsPushHub>) -> Self {
        let routes = build_default_routes(config.default_fee_bps, config.gas_abstraction_fee_bps);
        let mut trusted_validators = Vec::new();
        for pk_hex in &config.validator_pubkeys_hex {
            if let Ok(vk) = parse_verifying_key_hex(pk_hex) {
                trusted_validators.push((pk_hex.trim().to_ascii_lowercase(), vk));
            }
        }
        Self {
            config,
            routes,
            trusted_validators,
            state: RwLock::new(BridgeState {
                next_seq: 1,
                intents: HashMap::new(),
                intent_fifo: VecDeque::new(),
                replay_keys: HashSet::new(),
                claimed_tx_hashes: HashSet::new(),
                hourly_outflow_window: VecDeque::new(),
                total_inflow_source_atomic: 0,
                total_outflow_source_eq_atomic: 0,
                settled_intents: 0,
                paused: false,
                pause_reason: None,
            }),
            ws_hub,
        }
    }

    pub fn routes(&self) -> &[BridgeRoute] {
        &self.routes
    }

    pub fn find_route(&self, source: ChainId, dest: ChainId) -> Option<&BridgeRoute> {
        self.routes
            .iter()
            .find(|r| r.source_chain == source && r.dest_chain == dest)
    }

    pub fn quote(
        &self,
        source_chain: ChainId,
        dest_chain: ChainId,
        amount_atomic: u128,
    ) -> Result<BridgeQuote, String> {
        if source_chain == dest_chain {
            return Err("Source and destination chains must differ".to_string());
        }
        let route = self.find_route(source_chain, dest_chain).ok_or_else(|| {
            format!(
                "No active bridge route from {} to {}",
                source_chain, dest_chain
            )
        })?;

        if amount_atomic < route.min_amount_atomic {
            return Err(format!(
                "Amount {} below minimum {} atomic units for route {}",
                amount_atomic, route.min_amount_atomic, route.route_id
            ));
        }
        if amount_atomic > route.max_amount_atomic {
            return Err(format!(
                "Amount {} exceeds maximum {} atomic units for route {}",
                amount_atomic, route.max_amount_atomic, route.route_id
            ));
        }

        let bridge_fee = (amount_atomic
            .checked_mul(route.fee_bps as u128)
            .ok_or_else(|| "Bridge fee overflow".to_string())?
            / BPS_DENOMINATOR)
            .max(1);
        let gas_fee = (amount_atomic
            .checked_mul(route.gas_abstraction_fee_bps as u128)
            .ok_or_else(|| "Gas abstraction fee overflow".to_string())?
            / BPS_DENOMINATOR)
            .max(1);
        let total_fee = bridge_fee
            .checked_add(gas_fee)
            .ok_or_else(|| "Total fee overflow".to_string())?;
        let net_source = amount_atomic
            .checked_sub(total_fee)
            .ok_or_else(|| "Amount too small to cover bridge + gas fees".to_string())?;

        let dest_amount = scale_decimals(
            net_source,
            source_chain.spec().decimals,
            dest_chain.spec().decimals,
        )?;

        Ok(BridgeQuote {
            route_id: route.route_id.clone(),
            source_chain,
            dest_chain,
            source_chain_id: route.source_chain_id,
            dest_chain_id: route.dest_chain_id,
            source_adapter: route.source_adapter,
            dest_adapter: route.dest_adapter,
            finality_policy: route.finality_policy,
            source_amount_atomic: amount_atomic.to_string(),
            bridge_fee_atomic: bridge_fee.to_string(),
            gas_abstraction_fee_atomic: gas_fee.to_string(),
            total_fee_atomic: total_fee.to_string(),
            atomic_unit: "eqi",
            fee_eqi: total_fee.to_string(),
            net_source_atomic: net_source.to_string(),
            dest_amount_atomic: dest_amount.to_string(),
            required_source_confirmations: route.required_source_confirmations,
            eta_secs: route.eta_secs,
        })
    }

    pub async fn create_intent(
        &self,
        req: CreateBridgeIntentRequest,
    ) -> Result<BridgeIntent, String> {
        let now_ms = GatewaySecurityGuard::now_ms();
        let now_secs = now_ms / 1_000;

        if req.expiry_secs <= now_secs {
            return Err(format!(
                "Intent expired: expiry_secs ({}) <= current time ({})",
                req.expiry_secs, now_secs
            ));
        }

        let amount_atomic: u128 = req
            .amount_atomic
            .trim()
            .parse()
            .map_err(|_| "Invalid amount_atomic integer".to_string())?;

        if !validate_address(req.source_chain, &req.source_address) {
            return Err(format!(
                "Invalid {} source address '{}'",
                req.source_chain, req.source_address
            ));
        }
        if !validate_address(req.dest_chain, &req.dest_address) {
            return Err(format!(
                "Invalid {} destination address '{}'",
                req.dest_chain, req.dest_address
            ));
        }

        let quote = self.quote(req.source_chain, req.dest_chain, amount_atomic)?;
        let src_profile = chain_bridge_profile(req.source_chain);
        let dst_profile = chain_bridge_profile(req.dest_chain);

        let user_sig_verified = match (&req.user_pubkey_hex, &req.user_signature_hex) {
            (Some(pk), Some(sig)) => {
                verify_intent_user_signature(
                    pk,
                    sig,
                    src_profile.chain_numeric_id,
                    dst_profile.chain_numeric_id,
                    req.nonce,
                    req.expiry_secs,
                    req.source_address.trim(),
                    req.dest_address.trim(),
                    amount_atomic,
                )?;
                true
            }
            _ if self.config.require_user_signature => {
                return Err("User Ed25519 signature is required for bridge intents".to_string());
            }
            _ => false,
        };

        let replay_key = format!(
            "{}:{}:{}:{}",
            src_profile.chain_numeric_id,
            dst_profile.chain_numeric_id,
            req.source_address.trim().to_ascii_lowercase(),
            req.nonce
        );

        let intent = {
            let mut st = self.state.write().await;
            if st.paused {
                return Err(format!(
                    "BRIDGE_PAUSED: {}",
                    st.pause_reason
                        .as_deref()
                        .unwrap_or("Circuit breaker active")
                ));
            }
            if st.replay_keys.contains(&replay_key) {
                return Err(format!(
                    "Replay protection triggered: (source_chain_id={}, dest_chain_id={}, nonce={}) already used",
                    src_profile.chain_numeric_id, dst_profile.chain_numeric_id, req.nonce
                ));
            }
            st.replay_keys.insert(replay_key);

            let seq = st.next_seq;
            st.next_seq = st.next_seq.saturating_add(1);
            let commitment_digest = compute_intent_commitment(
                src_profile.chain_numeric_id,
                dst_profile.chain_numeric_id,
                req.nonce,
                req.expiry_secs,
                req.source_address.trim(),
                req.dest_address.trim(),
                amount_atomic,
            );
            let intent_id = format!("EQX-INT-{:06}-{}", seq, &commitment_digest[..8]);

            if st.intents.len() >= self.config.max_tracked_intents.max(16) {
                if let Some(oldest_id) = st.intent_fifo.pop_front() {
                    st.intents.remove(&oldest_id);
                }
            }

            let high_value_threshold =
                10u128.pow(req.source_chain.spec().decimals as u32).saturating_mul(1_000);
            let required_confs = if amount_atomic >= high_value_threshold {
                src_profile.high_value_confirmations
            } else {
                src_profile.min_confirmations
            };

            let intent = BridgeIntent {
                intent_id: intent_id.clone(),
                route_id: quote.route_id,
                source_chain: req.source_chain,
                dest_chain: req.dest_chain,
                source_chain_id: src_profile.chain_numeric_id,
                dest_chain_id: dst_profile.chain_numeric_id,
                nonce: req.nonce,
                expiry_secs: req.expiry_secs,
                source_address: req.source_address.trim().to_string(),
                dest_address: req.dest_address.trim().to_string(),
                source_amount_atomic: amount_atomic,
                bridge_fee_atomic: quote.bridge_fee_atomic.parse().unwrap_or(0),
                gas_abstraction_fee_atomic: quote
                    .gas_abstraction_fee_atomic
                    .parse()
                    .unwrap_or(0),
                dest_amount_atomic: quote.dest_amount_atomic.parse().unwrap_or(0),
                commitment_digest,
                user_pubkey_hex: req.user_pubkey_hex,
                user_signature_verified: user_sig_verified,
                status: BridgeIntentStatus::Registered,
                source_tx_hash: None,
                observed_confirmations: 0,
                required_confirmations: required_confs,
                finality_tag: None,
                attested_validators: Vec::new(),
                release_proof_hash: None,
                created_at_ms: now_ms,
                updated_at_ms: now_ms,
            };

            st.intents.insert(intent_id.clone(), intent.clone());
            st.intent_fifo.push_back(intent_id);
            intent
        };

        self.emit_intent_event(&intent);
        Ok(intent)
    }

    pub async fn attest_and_settle(
        &self,
        req: AttestBridgeIntentRequest,
    ) -> Result<BridgeIntent, String> {
        let now_ms = GatewaySecurityGuard::now_ms();
        let now_secs = now_ms / 1_000;
        let tx_clean = req.source_tx_hash.trim().to_string();

        let (intent_snapshot, maybe_pause_alert) = {
            let mut st = self.state.write().await;
            if st.paused {
                return Err(format!(
                    "BRIDGE_PAUSED: {}",
                    st.pause_reason
                        .as_deref()
                        .unwrap_or("Circuit breaker active")
                ));
            }

            let (
                source_chain,
                commitment_digest,
                required_confs,
                expiry_secs,
                status,
                source_amount_atomic,
                bridge_fee,
                gas_fee,
            ) = {
                let existing = st
                    .intents
                    .get(&req.intent_id)
                    .ok_or_else(|| format!("Bridge intent '{}' not found", req.intent_id))?;
                (
                    existing.source_chain,
                    existing.commitment_digest.clone(),
                    existing.required_confirmations,
                    existing.expiry_secs,
                    existing.status,
                    existing.source_amount_atomic,
                    existing.bridge_fee_atomic,
                    existing.gas_abstraction_fee_atomic,
                )
            };

            if status == BridgeIntentStatus::Settled {
                return Err(format!("Intent '{}' already settled", req.intent_id));
            }
            if now_secs > expiry_secs {
                if let Some(i) = st.intents.get_mut(&req.intent_id) {
                    i.status = BridgeIntentStatus::Expired;
                    i.updated_at_ms = now_ms;
                }
                return Err(format!("Intent '{}' has expired", req.intent_id));
            }
            if !validate_tx_hash(source_chain, &tx_clean) {
                return Err(format!(
                    "Invalid {} source tx hash '{}'",
                    source_chain, tx_clean
                ));
            }

            let tx_nullifier = format!("{}:{}", source_chain.as_str(), tx_clean.to_ascii_lowercase());
            if st.claimed_tx_hashes.contains(&tx_nullifier) {
                return Err(format!(
                    "Replay rejected: tx_hash '{}' already claimed",
                    tx_nullifier
                ));
            }

            // Enforce chain-specific strict finality policy: never allow unsigned finality_tag
            // alone to bypass required source confirmations.
            let profile = chain_bridge_profile(source_chain);
            let finality_ok = if profile.requires_finalized_commitment {
                let tag_ok = match req.finality_tag.as_deref() {
                    Some(t) => t.eq_ignore_ascii_case("finalized"),
                    None => true,
                };
                tag_ok && req.confirmations >= required_confs
            } else {
                req.confirmations >= required_confs
            };

            if !finality_ok {
                let i = st
                    .intents
                    .get_mut(&req.intent_id)
                    .ok_or_else(|| "Bridge intent not found during pending update".to_string())?;
                i.source_tx_hash = Some(tx_clean);
                i.observed_confirmations = req.confirmations;
                i.finality_tag = req.finality_tag.clone();
                i.status = BridgeIntentStatus::SourcePending;
                i.updated_at_ms = now_ms;
                (i.clone(), None)
            } else {
                // Verify m-of-n Ed25519 Quorum Attestations
                let verified_pks = self.verify_ed25519_quorum(
                    &req.intent_id,
                    &commitment_digest,
                    &tx_clean,
                    req.confirmations,
                    &req.attestations,
                )?;

                // Determine actual inflow & requested outflow for Accounting Invariant Check
                let verified_inflow = match &req.verified_inflow_atomic {
                    Some(s) => s
                        .trim()
                        .parse::<u128>()
                        .map_err(|_| "Invalid verified_inflow_atomic".to_string())?,
                    None => source_amount_atomic,
                };
                let net_expected_outflow = source_amount_atomic
                    .saturating_sub(bridge_fee.saturating_add(gas_fee));
                let requested_outflow = match &req.requested_outflow_source_eq_atomic {
                    Some(s) => s
                        .trim()
                        .parse::<u128>()
                        .map_err(|_| "Invalid requested_outflow_source_eq_atomic".to_string())?,
                    None => net_expected_outflow,
                };

                // Accounting Invariant Check: total_outflow must NEVER exceed total_inflow!
                let projected_inflow = st.total_inflow_source_atomic.saturating_add(verified_inflow);
                let projected_outflow = st
                    .total_outflow_source_eq_atomic
                    .saturating_add(requested_outflow);

                if requested_outflow > verified_inflow || projected_outflow > projected_inflow {
                    let reason = format!(
                        "Accounting invariant violated: outflow {} > inflow {} (projected_out={} > projected_in={})",
                        requested_outflow, verified_inflow, projected_outflow, projected_inflow
                    );
                    st.paused = true;
                    st.pause_reason = Some(reason.clone());
                    if let Some(i) = st.intents.get_mut(&req.intent_id) {
                        i.status = BridgeIntentStatus::Rejected;
                        i.updated_at_ms = now_ms;
                    }
                    self.ws_hub.publish(
                        WsTopic::QuorumAlerts,
                        json!({
                            "event": "bridge_circuit_breaker_paused",
                            "reason": reason,
                            "intent_id": req.intent_id
                        }),
                    );
                    return Err(format!("BRIDGE_CIRCUIT_BREAKER_PAUSED: {reason}"));
                }

                // Hourly Outflow Rate Limiter Check
                while let Some(front) = st.hourly_outflow_window.front() {
                    if now_ms.saturating_sub(front.timestamp_ms) > ONE_HOUR_MS {
                        st.hourly_outflow_window.pop_front();
                    } else {
                        break;
                    }
                }
                let used_hour: u128 = st
                    .hourly_outflow_window
                    .iter()
                    .map(|e| e.amount_atomic)
                    .sum();
                if used_hour.saturating_add(requested_outflow)
                    > self.config.hourly_outflow_limit_atomic
                {
                    let reason = format!(
                        "Hourly outflow limit exceeded: used {} + requested {} > limit {}",
                        used_hour, requested_outflow, self.config.hourly_outflow_limit_atomic
                    );
                    st.paused = true;
                    st.pause_reason = Some(reason.clone());
                    if let Some(i) = st.intents.get_mut(&req.intent_id) {
                        i.status = BridgeIntentStatus::Rejected;
                        i.updated_at_ms = now_ms;
                    }
                    self.ws_hub.publish(
                        WsTopic::QuorumAlerts,
                        json!({
                            "event": "bridge_circuit_breaker_paused",
                            "reason": reason,
                            "intent_id": req.intent_id
                        }),
                    );
                    return Err(format!("BRIDGE_CIRCUIT_BREAKER_PAUSED: {reason}"));
                }

                let release_proof = compute_release_proof(
                    &req.intent_id,
                    &commitment_digest,
                    &tx_clean,
                    &verified_pks,
                );

                st.claimed_tx_hashes.insert(tx_nullifier);
                st.total_inflow_source_atomic = projected_inflow;
                st.total_outflow_source_eq_atomic = projected_outflow;
                st.hourly_outflow_window.push_back(OutflowEntry {
                    timestamp_ms: now_ms,
                    amount_atomic: requested_outflow,
                });
                st.settled_intents = st.settled_intents.saturating_add(1);

                let i = st
                    .intents
                    .get_mut(&req.intent_id)
                    .ok_or_else(|| "Bridge intent not found during settlement".to_string())?;
                i.source_tx_hash = Some(tx_clean);
                i.observed_confirmations = req.confirmations;
                i.finality_tag = req.finality_tag.clone();
                i.attested_validators = verified_pks;
                i.release_proof_hash = Some(release_proof);
                i.status = BridgeIntentStatus::Settled;
                i.updated_at_ms = now_ms;
                (i.clone(), None::<String>)
            }
        };

        let _ = maybe_pause_alert;
        self.emit_intent_event(&intent_snapshot);
        Ok(intent_snapshot)
    }

    fn verify_ed25519_quorum(
        &self,
        intent_id: &str,
        commitment_digest: &str,
        tx_hash: &str,
        confirmations: u64,
        attestations: &[Ed25519Attestation],
    ) -> Result<Vec<String>, String> {
        if self.trusted_validators.is_empty() {
            return Err("No Ed25519 validator public keys configured".to_string());
        }

        let msg = attestation_signing_bytes(intent_id, commitment_digest, tx_hash, confirmations);
        let mut seen_pks = HashSet::new();
        let mut verified = Vec::new();

        for att in attestations {
            let pk_clean = att.validator_pubkey_hex.trim().to_ascii_lowercase();
            if !seen_pks.insert(pk_clean.clone()) {
                continue;
            }
            let Some((_, vk)) = self
                .trusted_validators
                .iter()
                .find(|(trusted_hex, _)| trusted_hex == &pk_clean)
            else {
                continue;
            };
            let Ok(sig) = parse_signature_hex(&att.signature_hex) else {
                continue;
            };
            if vk.verify_strict(&msg, &sig).is_ok() {
                verified.push(pk_clean);
            }
        }

        let required = self
            .config
            .required_validator_quorum
            .max(1)
            .min(self.trusted_validators.len());
        if verified.len() < required {
            return Err(format!(
                "Ed25519 validator quorum not met: verified {}/{} required attestations",
                verified.len(),
                required
            ));
        }
        verified.sort();
        Ok(verified)
    }

    pub async fn get_intent(&self, intent_id: &str) -> Option<BridgeIntent> {
        let st = self.state.read().await;
        st.intents.get(intent_id).cloned()
    }

    pub async fn list_intents(&self, limit: usize) -> Vec<BridgeIntent> {
        let st = self.state.read().await;
        st.intent_fifo
            .iter()
            .rev()
            .take(limit.min(200))
            .filter_map(|id| st.intents.get(id).cloned())
            .collect()
    }

    pub async fn security_status(&self) -> BridgeSecurityStatus {
        let now_ms = GatewaySecurityGuard::now_ms();
        let st = self.state.read().await;
        let active_intents = st
            .intents
            .values()
            .filter(|i| {
                matches!(
                    i.status,
                    BridgeIntentStatus::Registered
                        | BridgeIntentStatus::SourcePending
                        | BridgeIntentStatus::FinalityConfirmed
                )
            })
            .count();
        let hourly_used: u128 = st
            .hourly_outflow_window
            .iter()
            .filter(|e| now_ms.saturating_sub(e.timestamp_ms) <= ONE_HOUR_MS)
            .map(|e| e.amount_atomic)
            .sum();

        BridgeSecurityStatus {
            paused: st.paused,
            pause_reason: st.pause_reason.clone(),
            required_validator_quorum: self.config.required_validator_quorum,
            total_validators: self.trusted_validators.len(),
            total_inflow_source_atomic: st.total_inflow_source_atomic.to_string(),
            total_outflow_source_eq_atomic: st.total_outflow_source_eq_atomic.to_string(),
            hourly_outflow_used_atomic: hourly_used.to_string(),
            hourly_outflow_limit_atomic: self.config.hourly_outflow_limit_atomic.to_string(),
            total_intents: st.intents.len(),
            active_intents,
            settled_intents: st.settled_intents,
            replay_guards_count: st.replay_keys.len(),
        }
    }

    fn emit_intent_event(&self, intent: &BridgeIntent) {
        let payload = json!({
            "intent_id": intent.intent_id,
            "route_id": intent.route_id,
            "source_chain": intent.source_chain,
            "dest_chain": intent.dest_chain,
            "status": intent.status,
            "observed_confirmations": intent.observed_confirmations,
            "required_confirmations": intent.required_confirmations,
            "source_tx_hash": intent.source_tx_hash,
            "release_proof_hash": intent.release_proof_hash,
            "updated_at_ms": intent.updated_at_ms
        });
        self.ws_hub.publish(WsTopic::BridgeEvents, payload.clone());
        self.ws_hub
            .publish(WsTopic::BridgeOrder(intent.intent_id.clone()), payload);
    }
}

pub fn sign_intent_ed25519(
    signing_key: &SigningKey,
    source_chain_id: u64,
    dest_chain_id: u64,
    nonce: u64,
    expiry_secs: u64,
    source_addr: &str,
    dest_addr: &str,
    amount_atomic: u128,
) -> String {
    let msg = user_intent_signing_bytes(
        source_chain_id,
        dest_chain_id,
        nonce,
        expiry_secs,
        source_addr,
        dest_addr,
        amount_atomic,
    );
    hex::encode(signing_key.sign(&msg).to_bytes())
}

pub fn sign_attestation_ed25519(
    signing_key: &SigningKey,
    intent_id: &str,
    commitment_digest: &str,
    tx_hash: &str,
    confirmations: u64,
) -> String {
    let msg = attestation_signing_bytes(intent_id, commitment_digest, tx_hash, confirmations);
    hex::encode(signing_key.sign(&msg).to_bytes())
}

fn verify_intent_user_signature(
    pubkey_hex: &str,
    signature_hex: &str,
    source_chain_id: u64,
    dest_chain_id: u64,
    nonce: u64,
    expiry_secs: u64,
    source_addr: &str,
    dest_addr: &str,
    amount_atomic: u128,
) -> Result<(), String> {
    let vk = parse_verifying_key_hex(pubkey_hex)?;
    let sig = parse_signature_hex(signature_hex)?;
    let msg = user_intent_signing_bytes(
        source_chain_id,
        dest_chain_id,
        nonce,
        expiry_secs,
        source_addr,
        dest_addr,
        amount_atomic,
    );
    vk.verify_strict(&msg, &sig)
        .map_err(|_| "Invalid user Ed25519 intent signature".to_string())
}

fn parse_verifying_key_hex(raw: &str) -> Result<VerifyingKey, String> {
    let clean = raw.trim().strip_prefix("0x").unwrap_or(raw.trim());
    let bytes = hex::decode(clean).map_err(|_| "Invalid Ed25519 pubkey hex".to_string())?;
    let arr: [u8; 32] = bytes
        .try_into()
        .map_err(|_| "Ed25519 pubkey must be 32 bytes".to_string())?;
    VerifyingKey::from_bytes(&arr).map_err(|_| "Malformed Ed25519 pubkey".to_string())
}

fn parse_signature_hex(raw: &str) -> Result<Signature, String> {
    let clean = raw.trim().strip_prefix("0x").unwrap_or(raw.trim());
    let bytes = hex::decode(clean).map_err(|_| "Invalid Ed25519 signature hex".to_string())?;
    let arr: [u8; 64] = bytes
        .try_into()
        .map_err(|_| "Ed25519 signature must be 64 bytes".to_string())?;
    Ok(Signature::from_bytes(&arr))
}

fn push_lp_str(h: &mut Sha256, s: &str) {
    let bytes = s.as_bytes();
    h.update(&(bytes.len() as u32).to_be_bytes());
    h.update(bytes);
}

fn user_intent_signing_bytes(
    source_chain_id: u64,
    dest_chain_id: u64,
    nonce: u64,
    expiry_secs: u64,
    source_addr: &str,
    dest_addr: &str,
    amount_atomic: u128,
) -> Vec<u8> {
    let mut h = Sha256::new();
    h.update(DOMAIN_BRIDGE_INTENT_V1);
    h.update(&source_chain_id.to_be_bytes());
    h.update(&dest_chain_id.to_be_bytes());
    h.update(&nonce.to_be_bytes());
    h.update(&expiry_secs.to_be_bytes());
    push_lp_str(&mut h, source_addr);
    push_lp_str(&mut h, dest_addr);
    h.update(&amount_atomic.to_be_bytes());
    h.finalize().to_vec()
}

fn attestation_signing_bytes(
    intent_id: &str,
    commitment_digest: &str,
    tx_hash: &str,
    confirmations: u64,
) -> Vec<u8> {
    let mut h = Sha256::new();
    h.update(DOMAIN_BRIDGE_ATTEST_V1);
    push_lp_str(&mut h, intent_id);
    push_lp_str(&mut h, commitment_digest);
    push_lp_str(&mut h, tx_hash);
    h.update(&confirmations.to_be_bytes());
    h.finalize().to_vec()
}

fn compute_intent_commitment(
    source_chain_id: u64,
    dest_chain_id: u64,
    nonce: u64,
    expiry_secs: u64,
    source_addr: &str,
    dest_addr: &str,
    amount_atomic: u128,
) -> String {
    let digest = user_intent_signing_bytes(
        source_chain_id,
        dest_chain_id,
        nonce,
        expiry_secs,
        source_addr,
        dest_addr,
        amount_atomic,
    );
    hex::encode(digest)
}

fn compute_release_proof(
    intent_id: &str,
    commitment_digest: &str,
    tx_hash: &str,
    validators: &[String],
) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"EQX_BRIDGE_RELEASE_V1");
    hasher.update(intent_id.as_bytes());
    hasher.update(commitment_digest.as_bytes());
    hasher.update(tx_hash.as_bytes());
    for pk in validators {
        hasher.update(pk.as_bytes());
    }
    format!("0x{}", hasher.finalize().to_hex())
}

fn scale_decimals(amount: u128, from_dec: u8, to_dec: u8) -> Result<u128, String> {
    if from_dec == to_dec {
        return Ok(amount);
    }
    if to_dec > from_dec {
        let factor = 10u128
            .checked_pow((to_dec - from_dec) as u32)
            .ok_or_else(|| "Decimal scale overflow".to_string())?;
        amount
            .checked_mul(factor)
            .ok_or_else(|| "Scaled destination amount overflow".to_string())
    } else {
        let factor = 10u128
            .checked_pow((from_dec - to_dec) as u32)
            .ok_or_else(|| "Decimal scale overflow".to_string())?;
        Ok(amount / factor)
    }
}

fn build_default_routes(default_fee_bps: u64, gas_abstraction_fee_bps: u64) -> Vec<BridgeRoute> {
    let pairs = [
        (ChainId::Equinox, ChainId::Ethereum, 600),
        (ChainId::Ethereum, ChainId::Equinox, 900),
        (ChainId::Equinox, ChainId::Bitcoin, 1_800),
        (ChainId::Bitcoin, ChainId::Equinox, 1_800),
        (ChainId::Equinox, ChainId::Solana, 30),
        (ChainId::Solana, ChainId::Equinox, 30),
        (ChainId::Equinox, ChainId::Arbitrum, 25),
        (ChainId::Arbitrum, ChainId::Equinox, 25),
        (ChainId::Ethereum, ChainId::Arbitrum, 600),
        (ChainId::Arbitrum, ChainId::Ethereum, 45),
    ];

    pairs
        .into_iter()
        .map(|(src, dst, eta_secs)| {
            let src_prof = chain_bridge_profile(src);
            let dst_prof = chain_bridge_profile(dst);
            let src_spec = src.spec();
            let min_unit = 10u128.pow((src_spec.decimals as u32).saturating_sub(3));
            let max_unit = 10u128.pow(src_spec.decimals as u32).saturating_mul(100_000);
            BridgeRoute {
                route_id: format!("{}-to-{}", src.as_str(), dst.as_str()),
                source_chain: src,
                dest_chain: dst,
                source_chain_id: src_prof.chain_numeric_id,
                dest_chain_id: dst_prof.chain_numeric_id,
                source_adapter: src_prof.adapter_profile,
                dest_adapter: dst_prof.adapter_profile,
                finality_policy: src_prof.finality_policy,
                fee_bps: default_fee_bps,
                gas_abstraction_fee_bps,
                min_amount_atomic: min_unit,
                max_amount_atomic: max_unit,
                required_source_confirmations: src_prof.min_confirmations,
                eta_secs,
                vault_address: src_prof.vault_address,
            }
        })
        .collect()
}
