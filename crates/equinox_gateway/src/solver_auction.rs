#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;

use crate::aggregator::{mul_div_u256, SmartOrderRouter, SwapQuoteResponse, BPS_DENOMINATOR};
use crate::ws_engine::{WsPushHub, WsTopic};

pub const DOMAIN_GASLESS_SWAP_INTENT_V1: &[u8] = b"EQX_GASLESS_SWAP_INTENT_V1";
pub const MAX_TRACKED_SWAP_INTENTS: usize = 10_000;

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SwapIntentStatus {
    Open,
    Claimed,
    Filled,
    FallbackExecuted,
    Expired,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BondedSolver {
    pub solver_id: String,
    pub bond_atomic: u128,
    pub active: bool,
    pub filled_count: u64,
    pub slash_count: u64,
    pub total_slashed_atomic: u128,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SolverBid {
    pub solver_id: String,
    pub bid_amount_out_atomic: u128,
    pub submitted_at_secs: u64,
    pub disqualified: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IntentSettlementRecord {
    pub winner_solver_id: String,
    pub settled_amount_out_atomic: String,
    pub required_auction_price_atomic: String,
    pub settled_at_secs: u64,
    pub settlement_digest: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GaslessSwapIntent {
    pub intent_id: String,
    pub chain_id: u64,
    pub trader: String,
    pub input_asset: String,
    pub output_asset: String,
    pub amount_in_atomic: u128,
    pub start_amount_out_atomic: u128,
    pub min_amount_out_atomic: u128,
    pub created_at_secs: u64,
    pub deadline_secs: u64,
    pub nonce: u64,
    pub user_pubkey_hex: Option<String>,
    pub signature_verified: bool,
    pub status: SwapIntentStatus,
    pub claimed_by_solver: Option<String>,
    pub claim_deadline_secs: Option<u64>,
    pub winner_solver_id: Option<String>,
    pub bids: Vec<SolverBid>,
    pub slashed_solvers: Vec<String>,
    pub settlement: Option<IntentSettlementRecord>,
    pub fallback_route: Option<SwapQuoteResponse>,
    pub created_at_ms: u64,
}

impl GaslessSwapIntent {
    /// Decays expected output linearly from `start_amount_out_atomic` down to
    /// `min_amount_out_atomic` as time advances from `created_at_secs` to `deadline_secs`.
    pub fn dutch_auction_price_at(&self, timestamp_secs: u64) -> u128 {
        if timestamp_secs <= self.created_at_secs {
            return self.start_amount_out_atomic;
        }
        if timestamp_secs >= self.deadline_secs {
            return self.min_amount_out_atomic;
        }
        let duration = self.deadline_secs.saturating_sub(self.created_at_secs);
        if duration == 0 {
            return self.min_amount_out_atomic;
        }
        let elapsed = timestamp_secs - self.created_at_secs;
        let span = self
            .start_amount_out_atomic
            .saturating_sub(self.min_amount_out_atomic);
        let decay = mul_div_u256(span, elapsed as u128, duration as u128).unwrap_or(span);
        self.start_amount_out_atomic
            .saturating_sub(decay)
            .max(self.min_amount_out_atomic)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct RegisterSwapIntentRequest {
    pub trader: String,
    pub input_asset: String,
    pub output_asset: String,
    #[serde(alias = "amount_in_atomic")]
    pub amount_in: String,
    #[serde(alias = "start_amount_out_atomic", alias = "start_output_atomic")]
    pub start_amount_out: String,
    #[serde(alias = "min_amount_out_atomic", alias = "floor_output_atomic")]
    pub min_amount_out: String,
    #[serde(alias = "deadline_secs")]
    pub deadline: u64,
    pub nonce: u64,
    pub chain_id: u64,
    #[serde(default)]
    pub user_pubkey_hex: Option<String>,
    #[serde(default)]
    pub user_signature_hex: Option<String>,
    #[serde(default)]
    pub created_at_secs: Option<u64>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SolveSwapIntentRequest {
    pub intent_id: String,
    pub solver_id: String,
    #[serde(default, alias = "bid_amount_out_atomic", alias = "quoted_output_atomic")]
    pub bid_amount_out: Option<String>,
    /// `"bid"`, `"claim"` (locks intent until `claim_deadline_secs`), or `"settle"` (default).
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub claim_deadline_secs: Option<u64>,
    #[serde(default)]
    pub eval_timestamp_secs: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct IntentViewResponse {
    pub intent: GaslessSwapIntent,
    pub current_dutch_auction_price_atomic: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct SolverMetricsSnapshot {
    pub active_solvers: usize,
    pub total_slash_count: u64,
    pub open_intents: usize,
    pub total_intents: usize,
}

pub fn swap_intent_signing_message(
    chain_id: u64,
    trader: &str,
    input_asset: &str,
    output_asset: &str,
    amount_in: u128,
    start_amount_out: u128,
    min_amount_out: u128,
    deadline: u64,
    nonce: u64,
) -> Vec<u8> {
    let mut msg = Vec::with_capacity(192);
    msg.extend_from_slice(DOMAIN_GASLESS_SWAP_INTENT_V1);
    msg.extend_from_slice(&chain_id.to_le_bytes());
    for field in [trader.trim(), input_asset.trim(), output_asset.trim()] {
        let bytes = field.as_bytes();
        msg.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        msg.extend_from_slice(bytes);
    }
    msg.extend_from_slice(&amount_in.to_le_bytes());
    msg.extend_from_slice(&start_amount_out.to_le_bytes());
    msg.extend_from_slice(&min_amount_out.to_le_bytes());
    msg.extend_from_slice(&deadline.to_le_bytes());
    msg.extend_from_slice(&nonce.to_le_bytes());
    msg
}

#[allow(clippy::too_many_arguments)]
pub fn sign_swap_intent_ed25519(
    signing_key: &SigningKey,
    chain_id: u64,
    trader: &str,
    input_asset: &str,
    output_asset: &str,
    amount_in: u128,
    start_amount_out: u128,
    min_amount_out: u128,
    deadline: u64,
    nonce: u64,
) -> (String, String) {
    let msg = swap_intent_signing_message(
        chain_id,
        trader,
        input_asset,
        output_asset,
        amount_in,
        start_amount_out,
        min_amount_out,
        deadline,
        nonce,
    );
    let sig = signing_key.sign(&msg);
    (
        hex::encode(signing_key.verifying_key().to_bytes()),
        hex::encode(sig.to_bytes()),
    )
}

fn verify_intent_ed25519(pubkey_hex: &str, sig_hex: &str, msg: &[u8]) -> Result<(), String> {
    let pk_bytes = hex::decode(pubkey_hex.trim())
        .map_err(|_| "Invalid user_pubkey_hex encoding".to_string())?;
    let pk_arr: [u8; 32] = pk_bytes
        .try_into()
        .map_err(|_| "user_pubkey_hex must be 32 bytes".to_string())?;
    let vk = VerifyingKey::from_bytes(&pk_arr)
        .map_err(|_| "Invalid Ed25519 user_pubkey_hex".to_string())?;

    let sig_bytes = hex::decode(sig_hex.trim())
        .map_err(|_| "Invalid user_signature_hex encoding".to_string())?;
    let sig_arr: [u8; 64] = sig_bytes
        .try_into()
        .map_err(|_| "user_signature_hex must be 64 bytes".to_string())?;
    let sig = Signature::from_bytes(&sig_arr);
    vk.verify_strict(msg, &sig)
        .map_err(|_| "Ed25519 swap intent signature verification failed".to_string())
}

struct AuctionState {
    solvers: BTreeMap<String, BondedSolver>,
    intents: BTreeMap<String, GaslessSwapIntent>,
    order: VecDeque<String>,
    used_nonces: HashSet<(u64, String, u64)>,
    seq: u64,
}

impl AuctionState {
    fn new() -> Self {
        Self {
            solvers: BTreeMap::new(),
            intents: BTreeMap::new(),
            order: VecDeque::new(),
            used_nonces: HashSet::new(),
            seq: 0,
        }
    }
}

pub struct DutchAuctionIntentEngine {
    router: Arc<SmartOrderRouter>,
    ws_hub: Arc<WsPushHub>,
    min_solver_bond_atomic: u128,
    slash_penalty_bps: u64,
    require_intent_signature: bool,
    state: RwLock<AuctionState>,
    total_slash_count: AtomicU64,
}

impl DutchAuctionIntentEngine {
    pub fn new(
        router: Arc<SmartOrderRouter>,
        ws_hub: Arc<WsPushHub>,
        min_solver_bond_atomic: u128,
        slash_penalty_bps: u64,
        require_intent_signature: bool,
    ) -> Self {
        Self {
            router,
            ws_hub,
            min_solver_bond_atomic,
            slash_penalty_bps: slash_penalty_bps.clamp(100, 10_000),
            require_intent_signature,
            state: RwLock::new(AuctionState::new()),
            total_slash_count: AtomicU64::new(0),
        }
    }

    pub async fn register_solver(
        &self,
        solver_id: &str,
        bond_atomic: u128,
    ) -> Result<BondedSolver, String> {
        let clean = solver_id.trim().to_string();
        if clean.is_empty() {
            return Err("solver_id cannot be empty".to_string());
        }
        if bond_atomic < self.min_solver_bond_atomic {
            return Err(format!(
                "Solver bond {} below minimum required {}",
                bond_atomic, self.min_solver_bond_atomic
            ));
        }
        let mut g = self.state.write().await;
        let entry = g
            .solvers
            .entry(clean.clone())
            .and_modify(|s| {
                s.bond_atomic = s.bond_atomic.saturating_add(bond_atomic);
                s.active = s.bond_atomic >= self.min_solver_bond_atomic;
            })
            .or_insert_with(|| BondedSolver {
                solver_id: clean,
                bond_atomic,
                active: true,
                filled_count: 0,
                slash_count: 0,
                total_slashed_atomic: 0,
            });
        Ok(entry.clone())
    }

    pub async fn get_solver(&self, solver_id: &str) -> Option<BondedSolver> {
        self.state.read().await.solvers.get(solver_id.trim()).cloned()
    }

    pub async fn register_intent(
        &self,
        req: RegisterSwapIntentRequest,
    ) -> Result<GaslessSwapIntent, String> {
        let trader = req.trader.trim().to_string();
        if trader.is_empty() {
            return Err("trader address cannot be empty".to_string());
        }
        let in_sym = req.input_asset.trim().to_ascii_uppercase();
        let out_sym = req.output_asset.trim().to_ascii_uppercase();
        if in_sym.is_empty() || out_sym.is_empty() || in_sym == out_sym {
            return Err("Invalid input_asset/output_asset pair".to_string());
        }

        let amount_in = req
            .amount_in
            .trim()
            .parse::<u128>()
            .map_err(|_| "Invalid amount_in integer".to_string())?;
        let start_out = req
            .start_amount_out
            .trim()
            .parse::<u128>()
            .map_err(|_| "Invalid start_amount_out integer".to_string())?;
        let min_out = req
            .min_amount_out
            .trim()
            .parse::<u128>()
            .map_err(|_| "Invalid min_amount_out integer".to_string())?;
        if amount_in == 0 || min_out == 0 || start_out < min_out {
            return Err(
                "Invalid Dutch auction amounts: require amount_in > 0 and start_amount_out >= min_amount_out > 0"
                    .to_string(),
            );
        }

        let created_at_secs = req.created_at_secs.unwrap_or_else(now_secs);
        if req.deadline <= created_at_secs {
            return Err("Intent deadline must be greater than creation time".to_string());
        }

        let mut sig_verified = false;
        match (&req.user_pubkey_hex, &req.user_signature_hex) {
            (Some(pk), Some(sig)) => {
                let msg = swap_intent_signing_message(
                    req.chain_id,
                    &trader,
                    &in_sym,
                    &out_sym,
                    amount_in,
                    start_out,
                    min_out,
                    req.deadline,
                    req.nonce,
                );
                verify_intent_ed25519(pk, sig, &msg)?;
                sig_verified = true;
            }
            (None, None) => {
                if self.require_intent_signature {
                    return Err("Missing required Ed25519 swap intent signature".to_string());
                }
            }
            _ => {
                return Err(
                    "Both user_pubkey_hex and user_signature_hex must be provided together"
                        .to_string(),
                );
            }
        }

        let mut g = self.state.write().await;
        let nonce_key = (req.chain_id, trader.clone(), req.nonce);
        if g.used_nonces.contains(&nonce_key) {
            return Err(format!(
                "Replay rejected: nonce {} already used by {} on chain {}",
                req.nonce, trader, req.chain_id
            ));
        }

        g.seq = g.seq.saturating_add(1);
        let seq = g.seq;
        let mut h = Sha256::new();
        h.update(DOMAIN_GASLESS_SWAP_INTENT_V1);
        h.update(req.chain_id.to_le_bytes());
        h.update(trader.as_bytes());
        h.update(req.nonce.to_le_bytes());
        h.update(seq.to_le_bytes());
        let intent_id = format!("swap_{}", &hex::encode(h.finalize())[..24]);

        if g.intents.len() >= MAX_TRACKED_SWAP_INTENTS {
            while let Some(oldest_id) = g.order.pop_front() {
                if let Some(old) = g.intents.get(&oldest_id) {
                    if !matches!(old.status, SwapIntentStatus::Open | SwapIntentStatus::Claimed) {
                        g.intents.remove(&oldest_id);
                        break;
                    }
                }
            }
        }

        g.used_nonces.insert(nonce_key);
        let intent = GaslessSwapIntent {
            intent_id: intent_id.clone(),
            chain_id: req.chain_id,
            trader,
            input_asset: in_sym,
            output_asset: out_sym,
            amount_in_atomic: amount_in,
            start_amount_out_atomic: start_out,
            min_amount_out_atomic: min_out,
            created_at_secs,
            deadline_secs: req.deadline,
            nonce: req.nonce,
            user_pubkey_hex: req.user_pubkey_hex,
            signature_verified: sig_verified,
            status: SwapIntentStatus::Open,
            claimed_by_solver: None,
            claim_deadline_secs: None,
            winner_solver_id: None,
            bids: Vec::new(),
            slashed_solvers: Vec::new(),
            settlement: None,
            fallback_route: None,
            created_at_ms: now_ms(),
        };
        g.intents.insert(intent_id.clone(), intent.clone());
        g.order.push_back(intent_id);
        drop(g);

        self.ws_hub.publish(
            WsTopic::BridgeEvents,
            json!({
                "event": "swap_intent_registered",
                "intent_id": intent.intent_id,
                "chain_id": intent.chain_id,
                "input_asset": intent.input_asset,
                "output_asset": intent.output_asset,
                "amount_in_atomic": intent.amount_in_atomic.to_string(),
                "start_amount_out_atomic": intent.start_amount_out_atomic.to_string(),
                "min_amount_out_atomic": intent.min_amount_out_atomic.to_string()
            }),
        );

        Ok(intent)
    }

    pub async fn solve_intent(
        &self,
        req: SolveSwapIntentRequest,
    ) -> Result<GaslessSwapIntent, String> {
        let eval_ts = req.eval_timestamp_secs.unwrap_or_else(now_secs);
        let _ = self.process_expired_claims(eval_ts).await;

        let solver_id = req.solver_id.trim().to_string();
        if solver_id.is_empty() {
            return Err("solver_id cannot be empty".to_string());
        }
        let action = req
            .action
            .as_deref()
            .unwrap_or("settle")
            .trim()
            .to_ascii_lowercase();

        let (intent_snapshot, solver_ok) = {
            let g = self.state.read().await;
            let solver = g
                .solvers
                .get(&solver_id)
                .ok_or_else(|| format!("Solver '{}' is not registered", solver_id))?;
            let valid_bond = solver.active && solver.bond_atomic >= self.min_solver_bond_atomic;
            let intent = g
                .intents
                .get(req.intent_id.trim())
                .ok_or_else(|| format!("Swap intent '{}' not found", req.intent_id))?
                .clone();
            (intent, valid_bond)
        };
        if !solver_ok {
            return Err(format!(
                "Solver '{}' is inactive or below minimum bond {}",
                solver_id, self.min_solver_bond_atomic
            ));
        }

        if matches!(
            intent_snapshot.status,
            SwapIntentStatus::Filled
                | SwapIntentStatus::FallbackExecuted
                | SwapIntentStatus::Expired
        ) {
            return Err(format!(
                "Swap intent '{}' is already finalized ({:?})",
                intent_snapshot.intent_id, intent_snapshot.status
            ));
        }
        if eval_ts > intent_snapshot.deadline_secs {
            return Err(format!(
                "Swap intent '{}' deadline {} passed at {}",
                intent_snapshot.intent_id, intent_snapshot.deadline_secs, eval_ts
            ));
        }

        if intent_snapshot.status == SwapIntentStatus::Claimed
            && intent_snapshot.claimed_by_solver.as_deref() != Some(solver_id.as_str())
        {
            return Err(format!(
                "Swap intent '{}' is currently locked by solver {:?}",
                intent_snapshot.intent_id, intent_snapshot.claimed_by_solver
            ));
        }

        let bid_amount = match req.bid_amount_out {
            Some(ref s) => s
                .trim()
                .parse::<u128>()
                .map_err(|_| "Invalid bid_amount_out integer".to_string())?,
            None => {
                let q = self
                    .router
                    .quote_swap(
                        &intent_snapshot.input_asset,
                        &intent_snapshot.output_asset,
                        intent_snapshot.amount_in_atomic,
                        None,
                    )
                    .await?;
                q.net_amount_out
                    .parse::<u128>()
                    .map_err(|_| "Invalid router net_amount_out".to_string())?
            }
        };

        let required_price = intent_snapshot.dutch_auction_price_at(eval_ts);
        if bid_amount < required_price {
            return Err(format!(
                "Solver bid {} is below Dutch-auction required price {} at {}",
                bid_amount, required_price, eval_ts
            ));
        }

        let result_intent = {
            let mut g = self.state.write().await;
            let active_solvers: HashSet<String> = g
                .solvers
                .values()
                .filter(|s| s.active && s.bond_atomic >= self.min_solver_bond_atomic)
                .map(|s| s.solver_id.clone())
                .collect();

            let intent = g
                .intents
                .get_mut(&intent_snapshot.intent_id)
                .ok_or_else(|| "Intent missing during solve".to_string())?;

            // Re-validate state under the exclusive write lock to close TOCTOU races across .await
            if !active_solvers.contains(&solver_id) {
                return Err(format!(
                    "Solver '{}' is inactive or below minimum bond",
                    solver_id
                ));
            }
            if matches!(
                intent.status,
                SwapIntentStatus::Filled
                    | SwapIntentStatus::FallbackExecuted
                    | SwapIntentStatus::Expired
            ) {
                return Err(format!(
                    "Swap intent '{}' is already finalized ({:?})",
                    intent.intent_id, intent.status
                ));
            }
            if eval_ts > intent.deadline_secs {
                return Err(format!(
                    "Swap intent '{}' deadline {} passed at {}",
                    intent.intent_id, intent.deadline_secs, eval_ts
                ));
            }
            if intent.status == SwapIntentStatus::Claimed
                && intent.claimed_by_solver.as_deref() != Some(solver_id.as_str())
            {
                return Err(format!(
                    "Swap intent '{}' is currently locked by solver {:?}",
                    intent.intent_id, intent.claimed_by_solver
                ));
            }

            if let Some(existing) = intent
                .bids
                .iter_mut()
                .find(|b| b.solver_id == solver_id && !b.disqualified)
            {
                if bid_amount > existing.bid_amount_out_atomic {
                    existing.bid_amount_out_atomic = bid_amount;
                    existing.submitted_at_secs = eval_ts;
                }
            } else {
                intent.bids.push(SolverBid {
                    solver_id: solver_id.clone(),
                    bid_amount_out_atomic: bid_amount,
                    submitted_at_secs: eval_ts,
                    disqualified: false,
                });
            }

            // Pick highest valid active solver bid!
            let best_bid = intent
                .bids
                .iter()
                .filter(|b| !b.disqualified && active_solvers.contains(&b.solver_id))
                .max_by(|a, b| a.bid_amount_out_atomic.cmp(&b.bid_amount_out_atomic))
                .cloned()
                .ok_or_else(|| "No valid active solver bid found".to_string())?;

            match action.as_str() {
                "bid" => {
                    intent.winner_solver_id = Some(best_bid.solver_id.clone());
                }
                "claim" | "lock" => {
                    let claim_dl = req
                        .claim_deadline_secs
                        .unwrap_or(intent.deadline_secs)
                        .min(intent.deadline_secs);
                    intent.status = SwapIntentStatus::Claimed;
                    intent.claimed_by_solver = Some(best_bid.solver_id.clone());
                    intent.claim_deadline_secs = Some(claim_dl);
                    intent.winner_solver_id = Some(best_bid.solver_id.clone());
                }
                "settle" => {
                    let winner_id = best_bid.solver_id.clone();
                    let winner_out = best_bid.bid_amount_out_atomic;
                    if winner_out < required_price {
                        return Err(format!(
                            "Winning bid {} below required auction price {}",
                            winner_out, required_price
                        ));
                    }
                    let mut h = Sha256::new();
                    h.update(intent.intent_id.as_bytes());
                    h.update(winner_id.as_bytes());
                    h.update(winner_out.to_le_bytes());
                    h.update(eval_ts.to_le_bytes());
                    let digest = format!("0x{}", hex::encode(h.finalize()));

                    intent.status = SwapIntentStatus::Filled;
                    intent.winner_solver_id = Some(winner_id.clone());
                    intent.claimed_by_solver = Some(winner_id.clone());
                    intent.settlement = Some(IntentSettlementRecord {
                        winner_solver_id: winner_id.clone(),
                        settled_amount_out_atomic: winner_out.to_string(),
                        required_auction_price_atomic: required_price.to_string(),
                        settled_at_secs: eval_ts,
                        settlement_digest: digest,
                    });
                    let intent_clone = intent.clone();
                    if let Some(winner_solver) = g.solvers.get_mut(&winner_id) {
                        winner_solver.filled_count = winner_solver.filled_count.saturating_add(1);
                    }
                    drop(g);
                    self.router
                        .record_routed_volume(
                            crate::aggregator::RouteMode::ExternalAggregator,
                            intent_clone.amount_in_atomic,
                        )
                        .await;
                    self.ws_hub.publish(
                        WsTopic::BridgeEvents,
                        json!({
                            "event": "swap_intent_filled",
                            "intent_id": intent_clone.intent_id,
                            "winner_solver_id": intent_clone.winner_solver_id,
                            "settled_amount_out_atomic": winner_out.to_string()
                        }),
                    );
                    return Ok(intent_clone);
                }
                other => {
                    return Err(format!(
                        "Unsupported solve action '{}': expected 'bid', 'claim', or 'settle'",
                        other
                    ));
                }
            }

            intent.clone()
        };

        Ok(result_intent)
    }

    /// Slashes any solver whose claimed intent missed `claim_deadline_secs` (or `deadline_secs`),
    /// then automatically falls back to the next-best bonded solver or on-chain/external SOR route.
    pub async fn process_expired_claims(&self, eval_ts: u64) -> Vec<GaslessSwapIntent> {
        let mut fallback_candidates: Vec<(String, String, String, u128, u128)> = Vec::new();
        let mut updated = Vec::new();

        {
            let mut g = self.state.write().await;
            let intent_ids: Vec<String> = g.intents.keys().cloned().collect();
            for id in intent_ids {
                let (claimed_solver, is_expired_claim, min_out) = {
                    let Some(intent) = g.intents.get(&id) else {
                        continue;
                    };
                    if intent.status != SwapIntentStatus::Claimed {
                        continue;
                    }
                    let dl = intent.claim_deadline_secs.unwrap_or(intent.deadline_secs);
                    if eval_ts <= dl {
                        continue;
                    }
                    (intent.claimed_by_solver.clone(), true, intent.min_amount_out_atomic)
                };
                if !is_expired_claim {
                    continue;
                }

                // 1. Slash offending solver bond
                if let Some(ref offender_id) = claimed_solver {
                    let slash_amt = if let Some(solver) = g.solvers.get_mut(offender_id) {
                        let penalty = mul_div_u256(
                            solver.bond_atomic,
                            self.slash_penalty_bps as u128,
                            BPS_DENOMINATOR,
                        )
                        .unwrap_or(solver.bond_atomic)
                        .max(1)
                        .min(solver.bond_atomic);
                        solver.bond_atomic = solver.bond_atomic.saturating_sub(penalty);
                        solver.slash_count = solver.slash_count.saturating_add(1);
                        solver.total_slashed_atomic =
                            solver.total_slashed_atomic.saturating_add(penalty);
                        if solver.bond_atomic < self.min_solver_bond_atomic {
                            solver.active = false;
                        }
                        self.total_slash_count.fetch_add(1, Ordering::Relaxed);
                        penalty
                    } else {
                        0
                    };

                    if let Some(intent) = g.intents.get_mut(&id) {
                        if !intent.slashed_solvers.contains(offender_id) {
                            intent.slashed_solvers.push(offender_id.clone());
                        }
                        for bid in &mut intent.bids {
                            if &bid.solver_id == offender_id {
                                bid.disqualified = true;
                            }
                        }
                        intent.claimed_by_solver = None;
                        intent.claim_deadline_secs = None;
                        intent.winner_solver_id = None;
                    }

                    self.ws_hub.publish(
                        WsTopic::QuorumAlerts,
                        json!({
                            "event": "solver_bond_slashed",
                            "intent_id": id,
                            "solver_id": offender_id,
                            "slashed_atomic": slash_amt.to_string()
                        }),
                    );
                }

                // 2. Check next-best active bonded solver bid (if intent deadline not passed)
                let active_solvers: HashSet<String> = g
                    .solvers
                    .values()
                    .filter(|s| s.active && s.bond_atomic >= self.min_solver_bond_atomic)
                    .map(|s| s.solver_id.clone())
                    .collect();

                let mut promoted_solver_id: Option<String> = None;
                let mut promoted_bid_out: u128 = 0;
                let mut need_sor_fallback: Option<(String, String, u128, u128)> = None;

                if let Some(intent) = g.intents.get_mut(&id) {
                    let next_best = intent
                        .bids
                        .iter()
                        .filter(|b| {
                            !b.disqualified
                                && active_solvers.contains(&b.solver_id)
                                && b.bid_amount_out_atomic >= min_out
                        })
                        .max_by(|a, b| a.bid_amount_out_atomic.cmp(&b.bid_amount_out_atomic))
                        .cloned();

                    if let Some(best) = next_best {
                        if eval_ts <= intent.deadline_secs {
                            let req_price = intent.dutch_auction_price_at(eval_ts);
                            let mut h = Sha256::new();
                            h.update(intent.intent_id.as_bytes());
                            h.update(best.solver_id.as_bytes());
                            h.update(best.bid_amount_out_atomic.to_le_bytes());
                            h.update(eval_ts.to_le_bytes());
                            let digest = format!("0x{}", hex::encode(h.finalize()));

                            intent.status = SwapIntentStatus::Filled;
                            intent.winner_solver_id = Some(best.solver_id.clone());
                            intent.claimed_by_solver = Some(best.solver_id.clone());
                            intent.settlement = Some(IntentSettlementRecord {
                                winner_solver_id: best.solver_id.clone(),
                                settled_amount_out_atomic: best.bid_amount_out_atomic.to_string(),
                                required_auction_price_atomic: req_price.to_string(),
                                settled_at_secs: eval_ts,
                                settlement_digest: digest,
                            });
                            promoted_solver_id = Some(best.solver_id);
                            promoted_bid_out = best.bid_amount_out_atomic;
                            updated.push(intent.clone());
                        } else {
                            need_sor_fallback = Some((
                                intent.input_asset.clone(),
                                intent.output_asset.clone(),
                                intent.amount_in_atomic,
                                intent.min_amount_out_atomic,
                            ));
                        }
                    } else {
                        need_sor_fallback = Some((
                            intent.input_asset.clone(),
                            intent.output_asset.clone(),
                            intent.amount_in_atomic,
                            intent.min_amount_out_atomic,
                        ));
                    }
                }

                if let Some(sid) = promoted_solver_id {
                    if let Some(s) = g.solvers.get_mut(&sid) {
                        s.filled_count = s.filled_count.saturating_add(1);
                    }
                    let _ = promoted_bid_out;
                }
                if let Some((in_sym, out_sym, amt_in, min_out_val)) = need_sor_fallback {
                    fallback_candidates.push((id, in_sym, out_sym, amt_in, min_out_val));
                }
            }
        }

        // 3. Execute on-chain CommunityVault / External SOR fallback outside lock
        for (id, in_sym, out_sym, amt_in, min_out_val) in fallback_candidates {
            let quote_res = self.router.quote_swap(&in_sym, &out_sym, amt_in, None).await;
            let mut g = self.state.write().await;
            if let Some(intent) = g.intents.get_mut(&id) {
                // Guard against concurrent settlement occurring while quoting fallback outside the lock
                if !matches!(
                    intent.status,
                    SwapIntentStatus::Open | SwapIntentStatus::Claimed
                ) {
                    continue;
                }
                match quote_res {
                    Ok(plan) => {
                        let out_amt = plan.net_amount_out.parse::<u128>().unwrap_or(0);
                        if out_amt >= min_out_val {
                            let mode = plan.route_mode;
                            intent.status = SwapIntentStatus::FallbackExecuted;
                            intent.fallback_route = Some(plan);
                            updated.push(intent.clone());
                            drop(g);
                            self.router.record_routed_volume(mode, amt_in).await;
                            continue;
                        } else {
                            intent.status = SwapIntentStatus::Expired;
                            intent.fallback_route = Some(plan);
                        }
                    }
                    Err(_) => {
                        intent.status = SwapIntentStatus::Expired;
                    }
                }
                updated.push(intent.clone());
            }
        }

        updated
    }

    pub async fn get_intent_view(
        &self,
        intent_id: &str,
        eval_ts: Option<u64>,
    ) -> Option<IntentViewResponse> {
        let ts = eval_ts.unwrap_or_else(now_secs);
        let _ = self.process_expired_claims(ts).await;
        let g = self.state.read().await;
        g.intents.get(intent_id.trim()).map(|intent| {
            let price = intent.dutch_auction_price_at(ts);
            IntentViewResponse {
                intent: intent.clone(),
                current_dutch_auction_price_atomic: price.to_string(),
            }
        })
    }

    pub async fn metrics_snapshot(&self) -> SolverMetricsSnapshot {
        let g = self.state.read().await;
        let active_solvers = g
            .solvers
            .values()
            .filter(|s| s.active && s.bond_atomic >= self.min_solver_bond_atomic)
            .count();
        let open_intents = g
            .intents
            .values()
            .filter(|i| matches!(i.status, SwapIntentStatus::Open | SwapIntentStatus::Claimed))
            .count();
        SolverMetricsSnapshot {
            active_solvers,
            total_slash_count: self.total_slash_count.load(Ordering::Relaxed),
            open_intents,
            total_intents: g.intents.len(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aggregator::{
        AggFuture, CommunityVaultAdapter, ExternalDexAggregatorAdapter, ExternalPoolSpec,
        HttpExternalDexAggregator, PrivateRfqAdapter, RegisteredRfqRegistry, SourceQuote,
        VaultSnapshot, ATOMIC_UNITS_PER_EQX, DEFAULT_WALLET_ROUTING_FEE_BPS,
    };

    struct TestVault(VaultSnapshot);

    impl CommunityVaultAdapter for TestVault {
        fn fetch_vault_stats(&self) -> AggFuture<'_, Result<VaultSnapshot, String>> {
            Box::pin(async move { Ok(self.0.clone()) })
        }

        fn quote_vault_swap<'a>(
            &'a self,
            _input_asset: &'a str,
            _output_asset: &'a str,
            _amount_in: u128,
        ) -> AggFuture<'a, Result<SourceQuote, String>> {
            Box::pin(async move { Err("Vault empty in solver test".to_string()) })
        }
    }

    fn build_test_engine() -> (Arc<SmartOrderRouter>, DutchAuctionIntentEngine) {
        let vault: Arc<dyn CommunityVaultAdapter> = Arc::new(TestVault(VaultSnapshot {
            asset_symbol: "EQX".to_string(),
            tvl_atomic: 0,
            protocol_share_bps: 100,
            lp_share_bps: 9900,
            paused: false,
        }));
        let ext: Arc<dyn ExternalDexAggregatorAdapter> = Arc::new(
            HttpExternalDexAggregator::new(
                "mock-ext",
                Vec::new(),
                vec![ExternalPoolSpec {
                    venue_id: "1inch-evm-eqx-usdt".to_string(),
                    base_asset: "EQX".to_string(),
                    quote_asset: "USDT".to_string(),
                    reserve_base_atomic: 1_000_000 * ATOMIC_UNITS_PER_EQX,
                    reserve_quote_atomic: 500_000 * ATOMIC_UNITS_PER_EQX,
                    fee_bps: 30,
                    enabled: true,
                }],
            )
            .unwrap(),
        );
        let rfq: Arc<dyn PrivateRfqAdapter> = Arc::new(RegisteredRfqRegistry::new(Vec::new()));
        let router = Arc::new(SmartOrderRouter::new(
            vault,
            ext,
            rfq,
            DEFAULT_WALLET_ROUTING_FEE_BPS,
        ));
        let ws_hub = Arc::new(WsPushHub::new(64, 16));
        let engine = DutchAuctionIntentEngine::new(
            Arc::clone(&router),
            ws_hub,
            1_000 * ATOMIC_UNITS_PER_EQX,
            2_000, // 20% bond slash
            true,
        );
        (router, engine)
    }

    #[tokio::test]
    async fn test_d_dutch_auction_best_bid_wins_and_replay_blocked() {
        let (_router, engine) = build_test_engine();
        engine
            .register_solver("solver-alpha", 5_000 * ATOMIC_UNITS_PER_EQX)
            .await
            .unwrap();
        engine
            .register_solver("solver-beta", 5_000 * ATOMIC_UNITS_PER_EQX)
            .await
            .unwrap();

        let sk = SigningKey::from_bytes(&[7u8; 32]);
        let trader = "teqx1auctionuser";
        let amount_in = 1_000 * ATOMIC_UNITS_PER_EQX;
        let start_out = 510 * ATOMIC_UNITS_PER_EQX;
        let min_out = 450 * ATOMIC_UNITS_PER_EQX;
        let deadline = 2_100u64;
        let nonce = 11u64;
        let chain_id = 9333u64;
        let (pk_hex, sig_hex) = sign_swap_intent_ed25519(
            &sk, chain_id, trader, "EQX", "USDT", amount_in, start_out, min_out, deadline, nonce,
        );

        let req = RegisterSwapIntentRequest {
            trader: trader.to_string(),
            input_asset: "EQX".to_string(),
            output_asset: "USDT".to_string(),
            amount_in: amount_in.to_string(),
            start_amount_out: start_out.to_string(),
            min_amount_out: min_out.to_string(),
            deadline,
            nonce,
            chain_id,
            user_pubkey_hex: Some(pk_hex),
            user_signature_hex: Some(sig_hex),
            created_at_secs: Some(2_000),
        };

        // Invalid signature rejected
        let mut bad_sig = req.clone();
        bad_sig.nonce = 12;
        assert!(engine.register_intent(bad_sig).await.is_err());

        let intent = engine.register_intent(req.clone()).await.unwrap();
        assert!(intent.signature_verified);
        // Replay blocked
        assert!(engine.register_intent(req).await.is_err());

        // Auction curve decays over time: at t=2050 (50% of 100s), price = 480 EQX
        assert_eq!(intent.dutch_auction_price_at(2_050), 480 * ATOMIC_UNITS_PER_EQX);

        // Two solvers submit competing bids; solver-beta bids higher (495 > 485)
        engine
            .solve_intent(SolveSwapIntentRequest {
                intent_id: intent.intent_id.clone(),
                solver_id: "solver-alpha".to_string(),
                bid_amount_out: Some((485 * ATOMIC_UNITS_PER_EQX).to_string()),
                action: Some("bid".to_string()),
                claim_deadline_secs: None,
                eval_timestamp_secs: Some(2_050),
            })
            .await
            .unwrap();

        let filled = engine
            .solve_intent(SolveSwapIntentRequest {
                intent_id: intent.intent_id.clone(),
                solver_id: "solver-beta".to_string(),
                bid_amount_out: Some((495 * ATOMIC_UNITS_PER_EQX).to_string()),
                action: Some("settle".to_string()),
                claim_deadline_secs: None,
                eval_timestamp_secs: Some(2_050),
            })
            .await
            .unwrap();

        assert_eq!(filled.status, SwapIntentStatus::Filled);
        assert_eq!(filled.winner_solver_id.as_deref(), Some("solver-beta"));
        assert_eq!(
            filled.settlement.unwrap().settled_amount_out_atomic,
            (495 * ATOMIC_UNITS_PER_EQX).to_string()
        );
    }

    #[tokio::test]
    async fn test_e_griefing_solver_bond_slashed_and_auto_fallback_executed() {
        let (_router, engine) = build_test_engine();
        let initial_bond = 2_000 * ATOMIC_UNITS_PER_EQX;
        engine
            .register_solver("grief-solver", initial_bond)
            .await
            .unwrap();

        let sk = SigningKey::from_bytes(&[9u8; 32]);
        let trader = "teqx1victimuser";
        let amount_in = 1_000 * ATOMIC_UNITS_PER_EQX;
        let start_out = 510 * ATOMIC_UNITS_PER_EQX;
        let min_out = 400 * ATOMIC_UNITS_PER_EQX;
        let deadline = 3_100u64;
        let (pk_hex, sig_hex) = sign_swap_intent_ed25519(
            &sk, 9333, trader, "EQX", "USDT", amount_in, start_out, min_out, deadline, 55,
        );

        let intent = engine
            .register_intent(RegisterSwapIntentRequest {
                trader: trader.to_string(),
                input_asset: "EQX".to_string(),
                output_asset: "USDT".to_string(),
                amount_in: amount_in.to_string(),
                start_amount_out: start_out.to_string(),
                min_amount_out: min_out.to_string(),
                deadline,
                nonce: 55,
                chain_id: 9333,
                user_pubkey_hex: Some(pk_hex),
                user_signature_hex: Some(sig_hex),
                created_at_secs: Some(3_000),
            })
            .await
            .unwrap();

        // Griefing solver claims/locks the intent with claim_deadline = 3_060, then disappears
        let claimed = engine
            .solve_intent(SolveSwapIntentRequest {
                intent_id: intent.intent_id.clone(),
                solver_id: "grief-solver".to_string(),
                bid_amount_out: Some((490 * ATOMIC_UNITS_PER_EQX).to_string()),
                action: Some("claim".to_string()),
                claim_deadline_secs: Some(3_060),
                eval_timestamp_secs: Some(3_050),
            })
            .await
            .unwrap();
        assert_eq!(claimed.status, SwapIntentStatus::Claimed);

        // Deadline passes (eval_ts = 3_070 > 3_060) -> auto-slash 20% bond + auto-fallback to ExternalAggregator
        let view = engine
            .get_intent_view(&intent.intent_id, Some(3_070))
            .await
            .unwrap();
        assert_eq!(view.intent.status, SwapIntentStatus::FallbackExecuted);
        assert!(view.intent.fallback_route.is_some());
        assert_eq!(
            view.intent.slashed_solvers,
            vec!["grief-solver".to_string()]
        );

        let slashed_solver = engine.get_solver("grief-solver").await.unwrap();
        assert_eq!(slashed_solver.slash_count, 1);
        assert_eq!(slashed_solver.bond_atomic, 1_600 * ATOMIC_UNITS_PER_EQX);
        assert_eq!(engine.metrics_snapshot().await.total_slash_count, 1);
    }

    #[tokio::test]
    async fn test_f_concurrent_settle_toctou_allows_single_winner() {
        let (_router, engine) = build_test_engine();
        let initial_bond = 2_000 * ATOMIC_UNITS_PER_EQX;
        engine.register_solver("solver-a", initial_bond).await.unwrap();
        engine.register_solver("solver-b", initial_bond).await.unwrap();

        let sk = SigningKey::from_bytes(&[11u8; 32]);
        let trader = "teqx1racetest";
        let amount_in = 1_000 * ATOMIC_UNITS_PER_EQX;
        let start_out = 500 * ATOMIC_UNITS_PER_EQX;
        let min_out = 400 * ATOMIC_UNITS_PER_EQX;
        let deadline = 5_100u64;
        let (pk_hex, sig_hex) = sign_swap_intent_ed25519(
            &sk, 9333, trader, "EQX", "USDT", amount_in, start_out, min_out, deadline, 77,
        );

        let intent = engine
            .register_intent(RegisterSwapIntentRequest {
                trader: trader.to_string(),
                input_asset: "EQX".to_string(),
                output_asset: "USDT".to_string(),
                amount_in: amount_in.to_string(),
                start_amount_out: start_out.to_string(),
                min_amount_out: min_out.to_string(),
                deadline,
                nonce: 77,
                chain_id: 9333,
                user_pubkey_hex: Some(pk_hex),
                user_signature_hex: Some(sig_hex),
                created_at_secs: Some(5_000),
            })
            .await
            .unwrap();

        let req_a = SolveSwapIntentRequest {
            intent_id: intent.intent_id.clone(),
            solver_id: "solver-a".to_string(),
            bid_amount_out: None, // forces async router.quote_swap().await before write lock
            action: Some("settle".to_string()),
            claim_deadline_secs: None,
            eval_timestamp_secs: Some(5_010),
        };
        let req_b = SolveSwapIntentRequest {
            intent_id: intent.intent_id.clone(),
            solver_id: "solver-b".to_string(),
            bid_amount_out: None,
            action: Some("settle".to_string()),
            claim_deadline_secs: None,
            eval_timestamp_secs: Some(5_010),
        };

        let (res_a, res_b) = tokio::join!(engine.solve_intent(req_a), engine.solve_intent(req_b));
        let ok_count = usize::from(res_a.is_ok()) + usize::from(res_b.is_ok());
        assert_eq!(ok_count, 1, "Only one concurrent settle may succeed");

        let sa = engine.get_solver("solver-a").await.unwrap();
        let sb = engine.get_solver("solver-b").await.unwrap();
        assert_eq!(sa.filled_count + sb.filled_count, 1);
    }
}
