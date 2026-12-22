#![forbid(unsafe_code)]

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::sync::RwLock;

use crate::chains::ChainId;
use crate::config::SwapRouterConfig;
use crate::quorum::{QuorumMode, QuorumRpcEngine};

pub const BPS_DENOMINATOR: u128 = 10_000;
pub const EQI_PER_EQX: u128 = equinox_consensus::EQI_PER_EQX;
pub const MAX_SUPPLY_EQI: u128 = equinox_consensus::MAX_SUPPLY_EQI;
pub const ATOMIC_UNITS_PER_EQX: u128 = EQI_PER_EQX;
pub const DEFAULT_WALLET_ROUTING_FEE_BPS: u64 = 25;
pub const MAX_WALLET_ROUTING_FEE_BPS: u64 = SwapRouterConfig::MAX_WALLET_ROUTING_FEE_BPS;
pub const MIN_PROTOCOL_SHARE_BPS: u64 = 100;
pub const MAX_PROTOCOL_SHARE_BPS: u64 = 500;

pub type AggFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// 256-bit unsigned `(hi, lo)` multiplication.
pub fn mul_u128_wide(a: u128, b: u128) -> (u128, u128) {
    let a_lo = a & 0xFFFF_FFFF_FFFF_FFFF;
    let a_hi = a >> 64;
    let b_lo = b & 0xFFFF_FFFF_FFFF_FFFF;
    let b_hi = b >> 64;

    let ll = a_lo * b_lo;
    let lh = a_lo * b_hi;
    let hl = a_hi * b_lo;
    let hh = a_hi * b_hi;

    let mid1 = (ll >> 64) + (lh & 0xFFFF_FFFF_FFFF_FFFF) + (hl & 0xFFFF_FFFF_FFFF_FFFF);
    let lo = (ll & 0xFFFF_FFFF_FFFF_FFFF) | (mid1 << 64);
    let hi = hh + (lh >> 64) + (hl >> 64) + (mid1 >> 64);
    (hi, lo)
}

/// Divides 256-bit `(hi, lo)` by `denom`.
pub fn div_u256_by_u128(hi: u128, lo: u128, denom: u128) -> Result<u128, String> {
    if denom == 0 {
        return Err("Division by zero in 256-bit math".to_string());
    }
    if hi >= denom {
        return Err("256-bit division overflowed u128".to_string());
    }
    if hi == 0 {
        return Ok(lo / denom);
    }

    let mut rem = hi;
    let mut quot = 0u128;
    for bit in (0..128).rev() {
        let carry = rem >> 127;
        rem = (rem << 1) | ((lo >> bit) & 1);
        quot <<= 1;
        if carry == 1 || rem >= denom {
            rem = rem.wrapping_sub(denom);
            quot |= 1;
        }
    }
    Ok(quot)
}

/// Computes `floor(a * b / denom)` with full 256-bit intermediate product.
pub fn mul_div_u256(a: u128, b: u128, denom: u128) -> Result<u128, String> {
    let (hi, lo) = mul_u128_wide(a, b);
    div_u256_by_u128(hi, lo, denom)
}

fn sub_u256(a: (u128, u128), b: (u128, u128)) -> (u128, u128) {
    let (lo, borrow) = a.1.overflowing_sub(b.1);
    let hi = a.0.wrapping_sub(b.0).wrapping_sub(u128::from(borrow));
    (hi, lo)
}

fn shr_u256(v: (u128, u128), shift: u32) -> (u128, u128) {
    if shift == 0 {
        return v;
    }
    if shift >= 256 {
        return (0, 0);
    }
    if shift >= 128 {
        return (0, v.0 >> (shift - 128));
    }
    (v.0 >> shift, (v.1 >> shift) | (v.0 << (128 - shift)))
}

/// Computes `|p1 - p2| * 10_000 / p2` in 256-bit integer math.
pub fn ratio_bps_u256(p1: (u128, u128), p2: (u128, u128)) -> u64 {
    if p2 == (0, 0) {
        return 0;
    }
    let diff = if p1 >= p2 {
        sub_u256(p1, p2)
    } else {
        sub_u256(p2, p1)
    };
    if diff == (0, 0) {
        return 0;
    }
    let mut shift = if p2.0 > 0 {
        128 - p2.0.leading_zeros()
    } else {
        0
    };
    let mut d_scaled = shr_u256(diff, shift);
    let mut p2_scaled = shr_u256(p2, shift);
    while p2_scaled.1 == 0 && shift > 0 {
        shift -= 1;
        d_scaled = shr_u256(diff, shift);
        p2_scaled = shr_u256(p2, shift);
    }
    let p2_denom = p2_scaled.1.max(1);
    if d_scaled.0 > 0 {
        return u64::MAX;
    }
    match mul_div_u256(d_scaled.1, BPS_DENOMINATOR, p2_denom) {
        Ok(bps) => bps.min(u64::MAX as u128) as u64,
        Err(_) => u64::MAX,
    }
}

pub fn parse_u128_value(v: &Value) -> Option<u128> {
    v.as_u64()
        .map(|n| n as u128)
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u128>().ok()))
}

// ============================================================================
// 1. Source Traits & Models (Vault, External DEX Aggregator, Private MM RFQ)
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RouteMode {
    ExternalAggregator,
    CommunityVault,
    SplitHybrid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuoteSourceKind {
    CommunityVault,
    ExternalDexAggregator,
    PrivateMarketMakerRfq,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultSnapshot {
    pub asset_symbol: String,
    pub tvl_atomic: u128,
    pub protocol_share_bps: u64,
    pub lp_share_bps: u64,
    pub paused: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceQuote {
    pub venue_id: String,
    pub source_kind: QuoteSourceKind,
    pub input_asset: String,
    pub output_asset: String,
    pub amount_in_atomic: u128,
    pub gross_amount_out_atomic: u128,
    pub slippage_bps: u64,
    pub swap_fee_atomic: u128,
    pub protocol_share_bps: Option<u64>,
}

/// (a) Local On-Chain Community Vault provider (`eqx_getVaultStats` + `eqx_quoteVaultSwap`).
pub trait CommunityVaultAdapter: Send + Sync {
    fn fetch_vault_stats(&self) -> AggFuture<'_, Result<VaultSnapshot, String>>;

    fn quote_vault_swap<'a>(
        &'a self,
        input_asset: &'a str,
        output_asset: &'a str,
        amount_in: u128,
    ) -> AggFuture<'a, Result<SourceQuote, String>>;
}

/// (b) Pluggable External DEX Aggregator Adapter (1inch / Jupiter / Across style).
pub trait ExternalDexAggregatorAdapter: Send + Sync {
    fn provider_name(&self) -> &str;

    fn quote_external<'a>(
        &'a self,
        input_asset: &'a str,
        output_asset: &'a str,
        amount_in: u128,
    ) -> AggFuture<'a, Result<SourceQuote, String>>;
}

/// (c) Registered Private Market-Maker / Solver RFQ provider.
pub trait PrivateRfqAdapter: Send + Sync {
    fn quote_rfq<'a>(
        &'a self,
        input_asset: &'a str,
        output_asset: &'a str,
        amount_in: u128,
    ) -> AggFuture<'a, Result<SourceQuote, String>>;
}

// ============================================================================
// 2. Default Live & Pluggable Implementations
// ============================================================================

pub struct QuorumCommunityVaultAdapter {
    quorum: Arc<QuorumRpcEngine>,
}

impl QuorumCommunityVaultAdapter {
    pub fn new(quorum: Arc<QuorumRpcEngine>) -> Self {
        Self { quorum }
    }
}

impl CommunityVaultAdapter for QuorumCommunityVaultAdapter {
    fn fetch_vault_stats(&self) -> AggFuture<'_, Result<VaultSnapshot, String>> {
        Box::pin(async move {
            let outcome = self
                .quorum
                .execute_quorum_rpc(
                    ChainId::Equinox,
                    "eqx_getVaultStats",
                    &json!({}),
                    QuorumMode::BestEffortRead,
                )
                .await?;
            let val = outcome.result;
            let tvl_atomic = val
                .get("tvl_atomic")
                .or_else(|| val.get("tvl"))
                .and_then(parse_u128_value)
                .ok_or_else(|| "Missing tvl_atomic in eqx_getVaultStats".to_string())?;
            let protocol_share_bps = val
                .get("protocol_share_bps")
                .and_then(|v| v.as_u64())
                .unwrap_or(MIN_PROTOCOL_SHARE_BPS)
                .clamp(MIN_PROTOCOL_SHARE_BPS, MAX_PROTOCOL_SHARE_BPS);
            let lp_share_bps = val
                .get("lp_share_bps")
                .and_then(|v| v.as_u64())
                .unwrap_or(10_000u64 - protocol_share_bps);
            let paused = val.get("paused").and_then(|v| v.as_bool()).unwrap_or(false);
            let asset_symbol = val
                .get("asset_symbol")
                .and_then(|v| v.as_str())
                .unwrap_or("EQX")
                .to_ascii_uppercase();
            Ok(VaultSnapshot {
                asset_symbol,
                tvl_atomic,
                protocol_share_bps,
                lp_share_bps,
                paused,
            })
        })
    }

    fn quote_vault_swap<'a>(
        &'a self,
        input_asset: &'a str,
        output_asset: &'a str,
        amount_in: u128,
    ) -> AggFuture<'a, Result<SourceQuote, String>> {
        Box::pin(async move {
            let params = json!({
                "input_asset": input_asset,
                "amount_in_atomic": amount_in.to_string(),
            });
            let outcome = self
                .quorum
                .execute_quorum_rpc(
                    ChainId::Equinox,
                    "eqx_quoteVaultSwap",
                    &params,
                    QuorumMode::BestEffortRead,
                )
                .await?;
            let val = outcome.result;
            let quoted_out_sym = val
                .get("output_asset")
                .and_then(|v| v.as_str())
                .unwrap_or("USDT")
                .trim()
                .to_ascii_uppercase();
            if quoted_out_sym != output_asset.trim().to_ascii_uppercase() {
                return Err(format!(
                    "Vault output asset '{}' does not match requested '{}'",
                    quoted_out_sym, output_asset
                ));
            }
            let gross_amount_out_atomic = val
                .get("net_amount_out_atomic")
                .or_else(|| val.get("net_amount_out"))
                .and_then(parse_u128_value)
                .ok_or_else(|| "Missing net_amount_out in eqx_quoteVaultSwap".to_string())?;
            let swap_fee_atomic = val
                .get("total_swap_fee_atomic")
                .or_else(|| val.get("total_swap_fee"))
                .and_then(parse_u128_value)
                .unwrap_or(0);
            let slippage_bps = val
                .get("price_impact_bps")
                .and_then(|v| v.as_u64())
                .unwrap_or(0);
            let protocol_share_bps = val
                .get("protocol_share_bps")
                .and_then(|v| v.as_u64())
                .map(|b| b.clamp(MIN_PROTOCOL_SHARE_BPS, MAX_PROTOCOL_SHARE_BPS));

            Ok(SourceQuote {
                venue_id: "local-community-vault".to_string(),
                source_kind: QuoteSourceKind::CommunityVault,
                input_asset: input_asset.trim().to_ascii_uppercase(),
                output_asset: quoted_out_sym,
                amount_in_atomic: amount_in,
                gross_amount_out_atomic,
                slippage_bps,
                swap_fee_atomic,
                protocol_share_bps,
            })
        })
    }
}

/// Constant-product integer external liquidity pool model (used by fallback pools
/// and deterministic unit tests without network I/O).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalPoolSpec {
    pub venue_id: String,
    pub base_asset: String,
    pub quote_asset: String,
    pub reserve_base_atomic: u128,
    pub reserve_quote_atomic: u128,
    pub fee_bps: u64,
    pub enabled: bool,
}

impl ExternalPoolSpec {
    pub fn quote(
        &self,
        source_kind: QuoteSourceKind,
        input_asset: &str,
        output_asset: &str,
        amount_in: u128,
    ) -> Result<SourceQuote, String> {
        if !self.enabled || amount_in == 0 {
            return Err("External pool disabled or zero input".to_string());
        }
        let in_sym = input_asset.trim().to_ascii_uppercase();
        let out_sym = output_asset.trim().to_ascii_uppercase();
        let (reserve_in, reserve_out) =
            if in_sym == self.base_asset && out_sym == self.quote_asset {
                (self.reserve_base_atomic, self.reserve_quote_atomic)
            } else if in_sym == self.quote_asset && out_sym == self.base_asset {
                (self.reserve_quote_atomic, self.reserve_base_atomic)
            } else {
                return Err(format!(
                    "Pool '{}' does not support {in_sym}->{out_sym}",
                    self.venue_id
                ));
            };
        if reserve_in == 0 || reserve_out == 0 {
            return Err(format!("Pool '{}' has zero reserves", self.venue_id));
        }

        let fee = mul_div_u256(amount_in, self.fee_bps as u128, BPS_DENOMINATOR)?;
        let effective_in = amount_in
            .checked_sub(fee)
            .ok_or_else(|| "Fee exceeds input".to_string())?;
        if effective_in == 0 {
            return Err("Effective input is zero".to_string());
        }
        let denom = reserve_in
            .checked_add(effective_in)
            .ok_or_else(|| "Reserve overflow".to_string())?;
        let amount_out = mul_div_u256(effective_in, reserve_out, denom)?;
        if amount_out == 0 || amount_out >= reserve_out {
            return Err("Insufficient external pool liquidity".to_string());
        }
        let new_out = reserve_out
            .checked_sub(amount_out)
            .ok_or_else(|| "Output reserve underflow".to_string())?;
        let spot_before = mul_u128_wide(reserve_out, denom);
        let spot_after = mul_u128_wide(new_out, reserve_in);
        let slippage_bps = ratio_bps_u256(spot_after, spot_before);

        Ok(SourceQuote {
            venue_id: self.venue_id.clone(),
            source_kind,
            input_asset: in_sym,
            output_asset: out_sym,
            amount_in_atomic: amount_in,
            gross_amount_out_atomic: amount_out,
            slippage_bps,
            swap_fee_atomic: fee,
            protocol_share_bps: None,
        })
    }
}

/// Configurable HTTP External DEX Aggregator (1inch / Jupiter / Across style)
/// with deterministic local external venue depth fallback when no HTTP endpoint is set.
pub struct HttpExternalDexAggregator {
    provider_id: String,
    endpoints: Vec<String>,
    client: reqwest::Client,
    fallback_pools: RwLock<Vec<ExternalPoolSpec>>,
}

impl HttpExternalDexAggregator {
    pub fn new(
        provider_id: impl Into<String>,
        endpoints: Vec<String>,
        fallback_pools: Vec<ExternalPoolSpec>,
    ) -> Result<Self, String> {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_millis(2_500))
            .user_agent("equinox-gateway-sor/1.0")
            .build()
            .map_err(|e| format!("Failed to build external aggregator HTTP client: {e}"))?;
        Ok(Self {
            provider_id: provider_id.into(),
            endpoints,
            client,
            fallback_pools: RwLock::new(fallback_pools),
        })
    }

    pub fn with_default_pools(endpoints: Vec<String>) -> Result<Self, String> {
        Self::new(
            "1inch-jupiter-across-agg",
            endpoints,
            default_external_pools(),
        )
    }

    pub async fn set_fallback_pools(&self, pools: Vec<ExternalPoolSpec>) {
        *self.fallback_pools.write().await = pools;
    }
}

pub fn default_external_pools() -> Vec<ExternalPoolSpec> {
    vec![
        ExternalPoolSpec {
            venue_id: "1inch-evm-eqx-usdt".to_string(),
            base_asset: "EQX".to_string(),
            quote_asset: "USDT".to_string(),
            reserve_base_atomic: 2_000_000 * ATOMIC_UNITS_PER_EQX,
            reserve_quote_atomic: 1_000_000 * ATOMIC_UNITS_PER_EQX,
            fee_bps: 30,
            enabled: true,
        },
        ExternalPoolSpec {
            venue_id: "across-bridge-eqx-usdt".to_string(),
            base_asset: "EQX".to_string(),
            quote_asset: "USDT".to_string(),
            reserve_base_atomic: 1_200_000 * ATOMIC_UNITS_PER_EQX,
            reserve_quote_atomic: 600_000 * ATOMIC_UNITS_PER_EQX,
            fee_bps: 35,
            enabled: true,
        },
        ExternalPoolSpec {
            venue_id: "jupiter-sol-eqx-usdc".to_string(),
            base_asset: "EQX".to_string(),
            quote_asset: "USDC".to_string(),
            reserve_base_atomic: 1_000_000 * ATOMIC_UNITS_PER_EQX,
            reserve_quote_atomic: 500_000 * ATOMIC_UNITS_PER_EQX,
            fee_bps: 25,
            enabled: true,
        },
    ]
}

impl ExternalDexAggregatorAdapter for HttpExternalDexAggregator {
    fn provider_name(&self) -> &str {
        &self.provider_id
    }

    fn quote_external<'a>(
        &'a self,
        input_asset: &'a str,
        output_asset: &'a str,
        amount_in: u128,
    ) -> AggFuture<'a, Result<SourceQuote, String>> {
        Box::pin(async move {
            let in_sym = input_asset.trim().to_ascii_uppercase();
            let out_sym = output_asset.trim().to_ascii_uppercase();
            for url in &self.endpoints {
                let resp = self
                    .client
                    .get(url)
                    .query(&[
                        ("input_asset", in_sym.as_str()),
                        ("output_asset", out_sym.as_str()),
                        ("amount_in_atomic", &amount_in.to_string()),
                    ])
                    .send()
                    .await;
                if let Ok(r) = resp {
                    if r.status().is_success() {
                        if let Ok(val) = r.json::<Value>().await {
                            if let Some(out) = val
                                .get("net_amount_out_atomic")
                                .or_else(|| val.get("amount_out"))
                                .and_then(parse_u128_value)
                            {
                                let fee = val
                                    .get("fee_atomic")
                                    .and_then(parse_u128_value)
                                    .unwrap_or(0);
                                let slippage_bps = val
                                    .get("slippage_bps")
                                    .and_then(|v| v.as_u64())
                                    .unwrap_or(0);
                                return Ok(SourceQuote {
                                    venue_id: url.clone(),
                                    source_kind: QuoteSourceKind::ExternalDexAggregator,
                                    input_asset: in_sym,
                                    output_asset: out_sym,
                                    amount_in_atomic: amount_in,
                                    gross_amount_out_atomic: out,
                                    slippage_bps,
                                    swap_fee_atomic: fee,
                                    protocol_share_bps: None,
                                });
                            }
                        }
                    }
                }
            }

            let pools = self.fallback_pools.read().await;
            pools
                .iter()
                .filter_map(|p| {
                    p.quote(
                        QuoteSourceKind::ExternalDexAggregator,
                        &in_sym,
                        &out_sym,
                        amount_in,
                    )
                    .ok()
                })
                .max_by(|a, b| a.gross_amount_out_atomic.cmp(&b.gross_amount_out_atomic))
                .ok_or_else(|| format!("No external DEX route for {in_sym}->{out_sym}"))
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PrivateRfqQuoteEntry {
    pub maker_id: String,
    pub input_asset: String,
    pub output_asset: String,
    pub max_amount_in_atomic: u128,
    /// Fixed-point 1e8 rate: output = floor(amount_in * rate_fp8 / 1e8)
    pub rate_fp8: u128,
    pub fee_bps: u64,
    pub slippage_bps: u64,
}

pub struct RegisteredRfqRegistry {
    quotes: RwLock<Vec<PrivateRfqQuoteEntry>>,
}

impl RegisteredRfqRegistry {
    pub fn new(initial: Vec<PrivateRfqQuoteEntry>) -> Self {
        Self {
            quotes: RwLock::new(initial),
        }
    }

    pub async fn register_quote(&self, entry: PrivateRfqQuoteEntry) {
        self.quotes.write().await.push(entry);
    }

    pub async fn clear(&self) {
        self.quotes.write().await.clear();
    }
}

impl PrivateRfqAdapter for RegisteredRfqRegistry {
    fn quote_rfq<'a>(
        &'a self,
        input_asset: &'a str,
        output_asset: &'a str,
        amount_in: u128,
    ) -> AggFuture<'a, Result<SourceQuote, String>> {
        Box::pin(async move {
            if amount_in == 0 {
                return Err("RFQ amount_in must be > 0".to_string());
            }
            let in_sym = input_asset.trim().to_ascii_uppercase();
            let out_sym = output_asset.trim().to_ascii_uppercase();
            let list = self.quotes.read().await;
            let mut best: Option<SourceQuote> = None;
            for entry in list.iter() {
                if entry.input_asset.eq_ignore_ascii_case(&in_sym)
                    && entry.output_asset.eq_ignore_ascii_case(&out_sym)
                    && amount_in <= entry.max_amount_in_atomic
                {
                    let fee = mul_div_u256(amount_in, entry.fee_bps as u128, BPS_DENOMINATOR)?;
                    let eff_in = amount_in.saturating_sub(fee);
                    let out = mul_div_u256(eff_in, entry.rate_fp8, ATOMIC_UNITS_PER_EQX)?;
                    if out == 0 {
                        continue;
                    }
                    let candidate = SourceQuote {
                        venue_id: entry.maker_id.clone(),
                        source_kind: QuoteSourceKind::PrivateMarketMakerRfq,
                        input_asset: in_sym.clone(),
                        output_asset: out_sym.clone(),
                        amount_in_atomic: amount_in,
                        gross_amount_out_atomic: out,
                        slippage_bps: entry.slippage_bps,
                        swap_fee_atomic: fee,
                        protocol_share_bps: None,
                    };
                    if best
                        .as_ref()
                        .map(|b| candidate.gross_amount_out_atomic > b.gross_amount_out_atomic)
                        .unwrap_or(true)
                    {
                        best = Some(candidate);
                    }
                }
            }
            best.ok_or_else(|| format!("No private MM RFQ available for {in_sym}->{out_sym}"))
        })
    }
}

// ============================================================================
// 3. Smart Order Router (Two-Phase + SplitHybrid + Transparency Breakdown)
// ============================================================================

#[derive(Debug, Clone, Deserialize)]
pub struct SwapQuoteRequest {
    pub input_asset: String,
    pub output_asset: String,
    pub amount_in_atomic: String,
    #[serde(default)]
    pub max_slippage_bps: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteLeg {
    pub venue_id: String,
    pub source_type: QuoteSourceKind,
    pub allocation_bps: u64,
    pub allocation_pct: u64,
    pub amount_in_atomic: String,
    pub net_amount_out_atomic: String,
    pub slippage_bps: u64,
    pub fee_bps: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeeBreakdown {
    pub atomic_unit: String,
    pub wallet_routing_fee_bps: u64,
    pub wallet_routing_fee_atomic: String,
    pub algorithmic_protocol_share_bps: Option<u64>,
    pub lp_share_bps: Option<u64>,
    pub total_swap_fee_atomic: String,
    pub fee_eqi: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SwapQuoteResponse {
    pub atomic_unit: String,
    pub route_mode: RouteMode,
    pub input_asset: String,
    pub output_asset: String,
    pub amount_in_atomic: String,
    pub net_amount_out: String,
    pub net_amount_out_atomic: String,
    pub slippage_bps: u64,
    pub community_vault_tvl_atomic: String,
    pub legs: Vec<RouteLeg>,
    pub fee_breakdown: FeeBreakdown,
}

#[derive(Debug, Clone, Serialize)]
pub struct AggregatorMetricsSnapshot {
    pub routed_volume_external_atomic: u128,
    pub routed_volume_community_vault_atomic: u128,
    pub routed_volume_split_hybrid_atomic: u128,
    pub last_algorithmic_protocol_share_bps: u64,
}

struct EvaluatedSingleVenue {
    quote: SourceQuote,
    wallet_fee_bps: u64,
    wallet_fee_atomic: u128,
    net_amount_out: u128,
}

pub struct SmartOrderRouter {
    vault: Arc<dyn CommunityVaultAdapter>,
    external: Arc<dyn ExternalDexAggregatorAdapter>,
    rfq: Arc<dyn PrivateRfqAdapter>,
    wallet_routing_fee_bps: u64,
    routed_volume_external_atomic: RwLock<u128>,
    routed_volume_vault_atomic: RwLock<u128>,
    routed_volume_split_atomic: RwLock<u128>,
    last_protocol_share_bps: AtomicU64,
}

impl SmartOrderRouter {
    pub fn new(
        vault: Arc<dyn CommunityVaultAdapter>,
        external: Arc<dyn ExternalDexAggregatorAdapter>,
        rfq: Arc<dyn PrivateRfqAdapter>,
        wallet_routing_fee_bps: u64,
    ) -> Self {
        Self {
            vault,
            external,
            rfq,
            wallet_routing_fee_bps: wallet_routing_fee_bps.min(MAX_WALLET_ROUTING_FEE_BPS),
            routed_volume_external_atomic: RwLock::new(0),
            routed_volume_vault_atomic: RwLock::new(0),
            routed_volume_split_atomic: RwLock::new(0),
            last_protocol_share_bps: AtomicU64::new(MIN_PROTOCOL_SHARE_BPS),
        }
    }

    pub fn wallet_routing_fee_bps(&self) -> u64 {
        self.wallet_routing_fee_bps
    }

    pub fn vault_adapter(&self) -> &Arc<dyn CommunityVaultAdapter> {
        &self.vault
    }

    pub async fn record_routed_volume(&self, mode: RouteMode, amount_in: u128) {
        match mode {
            RouteMode::ExternalAggregator => {
                let mut g = self.routed_volume_external_atomic.write().await;
                *g = g.saturating_add(amount_in);
            }
            RouteMode::CommunityVault => {
                let mut g = self.routed_volume_vault_atomic.write().await;
                *g = g.saturating_add(amount_in);
            }
            RouteMode::SplitHybrid => {
                let mut g = self.routed_volume_split_atomic.write().await;
                *g = g.saturating_add(amount_in);
            }
        }
    }

    pub async fn metrics_snapshot(&self) -> AggregatorMetricsSnapshot {
        AggregatorMetricsSnapshot {
            routed_volume_external_atomic: *self.routed_volume_external_atomic.read().await,
            routed_volume_community_vault_atomic: *self.routed_volume_vault_atomic.read().await,
            routed_volume_split_hybrid_atomic: *self.routed_volume_split_atomic.read().await,
            last_algorithmic_protocol_share_bps: self
                .last_protocol_share_bps
                .load(Ordering::Relaxed),
        }
    }

    fn apply_wallet_fee(&self, quote: SourceQuote) -> Result<EvaluatedSingleVenue, String> {
        let fee_bps = match quote.source_kind {
            QuoteSourceKind::CommunityVault => 0,
            QuoteSourceKind::ExternalDexAggregator | QuoteSourceKind::PrivateMarketMakerRfq => {
                self.wallet_routing_fee_bps
            }
        };
        let wallet_fee_atomic = if fee_bps == 0 {
            0
        } else {
            mul_div_u256(quote.gross_amount_out_atomic, fee_bps as u128, BPS_DENOMINATOR)?
        };
        let net_amount_out = quote
            .gross_amount_out_atomic
            .checked_sub(wallet_fee_atomic)
            .ok_or_else(|| "Wallet routing fee exceeds quote output".to_string())?;
        Ok(EvaluatedSingleVenue {
            quote,
            wallet_fee_bps: fee_bps,
            wallet_fee_atomic,
            net_amount_out,
        })
    }

    async fn best_external_or_rfq(
        &self,
        in_sym: &str,
        out_sym: &str,
        amount_in: u128,
    ) -> Result<EvaluatedSingleVenue, String> {
        let (ext_res, rfq_res) = tokio::join!(
            self.external.quote_external(in_sym, out_sym, amount_in),
            self.rfq.quote_rfq(in_sym, out_sym, amount_in),
        );
        let mut candidates = Vec::new();
        if let Ok(q) = ext_res {
            if let Ok(ev) = self.apply_wallet_fee(q) {
                if ev.net_amount_out > 0 {
                    candidates.push(ev);
                }
            }
        }
        if let Ok(q) = rfq_res {
            if let Ok(ev) = self.apply_wallet_fee(q) {
                if ev.net_amount_out > 0 {
                    candidates.push(ev);
                }
            }
        }
        candidates
            .into_iter()
            .max_by(|a, b| a.net_amount_out.cmp(&b.net_amount_out))
            .ok_or_else(|| format!("No external or RFQ quote available for {in_sym}->{out_sym}"))
    }

    /// Quotes all 3 sources in parallel using `tokio::join!` and selects the optimal
    /// `ExternalAggregator`, `CommunityVault`, or `SplitHybrid` execution route.
    pub async fn quote_swap(
        &self,
        input_asset: &str,
        output_asset: &str,
        amount_in: u128,
        max_slippage_bps: Option<u64>,
    ) -> Result<SwapQuoteResponse, String> {
        let in_sym = input_asset.trim().to_ascii_uppercase();
        let out_sym = output_asset.trim().to_ascii_uppercase();
        if in_sym.is_empty() || out_sym.is_empty() || in_sym == out_sym {
            return Err("Invalid swap asset pair".to_string());
        }
        if amount_in == 0 {
            return Err("amount_in_atomic must be > 0".to_string());
        }

        // Parallel 3-source fanout (+ live vault stats) via tokio::join!
        let (vault_stats_res, vault_full_res, ext_full_res, rfq_full_res) = tokio::join!(
            self.vault.fetch_vault_stats(),
            self.vault.quote_vault_swap(&in_sym, &out_sym, amount_in),
            self.external.quote_external(&in_sym, &out_sym, amount_in),
            self.rfq.quote_rfq(&in_sym, &out_sym, amount_in),
        );

        let vault_stats = vault_stats_res.ok();
        let vault_tvl = vault_stats
            .as_ref()
            .filter(|s| !s.paused)
            .map(|s| s.tvl_atomic)
            .unwrap_or(0);
        if let Some(ref st) = vault_stats {
            self.last_protocol_share_bps
                .store(st.protocol_share_bps, Ordering::Relaxed);
        }

        let vault_usable = vault_tvl > 0;

        // 1. Evaluate 100% External / RFQ candidate
        let best_ext_full = [ext_full_res, rfq_full_res]
            .into_iter()
            .filter_map(|r| r.ok())
            .filter_map(|q| self.apply_wallet_fee(q).ok())
            .filter(|ev| ev.net_amount_out > 0)
            .max_by(|a, b| a.net_amount_out.cmp(&b.net_amount_out));

        // 2. Evaluate 100% Local Community Vault candidate (if usable)
        let vault_full = if vault_usable {
            vault_full_res
                .ok()
                .and_then(|q| self.apply_wallet_fee(q).ok())
                .filter(|ev| ev.net_amount_out > 0)
        } else {
            None
        };

        let mut best_single_out: u128 = 0;
        let mut best_plan: Option<(u128, RouteMode, SwapQuoteResponse)> = None;

        if let Some(ref ev) = best_ext_full {
            best_single_out = best_single_out.max(ev.net_amount_out);
            let resp = Self::build_single_response(
                RouteMode::ExternalAggregator,
                &in_sym,
                &out_sym,
                amount_in,
                vault_tvl,
                ev,
                None,
            );
            best_plan = Some((ev.net_amount_out, RouteMode::ExternalAggregator, resp));
        }

        if let Some(ref v_ev) = vault_full {
            best_single_out = best_single_out.max(v_ev.net_amount_out);
            let proto_bps = v_ev
                .quote
                .protocol_share_bps
                .or_else(|| vault_stats.as_ref().map(|s| s.protocol_share_bps))
                .unwrap_or(MIN_PROTOCOL_SHARE_BPS)
                .clamp(MIN_PROTOCOL_SHARE_BPS, MAX_PROTOCOL_SHARE_BPS);
            self.last_protocol_share_bps
                .store(proto_bps, Ordering::Relaxed);
            // Phase 2 preference: if CommunityVault >= best external, prefer CommunityVault (no wallet fee).
            let take_vault = match &best_plan {
                None => true,
                Some((ext_out, _, _)) => v_ev.net_amount_out >= *ext_out,
            };
            if take_vault {
                let resp = Self::build_single_response(
                    RouteMode::CommunityVault,
                    &in_sym,
                    &out_sym,
                    amount_in,
                    vault_tvl,
                    v_ev,
                    Some(proto_bps),
                );
                best_plan = Some((v_ev.net_amount_out, RouteMode::CommunityVault, resp));
            }
        }

        // 3. Evaluate SplitHybrid routes (10%..=90%) when vault is usable
        if vault_usable {
            for vault_bps in [1_000u64, 2_000, 3_000, 4_000, 5_000, 6_000, 7_000, 8_000, 9_000] {
                let ext_bps = 10_000u64 - vault_bps;
                let vault_in = mul_div_u256(amount_in, vault_bps as u128, BPS_DENOMINATOR)?;
                let ext_in = amount_in.saturating_sub(vault_in);
                if vault_in == 0 || ext_in == 0 {
                    continue;
                }

                let (v_res, e_res) = tokio::join!(
                    self.vault.quote_vault_swap(&in_sym, &out_sym, vault_in),
                    self.best_external_or_rfq(&in_sym, &out_sym, ext_in),
                );
                let (Ok(vq), Ok(ext_ev)) = (v_res, e_res) else {
                    continue;
                };
                let Ok(v_ev) = self.apply_wallet_fee(vq) else {
                    continue;
                };
                if v_ev.net_amount_out == 0 || ext_ev.net_amount_out == 0 {
                    continue;
                }

                let combined_out = v_ev.net_amount_out.saturating_add(ext_ev.net_amount_out);
                // Only choose SplitHybrid when it strictly beats every single venue!
                if combined_out > best_single_out {
                    let current_best_out = best_plan.as_ref().map(|p| p.0).unwrap_or(0);
                    if combined_out > current_best_out {
                        let proto_bps = v_ev
                            .quote
                            .protocol_share_bps
                            .or_else(|| vault_stats.as_ref().map(|s| s.protocol_share_bps))
                            .unwrap_or(MIN_PROTOCOL_SHARE_BPS)
                            .clamp(MIN_PROTOCOL_SHARE_BPS, MAX_PROTOCOL_SHARE_BPS);
                        let lp_bps = 10_000u64 - proto_bps;
                        self.last_protocol_share_bps
                            .store(proto_bps, Ordering::Relaxed);

                        let weighted_slippage = (((v_ev.quote.slippage_bps as u128)
                            * (vault_bps as u128)
                            + (ext_ev.quote.slippage_bps as u128) * (ext_bps as u128))
                            / BPS_DENOMINATOR) as u64;
                        let total_swap_fee = v_ev
                            .quote
                            .swap_fee_atomic
                            .saturating_add(ext_ev.quote.swap_fee_atomic);

                        let total_fee_eqi = total_swap_fee.saturating_add(ext_ev.wallet_fee_atomic);
                        let resp = SwapQuoteResponse {
                            atomic_unit: "eqi".to_string(),
                            route_mode: RouteMode::SplitHybrid,
                            input_asset: in_sym.clone(),
                            output_asset: out_sym.clone(),
                            amount_in_atomic: amount_in.to_string(),
                            net_amount_out: combined_out.to_string(),
                            net_amount_out_atomic: combined_out.to_string(),
                            slippage_bps: weighted_slippage,
                            community_vault_tvl_atomic: vault_tvl.to_string(),
                            legs: vec![
                                RouteLeg {
                                    venue_id: v_ev.quote.venue_id,
                                    source_type: v_ev.quote.source_kind,
                                    allocation_bps: vault_bps,
                                    allocation_pct: vault_bps / 100,
                                    amount_in_atomic: vault_in.to_string(),
                                    net_amount_out_atomic: v_ev.net_amount_out.to_string(),
                                    slippage_bps: v_ev.quote.slippage_bps,
                                    fee_bps: 0,
                                },
                                RouteLeg {
                                    venue_id: ext_ev.quote.venue_id,
                                    source_type: ext_ev.quote.source_kind,
                                    allocation_bps: ext_bps,
                                    allocation_pct: ext_bps / 100,
                                    amount_in_atomic: ext_in.to_string(),
                                    net_amount_out_atomic: ext_ev.net_amount_out.to_string(),
                                    slippage_bps: ext_ev.quote.slippage_bps,
                                    fee_bps: ext_ev.wallet_fee_bps,
                                },
                            ],
                            fee_breakdown: FeeBreakdown {
                                atomic_unit: "eqi".to_string(),
                                wallet_routing_fee_bps: ext_ev.wallet_fee_bps,
                                wallet_routing_fee_atomic: ext_ev.wallet_fee_atomic.to_string(),
                                algorithmic_protocol_share_bps: Some(proto_bps),
                                lp_share_bps: Some(lp_bps),
                                total_swap_fee_atomic: total_swap_fee.to_string(),
                                fee_eqi: total_fee_eqi.to_string(),
                            },
                        };
                        best_plan = Some((combined_out, RouteMode::SplitHybrid, resp));
                    }
                }
            }
        }

        let (_, _, plan) = best_plan.ok_or_else(|| {
            format!("No liquidity route available for {in_sym}->{out_sym} ({amount_in})")
        })?;

        if let Some(max_slip) = max_slippage_bps {
            if plan.slippage_bps > max_slip {
                return Err(format!(
                    "Slippage {} bps exceeds max_slippage_bps {}",
                    plan.slippage_bps, max_slip
                ));
            }
        }

        Ok(plan)
    }

    fn build_single_response(
        mode: RouteMode,
        in_sym: &str,
        out_sym: &str,
        amount_in: u128,
        vault_tvl: u128,
        ev: &EvaluatedSingleVenue,
        vault_proto_bps: Option<u64>,
    ) -> SwapQuoteResponse {
        let (proto_opt, lp_opt) = match vault_proto_bps {
            Some(p) => (Some(p), Some(10_000u64 - p)),
            None => (None, None),
        };
        let total_fee_eqi = ev
            .quote
            .swap_fee_atomic
            .saturating_add(ev.wallet_fee_atomic);
        SwapQuoteResponse {
            atomic_unit: "eqi".to_string(),
            route_mode: mode,
            input_asset: in_sym.to_string(),
            output_asset: out_sym.to_string(),
            amount_in_atomic: amount_in.to_string(),
            net_amount_out: ev.net_amount_out.to_string(),
            net_amount_out_atomic: ev.net_amount_out.to_string(),
            slippage_bps: ev.quote.slippage_bps,
            community_vault_tvl_atomic: vault_tvl.to_string(),
            legs: vec![RouteLeg {
                venue_id: ev.quote.venue_id.clone(),
                source_type: ev.quote.source_kind,
                allocation_bps: 10_000,
                allocation_pct: 100,
                amount_in_atomic: amount_in.to_string(),
                net_amount_out_atomic: ev.net_amount_out.to_string(),
                slippage_bps: ev.quote.slippage_bps,
                fee_bps: ev.wallet_fee_bps,
            }],
            fee_breakdown: FeeBreakdown {
                atomic_unit: "eqi".to_string(),
                wallet_routing_fee_bps: ev.wallet_fee_bps,
                wallet_routing_fee_atomic: ev.wallet_fee_atomic.to_string(),
                algorithmic_protocol_share_bps: proto_opt,
                lp_share_bps: lp_opt,
                total_swap_fee_atomic: ev.quote.swap_fee_atomic.to_string(),
                fee_eqi: total_fee_eqi.to_string(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockVaultAdapter {
        stats: RwLock<Result<VaultSnapshot, String>>,
        pool: RwLock<Option<ExternalPoolSpec>>,
    }

    impl MockVaultAdapter {
        fn empty() -> Self {
            Self {
                stats: RwLock::new(Ok(VaultSnapshot {
                    asset_symbol: "EQX".to_string(),
                    tvl_atomic: 0,
                    protocol_share_bps: 100,
                    lp_share_bps: 9900,
                    paused: false,
                })),
                pool: RwLock::new(None),
            }
        }

        async fn set_vault(&self, tvl: u128, quote_reserve: u128, proto_bps: u64, paused: bool) {
            *self.stats.write().await = Ok(VaultSnapshot {
                asset_symbol: "EQX".to_string(),
                tvl_atomic: tvl,
                protocol_share_bps: proto_bps,
                lp_share_bps: 10_000u64 - proto_bps,
                paused,
            });
            *self.pool.write().await = if tvl > 0 && !paused {
                Some(ExternalPoolSpec {
                    venue_id: "local-community-vault".to_string(),
                    base_asset: "EQX".to_string(),
                    quote_asset: "USDT".to_string(),
                    reserve_base_atomic: tvl,
                    reserve_quote_atomic: quote_reserve,
                    fee_bps: 30,
                    enabled: true,
                })
            } else {
                None
            };
        }
    }

    impl CommunityVaultAdapter for MockVaultAdapter {
        fn fetch_vault_stats(&self) -> AggFuture<'_, Result<VaultSnapshot, String>> {
            Box::pin(async move { self.stats.read().await.clone() })
        }

        fn quote_vault_swap<'a>(
            &'a self,
            input_asset: &'a str,
            output_asset: &'a str,
            amount_in: u128,
        ) -> AggFuture<'a, Result<SourceQuote, String>> {
            Box::pin(async move {
                let st = self.stats.read().await.clone()?;
                if st.paused || st.tvl_atomic == 0 {
                    return Err("Vault paused or empty".to_string());
                }
                let pool_guard = self.pool.read().await;
                let pool = pool_guard
                    .as_ref()
                    .ok_or_else(|| "Vault pool uninitialized".to_string())?;
                let mut q = pool.quote(
                    QuoteSourceKind::CommunityVault,
                    input_asset,
                    output_asset,
                    amount_in,
                )?;
                q.protocol_share_bps = Some(st.protocol_share_bps);
                Ok(q)
            })
        }
    }

    #[tokio::test]
    async fn test_a_empty_vault_selects_phase1_external_aggregator_with_25bps_fee() {
        let vault = Arc::new(MockVaultAdapter::empty());
        let ext = Arc::new(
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
        let rfq = Arc::new(RegisteredRfqRegistry::new(Vec::new()));
        let sor = SmartOrderRouter::new(vault, ext, rfq, DEFAULT_WALLET_ROUTING_FEE_BPS);

        let quote = sor
            .quote_swap("EQX", "USDT", 10_000 * ATOMIC_UNITS_PER_EQX, None)
            .await
            .unwrap();
        assert_eq!(quote.route_mode, RouteMode::ExternalAggregator);
        assert_eq!(quote.fee_breakdown.wallet_routing_fee_bps, 25);
        assert!(quote.fee_breakdown.algorithmic_protocol_share_bps.is_none());
        assert_eq!(quote.legs.len(), 1);
        assert_eq!(quote.legs[0].allocation_bps, 10_000);
        assert!(quote.net_amount_out.parse::<u128>().unwrap() > 0);
    }

    #[tokio::test]
    async fn test_b_deep_vault_selects_phase2_community_vault_with_1_to_5pct_split() {
        let vault = Arc::new(MockVaultAdapter::empty());
        vault
            .set_vault(
                10_000_000 * ATOMIC_UNITS_PER_EQX,
                5_000_000 * ATOMIC_UNITS_PER_EQX,
                250,
                false,
            )
            .await;

        let ext = Arc::new(
            HttpExternalDexAggregator::new(
                "mock-ext",
                Vec::new(),
                vec![ExternalPoolSpec {
                    venue_id: "1inch-evm-eqx-usdt".to_string(),
                    base_asset: "EQX".to_string(),
                    quote_asset: "USDT".to_string(),
                    reserve_base_atomic: 500_000 * ATOMIC_UNITS_PER_EQX,
                    reserve_quote_atomic: 250_000 * ATOMIC_UNITS_PER_EQX,
                    fee_bps: 30,
                    enabled: true,
                }],
            )
            .unwrap(),
        );
        let rfq = Arc::new(RegisteredRfqRegistry::new(Vec::new()));
        let sor = SmartOrderRouter::new(vault, ext, rfq, DEFAULT_WALLET_ROUTING_FEE_BPS);

        let quote = sor
            .quote_swap("EQX", "USDT", 5_000 * ATOMIC_UNITS_PER_EQX, None)
            .await
            .unwrap();
        assert_eq!(quote.route_mode, RouteMode::CommunityVault);
        assert_eq!(quote.fee_breakdown.wallet_routing_fee_bps, 0);
        assert_eq!(quote.fee_breakdown.wallet_routing_fee_atomic, "0");
        assert_eq!(quote.fee_breakdown.algorithmic_protocol_share_bps, Some(250));
        assert_eq!(quote.fee_breakdown.lp_share_bps, Some(9750));
    }

    #[tokio::test]
    async fn test_c_large_trade_selects_split_hybrid_beating_single_venues() {
        let vault = Arc::new(MockVaultAdapter::empty());
        vault
            .set_vault(
                200_000 * ATOMIC_UNITS_PER_EQX,
                100_000 * ATOMIC_UNITS_PER_EQX,
                150,
                false,
            )
            .await;

        let ext = Arc::new(
            HttpExternalDexAggregator::new(
                "mock-ext",
                Vec::new(),
                vec![ExternalPoolSpec {
                    venue_id: "1inch-evm-eqx-usdt".to_string(),
                    base_asset: "EQX".to_string(),
                    quote_asset: "USDT".to_string(),
                    reserve_base_atomic: 200_000 * ATOMIC_UNITS_PER_EQX,
                    reserve_quote_atomic: 100_000 * ATOMIC_UNITS_PER_EQX,
                    fee_bps: 30,
                    enabled: true,
                }],
            )
            .unwrap(),
        );
        let rfq = Arc::new(RegisteredRfqRegistry::new(Vec::new()));
        let sor = SmartOrderRouter::new(
            Arc::clone(&vault) as Arc<dyn CommunityVaultAdapter>,
            Arc::clone(&ext) as Arc<dyn ExternalDexAggregatorAdapter>,
            rfq,
            DEFAULT_WALLET_ROUTING_FEE_BPS,
        );

        let large_trade = 80_000 * ATOMIC_UNITS_PER_EQX;
        let vault_only = vault
            .quote_vault_swap("EQX", "USDT", large_trade)
            .await
            .unwrap()
            .gross_amount_out_atomic;
        let ext_only_gross = ext
            .quote_external("EQX", "USDT", large_trade)
            .await
            .unwrap()
            .gross_amount_out_atomic;

        let split = sor
            .quote_swap("EQX", "USDT", large_trade, None)
            .await
            .unwrap();
        let split_out = split.net_amount_out.parse::<u128>().unwrap();

        assert_eq!(split.route_mode, RouteMode::SplitHybrid);
        assert_eq!(split.legs.len(), 2);
        assert_eq!(
            split.legs[0].allocation_bps + split.legs[1].allocation_bps,
            10_000
        );
        assert!(split_out > vault_only);
        assert!(split_out > ext_only_gross);
    }
}
