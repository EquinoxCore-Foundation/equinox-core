#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

use equinox_consensus::ATOMIC_UNITS_PER_EQX;
use equinox_crypto::address::hash160;
use equinox_crypto::signer::verify_canonical;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::script::normalize_eqx_name;

pub const BPS_DENOMINATOR: u128 = 10_000;
pub const FEE_TIER_STABLE_BPS: u64 = 3; // 0.03% — Stable Pairs
pub const FEE_TIER_STANDARD_BPS: u64 = 30; // 0.30% — Standard Pairs (Default)
pub const FEE_TIER_HIGH_VOLATILITY_BPS: u64 = 90; // 0.90% — High Volatility / New Launches

// 3-Way Proportional Fee Split: 50% LP Reserve, 33.33% Builder, 16.67% Founder Treasury
pub const SPLIT_LP_BPS: u128 = 5_000;
pub const SPLIT_BUILDER_BPS: u128 = 3_333;
pub const SPLIT_FOUNDER_BPS: u128 = 1_667;

// Anti-Whale Circuit Breaker: single swap cannot drain > 5% (500 bps) of pool output reserve
pub const ANTI_WHALE_MAX_DRAIN_BPS: u128 = 500;
// Built-in "anti_whale_2pct" hook max price impact: 2% (200 bps)
pub const HOOK_ANTI_WHALE_2PCT_MAX_IMPACT_BPS: u64 = 200;

pub const MINIMUM_LIQUIDITY_LOCK: u128 = 1_000;

// Immutable Algorithmic Protocol Fee-Share Constants (Zero Admin Control)
pub const MIN_PROTOCOL_SHARE_BPS: u64 = 100; // 1.00%
pub const MAX_VOLUME_BASE_PROTOCOL_SHARE_BPS: u64 = 400; // 4.00% max volume-driven base
pub const MAX_IMPACT_BOOST_PROTOCOL_SHARE_BPS: u64 = 100; // +1.00% max single-trade impact boost
pub const MAX_PROTOCOL_SHARE_BPS: u64 = 500; // 5.00% hard ceiling

// Single-Sided Community Liquidity Vault Constants (ERC-4626 Virtual Offset + Guards)
pub const VIRTUAL_SHARES_OFFSET: u128 = 1_000_000;
pub const VIRTUAL_ASSETS_OFFSET: u128 = 1;
pub const VAULT_SWAP_FEE_BPS: u64 = 30; // 0.30% immutable vault swap fee
pub const VAULT_WITHDRAW_COOLDOWN_BLOCKS: u64 = 20;
pub const VAULT_ROLLING_WINDOW_SECS: u64 = 86_400;
pub const VAULT_ASSUMED_BLOCK_SECS: u64 = 10;
pub const MAX_RULES_PER_HOOK: usize = 16;
pub const MAX_LIST_ADDRS_PER_RULE: usize = 64;
pub const MAX_HOOK_LOGS: usize = 100;
pub const MAX_TAG_BYTES: usize = 64;
pub const DOMAIN_SWAP_HOOK_AUTH_V1: &[u8] = b"EQX_SWAP_HOOK_AUTH_V1";
pub const MAX_HOOK_AUTH_NONCES: usize = 100_000;
pub const DOMAIN_DEFI_AUTH_V1: &[u8] = b"EQX_DEFI_AUTH_V1";
pub const MAX_DEFI_AUTH_NONCES: usize = 100_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeeTierPreset {
    Stable,
    Standard,
    HighVolatility,
}

impl FeeTierPreset {
    pub fn from_str_or_bps(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "stable" | "stable_pairs" | "3" => Some(Self::Stable),
            "standard" | "default" | "30" => Some(Self::Standard),
            "high_volatility" | "high" | "volatile" | "new_launches" | "90" => {
                Some(Self::HighVolatility)
            }
            _ => None,
        }
    }

    pub fn from_bps(bps: u64) -> Result<Self, String> {
        match bps {
            FEE_TIER_STABLE_BPS => Ok(Self::Stable),
            FEE_TIER_STANDARD_BPS => Ok(Self::Standard),
            FEE_TIER_HIGH_VOLATILITY_BPS => Ok(Self::HighVolatility),
            other => Err(format!(
                "Unsupported fee tier {} bps: supported tiers are 3 bps (stable), 30 bps (standard), 90 bps (high_volatility)",
                other
            )),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Standard => "standard",
            Self::HighVolatility => "high_volatility",
        }
    }

    pub fn fee_bps(self) -> u64 {
        match self {
            Self::Stable => FEE_TIER_STABLE_BPS,
            Self::Standard => FEE_TIER_STANDARD_BPS,
            Self::HighVolatility => FEE_TIER_HIGH_VOLATILITY_BPS,
        }
    }

    pub fn default_config(self, dynamic_enabled: bool) -> FeeTierConfig {
        let base = self.fee_bps();
        FeeTierConfig {
            tier_name: self.name().to_string(),
            base_fee_bps: base,
            min_fee_bps: FEE_TIER_STABLE_BPS,
            max_fee_bps: FEE_TIER_HIGH_VOLATILITY_BPS,
            dynamic_enabled,
            volatility_ema_bps: 0,
            last_spot_fp8: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeeTierConfig {
    pub tier_name: String,
    pub base_fee_bps: u64,
    pub min_fee_bps: u64,
    pub max_fee_bps: u64,
    pub dynamic_enabled: bool,
    pub volatility_ema_bps: u64,
    pub last_spot_fp8: u128,
}

impl FeeTierConfig {
    pub fn from_tier_bps(
        tier_name: String,
        base_fee_bps: u64,
        dynamic_enabled: bool,
    ) -> Result<Self, String> {
        let preset = FeeTierPreset::from_bps(base_fee_bps)?;
        let resolved_name = if tier_name.trim().is_empty() {
            preset.name().to_string()
        } else {
            tier_name.trim().to_ascii_lowercase()
        };
        Ok(Self {
            tier_name: resolved_name,
            base_fee_bps: preset.fee_bps(),
            min_fee_bps: FEE_TIER_STABLE_BPS,
            max_fee_bps: FEE_TIER_HIGH_VOLATILITY_BPS,
            dynamic_enabled,
            volatility_ema_bps: 0,
            last_spot_fp8: 0,
        })
    }

    /// Computes effective fee tier in bps (snapping / clamping within supported 3 / 30 / 90 bounds when dynamic).
    pub fn compute_effective_fee_bps(
        &self,
        amount_in: u128,
        input_reserve: u128,
        mempool_pending_count: usize,
    ) -> u64 {
        if !self.dynamic_enabled || input_reserve == 0 {
            return self.base_fee_bps;
        }

        let impact_bps = amount_in
            .saturating_mul(BPS_DENOMINATOR)
            .checked_div(input_reserve)
            .unwrap_or(5_000)
            .min(5_000) as u64;

        let impact_addon = impact_bps / 10;
        let vol_addon = self.volatility_ema_bps / 5;
        let congestion_addon = (mempool_pending_count.min(200) as u64) / 10;
        let score = self
            .base_fee_bps
            .saturating_add(impact_addon)
            .saturating_add(vol_addon)
            .saturating_add(congestion_addon);

        // Escalate dynamically across the 3 supported tiers (3 -> 30 -> 90 bps)
        if score <= 15 && self.base_fee_bps == FEE_TIER_STABLE_BPS {
            FEE_TIER_STABLE_BPS
        } else if score >= 60 {
            FEE_TIER_HIGH_VOLATILITY_BPS
        } else if self.base_fee_bps == FEE_TIER_HIGH_VOLATILITY_BPS {
            FEE_TIER_HIGH_VOLATILITY_BPS
        } else {
            FEE_TIER_STANDARD_BPS
        }
    }

    pub fn to_json(&self, current_effective_bps: u64) -> Value {
        json!({
            "tier_name": self.tier_name,
            "mode": if self.dynamic_enabled { "dynamic" } else { "static" },
            "dynamic_enabled": self.dynamic_enabled,
            "base_fee_bps": self.base_fee_bps,
            "min_fee_bps": self.min_fee_bps,
            "max_fee_bps": self.max_fee_bps,
            "effective_fee_bps": current_effective_bps,
            "fee_split_bps": {
                "lp_reserve_bps": SPLIT_LP_BPS as u64,
                "builder_bps": SPLIT_BUILDER_BPS as u64,
                "founder_treasury_bps": SPLIT_FOUNDER_BPS as u64
            },
            "volatility_ema_bps": self.volatility_ema_bps,
            "last_spot_fp8": self.last_spot_fp8.to_string()
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookPhase {
    BeforeSwap,
    AfterSwap,
    Both,
}

impl HookPhase {
    pub fn from_str(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "before_swap" | "beforeswap" | "before" => Ok(Self::BeforeSwap),
            "after_swap" | "afterswap" | "after" => Ok(Self::AfterSwap),
            "both" | "all" => Ok(Self::Both),
            other => Err(format!(
                "Invalid hook phase '{}': expected before_swap, after_swap, or both",
                other
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::BeforeSwap => "before_swap",
            Self::AfterSwap => "after_swap",
            Self::Both => "both",
        }
    }

    pub fn matches(self, target: HookPhase) -> bool {
        self == Self::Both || self == target
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookRule {
    MaxSlippageBps { max_bps: u64 },
    MaxTradeSizeBps { max_pool_bps: u64 },
    CooldownBlocks { min_blocks: u64 },
    AddressAllowlist { addresses: Vec<String> },
    AddressDenylist { addresses: Vec<String> },
    DynamicFeeOverride { min_volume_atomic: u128, fee_bps: u64 },
    FeeSurchargeBps { delta_bps: i64 },
    MinChainHeight { min_height: u64 },
    CircuitBreakerBps { max_price_move_bps: u64 },
    ProtocolCashbackBps { rebate_bps: u64 },
    EmitEvent { tag: String },
}

impl HookRule {
    pub fn validate(&self) -> Result<(), String> {
        match self {
            Self::MaxSlippageBps { max_bps } => {
                if *max_bps == 0 || *max_bps > 10_000 {
                    return Err("MaxSlippageBps max_bps must be in 1..=10000".to_string());
                }
            }
            Self::MaxTradeSizeBps { max_pool_bps } => {
                if *max_pool_bps == 0 || *max_pool_bps > 10_000 {
                    return Err("MaxTradeSizeBps max_pool_bps must be in 1..=10000".to_string());
                }
            }
            Self::CooldownBlocks { min_blocks } => {
                if *min_blocks == 0 || *min_blocks > 100_000 {
                    return Err("CooldownBlocks min_blocks must be in 1..=100000".to_string());
                }
            }
            Self::AddressAllowlist { addresses } | Self::AddressDenylist { addresses } => {
                if addresses.is_empty() || addresses.len() > MAX_LIST_ADDRS_PER_RULE {
                    return Err(format!(
                        "Address list must contain 1..={} entries",
                        MAX_LIST_ADDRS_PER_RULE
                    ));
                }
                if addresses.iter().any(|a| a.trim().is_empty()) {
                    return Err("Address list cannot contain empty addresses".to_string());
                }
            }
            Self::DynamicFeeOverride {
                min_volume_atomic,
                fee_bps,
            } => {
                if *min_volume_atomic == 0 {
                    return Err("DynamicFeeOverride min_volume_atomic must be > 0".to_string());
                }
                FeeTierPreset::from_bps(*fee_bps)?;
            }
            Self::FeeSurchargeBps { delta_bps } => {
                if *delta_bps < -(FEE_TIER_HIGH_VOLATILITY_BPS as i64)
                    || *delta_bps > (FEE_TIER_HIGH_VOLATILITY_BPS as i64)
                {
                    return Err(format!(
                        "FeeSurchargeBps delta_bps must be in -{}..={}",
                        FEE_TIER_HIGH_VOLATILITY_BPS, FEE_TIER_HIGH_VOLATILITY_BPS
                    ));
                }
            }
            Self::MinChainHeight { .. } => {}
            Self::CircuitBreakerBps { max_price_move_bps } => {
                if *max_price_move_bps == 0 || *max_price_move_bps > 10_000 {
                    return Err(
                        "CircuitBreakerBps max_price_move_bps must be in 1..=10000".to_string()
                    );
                }
            }
            Self::ProtocolCashbackBps { rebate_bps } => {
                if *rebate_bps == 0 || *rebate_bps > 5_000 {
                    return Err("ProtocolCashbackBps rebate_bps must be in 1..=5000".to_string());
                }
            }
            Self::EmitEvent { tag } => {
                let t = tag.trim();
                if t.is_empty() || t.len() > MAX_TAG_BYTES {
                    return Err(format!(
                        "EmitEvent tag length must be 1..={} bytes",
                        MAX_TAG_BYTES
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn from_json(v: &Value) -> Result<Self, String> {
        let kind = v
            .get("type")
            .or_else(|| v.get("rule"))
            .and_then(|x| x.as_str())
            .ok_or_else(|| "Missing rule 'type'".to_string())?
            .trim()
            .to_ascii_lowercase();

        let rule = match kind.as_str() {
            "max_slippage_bps" | "max_slippage" => {
                let max_bps = v
                    .get("max_bps")
                    .and_then(|x| x.as_u64())
                    .ok_or_else(|| "max_slippage_bps requires u64 'max_bps'".to_string())?;
                Self::MaxSlippageBps { max_bps }
            }
            "max_trade_size_bps" | "whale_guard" => {
                let max_pool_bps = v
                    .get("max_pool_bps")
                    .and_then(|x| x.as_u64())
                    .ok_or_else(|| "max_trade_size_bps requires u64 'max_pool_bps'".to_string())?;
                Self::MaxTradeSizeBps { max_pool_bps }
            }
            "cooldown_blocks" | "cooldown" => {
                let min_blocks = v
                    .get("min_blocks")
                    .and_then(|x| x.as_u64())
                    .ok_or_else(|| "cooldown_blocks requires u64 'min_blocks'".to_string())?;
                Self::CooldownBlocks { min_blocks }
            }
            "address_allowlist" | "allowlist" => {
                let arr = v
                    .get("addresses")
                    .and_then(|x| x.as_array())
                    .ok_or_else(|| "address_allowlist requires array 'addresses'".to_string())?;
                let addresses = arr
                    .iter()
                    .filter_map(|item| item.as_str().map(|s| s.trim().to_string()))
                    .collect();
                Self::AddressAllowlist { addresses }
            }
            "address_denylist" | "denylist" => {
                let arr = v
                    .get("addresses")
                    .and_then(|x| x.as_array())
                    .ok_or_else(|| "address_denylist requires array 'addresses'".to_string())?;
                let addresses = arr
                    .iter()
                    .filter_map(|item| item.as_str().map(|s| s.trim().to_string()))
                    .collect();
                Self::AddressDenylist { addresses }
            }
            "dynamic_fee_override" | "fee_override" => {
                let min_volume_atomic = v
                    .get("min_volume_atomic")
                    .and_then(|x| {
                        x.as_u64()
                            .map(|n| n as u128)
                            .or_else(|| x.as_str().and_then(|s| s.trim().parse::<u128>().ok()))
                    })
                    .ok_or_else(|| {
                        "dynamic_fee_override requires 'min_volume_atomic'".to_string()
                    })?;
                let fee_bps = v
                    .get("fee_bps")
                    .and_then(|x| x.as_u64())
                    .ok_or_else(|| "dynamic_fee_override requires u64 'fee_bps'".to_string())?;
                Self::DynamicFeeOverride {
                    min_volume_atomic,
                    fee_bps,
                }
            }
            "fee_surcharge_bps" | "fee_delta_bps" => {
                let delta_bps = v
                    .get("delta_bps")
                    .and_then(|x| x.as_i64())
                    .ok_or_else(|| "fee_surcharge_bps requires i64 'delta_bps'".to_string())?;
                Self::FeeSurchargeBps { delta_bps }
            }
            "min_chain_height" | "min_height" => {
                let min_height = v
                    .get("min_height")
                    .and_then(|x| x.as_u64())
                    .ok_or_else(|| "min_chain_height requires u64 'min_height'".to_string())?;
                Self::MinChainHeight { min_height }
            }
            "circuit_breaker_bps" | "circuit_breaker" => {
                let max_price_move_bps = v
                    .get("max_price_move_bps")
                    .and_then(|x| x.as_u64())
                    .ok_or_else(|| {
                        "circuit_breaker_bps requires u64 'max_price_move_bps'".to_string()
                    })?;
                Self::CircuitBreakerBps { max_price_move_bps }
            }
            "protocol_cashback_bps" | "cashback" => {
                let rebate_bps = v
                    .get("rebate_bps")
                    .and_then(|x| x.as_u64())
                    .ok_or_else(|| "protocol_cashback_bps requires u64 'rebate_bps'".to_string())?;
                Self::ProtocolCashbackBps { rebate_bps }
            }
            "emit_event" | "event" => {
                let tag = v
                    .get("tag")
                    .and_then(|x| x.as_str())
                    .ok_or_else(|| "emit_event requires string 'tag'".to_string())?
                    .trim()
                    .to_string();
                Self::EmitEvent { tag }
            }
            other => return Err(format!("Unsupported swap hook rule type '{}'", other)),
        };

        rule.validate()?;
        Ok(rule)
    }

    pub fn to_json(&self) -> Value {
        match self {
            Self::MaxSlippageBps { max_bps } => {
                json!({ "type": "max_slippage_bps", "max_bps": max_bps })
            }
            Self::MaxTradeSizeBps { max_pool_bps } => {
                json!({ "type": "max_trade_size_bps", "max_pool_bps": max_pool_bps })
            }
            Self::CooldownBlocks { min_blocks } => {
                json!({ "type": "cooldown_blocks", "min_blocks": min_blocks })
            }
            Self::AddressAllowlist { addresses } => {
                json!({ "type": "address_allowlist", "addresses": addresses })
            }
            Self::AddressDenylist { addresses } => {
                json!({ "type": "address_denylist", "addresses": addresses })
            }
            Self::DynamicFeeOverride {
                min_volume_atomic,
                fee_bps,
            } => json!({
                "type": "dynamic_fee_override",
                "min_volume_atomic": min_volume_atomic.to_string(),
                "fee_bps": fee_bps
            }),
            Self::FeeSurchargeBps { delta_bps } => {
                json!({ "type": "fee_surcharge_bps", "delta_bps": delta_bps })
            }
            Self::MinChainHeight { min_height } => {
                json!({ "type": "min_chain_height", "min_height": min_height })
            }
            Self::CircuitBreakerBps { max_price_move_bps } => {
                json!({ "type": "circuit_breaker_bps", "max_price_move_bps": max_price_move_bps })
            }
            Self::ProtocolCashbackBps { rebate_bps } => {
                json!({ "type": "protocol_cashback_bps", "rebate_bps": rebate_bps })
            }
            Self::EmitEvent { tag } => json!({ "type": "emit_event", "tag": tag }),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwapHook {
    pub hook_id: String,
    pub name: String,
    pub pool_id: String,
    pub owner: String,
    pub phase: HookPhase,
    pub priority: u32,
    pub enabled: bool,
    pub rules: Vec<HookRule>,
    pub execution_count: u64,
    pub revert_count: u64,
    pub last_executed_height: u64,
    pub created_height: u64,
}

impl SwapHook {
    pub fn to_json(&self) -> Value {
        json!({
            "hook_id": self.hook_id,
            "name": self.name,
            "pool_id": self.pool_id,
            "owner": self.owner,
            "phase": self.phase.as_str(),
            "priority": self.priority,
            "enabled": self.enabled,
            "rules": self.rules.iter().map(HookRule::to_json).collect::<Vec<_>>(),
            "execution_count": self.execution_count,
            "revert_count": self.revert_count,
            "last_executed_height": self.last_executed_height,
            "created_height": self.created_height
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SwapHookExecutionLog {
    pub hook_id: String,
    pub pool_id: String,
    pub phase: String,
    pub trader: String,
    pub allowed: bool,
    pub effective_fee_bps: u64,
    pub rebate_atomic: u128,
    pub events: Vec<String>,
    pub revert_reason: Option<String>,
    pub block_height: u64,
    pub timestamp: u64,
}

impl SwapHookExecutionLog {
    pub fn to_json(&self) -> Value {
        json!({
            "hook_id": self.hook_id,
            "pool_id": self.pool_id,
            "phase": self.phase,
            "trader": self.trader,
            "allowed": self.allowed,
            "effective_fee_bps": self.effective_fee_bps,
            "rebate_atomic": self.rebate_atomic.to_string(),
            "events": self.events,
            "revert_reason": self.revert_reason,
            "block_height": self.block_height,
            "timestamp": self.timestamp
        })
    }
}

#[derive(Debug, Clone)]
pub struct DexPool {
    pub pool_id: String,
    pub owner: String,
    pub token_a: String,
    pub token_b: String,
    pub reserve_a: u128,
    pub reserve_b: u128,
    pub total_lp_shares: u128,
    pub lp_balances: HashMap<String, u128>,
    pub lp_locks: HashMap<String, u64>,
    pub fee_config: FeeTierConfig,
    pub builder_address: String,
    pub founder_treasury_address: String,
    pub builder_fees_a: u128,
    pub builder_fees_b: u128,
    pub founder_fees_a: u128,
    pub founder_fees_b: u128,
    pub lp_fees_a: u128,
    pub lp_fees_b: u128,
    pub cumulative_volume_a: u128,
    pub cumulative_volume_b: u128,
    pub swap_count: u64,
    pub auto_dca_count: u64,
}

impl DexPool {
    pub fn new(
        pool_id: String,
        token_a: String,
        token_b: String,
        fee_config: FeeTierConfig,
        builder_address: String,
        founder_treasury_address: String,
    ) -> Result<Self, String> {
        let pid = pool_id.trim().to_string();
        let ta = token_a.trim().to_ascii_uppercase();
        let tb = token_b.trim().to_ascii_uppercase();
        if pid.is_empty() || ta.is_empty() || tb.is_empty() || ta == tb {
            return Err("Invalid pool_id or distinct token_a/token_b symbols".to_string());
        }
        Ok(Self {
            pool_id: pid,
            owner: builder_address.clone(),
            token_a: ta,
            token_b: tb,
            reserve_a: 0,
            reserve_b: 0,
            total_lp_shares: 0,
            lp_balances: HashMap::new(),
            lp_locks: HashMap::new(),
            fee_config,
            builder_address,
            founder_treasury_address,
            builder_fees_a: 0,
            builder_fees_b: 0,
            founder_fees_a: 0,
            founder_fees_b: 0,
            lp_fees_a: 0,
            lp_fees_b: 0,
            cumulative_volume_a: 0,
            cumulative_volume_b: 0,
            swap_count: 0,
            auto_dca_count: 0,
        })
    }

    pub fn integer_sqrt_u128(n: u128) -> u128 {
        if n < 2 {
            return n;
        }
        let mut x0 = 1u128 << ((128 - n.leading_zeros() + 1) / 2);
        loop {
            let x1 = (x0 + n / x0) / 2;
            if x1 >= x0 {
                return x0;
            }
            x0 = x1;
        }
    }

    pub fn mul_u128_wide(a: u128, b: u128) -> (u128, u128) {
        let a_lo = a & 0xFFFF_FFFF_FFFF_FFFF;
        let a_hi = a >> 64;
        let b_lo = b & 0xFFFF_FFFF_FFFF_FFFF;
        let b_hi = b >> 64;

        let p0 = a_lo * b_lo;
        let p1 = a_lo * b_hi;
        let p2 = a_hi * b_lo;
        let p3 = a_hi * b_hi;

        let cy = ((p0 >> 64) + (p1 & 0xFFFF_FFFF_FFFF_FFFF) + (p2 & 0xFFFF_FFFF_FFFF_FFFF)) >> 64;
        let lo = p0.wrapping_add(p1 << 64).wrapping_add(p2 << 64);
        let hi = p3 + (p1 >> 64) + (p2 >> 64) + cy;
        (hi, lo)
    }

    /// Exact unsigned 256-bit / 128-bit division without precision loss or premature u128 overflow.
    pub fn div_u256_by_u128(hi: u128, lo: u128, denom: u128) -> Result<u128, String> {
        if denom == 0 {
            return Err("Division by zero".to_string());
        }
        if hi == 0 {
            return Ok(lo / denom);
        }
        if hi >= denom {
            return Err("256-bit division quotient overflows u128".to_string());
        }
        let mut rem = hi;
        let mut quot = 0u128;
        for bit in (0..128).rev() {
            let next_bit = (lo >> bit) & 1;
            let carry = rem >> 127;
            rem = (rem << 1) | next_bit;
            quot <<= 1;
            if carry != 0 || rem >= denom {
                rem = rem.wrapping_sub(denom);
                quot |= 1;
            }
        }
        Ok(quot)
    }

    /// Computes `floor(a * b / denom)` using full 256-bit intermediate product.
    pub fn mul_div_u256(a: u128, b: u128, denom: u128) -> Result<u128, String> {
        let (hi, lo) = Self::mul_u128_wide(a, b);
        Self::div_u256_by_u128(hi, lo, denom)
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

    /// Computes `|p1 - p2| * 10_000 / p2` in 256-bit arithmetic so extreme reserve ratios
    /// never truncate spot prices to zero and bypass price-impact circuit breakers.
    pub fn ratio_bps_u256(p1: (u128, u128), p2: (u128, u128)) -> u64 {
        if p2 == (0, 0) {
            return 0;
        }
        let diff = if p1 >= p2 {
            Self::sub_u256(p1, p2)
        } else {
            Self::sub_u256(p2, p1)
        };
        if diff == (0, 0) {
            return 0;
        }
        let mut shift = if p2.0 > 0 {
            128 - p2.0.leading_zeros()
        } else {
            0
        };
        let mut d_scaled = Self::shr_u256(diff, shift);
        let mut p2_scaled = Self::shr_u256(p2, shift);
        while p2_scaled.1 == 0 && shift > 0 {
            shift -= 1;
            d_scaled = Self::shr_u256(diff, shift);
            p2_scaled = Self::shr_u256(p2, shift);
        }
        let p2_denom = p2_scaled.1.max(1);
        if d_scaled.0 > 0 {
            // Trade shifted price by > 2^128x — saturate to u64::MAX bps.
            return u64::MAX;
        }
        match Self::mul_div_u256(d_scaled.1, BPS_DENOMINATOR, p2_denom) {
            Ok(bps) => bps.min(u64::MAX as u128) as u64,
            Err(_) => u64::MAX,
        }
    }

    pub fn spot_price_fp8(&self) -> u128 {
        if self.reserve_a == 0 {
            return 0;
        }
        self.reserve_b
            .saturating_mul(ATOMIC_UNITS_PER_EQX)
            / self.reserve_a
    }

    pub fn add_liquidity(
        &mut self,
        provider: &str,
        amount_a: u128,
        amount_b: u128,
        lock_until_height: Option<u64>,
    ) -> Result<u128, String> {
        let clean_provider = provider.trim();
        if clean_provider.is_empty() || amount_a == 0 || amount_b == 0 {
            return Err("Provider and liquidity amounts must be non-empty and > 0".to_string());
        }

        let minted_shares = if self.total_lp_shares == 0 {
            let product = amount_a
                .checked_mul(amount_b)
                .ok_or_else(|| "Initial liquidity product overflow".to_string())?;
            let gross = Self::integer_sqrt_u128(product);
            if gross <= MINIMUM_LIQUIDITY_LOCK {
                return Err(format!(
                    "Initial liquidity geometric mean ({}) must exceed MINIMUM_LIQUIDITY_LOCK ({})",
                    gross, MINIMUM_LIQUIDITY_LOCK
                ));
            }
            let user_shares = gross - MINIMUM_LIQUIDITY_LOCK;
            self.reserve_a = amount_a;
            self.reserve_b = amount_b;
            self.total_lp_shares = gross;
            self.lp_balances
                .insert("BURN_RESERVE_LOCK".to_string(), MINIMUM_LIQUIDITY_LOCK);
            self.lp_balances
                .insert(clean_provider.to_string(), user_shares);
            self.fee_config.last_spot_fp8 = self.spot_price_fp8();
            user_shares
        } else {
            let shares_a = Self::mul_div_u256(amount_a, self.total_lp_shares, self.reserve_a)
                .map_err(|e| format!("LP share calculation error on token_a: {}", e))?;
            let shares_b = Self::mul_div_u256(amount_b, self.total_lp_shares, self.reserve_b)
                .map_err(|e| format!("LP share calculation error on token_b: {}", e))?;
            let minted = shares_a.min(shares_b);
            if minted == 0 {
                return Err("Deposit amounts too small to mint 1 LP share".to_string());
            }
            self.reserve_a = self
                .reserve_a
                .checked_add(amount_a)
                .ok_or_else(|| "Reserve A overflow".to_string())?;
            self.reserve_b = self
                .reserve_b
                .checked_add(amount_b)
                .ok_or_else(|| "Reserve B overflow".to_string())?;
            self.total_lp_shares = self
                .total_lp_shares
                .checked_add(minted)
                .ok_or_else(|| "Total LP shares overflow".to_string())?;
            let cur = self.lp_balances.get(clean_provider).copied().unwrap_or(0);
            self.lp_balances.insert(
                clean_provider.to_string(),
                cur.checked_add(minted)
                    .ok_or_else(|| "User LP balance overflow".to_string())?,
            );
            minted
        };

        if let Some(unlock_h) = lock_until_height {
            let existing = self.lp_locks.get(clean_provider).copied().unwrap_or(0);
            self.lp_locks
                .insert(clean_provider.to_string(), existing.max(unlock_h));
        }

        Ok(minted_shares)
    }

    pub fn remove_liquidity(
        &mut self,
        provider: &str,
        lp_shares_to_burn: u128,
        current_height: u64,
    ) -> Result<(u128, u128), String> {
        let clean_provider = provider.trim();
        if clean_provider == "BURN_RESERVE_LOCK" {
            return Err("Permanently locked minimum liquidity cannot be withdrawn".to_string());
        }
        if let Some(&unlock_h) = self.lp_locks.get(clean_provider) {
            if current_height < unlock_h {
                return Err(format!(
                    "LP shares locked until block #{} (current height #{})",
                    unlock_h, current_height
                ));
            }
        }
        if lp_shares_to_burn == 0 || self.total_lp_shares == 0 {
            return Err("Invalid LP burn amount".to_string());
        }
        let user_shares = self.lp_balances.get(clean_provider).copied().unwrap_or(0);
        if user_shares < lp_shares_to_burn {
            return Err("Insufficient LP share balance".to_string());
        }

        let out_a = lp_shares_to_burn
            .checked_mul(self.reserve_a)
            .ok_or_else(|| "Withdrawal calculation overflow on token_a".to_string())?
            / self.total_lp_shares;
        let out_b = lp_shares_to_burn
            .checked_mul(self.reserve_b)
            .ok_or_else(|| "Withdrawal calculation overflow on token_b".to_string())?
            / self.total_lp_shares;
        if out_a == 0 || out_b == 0 {
            return Err("Withdrawn token amounts round to zero".to_string());
        }

        self.reserve_a = self
            .reserve_a
            .checked_sub(out_a)
            .ok_or_else(|| "Reserve A underflow".to_string())?;
        self.reserve_b = self
            .reserve_b
            .checked_sub(out_b)
            .ok_or_else(|| "Reserve B underflow".to_string())?;
        self.total_lp_shares = self
            .total_lp_shares
            .checked_sub(lp_shares_to_burn)
            .ok_or_else(|| "Total LP shares underflow".to_string())?;
        let next_user_shares = user_shares
            .checked_sub(lp_shares_to_burn)
            .ok_or_else(|| "User LP share balance underflow".to_string())?;
        if next_user_shares == 0 {
            self.lp_balances.remove(clean_provider);
        } else {
            self.lp_balances
                .insert(clean_provider.to_string(), next_user_shares);
        }
        Ok((out_a, out_b))
    }

    pub fn reserves_for_input(&self, input_token: &str) -> Result<(bool, u128, u128), String> {
        let norm = input_token.trim().to_ascii_uppercase();
        if norm == self.token_a {
            Ok((true, self.reserve_a, self.reserve_b))
        } else if norm == self.token_b {
            Ok((false, self.reserve_b, self.reserve_a))
        } else {
            Err(format!(
                "Unsupported token '{}' for pool '{}' ({}/{})",
                input_token, self.pool_id, self.token_a, self.token_b
            ))
        }
    }

    pub fn compute_quote_with_fee(
        &self,
        input_token: &str,
        amount_in: u128,
        effective_fee_bps: u64,
    ) -> Result<SwapQuoteBreakdown, String> {
        if amount_in == 0 {
            return Err("Swap amount_in must be > 0".to_string());
        }
        let (is_a_to_b, reserve_in, reserve_out) = self.reserves_for_input(input_token)?;
        if reserve_in == 0 || reserve_out == 0 {
            return Err("Pool has zero liquidity".to_string());
        }
        let fee_bps = (effective_fee_bps as u128).min(BPS_DENOMINATOR - 1);
        let fee_multiplier = BPS_DENOMINATOR - fee_bps;

        let input_after_fee = amount_in
            .checked_mul(fee_multiplier)
            .ok_or_else(|| "Swap fee multiplication overflow".to_string())?;
        let denominator = reserve_in
            .checked_mul(BPS_DENOMINATOR)
            .ok_or_else(|| "Swap denominator overflow".to_string())?
            .checked_add(input_after_fee)
            .ok_or_else(|| "Swap denominator addition overflow".to_string())?;

        let amount_out = Self::mul_div_u256(input_after_fee, reserve_out, denominator)
            .map_err(|e| format!("Swap constant-product calculation overflow: {}", e))?;
        if amount_out == 0 || amount_out >= reserve_out {
            return Err("Swap output is zero or drains entire reserve".to_string());
        }

        // Anti-Whale Circuit Breaker: reject any single swap draining > 5% of pool output reserve
        let drain_lhs = amount_out
            .checked_mul(BPS_DENOMINATOR)
            .ok_or_else(|| "Drain check overflow".to_string())?;
        let drain_rhs = reserve_out
            .checked_mul(ANTI_WHALE_MAX_DRAIN_BPS)
            .ok_or_else(|| "Drain threshold overflow".to_string())?;
        let drain_bps = (drain_lhs / reserve_out) as u64;

        // Exact 3-way split: 50% LP Reserve, 33.33% Builder, 16.67% Founder Treasury
        let total_fee_atomic = Self::mul_div_u256(amount_in, fee_bps, BPS_DENOMINATOR)?;
        let lp_fee_atomic = Self::mul_div_u256(total_fee_atomic, SPLIT_LP_BPS, BPS_DENOMINATOR)?;
        let builder_fee_atomic =
            Self::mul_div_u256(total_fee_atomic, SPLIT_BUILDER_BPS, BPS_DENOMINATOR)?;
        let founder_fee_atomic = total_fee_atomic
            .saturating_sub(lp_fee_atomic)
            .saturating_sub(builder_fee_atomic);

        let external_fee_out = builder_fee_atomic.saturating_add(founder_fee_atomic);
        let pool_in_credit = amount_in
            .checked_sub(external_fee_out)
            .ok_or_else(|| "External fee exceeds input".to_string())?;

        let (new_a, new_b) = if is_a_to_b {
            (
                self.reserve_a
                    .checked_add(pool_in_credit)
                    .ok_or_else(|| "Reserve A overflow".to_string())?,
                self.reserve_b
                    .checked_sub(amount_out)
                    .ok_or_else(|| "Reserve B underflow".to_string())?,
            )
        } else {
            (
                self.reserve_a
                    .checked_sub(amount_out)
                    .ok_or_else(|| "Reserve A underflow".to_string())?,
                self.reserve_b
                    .checked_add(pool_in_credit)
                    .ok_or_else(|| "Reserve B overflow".to_string())?,
            )
        };

        let spot_after = if new_a > 0 {
            Self::mul_div_u256(new_b, ATOMIC_UNITS_PER_EQX, new_a).unwrap_or(u128::MAX)
        } else {
            0
        };
        let price_impact_bps = Self::ratio_bps_u256(
            Self::mul_u128_wide(new_b, self.reserve_a),
            Self::mul_u128_wide(self.reserve_b, new_a),
        );

        Ok(SwapQuoteBreakdown {
            is_a_to_b,
            amount_out,
            total_fee_atomic,
            lp_fee_atomic,
            builder_fee_atomic,
            founder_fee_atomic,
            reserve_drain_bps: drain_bps,
            exceeds_5pct_circuit_breaker: drain_lhs > drain_rhs,
            price_impact_bps,
            new_reserve_a: new_a,
            new_reserve_b: new_b,
            spot_after_fp8: spot_after,
        })
    }

    pub fn to_json(&self, mempool_pending_count: usize) -> Value {
        let sample_in = self.reserve_a / 100;
        let eff_fee = self
            .fee_config
            .compute_effective_fee_bps(sample_in, self.reserve_a, mempool_pending_count);
        json!({
            "pool_id": self.pool_id,
            "owner": self.owner,
            "token_a": self.token_a,
            "token_b": self.token_b,
            "reserve_a_atomic": self.reserve_a.to_string(),
            "reserve_b_atomic": self.reserve_b.to_string(),
            "spot_price_fp8": self.spot_price_fp8().to_string(),
            "total_lp_shares": self.total_lp_shares.to_string(),
            "fee_tier": self.fee_config.to_json(eff_fee),
            "builder_address": self.builder_address,
            "founder_treasury_address": self.founder_treasury_address,
            "accrued_fees": {
                "lp_fees_a_atomic": self.lp_fees_a.to_string(),
                "lp_fees_b_atomic": self.lp_fees_b.to_string(),
                "builder_fees_a_atomic": self.builder_fees_a.to_string(),
                "builder_fees_b_atomic": self.builder_fees_b.to_string(),
                "founder_fees_a_atomic": self.founder_fees_a.to_string(),
                "founder_fees_b_atomic": self.founder_fees_b.to_string()
            },
            "cumulative_volume_a_atomic": self.cumulative_volume_a.to_string(),
            "cumulative_volume_b_atomic": self.cumulative_volume_b.to_string(),
            "swap_count": self.swap_count,
            "auto_dca_count": self.auto_dca_count
        })
    }
}

#[derive(Debug, Clone)]
pub struct SwapQuoteBreakdown {
    pub is_a_to_b: bool,
    pub amount_out: u128,
    pub total_fee_atomic: u128,
    pub lp_fee_atomic: u128,
    pub builder_fee_atomic: u128,
    pub founder_fee_atomic: u128,
    pub reserve_drain_bps: u64,
    pub exceeds_5pct_circuit_breaker: bool,
    pub price_impact_bps: u64,
    pub new_reserve_a: u128,
    pub new_reserve_b: u128,
    pub spot_after_fp8: u128,
}

#[derive(Debug, Clone)]
pub struct SwapSimulationResult {
    pub allowed: bool,
    pub revert_reason: Option<String>,
    pub pool_id: String,
    pub hook_id: String,
    pub auto_dca: bool,
    pub input_token: String,
    pub output_token: String,
    pub base_dynamic_fee_bps: u64,
    pub effective_fee_bps: u64,
    pub amount_in_atomic: u128,
    pub amount_out_atomic: u128,
    pub total_fee_atomic: u128,
    pub lp_fee_atomic: u128,
    pub builder_fee_atomic: u128,
    pub founder_fee_atomic: u128,
    pub builder_address: String,
    pub founder_treasury_address: String,
    pub rebate_atomic: u128,
    pub price_impact_bps: u64,
    pub reserve_drain_bps: u64,
    pub triggered_hooks: Vec<String>,
    pub emitted_events: Vec<String>,
    pub hook_logs: Vec<SwapHookExecutionLog>,
    pub quote: SwapQuoteBreakdown,
}

pub fn validate_requested_hook_id(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok("standard".to_string());
    }
    match trimmed {
        "standard" | "anti_whale_2pct" | "auto_dca" => Ok(trimmed.to_string()),
        s if s.starts_with("hook_") && s.len() > 5 => Ok(s.to_string()),
        s if s.starts_with('@') || s.ends_with(".eqx") => {
            let norm = normalize_eqx_name(s)?;
            Ok(format!("@{}.eqx", norm))
        }
        other => Err(format!(
            "Unsupported hook_id '{}': expected 'standard', 'anti_whale_2pct', 'auto_dca', '@name.eqx' handle, or registered hook_* ID",
            other
        )),
    }
}

#[derive(Clone)]
pub struct TestnetDexEngine {
    pub default_builder_address: String,
    pub default_founder_treasury_address: String,
    pub pools: BTreeMap<String, DexPool>,
    pub token_balances: HashMap<(String, [u8; 20]), u128>,
    pub community_vault: CommunityLiquidityVault,
    pub hooks: BTreeMap<String, SwapHook>,
    pub trader_last_swap_height: HashMap<(String, String), u64>,
    pub trader_rebates: HashMap<String, u128>,
    pub dca_executions: HashMap<(String, String), u64>,
    pub hook_logs: Vec<SwapHookExecutionLog>,
    pub used_hook_auth_nonces: HashSet<([u8; 32], u64)>,
    pub hook_auth_nonce_order: VecDeque<([u8; 32], u64)>,
    pub used_defi_auth_nonces: HashSet<([u8; 32], u64)>,
    pub defi_auth_nonce_order: VecDeque<([u8; 32], u64)>,
    hook_nonce: u64,
}

impl TestnetDexEngine {
    pub fn new_with_testnet_defaults(
        default_builder_address: String,
        default_founder_treasury_address: String,
    ) -> Self {
        let mut community_vault = CommunityLiquidityVault::new(
            "EQX".to_string(),
            default_founder_treasury_address.clone(),
            Some(10_000_000 * ATOMIC_UNITS_PER_EQX),
        );
        let _ = community_vault.deposit(
            "EQX_TESTNET_GENESIS_VAULT_LP",
            100_000 * ATOMIC_UNITS_PER_EQX,
            0,
        );

        let mut engine = Self {
            default_builder_address: default_builder_address.clone(),
            default_founder_treasury_address: default_founder_treasury_address.clone(),
            pools: BTreeMap::new(),
            token_balances: HashMap::new(),
            community_vault,
            hooks: BTreeMap::new(),
            trader_last_swap_height: HashMap::new(),
            trader_rebates: HashMap::new(),
            dca_executions: HashMap::new(),
            hook_logs: Vec::new(),
            used_hook_auth_nonces: HashSet::new(),
            hook_auth_nonce_order: VecDeque::new(),
            used_defi_auth_nonces: HashSet::new(),
            defi_auth_nonce_order: VecDeque::new(),
            hook_nonce: 0,
        };

        // Pre-seed canonical EQX_USDT pool on Testnet with Standard (30 bps) fee tier.
        let mut eqx_usdt = DexPool::new(
            "EQX_USDT".to_string(),
            "EQX".to_string(),
            "USDT".to_string(),
            FeeTierPreset::Standard.default_config(true),
            default_builder_address,
            default_founder_treasury_address,
        )
        .expect("default EQX_USDT pool");
        let _ = eqx_usdt.add_liquidity(
            "EQX_TESTNET_GENESIS_LP",
            100_000 * ATOMIC_UNITS_PER_EQX,
            50_000 * ATOMIC_UNITS_PER_EQX,
            None,
        );
        engine.pools.insert("EQX_USDT".to_string(), eqx_usdt);
        engine
    }

    pub fn new_empty() -> Self {
        Self {
            default_builder_address: String::new(),
            default_founder_treasury_address: String::new(),
            pools: BTreeMap::new(),
            token_balances: HashMap::new(),
            community_vault: CommunityLiquidityVault::new("EQX".to_string(), String::new(), None),
            hooks: BTreeMap::new(),
            trader_last_swap_height: HashMap::new(),
            trader_rebates: HashMap::new(),
            dca_executions: HashMap::new(),
            hook_logs: Vec::new(),
            used_hook_auth_nonces: HashSet::new(),
            hook_auth_nonce_order: VecDeque::new(),
            used_defi_auth_nonces: HashSet::new(),
            defi_auth_nonce_order: VecDeque::new(),
            hook_nonce: 0,
        }
    }

    pub fn token_balance_of(&self, symbol: &str, owner_h160: &[u8; 20]) -> u128 {
        self.token_balances
            .get(&(symbol.trim().to_ascii_uppercase(), *owner_h160))
            .copied()
            .unwrap_or(0)
    }

    pub fn credit_token_balance(
        &mut self,
        symbol: &str,
        owner_h160: [u8; 20],
        amount: u128,
    ) -> Result<u128, String> {
        let sym = symbol.trim().to_ascii_uppercase();
        if sym.is_empty() {
            return Err("Token symbol cannot be empty".to_string());
        }
        let cur = self.token_balance_of(&sym, &owner_h160);
        let next = cur
            .checked_add(amount)
            .ok_or_else(|| format!("{} token balance overflow", sym))?;
        self.token_balances.insert((sym, owner_h160), next);
        Ok(next)
    }

    pub fn debit_token_balance(
        &mut self,
        symbol: &str,
        owner_h160: &[u8; 20],
        amount: u128,
    ) -> Result<u128, String> {
        let sym = symbol.trim().to_ascii_uppercase();
        let cur = self.token_balance_of(&sym, owner_h160);
        let next = cur.checked_sub(amount).ok_or_else(|| {
            format!(
                "Insufficient {} balance: available {}, required {}",
                sym, cur, amount
            )
        })?;
        if next == 0 {
            self.token_balances.remove(&(sym, *owner_h160));
        } else {
            self.token_balances.insert((sym, *owner_h160), next);
        }
        Ok(next)
    }

    pub fn create_pool(
        &mut self,
        pool_id: &str,
        token_a: &str,
        token_b: &str,
        fee_config: FeeTierConfig,
        builder_address: Option<String>,
        founder_treasury_address: Option<String>,
    ) -> Result<&DexPool, String> {
        self.create_pool_with_owner(
            pool_id,
            token_a,
            token_b,
            fee_config,
            None,
            builder_address,
            founder_treasury_address,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn create_pool_with_owner(
        &mut self,
        pool_id: &str,
        token_a: &str,
        token_b: &str,
        fee_config: FeeTierConfig,
        owner_address: Option<String>,
        builder_address: Option<String>,
        founder_treasury_address: Option<String>,
    ) -> Result<&DexPool, String> {
        let pid = pool_id.trim().to_string();
        if self.pools.contains_key(&pid) {
            return Err(format!("Pool '{}' already exists", pid));
        }
        let b_addr = builder_address.unwrap_or_else(|| self.default_builder_address.clone());
        let f_addr =
            founder_treasury_address.unwrap_or_else(|| self.default_founder_treasury_address.clone());
        let mut pool = DexPool::new(
            pid.clone(),
            token_a.to_string(),
            token_b.to_string(),
            fee_config,
            b_addr,
            f_addr,
        )?;
        if let Some(owner) = owner_address {
            let clean_owner = owner.trim();
            if !clean_owner.is_empty() {
                pool.owner = clean_owner.to_string();
            }
        }
        self.pools.insert(pid.clone(), pool);
        Ok(self.pools.get(&pid).unwrap())
    }

    pub fn set_pool_fee_tier(
        &mut self,
        pool_id: &str,
        fee_config: FeeTierConfig,
    ) -> Result<&DexPool, String> {
        let pool = self
            .pools
            .get_mut(pool_id.trim())
            .ok_or_else(|| format!("Pool '{}' not found", pool_id))?;
        let preserved_vol = pool.fee_config.volatility_ema_bps;
        let preserved_spot = pool.fee_config.last_spot_fp8;
        pool.fee_config = fee_config;
        pool.fee_config.volatility_ema_bps = preserved_vol;
        pool.fee_config.last_spot_fp8 = preserved_spot;
        Ok(pool)
    }

    fn push_lp_str(buf: &mut Vec<u8>, s: &str) {
        let bytes = s.as_bytes();
        buf.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        buf.extend_from_slice(bytes);
    }

    pub fn hook_register_payload(
        chain_id: u64,
        pool_id: &str,
        name: &str,
        owner: &str,
        phase: HookPhase,
        custom_hook_id: Option<&str>,
        nonce: u64,
    ) -> Vec<u8> {
        let mut buf = Vec::with_capacity(128);
        buf.extend_from_slice(b"EQX_HOOK_REGISTER_V1");
        buf.extend_from_slice(&chain_id.to_le_bytes());
        Self::push_lp_str(&mut buf, pool_id.trim());
        Self::push_lp_str(&mut buf, name.trim());
        Self::push_lp_str(&mut buf, owner.trim());
        Self::push_lp_str(&mut buf, phase.as_str());
        Self::push_lp_str(&mut buf, custom_hook_id.map(str::trim).unwrap_or(""));
        buf.extend_from_slice(&nonce.to_le_bytes());
        buf
    }

    pub fn hook_toggle_payload(
        chain_id: u64,
        hook_id: &str,
        enabled: bool,
        nonce: u64,
    ) -> Vec<u8> {
        let mut buf = Vec::with_capacity(96);
        buf.extend_from_slice(b"EQX_HOOK_TOGGLE_V1");
        buf.extend_from_slice(&chain_id.to_le_bytes());
        Self::push_lp_str(&mut buf, hook_id.trim());
        buf.push(u8::from(enabled));
        buf.extend_from_slice(&nonce.to_le_bytes());
        buf
    }

    pub fn hook_remove_payload(chain_id: u64, hook_id: &str, nonce: u64) -> Vec<u8> {
        let mut buf = Vec::with_capacity(96);
        buf.extend_from_slice(b"EQX_HOOK_REMOVE_V1");
        buf.extend_from_slice(&chain_id.to_le_bytes());
        Self::push_lp_str(&mut buf, hook_id.trim());
        buf.extend_from_slice(&nonce.to_le_bytes());
        buf
    }

    fn verify_hook_owner_signature(
        &self,
        expected_owner_h160: &[u8; 20],
        owner_pubkey: &[u8; 32],
        payload: &[u8],
        owner_signature: &[u8; 64],
        nonce: u64,
    ) -> Result<(), String> {
        if hash160(owner_pubkey) != *expected_owner_h160 {
            return Err("Owner public key does not match hook owner address".to_string());
        }
        verify_canonical(
            owner_pubkey,
            DOMAIN_SWAP_HOOK_AUTH_V1,
            payload,
            owner_signature,
        )
        .map_err(|_| "Invalid Ed25519 hook owner signature".to_string())?;
        if self.used_hook_auth_nonces.contains(&(*owner_pubkey, nonce)) {
            return Err("Replay rejected: hook authorization nonce already used".to_string());
        }
        Ok(())
    }

    fn record_hook_auth_nonce(&mut self, owner_pubkey: [u8; 32], nonce: u64) {
        let key = (owner_pubkey, nonce);
        if self.used_hook_auth_nonces.contains(&key) {
            return;
        }
        while self.used_hook_auth_nonces.len() >= MAX_HOOK_AUTH_NONCES {
            if let Some(oldest) = self.hook_auth_nonce_order.pop_front() {
                self.used_hook_auth_nonces.remove(&oldest);
            } else {
                break;
            }
        }
        if self.used_hook_auth_nonces.insert(key) {
            self.hook_auth_nonce_order.push_back(key);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn defi_create_pool_payload(
        chain_id: u64,
        pool_id: &str,
        token_a: &str,
        token_b: &str,
        creator: &str,
        base_fee_bps: u64,
        dynamic_enabled: bool,
        builder_address: &str,
        founder_treasury_address: &str,
        init_a: u128,
        init_b: u128,
        nonce: u64,
        expiry: u64,
    ) -> Vec<u8> {
        let mut buf = Vec::with_capacity(256);
        buf.extend_from_slice(b"EQX_DEFI_CREATE_POOL_V1");
        buf.extend_from_slice(&chain_id.to_le_bytes());
        Self::push_lp_str(&mut buf, pool_id.trim());
        Self::push_lp_str(&mut buf, &token_a.trim().to_ascii_uppercase());
        Self::push_lp_str(&mut buf, &token_b.trim().to_ascii_uppercase());
        Self::push_lp_str(&mut buf, creator.trim());
        buf.extend_from_slice(&base_fee_bps.to_le_bytes());
        buf.push(u8::from(dynamic_enabled));
        Self::push_lp_str(&mut buf, builder_address.trim());
        Self::push_lp_str(&mut buf, founder_treasury_address.trim());
        buf.extend_from_slice(&init_a.to_le_bytes());
        buf.extend_from_slice(&init_b.to_le_bytes());
        buf.extend_from_slice(&nonce.to_le_bytes());
        buf.extend_from_slice(&expiry.to_le_bytes());
        buf
    }

    pub fn defi_set_fee_tier_payload(
        chain_id: u64,
        pool_id: &str,
        actor: &str,
        base_fee_bps: u64,
        dynamic_enabled: bool,
        nonce: u64,
        expiry: u64,
    ) -> Vec<u8> {
        let mut buf = Vec::with_capacity(128);
        buf.extend_from_slice(b"EQX_DEFI_SET_FEE_TIER_V1");
        buf.extend_from_slice(&chain_id.to_le_bytes());
        Self::push_lp_str(&mut buf, pool_id.trim());
        Self::push_lp_str(&mut buf, actor.trim());
        buf.extend_from_slice(&base_fee_bps.to_le_bytes());
        buf.push(u8::from(dynamic_enabled));
        buf.extend_from_slice(&nonce.to_le_bytes());
        buf.extend_from_slice(&expiry.to_le_bytes());
        buf
    }

    #[allow(clippy::too_many_arguments)]
    pub fn defi_add_liquidity_payload(
        chain_id: u64,
        pool_id: &str,
        provider: &str,
        amount_a: u128,
        amount_b: u128,
        lock_until_height: Option<u64>,
        nonce: u64,
        expiry: u64,
    ) -> Vec<u8> {
        let mut buf = Vec::with_capacity(160);
        buf.extend_from_slice(b"EQX_DEFI_ADD_LIQUIDITY_V1");
        buf.extend_from_slice(&chain_id.to_le_bytes());
        Self::push_lp_str(&mut buf, pool_id.trim());
        Self::push_lp_str(&mut buf, provider.trim());
        buf.extend_from_slice(&amount_a.to_le_bytes());
        buf.extend_from_slice(&amount_b.to_le_bytes());
        match lock_until_height {
            Some(h) => {
                buf.push(1);
                buf.extend_from_slice(&h.to_le_bytes());
            }
            None => {
                buf.push(0);
                buf.extend_from_slice(&0u64.to_le_bytes());
            }
        }
        buf.extend_from_slice(&nonce.to_le_bytes());
        buf.extend_from_slice(&expiry.to_le_bytes());
        buf
    }

    pub fn defi_remove_liquidity_payload(
        chain_id: u64,
        pool_id: &str,
        provider: &str,
        lp_shares: u128,
        nonce: u64,
        expiry: u64,
    ) -> Vec<u8> {
        let mut buf = Vec::with_capacity(128);
        buf.extend_from_slice(b"EQX_DEFI_REMOVE_LIQUIDITY_V1");
        buf.extend_from_slice(&chain_id.to_le_bytes());
        Self::push_lp_str(&mut buf, pool_id.trim());
        Self::push_lp_str(&mut buf, provider.trim());
        buf.extend_from_slice(&lp_shares.to_le_bytes());
        buf.extend_from_slice(&nonce.to_le_bytes());
        buf.extend_from_slice(&expiry.to_le_bytes());
        buf
    }

    #[allow(clippy::too_many_arguments)]
    pub fn defi_execute_swap_payload(
        chain_id: u64,
        pool_id: &str,
        input_token: &str,
        amount_in: u128,
        min_out: u128,
        hook_id: &str,
        trader: &str,
        fee_tier_bps: Option<u64>,
        nonce: u64,
        expiry: u64,
    ) -> Vec<u8> {
        let mut buf = Vec::with_capacity(192);
        buf.extend_from_slice(b"EQX_DEFI_EXECUTE_SWAP_V1");
        buf.extend_from_slice(&chain_id.to_le_bytes());
        Self::push_lp_str(&mut buf, pool_id.trim());
        Self::push_lp_str(&mut buf, &input_token.trim().to_ascii_uppercase());
        buf.extend_from_slice(&amount_in.to_le_bytes());
        buf.extend_from_slice(&min_out.to_le_bytes());
        Self::push_lp_str(&mut buf, hook_id.trim());
        Self::push_lp_str(&mut buf, trader.trim());
        match fee_tier_bps {
            Some(bps) => {
                buf.push(1);
                buf.extend_from_slice(&bps.to_le_bytes());
            }
            None => {
                buf.push(0);
                buf.extend_from_slice(&0u64.to_le_bytes());
            }
        }
        buf.extend_from_slice(&nonce.to_le_bytes());
        buf.extend_from_slice(&expiry.to_le_bytes());
        buf
    }

    #[allow(clippy::too_many_arguments)]
    pub fn defi_create_launch_payload(
        chain_id: u64,
        mode: &str,
        quote_asset: &str,
        name: &str,
        symbol: &str,
        decimals: u8,
        creator: &str,
        total_supply_atomic: u128,
        sale_allocation_atomic: u128,
        lp_allocation_atomic: u128,
        soft_cap_eqx_atomic: u128,
        hard_cap_eqx_atomic: u128,
        min_contribution_atomic: u128,
        max_contribution_atomic: u128,
        initial_eqx_liquidity_atomic: u128,
        lp_lock_blocks: u64,
        vesting_lock_secs: u64,
        creator_fee_bps: u64,
        builder_fee_bps: u64,
        anti_snipe_max_bps: u64,
        anti_snipe_cooldown_blocks: u64,
        start_height: Option<u64>,
        end_height: Option<u64>,
        start_timestamp: Option<u64>,
        duration_secs: Option<u64>,
        end_timestamp: Option<u64>,
        nonce: u64,
        expiry: u64,
    ) -> Vec<u8> {
        let mut buf = Vec::with_capacity(384);
        buf.extend_from_slice(b"EQX_LAUNCH_CREATE_V1");
        buf.extend_from_slice(&chain_id.to_le_bytes());
        Self::push_lp_str(&mut buf, &mode.trim().to_ascii_lowercase());
        Self::push_lp_str(&mut buf, quote_asset.trim());
        Self::push_lp_str(&mut buf, name.trim());
        Self::push_lp_str(&mut buf, &symbol.trim().to_ascii_uppercase());
        buf.push(decimals);
        Self::push_lp_str(&mut buf, creator.trim());
        buf.extend_from_slice(&total_supply_atomic.to_le_bytes());
        buf.extend_from_slice(&sale_allocation_atomic.to_le_bytes());
        buf.extend_from_slice(&lp_allocation_atomic.to_le_bytes());
        buf.extend_from_slice(&soft_cap_eqx_atomic.to_le_bytes());
        buf.extend_from_slice(&hard_cap_eqx_atomic.to_le_bytes());
        buf.extend_from_slice(&min_contribution_atomic.to_le_bytes());
        buf.extend_from_slice(&max_contribution_atomic.to_le_bytes());
        buf.extend_from_slice(&initial_eqx_liquidity_atomic.to_le_bytes());
        buf.extend_from_slice(&lp_lock_blocks.to_le_bytes());
        buf.extend_from_slice(&vesting_lock_secs.to_le_bytes());
        buf.extend_from_slice(&creator_fee_bps.to_le_bytes());
        buf.extend_from_slice(&builder_fee_bps.to_le_bytes());
        buf.extend_from_slice(&anti_snipe_max_bps.to_le_bytes());
        buf.extend_from_slice(&anti_snipe_cooldown_blocks.to_le_bytes());
        for opt in [
            start_height,
            end_height,
            start_timestamp,
            duration_secs,
            end_timestamp,
        ] {
            match opt {
                Some(v) => {
                    buf.push(1);
                    buf.extend_from_slice(&v.to_le_bytes());
                }
                None => {
                    buf.push(0);
                    buf.extend_from_slice(&0u64.to_le_bytes());
                }
            }
        }
        buf.extend_from_slice(&nonce.to_le_bytes());
        buf.extend_from_slice(&expiry.to_le_bytes());
        buf
    }

    pub fn defi_contribute_launch_payload(
        chain_id: u64,
        launch_id: &str,
        contributor: &str,
        amount_atomic: u128,
        nonce: u64,
        expiry: u64,
    ) -> Vec<u8> {
        let mut buf = Vec::with_capacity(160);
        buf.extend_from_slice(b"EQX_LAUNCH_CONTRIBUTE_V1");
        buf.extend_from_slice(&chain_id.to_le_bytes());
        Self::push_lp_str(&mut buf, launch_id.trim());
        Self::push_lp_str(&mut buf, contributor.trim());
        buf.extend_from_slice(&amount_atomic.to_le_bytes());
        buf.extend_from_slice(&nonce.to_le_bytes());
        buf.extend_from_slice(&expiry.to_le_bytes());
        buf
    }

    pub fn defi_finalize_launch_payload(
        chain_id: u64,
        launch_id: &str,
        actor: &str,
        fee_bps_override: Option<u64>,
        dynamic_enabled: Option<bool>,
        nonce: u64,
        expiry: u64,
    ) -> Vec<u8> {
        let mut buf = Vec::with_capacity(160);
        buf.extend_from_slice(b"EQX_LAUNCH_FINALIZE_V1");
        buf.extend_from_slice(&chain_id.to_le_bytes());
        Self::push_lp_str(&mut buf, launch_id.trim());
        Self::push_lp_str(&mut buf, actor.trim());
        match fee_bps_override {
            Some(bps) => {
                buf.push(1);
                buf.extend_from_slice(&bps.to_le_bytes());
            }
            None => {
                buf.push(0);
                buf.extend_from_slice(&0u64.to_le_bytes());
            }
        }
        buf.push(match dynamic_enabled {
            Some(true) => 2,
            Some(false) => 1,
            None => 0,
        });
        buf.extend_from_slice(&nonce.to_le_bytes());
        buf.extend_from_slice(&expiry.to_le_bytes());
        buf
    }

    pub fn defi_claim_launch_payload(
        chain_id: u64,
        launch_id: &str,
        contributor: &str,
        nonce: u64,
        expiry: u64,
    ) -> Vec<u8> {
        let mut buf = Vec::with_capacity(144);
        buf.extend_from_slice(b"EQX_LAUNCH_CLAIM_V1");
        buf.extend_from_slice(&chain_id.to_le_bytes());
        Self::push_lp_str(&mut buf, launch_id.trim());
        Self::push_lp_str(&mut buf, contributor.trim());
        buf.extend_from_slice(&nonce.to_le_bytes());
        buf.extend_from_slice(&expiry.to_le_bytes());
        buf
    }

    pub fn defi_refund_launch_payload(
        chain_id: u64,
        launch_id: &str,
        contributor: &str,
        nonce: u64,
        expiry: u64,
    ) -> Vec<u8> {
        let mut buf = Vec::with_capacity(144);
        buf.extend_from_slice(b"EQX_LAUNCH_REFUND_V1");
        buf.extend_from_slice(&chain_id.to_le_bytes());
        Self::push_lp_str(&mut buf, launch_id.trim());
        Self::push_lp_str(&mut buf, contributor.trim());
        buf.extend_from_slice(&nonce.to_le_bytes());
        buf.extend_from_slice(&expiry.to_le_bytes());
        buf
    }

    pub fn defi_cancel_launch_payload(
        chain_id: u64,
        launch_id: &str,
        creator: &str,
        nonce: u64,
        expiry: u64,
    ) -> Vec<u8> {
        let mut buf = Vec::with_capacity(144);
        buf.extend_from_slice(b"EQX_LAUNCH_CANCEL_V1");
        buf.extend_from_slice(&chain_id.to_le_bytes());
        Self::push_lp_str(&mut buf, launch_id.trim());
        Self::push_lp_str(&mut buf, creator.trim());
        buf.extend_from_slice(&nonce.to_le_bytes());
        buf.extend_from_slice(&expiry.to_le_bytes());
        buf
    }

    #[allow(clippy::too_many_arguments)]
    pub fn verify_defi_actor_signature(
        &self,
        expected_actor_h160: &[u8; 20],
        actor_pubkey: &[u8; 32],
        payload: &[u8],
        signature: &[u8; 64],
        nonce: u64,
        expiry: u64,
        now_ts: u64,
    ) -> Result<(), String> {
        if nonce == 0 {
            return Err("Replay-resistant nonce must be greater than zero".to_string());
        }
        if expiry == 0 || now_ts > expiry {
            return Err("Signed DeFi request has expired or missing valid expiry".to_string());
        }
        if hash160(actor_pubkey) != *expected_actor_h160 {
            return Err("Public key does not derive the expected actor address".to_string());
        }
        if self.used_defi_auth_nonces.contains(&(*actor_pubkey, nonce)) {
            return Err("Replay rejected: DeFi authorization nonce already consumed".to_string());
        }
        verify_canonical(actor_pubkey, DOMAIN_DEFI_AUTH_V1, payload, signature)
            .map_err(|_| "Unauthorized: invalid Ed25519 DeFi signature".to_string())?;
        Ok(())
    }

    pub fn record_defi_auth_nonce(&mut self, actor_pubkey: [u8; 32], nonce: u64) {
        let key = (actor_pubkey, nonce);
        if self.used_defi_auth_nonces.contains(&key) {
            return;
        }
        while self.used_defi_auth_nonces.len() >= MAX_DEFI_AUTH_NONCES {
            if let Some(oldest) = self.defi_auth_nonce_order.pop_front() {
                self.used_defi_auth_nonces.remove(&oldest);
            } else {
                break;
            }
        }
        if self.used_defi_auth_nonces.insert(key) {
            self.defi_auth_nonce_order.push_back(key);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn register_swap_hook_authorized(
        &mut self,
        name: &str,
        pool_id: &str,
        owner: &str,
        expected_owner_h160: &[u8; 20],
        owner_pubkey: &[u8; 32],
        owner_signature: &[u8; 64],
        nonce: u64,
        chain_id: u64,
        phase: HookPhase,
        priority: u32,
        enabled: bool,
        rules: Vec<HookRule>,
        current_height: u64,
        custom_hook_id: Option<&str>,
    ) -> Result<SwapHook, String> {
        let payload = Self::hook_register_payload(
            chain_id,
            pool_id,
            name,
            owner,
            phase,
            custom_hook_id,
            nonce,
        );
        self.verify_hook_owner_signature(
            expected_owner_h160,
            owner_pubkey,
            &payload,
            owner_signature,
            nonce,
        )?;
        let hook = self.register_swap_hook(
            name,
            pool_id,
            owner,
            phase,
            priority,
            enabled,
            rules,
            current_height,
            custom_hook_id,
        )?;
        self.record_hook_auth_nonce(*owner_pubkey, nonce);
        Ok(hook)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn register_swap_hook(
        &mut self,
        name: &str,
        pool_id: &str,
        owner: &str,
        phase: HookPhase,
        priority: u32,
        enabled: bool,
        rules: Vec<HookRule>,
        current_height: u64,
        custom_hook_id: Option<&str>,
    ) -> Result<SwapHook, String> {
        let pid = pool_id.trim();
        if !self.pools.contains_key(pid) {
            return Err(format!("Pool '{}' not found", pid));
        }
        let clean_name = name.trim();
        if clean_name.is_empty() || clean_name.len() > MAX_TAG_BYTES {
            return Err(format!("Hook name must be 1..={} bytes", MAX_TAG_BYTES));
        }
        if rules.is_empty() || rules.len() > MAX_RULES_PER_HOOK {
            return Err(format!(
                "Hook must have 1..={} programmable rules",
                MAX_RULES_PER_HOOK
            ));
        }
        for r in &rules {
            r.validate()?;
        }

        let hook_id = if let Some(custom) = custom_hook_id {
            validate_requested_hook_id(custom)?
        } else {
            self.hook_nonce = self.hook_nonce.saturating_add(1);
            let mut hasher = Sha256::new();
            hasher.update(b"EQX_SWAP_HOOK_V1");
            hasher.update(&self.hook_nonce.to_le_bytes());
            hasher.update(pid.as_bytes());
            hasher.update(clean_name.as_bytes());
            hasher.update(owner.trim().as_bytes());
            let digest: [u8; 32] = hasher.finalize().into();
            format!(
                "hook_{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
                digest[0],
                digest[1],
                digest[2],
                digest[3],
                digest[4],
                digest[5],
                digest[6],
                digest[7]
            )
        };

        if self.hooks.contains_key(&hook_id) {
            return Err(format!("Swap hook '{}' already exists", hook_id));
        }
        let hook = SwapHook {
            hook_id: hook_id.clone(),
            name: clean_name.to_string(),
            pool_id: pid.to_string(),
            owner: owner.trim().to_string(),
            phase,
            priority,
            enabled,
            rules,
            execution_count: 0,
            revert_count: 0,
            last_executed_height: 0,
            created_height: current_height,
        };
        self.hooks.insert(hook_id, hook.clone());
        Ok(hook)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_hook_enabled(
        &mut self,
        hook_id: &str,
        enabled: bool,
        expected_owner_h160: &[u8; 20],
        owner_pubkey: &[u8; 32],
        owner_signature: &[u8; 64],
        nonce: u64,
        chain_id: u64,
    ) -> Result<SwapHook, String> {
        let key = hook_id.trim();
        if !self.hooks.contains_key(key) {
            return Err(format!("Swap hook '{}' not found", hook_id));
        }
        let payload = Self::hook_toggle_payload(chain_id, key, enabled, nonce);
        self.verify_hook_owner_signature(
            expected_owner_h160,
            owner_pubkey,
            &payload,
            owner_signature,
            nonce,
        )?;
        let hook = self
            .hooks
            .get_mut(key)
            .ok_or_else(|| format!("Swap hook '{}' not found", hook_id))?;
        hook.enabled = enabled;
        let updated = hook.clone();
        self.record_hook_auth_nonce(*owner_pubkey, nonce);
        Ok(updated)
    }

    pub fn remove_hook(
        &mut self,
        hook_id: &str,
        expected_owner_h160: &[u8; 20],
        owner_pubkey: &[u8; 32],
        owner_signature: &[u8; 64],
        nonce: u64,
        chain_id: u64,
    ) -> Result<SwapHook, String> {
        let key = hook_id.trim();
        if !self.hooks.contains_key(key) {
            return Err(format!("Swap hook '{}' not found", hook_id));
        }
        let payload = Self::hook_remove_payload(chain_id, key, nonce);
        self.verify_hook_owner_signature(
            expected_owner_h160,
            owner_pubkey,
            &payload,
            owner_signature,
            nonce,
        )?;
        let removed = self
            .hooks
            .remove(key)
            .ok_or_else(|| format!("Swap hook '{}' not found", hook_id))?;
        self.record_hook_auth_nonce(*owner_pubkey, nonce);
        Ok(removed)
    }

    fn sorted_hooks_for_pool(
        &self,
        pool_id: &str,
        phase: HookPhase,
        requested_hook_id: &str,
    ) -> Vec<SwapHook> {
        let mut list: Vec<SwapHook> = self
            .hooks
            .values()
            .filter(|h| {
                h.enabled
                    && h.pool_id == pool_id
                    && h.phase.matches(phase)
                    && (!h.hook_id.starts_with('@') || h.hook_id == requested_hook_id)
            })
            .cloned()
            .collect();
        list.sort_by(|a, b| a.priority.cmp(&b.priority).then_with(|| a.hook_id.cmp(&b.hook_id)));
        list
    }

    #[allow(dead_code, clippy::too_many_arguments)]
    pub fn simulate_swap(
        &self,
        pool_id: &str,
        input_token: &str,
        amount_in: u128,
        min_output_amount: u128,
        trader: &str,
        requested_hook_id: &str,
        current_height: u64,
        current_timestamp: u64,
        mempool_pending_count: usize,
    ) -> Result<SwapSimulationResult, String> {
        self.simulate_swap_with_fee_tier(
            pool_id,
            input_token,
            amount_in,
            min_output_amount,
            trader,
            requested_hook_id,
            None,
            current_height,
            current_timestamp,
            mempool_pending_count,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn simulate_swap_with_fee_tier(
        &self,
        pool_id: &str,
        input_token: &str,
        amount_in: u128,
        min_output_amount: u128,
        trader: &str,
        requested_hook_id: &str,
        fee_tier_override_bps: Option<u64>,
        current_height: u64,
        current_timestamp: u64,
        mempool_pending_count: usize,
    ) -> Result<SwapSimulationResult, String> {
        let pid = pool_id.trim();
        let hook_mode = validate_requested_hook_id(requested_hook_id)?;
        let pool = self
            .pools
            .get(pid)
            .ok_or_else(|| format!("Pool '{}' not found", pid))?;
        let (is_a_to_b, reserve_in, _) = pool.reserves_for_input(input_token)?;
        let output_token = if is_a_to_b {
            pool.token_b.clone()
        } else {
            pool.token_a.clone()
        };

        let base_dynamic_fee_bps = if let Some(override_bps) = fee_tier_override_bps {
            let mut override_cfg = FeeTierConfig::from_tier_bps(
                String::new(),
                override_bps,
                pool.fee_config.dynamic_enabled,
            )?;
            override_cfg.volatility_ema_bps = pool.fee_config.volatility_ema_bps;
            override_cfg.last_spot_fp8 = pool.fee_config.last_spot_fp8;
            override_cfg.compute_effective_fee_bps(amount_in, reserve_in, mempool_pending_count)
        } else {
            pool.fee_config
                .compute_effective_fee_bps(amount_in, reserve_in, mempool_pending_count)
        };
        let mut effective_fee_bps = base_dynamic_fee_bps;
        let mut triggered_hooks = vec![hook_mode.clone()];
        let mut emitted_events = Vec::new();
        let mut logs = Vec::new();
        let mut revert_reason: Option<String> = None;
        let auto_dca = hook_mode == "auto_dca";

        if auto_dca {
            emitted_events.push("hook:auto_dca:recurring_micro_swap".to_string());
        } else if hook_mode.starts_with('@') {
            emitted_events.push(format!("hook:custom_handle:{}", hook_mode));
        }

        let clean_trader = trader.trim();
        let trade_size_bps = if reserve_in > 0 {
            amount_in.saturating_mul(BPS_DENOMINATOR) / reserve_in
        } else {
            BPS_DENOMINATOR
        };

        // 1. Evaluate registered BeforeSwap hooks
        let before_hooks = self.sorted_hooks_for_pool(pid, HookPhase::BeforeSwap, &hook_mode);
        for hook in &before_hooks {
            let mut hook_events = Vec::new();
            let mut hook_err: Option<String> = None;

            for rule in &hook.rules {
                match rule {
                    HookRule::MinChainHeight { min_height } => {
                        if current_height < *min_height {
                            hook_err = Some(format!(
                                "Hook '{}' blocked swap before block #{} (current #{})",
                                hook.hook_id, min_height, current_height
                            ));
                            break;
                        }
                    }
                    HookRule::AddressDenylist { addresses } => {
                        if clean_trader.is_empty() {
                            hook_err = Some(format!(
                                "Hook '{}' requires trader address for denylist enforcement",
                                hook.hook_id
                            ));
                            break;
                        }
                        if addresses.iter().any(|a| a == clean_trader) {
                            hook_err = Some(format!(
                                "Hook '{}' denied address '{}'",
                                hook.hook_id, clean_trader
                            ));
                            break;
                        }
                    }
                    HookRule::AddressAllowlist { addresses } => {
                        if clean_trader.is_empty() || !addresses.iter().any(|a| a == clean_trader)
                        {
                            hook_err = Some(format!(
                                "Hook '{}' requires allowlisted trader address",
                                hook.hook_id
                            ));
                            break;
                        }
                    }
                    HookRule::MaxTradeSizeBps { max_pool_bps } => {
                        if trade_size_bps > (*max_pool_bps as u128) {
                            hook_err = Some(format!(
                                "Hook '{}' rejected whale trade ({} bps > max {} bps)",
                                hook.hook_id, trade_size_bps, max_pool_bps
                            ));
                            break;
                        }
                    }
                    HookRule::CooldownBlocks { min_blocks } => {
                        if clean_trader.is_empty() {
                            hook_err = Some(format!(
                                "Hook '{}' requires trader address for cooldown enforcement",
                                hook.hook_id
                            ));
                            break;
                        }
                        if let Some(&last_h) = self
                            .trader_last_swap_height
                            .get(&(pid.to_string(), clean_trader.to_string()))
                        {
                            if current_height < last_h.saturating_add(*min_blocks) {
                                hook_err = Some(format!(
                                    "Hook '{}' cooldown active until block #{} (current #{})",
                                    hook.hook_id,
                                    last_h.saturating_add(*min_blocks),
                                    current_height
                                ));
                                break;
                            }
                        }
                    }
                    HookRule::DynamicFeeOverride {
                        min_volume_atomic,
                        fee_bps,
                    } => {
                        if amount_in >= *min_volume_atomic {
                            effective_fee_bps = *fee_bps;
                        }
                    }
                    HookRule::FeeSurchargeBps { delta_bps } => {
                        let adjusted = (effective_fee_bps as i64).saturating_add(*delta_bps);
                        effective_fee_bps = adjusted.clamp(
                            FEE_TIER_STABLE_BPS as i64,
                            FEE_TIER_HIGH_VOLATILITY_BPS as i64,
                        ) as u64;
                    }
                    HookRule::EmitEvent { tag } => {
                        let ev = format!("before_swap:{}:{}", hook.hook_id, tag);
                        hook_events.push(ev.clone());
                        emitted_events.push(ev);
                    }
                    HookRule::MaxSlippageBps { .. }
                    | HookRule::CircuitBreakerBps { .. }
                    | HookRule::ProtocolCashbackBps { .. } => {}
                }
            }

            if !triggered_hooks.contains(&hook.hook_id) {
                triggered_hooks.push(hook.hook_id.clone());
            }
            logs.push(SwapHookExecutionLog {
                hook_id: hook.hook_id.clone(),
                pool_id: pid.to_string(),
                phase: "before_swap".to_string(),
                trader: clean_trader.to_string(),
                allowed: hook_err.is_none(),
                effective_fee_bps,
                rebate_atomic: 0,
                events: hook_events,
                revert_reason: hook_err.clone(),
                block_height: current_height,
                timestamp: current_timestamp,
            });
            if hook_err.is_some() {
                revert_reason = hook_err;
                break;
            }
        }

        // 2. Compute AMM constant-product quote with 3-way split & 5% Anti-Whale Circuit Breaker
        let quote = pool.compute_quote_with_fee(input_token, amount_in, effective_fee_bps)?;
        if revert_reason.is_none() && quote.exceeds_5pct_circuit_breaker {
            revert_reason = Some(format!(
                "Anti-Whale circuit breaker triggered: swap drains {} bps (> max 500 bps / 5% of pool reserve)",
                quote.reserve_drain_bps
            ));
        }
        if revert_reason.is_none() && hook_mode == "anti_whale_2pct" {
            if quote.price_impact_bps > HOOK_ANTI_WHALE_2PCT_MAX_IMPACT_BPS {
                revert_reason = Some(format!(
                    "Hook 'anti_whale_2pct' rejected swap: price impact {} bps > max {} bps (2%)",
                    quote.price_impact_bps, HOOK_ANTI_WHALE_2PCT_MAX_IMPACT_BPS
                ));
            } else {
                emitted_events.push("hook:anti_whale_2pct:passed".to_string());
            }
        }
        if revert_reason.is_none() && quote.amount_out < min_output_amount {
            revert_reason = Some(format!(
                "Slippage limit exceeded: output {} < min_output_amount {}",
                quote.amount_out, min_output_amount
            ));
        }

        // 3. Evaluate MaxSlippageBps + AfterSwap hooks
        let mut total_rebate_atomic: u128 = 0;
        if revert_reason.is_none() {
            for hook in &before_hooks {
                for rule in &hook.rules {
                    if let HookRule::MaxSlippageBps { max_bps } = rule {
                        if quote.price_impact_bps > *max_bps {
                            revert_reason = Some(format!(
                                "Hook '{}' rejected swap: price impact {} bps > max {} bps",
                                hook.hook_id, quote.price_impact_bps, max_bps
                            ));
                            break;
                        }
                    }
                }
                if revert_reason.is_some() {
                    break;
                }
            }
        }

        if revert_reason.is_none() {
            let after_hooks = self.sorted_hooks_for_pool(pid, HookPhase::AfterSwap, &hook_mode);
            for hook in &after_hooks {
                let mut hook_events = Vec::new();
                let mut hook_err: Option<String> = None;
                let mut hook_rebate: u128 = 0;

                for rule in &hook.rules {
                    match rule {
                        HookRule::CircuitBreakerBps { max_price_move_bps } => {
                            if quote.price_impact_bps > *max_price_move_bps {
                                hook_err = Some(format!(
                                    "CircuitBreaker hook '{}' reverted swap: price move {} bps > max {} bps",
                                    hook.hook_id, quote.price_impact_bps, max_price_move_bps
                                ));
                                break;
                            }
                        }
                        HookRule::ProtocolCashbackBps { rebate_bps } => {
                            let r = quote
                                .total_fee_atomic
                                .saturating_mul(*rebate_bps as u128)
                                / BPS_DENOMINATOR;
                            hook_rebate = hook_rebate.saturating_add(r);
                        }
                        HookRule::EmitEvent { tag } => {
                            let ev = format!("after_swap:{}:{}", hook.hook_id, tag);
                            hook_events.push(ev.clone());
                            emitted_events.push(ev);
                        }
                        _ => {}
                    }
                }

                if hook_err.is_none() {
                    let remaining_fee_cap = quote.total_fee_atomic.saturating_sub(total_rebate_atomic);
                    hook_rebate = hook_rebate.min(remaining_fee_cap);
                    total_rebate_atomic = total_rebate_atomic.saturating_add(hook_rebate);
                }
                if !triggered_hooks.contains(&hook.hook_id) {
                    triggered_hooks.push(hook.hook_id.clone());
                }
                logs.push(SwapHookExecutionLog {
                    hook_id: hook.hook_id.clone(),
                    pool_id: pid.to_string(),
                    phase: "after_swap".to_string(),
                    trader: clean_trader.to_string(),
                    allowed: hook_err.is_none(),
                    effective_fee_bps,
                    rebate_atomic: hook_rebate,
                    events: hook_events,
                    revert_reason: hook_err.clone(),
                    block_height: current_height,
                    timestamp: current_timestamp,
                });
                if hook_err.is_some() {
                    revert_reason = hook_err;
                    break;
                }
            }
        }

        Ok(SwapSimulationResult {
            allowed: revert_reason.is_none(),
            revert_reason,
            pool_id: pid.to_string(),
            hook_id: hook_mode,
            auto_dca,
            input_token: input_token.trim().to_ascii_uppercase(),
            output_token,
            base_dynamic_fee_bps,
            effective_fee_bps,
            amount_in_atomic: amount_in,
            amount_out_atomic: quote.amount_out,
            total_fee_atomic: quote.total_fee_atomic,
            lp_fee_atomic: quote.lp_fee_atomic,
            builder_fee_atomic: quote.builder_fee_atomic,
            founder_fee_atomic: quote.founder_fee_atomic,
            builder_address: pool.builder_address.clone(),
            founder_treasury_address: pool.founder_treasury_address.clone(),
            rebate_atomic: total_rebate_atomic,
            price_impact_bps: quote.price_impact_bps,
            reserve_drain_bps: quote.reserve_drain_bps,
            triggered_hooks,
            emitted_events,
            hook_logs: logs,
            quote,
        })
    }

    #[allow(dead_code, clippy::too_many_arguments)]
    pub fn execute_swap(
        &mut self,
        pool_id: &str,
        input_token: &str,
        amount_in: u128,
        min_output_amount: u128,
        trader: &str,
        requested_hook_id: &str,
        current_height: u64,
        current_timestamp: u64,
        mempool_pending_count: usize,
    ) -> Result<SwapSimulationResult, String> {
        self.execute_swap_with_fee_tier(
            pool_id,
            input_token,
            amount_in,
            min_output_amount,
            trader,
            requested_hook_id,
            None,
            current_height,
            current_timestamp,
            mempool_pending_count,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn execute_swap_with_fee_tier(
        &mut self,
        pool_id: &str,
        input_token: &str,
        amount_in: u128,
        min_output_amount: u128,
        trader: &str,
        requested_hook_id: &str,
        fee_tier_override_bps: Option<u64>,
        current_height: u64,
        current_timestamp: u64,
        mempool_pending_count: usize,
    ) -> Result<SwapSimulationResult, String> {
        let pid_check = pool_id.trim();
        if let (Some(override_bps), Some(pool)) = (fee_tier_override_bps, self.pools.get(pid_check))
        {
            if override_bps < pool.fee_config.base_fee_bps {
                return Err(format!(
                    "Caller fee_tier_bps ({}) cannot undercut pool base_fee_bps ({})",
                    override_bps, pool.fee_config.base_fee_bps
                ));
            }
        }
        let sim = self.simulate_swap_with_fee_tier(
            pool_id,
            input_token,
            amount_in,
            min_output_amount,
            trader,
            requested_hook_id,
            fee_tier_override_bps,
            current_height,
            current_timestamp,
            mempool_pending_count,
        )?;

        for log in &sim.hook_logs {
            if let Some(h) = self.hooks.get_mut(&log.hook_id) {
                h.execution_count = h.execution_count.saturating_add(1);
                h.last_executed_height = current_height;
                if !log.allowed {
                    h.revert_count = h.revert_count.saturating_add(1);
                }
            }
            self.hook_logs.push(log.clone());
            if self.hook_logs.len() > MAX_HOOK_LOGS {
                self.hook_logs.remove(0);
            }
        }

        if let Some(reason) = sim.revert_reason {
            return Err(reason);
        }

        let pid = pool_id.trim();
        let pool = self.pools.get_mut(pid).unwrap();
        let k_before = DexPool::mul_u128_wide(pool.reserve_a, pool.reserve_b);
        let k_after = DexPool::mul_u128_wide(sim.quote.new_reserve_a, sim.quote.new_reserve_b);
        if k_after < k_before {
            return Err("Constant-product invariant (k_after >= k_before) violated".to_string());
        }

        pool.reserve_a = sim.quote.new_reserve_a;
        pool.reserve_b = sim.quote.new_reserve_b;
        if sim.quote.is_a_to_b {
            pool.lp_fees_a = pool.lp_fees_a.saturating_add(sim.quote.lp_fee_atomic);
            pool.builder_fees_a = pool
                .builder_fees_a
                .saturating_add(sim.quote.builder_fee_atomic);
            pool.founder_fees_a = pool
                .founder_fees_a
                .saturating_add(sim.quote.founder_fee_atomic);
            pool.cumulative_volume_a = pool.cumulative_volume_a.saturating_add(amount_in);
        } else {
            pool.lp_fees_b = pool.lp_fees_b.saturating_add(sim.quote.lp_fee_atomic);
            pool.builder_fees_b = pool
                .builder_fees_b
                .saturating_add(sim.quote.builder_fee_atomic);
            pool.founder_fees_b = pool
                .founder_fees_b
                .saturating_add(sim.quote.founder_fee_atomic);
            pool.cumulative_volume_b = pool.cumulative_volume_b.saturating_add(amount_in);
        }
        pool.swap_count = pool.swap_count.saturating_add(1);
        if sim.auto_dca {
            pool.auto_dca_count = pool.auto_dca_count.saturating_add(1);
        }

        pool.fee_config.volatility_ema_bps =
            (pool.fee_config.volatility_ema_bps.saturating_mul(3) + sim.quote.price_impact_bps)
                / 4;
        pool.fee_config.last_spot_fp8 = sim.quote.spot_after_fp8;

        let clean_trader = trader.trim();
        if !clean_trader.is_empty() {
            self.trader_last_swap_height
                .insert((pid.to_string(), clean_trader.to_string()), current_height);
            if sim.auto_dca {
                *self
                    .dca_executions
                    .entry((pid.to_string(), clean_trader.to_string()))
                    .or_insert(0) += 1;
            }
            if sim.rebate_atomic > 0 {
                *self
                    .trader_rebates
                    .entry(clean_trader.to_string())
                    .or_insert(0) += sim.rebate_atomic;
            }
        }

        Ok(sim)
    }

    pub fn vault_reference_spot_fp8(&self) -> u128 {
        self.pools
            .get("EQX_USDT")
            .map(DexPool::spot_price_fp8)
            .filter(|&p| p > 0)
            .unwrap_or(ATOMIC_UNITS_PER_EQX)
    }

    pub fn quote_vault_swap(
        &self,
        input_asset: &str,
        amount_in: u128,
        current_height: u64,
        current_timestamp: u64,
    ) -> Result<VaultSwapQuote, String> {
        self.community_vault.quote_swap(
            input_asset,
            amount_in,
            self.vault_reference_spot_fp8(),
            current_height,
            current_timestamp,
        )
    }

    pub fn execute_vault_swap(
        &mut self,
        input_asset: &str,
        amount_in: u128,
        current_height: u64,
        current_timestamp: u64,
    ) -> Result<VaultSwapQuote, String> {
        let spot_fp8 = self.vault_reference_spot_fp8();
        self.community_vault.execute_swap(
            input_asset,
            amount_in,
            spot_fp8,
            current_height,
            current_timestamp,
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultSwapQuote {
    pub input_asset: String,
    pub output_asset: String,
    pub amount_in: u128,
    pub net_amount_out: u128,
    pub price_impact_bps: u64,
    pub total_swap_fee: u128,
    pub protocol_share_bps: u64,
    pub lp_share_bps: u64,
    pub protocol_cut: u128,
    pub lp_cut: u128,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VaultStatsSnapshot {
    pub asset_symbol: String,
    pub total_lp_assets: u128,
    pub total_shares: u128,
    pub nav_fp8: u128,
    pub rolling_24h_volume: u128,
    pub protocol_share_bps: u64,
    pub lp_share_bps: u64,
    pub protocol_fee_accrued: u128,
    pub actual_vault_balance: u128,
    pub max_tvl_cap: Option<u128>,
    pub paused: bool,
}

/// Non-custodial, adminless single-sided community liquidity vault with ERC-4626
/// virtual offsets and an immutable algorithmic 1%–5% protocol fee-share engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommunityLiquidityVault {
    pub asset_symbol: String,
    pub treasury_address: String,
    pub total_lp_assets: u128,
    pub total_shares: u128,
    pub lp_shares: BTreeMap<String, u128>,
    pub last_deposit_height: HashMap<String, u64>,
    pub protocol_fee_accrued: u128,
    pub actual_vault_balance: u128,
    pub rolling_24h_volume: u128,
    pub last_volume_height: u64,
    pub last_volume_timestamp: u64,
    pub max_tvl_cap: Option<u128>,
    pub paused: bool,
    pub swap_count: u64,
}

impl CommunityLiquidityVault {
    pub fn new(
        asset_symbol: String,
        treasury_address: String,
        max_tvl_cap: Option<u128>,
    ) -> Self {
        Self {
            asset_symbol: asset_symbol.trim().to_ascii_uppercase(),
            treasury_address: treasury_address.trim().to_string(),
            total_lp_assets: 0,
            total_shares: 0,
            lp_shares: BTreeMap::new(),
            last_deposit_height: HashMap::new(),
            protocol_fee_accrued: 0,
            actual_vault_balance: 0,
            rolling_24h_volume: 0,
            last_volume_height: 0,
            last_volume_timestamp: 0,
            max_tvl_cap,
            paused: false,
            swap_count: 0,
        }
    }

    pub fn check_solvency(&self) -> bool {
        match self.total_lp_assets.checked_add(self.protocol_fee_accrued) {
            Some(required) => required <= self.actual_vault_balance,
            None => false,
        }
    }

    pub fn enforce_solvency(&mut self) -> Result<(), String> {
        if !self.check_solvency() {
            self.paused = true;
            return Err(
                "Vault auto-paused: solvency invariant violated (total_lp_assets + protocol_fee_accrued > actual_vault_balance)"
                    .to_string(),
            );
        }
        Ok(())
    }

    /// Updates observed actual vault balance and auto-pauses immediately if insolvent.
    pub fn sync_actual_vault_balance(&mut self, observed_actual_balance: u128) -> bool {
        self.actual_vault_balance = observed_actual_balance;
        if !self.check_solvency() {
            self.paused = true;
            return false;
        }
        true
    }

    /// Share NAV in 1e8 fixed-point scaled per `VIRTUAL_SHARES_OFFSET` base unit
    /// (starts at `100_000_000` = `1.00000000` and increases as LP fees auto-compound).
    pub fn nav_fp8(&self) -> u128 {
        let effective_assets = self.total_lp_assets.saturating_add(VIRTUAL_ASSETS_OFFSET);
        let effective_shares = self.total_shares.saturating_add(VIRTUAL_SHARES_OFFSET);
        let unit_scale = ATOMIC_UNITS_PER_EQX.saturating_mul(VIRTUAL_SHARES_OFFSET);
        DexPool::mul_div_u256(unit_scale, effective_assets, effective_shares).unwrap_or(0)
    }

    pub fn effective_rolling_volume(&self, current_height: u64, current_timestamp: u64) -> u128 {
        if self.rolling_24h_volume == 0 {
            return 0;
        }
        let elapsed_secs = current_timestamp.saturating_sub(self.last_volume_timestamp);
        let elapsed_block_secs = current_height
            .saturating_sub(self.last_volume_height)
            .saturating_mul(VAULT_ASSUMED_BLOCK_SECS);
        let elapsed = elapsed_secs.max(elapsed_block_secs);
        if elapsed == 0 {
            return self.rolling_24h_volume;
        }
        if elapsed >= VAULT_ROLLING_WINDOW_SECS {
            return 0;
        }
        let remaining = (VAULT_ROLLING_WINDOW_SECS - elapsed) as u128;
        DexPool::mul_div_u256(
            self.rolling_24h_volume,
            remaining,
            VAULT_ROLLING_WINDOW_SECS as u128,
        )
        .unwrap_or(0)
    }

    /// Hybrid algorithmic 1%–5% protocol fee-share:
    /// - Rolling 24h EWMA volume moves base share smoothly across 100..=400 bps.
    /// - Single-trade size relative to `total_lp_assets` adds 0..=100 bps impact boost.
    /// - Strictly clamped to `MIN_PROTOCOL_SHARE_BPS..=MAX_PROTOCOL_SHARE_BPS` (100..=500 bps).
    pub fn compute_protocol_share_bps(
        &self,
        trade_amount_vault_units: u128,
        current_height: u64,
        current_timestamp: u64,
    ) -> u64 {
        let rolling_vol = self.effective_rolling_volume(current_height, current_timestamp);
        let volume_span = (MAX_VOLUME_BASE_PROTOCOL_SHARE_BPS - MIN_PROTOCOL_SHARE_BPS) as u128;

        let volume_addon = if self.total_lp_assets == 0 || rolling_vol == 0 {
            0
        } else {
            let capped_vol = rolling_vol.min(self.total_lp_assets);
            DexPool::mul_div_u256(capped_vol, volume_span, self.total_lp_assets)
                .unwrap_or(volume_span)
                .min(volume_span)
        };

        let impact_span = MAX_IMPACT_BOOST_PROTOCOL_SHARE_BPS as u128;
        let impact_boost = if self.total_lp_assets == 0 || trade_amount_vault_units == 0 {
            0
        } else {
            // Reaches full +100 bps boost when single trade uses >= 10% (1000 bps) of total_lp_assets.
            let threshold = (self.total_lp_assets / 10).max(1);
            let capped_trade = trade_amount_vault_units.min(threshold);
            DexPool::mul_div_u256(capped_trade, impact_span, threshold)
                .unwrap_or(impact_span)
                .min(impact_span)
        };

        let raw = (MIN_PROTOCOL_SHARE_BPS as u128)
            .saturating_add(volume_addon)
            .saturating_add(impact_boost);
        raw.clamp(MIN_PROTOCOL_SHARE_BPS as u128, MAX_PROTOCOL_SHARE_BPS as u128) as u64
    }

    /// LP-favoring rounding: `protocol_cut` is floored and every remaining dust unit goes to `lp_cut`.
    pub fn split_fee_lp_favoring(
        total_fee: u128,
        protocol_share_bps: u64,
    ) -> Result<(u128, u128), String> {
        let clamped_bps = protocol_share_bps.clamp(MIN_PROTOCOL_SHARE_BPS, MAX_PROTOCOL_SHARE_BPS);
        let protocol_cut =
            DexPool::mul_div_u256(total_fee, clamped_bps as u128, BPS_DENOMINATOR)?;
        let lp_cut = total_fee
            .checked_sub(protocol_cut)
            .ok_or_else(|| "Vault fee split underflow".to_string())?;
        Ok((protocol_cut, lp_cut))
    }

    pub fn deposit(
        &mut self,
        depositor: &str,
        assets: u128,
        current_height: u64,
    ) -> Result<u128, String> {
        self.enforce_solvency()?;
        if self.paused {
            return Err("Vault is paused".to_string());
        }
        let clean_depositor = depositor.trim();
        if clean_depositor.is_empty() {
            return Err("Depositor address cannot be empty".to_string());
        }
        if assets == 0 {
            return Err("Deposit amount must be > 0".to_string());
        }

        let new_total_assets = self
            .total_lp_assets
            .checked_add(assets)
            .ok_or_else(|| "Vault total_lp_assets overflow".to_string())?;
        if let Some(cap) = self.max_tvl_cap {
            if new_total_assets > cap {
                return Err(format!(
                    "Guarded launch cap exceeded: {} > max_tvl_cap {}",
                    new_total_assets, cap
                ));
            }
        }

        let effective_shares = self
            .total_shares
            .checked_add(VIRTUAL_SHARES_OFFSET)
            .ok_or_else(|| "Vault virtual shares overflow".to_string())?;
        let effective_assets = self
            .total_lp_assets
            .checked_add(VIRTUAL_ASSETS_OFFSET)
            .ok_or_else(|| "Vault virtual assets overflow".to_string())?;
        let shares_minted =
            DexPool::mul_div_u256(assets, effective_shares, effective_assets)?;
        if shares_minted == 0 {
            return Err("Deposit too small to mint vault shares".to_string());
        }

        let new_total_shares = self
            .total_shares
            .checked_add(shares_minted)
            .ok_or_else(|| "Vault total_shares overflow".to_string())?;
        let new_actual_balance = self
            .actual_vault_balance
            .checked_add(assets)
            .ok_or_else(|| "Vault actual balance overflow".to_string())?;
        let current_user_shares = self.lp_shares.get(clean_depositor).copied().unwrap_or(0);
        let new_user_shares = current_user_shares
            .checked_add(shares_minted)
            .ok_or_else(|| "Depositor share balance overflow".to_string())?;

        self.total_lp_assets = new_total_assets;
        self.total_shares = new_total_shares;
        self.actual_vault_balance = new_actual_balance;
        self.lp_shares.insert(clean_depositor.to_string(), new_user_shares);
        self.last_deposit_height
            .insert(clean_depositor.to_string(), current_height);

        self.enforce_solvency()?;
        Ok(shares_minted)
    }

    pub fn preview_redeem(&self, shares: u128) -> Result<u128, String> {
        if shares == 0 {
            return Err("Shares to redeem must be > 0".to_string());
        }
        let effective_assets = self
            .total_lp_assets
            .checked_add(VIRTUAL_ASSETS_OFFSET)
            .ok_or_else(|| "Vault virtual assets overflow".to_string())?;
        let effective_shares = self
            .total_shares
            .checked_add(VIRTUAL_SHARES_OFFSET)
            .ok_or_else(|| "Vault virtual shares overflow".to_string())?;
        DexPool::mul_div_u256(shares, effective_assets, effective_shares)
    }

    pub fn redeem(
        &mut self,
        owner: &str,
        shares: u128,
        current_height: u64,
    ) -> Result<u128, String> {
        self.enforce_solvency()?;
        if self.paused {
            return Err("Vault is paused".to_string());
        }
        let clean_owner = owner.trim();
        if clean_owner.is_empty() {
            return Err("Owner address cannot be empty".to_string());
        }
        if shares == 0 {
            return Err("Shares to redeem must be > 0".to_string());
        }

        let user_shares = self.lp_shares.get(clean_owner).copied().unwrap_or(0);
        if shares > user_shares {
            return Err(format!(
                "Insufficient vault shares: owned {} < requested {}",
                user_shares, shares
            ));
        }

        let deposit_height = self
            .last_deposit_height
            .get(clean_owner)
            .copied()
            .unwrap_or(0);
        let unlock_height = deposit_height.saturating_add(VAULT_WITHDRAW_COOLDOWN_BLOCKS);
        if current_height < unlock_height {
            return Err(format!(
                "JIT/Flash-deposit cooldown active: deposited at block {}, unlock at block {} (current {})",
                deposit_height, unlock_height, current_height
            ));
        }

        let assets_out = self.preview_redeem(shares)?;
        if assets_out == 0 {
            return Err("Redeem amount rounds to zero".to_string());
        }
        if assets_out > self.total_lp_assets || assets_out > self.actual_vault_balance {
            self.paused = true;
            return Err("Vault liquidity insufficient for redemption".to_string());
        }

        self.total_shares = self
            .total_shares
            .checked_sub(shares)
            .ok_or_else(|| "Vault total_shares underflow".to_string())?;
        self.total_lp_assets = self
            .total_lp_assets
            .checked_sub(assets_out)
            .ok_or_else(|| "Vault total_lp_assets underflow".to_string())?;
        self.actual_vault_balance = self
            .actual_vault_balance
            .checked_sub(assets_out)
            .ok_or_else(|| "Vault actual_vault_balance underflow".to_string())?;

        let remaining_shares = user_shares - shares;
        if remaining_shares == 0 {
            self.lp_shares.remove(clean_owner);
        } else {
            self.lp_shares
                .insert(clean_owner.to_string(), remaining_shares);
        }

        self.enforce_solvency()?;
        Ok(assets_out)
    }

    /// Zero Admin-Drain: treasury can ONLY claim accrued protocol fees from the
    /// segregated `protocol_fee_accrued` bucket and can never touch `total_lp_assets`.
    pub fn claim_protocol_fees(
        &mut self,
        caller: &str,
        amount: Option<u128>,
    ) -> Result<u128, String> {
        self.enforce_solvency()?;
        if self.paused {
            return Err("Vault is paused".to_string());
        }
        let clean_caller = caller.trim();
        if self.treasury_address.is_empty() || clean_caller != self.treasury_address {
            return Err("Unauthorized: only configured treasury address can claim protocol fees".to_string());
        }
        let to_claim = amount.unwrap_or(self.protocol_fee_accrued);
        if to_claim == 0 {
            return Err("No protocol fees to claim".to_string());
        }
        if to_claim > self.protocol_fee_accrued {
            return Err(format!(
                "Requested claim {} exceeds protocol_fee_accrued {}; LP funds are untouchable",
                to_claim, self.protocol_fee_accrued
            ));
        }
        if to_claim > self.actual_vault_balance {
            self.paused = true;
            return Err("Vault actual balance insufficient for protocol fee claim".to_string());
        }

        self.protocol_fee_accrued = self
            .protocol_fee_accrued
            .checked_sub(to_claim)
            .ok_or_else(|| "protocol_fee_accrued underflow".to_string())?;
        self.actual_vault_balance = self
            .actual_vault_balance
            .checked_sub(to_claim)
            .ok_or_else(|| "actual_vault_balance underflow".to_string())?;

        self.enforce_solvency()?;
        Ok(to_claim)
    }

    /// Test/audit-only helper simulating direct out-of-band token donation to the vault.
    pub fn donate_assets(&mut self, amount: u128) -> Result<(), String> {
        if amount == 0 {
            return Err("Donation must be > 0".to_string());
        }
        self.total_lp_assets = self
            .total_lp_assets
            .checked_add(amount)
            .ok_or_else(|| "total_lp_assets overflow".to_string())?;
        self.actual_vault_balance = self
            .actual_vault_balance
            .checked_add(amount)
            .ok_or_else(|| "actual_vault_balance overflow".to_string())?;
        self.enforce_solvency()
    }

    pub fn stats_snapshot(
        &self,
        current_height: u64,
        current_timestamp: u64,
    ) -> VaultStatsSnapshot {
        let rolling = self.effective_rolling_volume(current_height, current_timestamp);
        let protocol_share_bps =
            self.compute_protocol_share_bps(0, current_height, current_timestamp);
        let lp_share_bps = (BPS_DENOMINATOR as u64).saturating_sub(protocol_share_bps);
        VaultStatsSnapshot {
            asset_symbol: self.asset_symbol.clone(),
            total_lp_assets: self.total_lp_assets,
            total_shares: self.total_shares,
            nav_fp8: self.nav_fp8(),
            rolling_24h_volume: rolling,
            protocol_share_bps,
            lp_share_bps,
            protocol_fee_accrued: self.protocol_fee_accrued,
            actual_vault_balance: self.actual_vault_balance,
            max_tvl_cap: self.max_tvl_cap,
            paused: self.paused || !self.check_solvency(),
        }
    }

    fn compute_quote_internal(
        &self,
        input_asset: &str,
        amount_in: u128,
        spot_fp8: u128,
        current_height: u64,
        current_timestamp: u64,
    ) -> Result<(VaultSwapQuote, u128, u128), String> {
        if self.paused || !self.check_solvency() {
            return Err("Vault is paused".to_string());
        }
        if self.total_lp_assets == 0 {
            return Err("Vault has zero liquidity".to_string());
        }
        if amount_in == 0 {
            return Err("Swap amount_in must be > 0".to_string());
        }
        let clean_input = input_asset.trim().to_ascii_uppercase();
        if clean_input.is_empty() {
            return Err("input_asset cannot be empty".to_string());
        }
        let safe_spot_fp8 = spot_fp8.max(1);
        let quote_reserve = DexPool::mul_div_u256(
            self.total_lp_assets,
            safe_spot_fp8,
            ATOMIC_UNITS_PER_EQX,
        )?
        .max(1);

        let is_vault_input = clean_input == self.asset_symbol;
        let (output_asset, virtual_in, virtual_out, trade_vault_units) = if is_vault_input {
            (
                "USDT".to_string(),
                self.total_lp_assets,
                quote_reserve,
                amount_in,
            )
        } else {
            let eqx_equiv = DexPool::mul_div_u256(amount_in, ATOMIC_UNITS_PER_EQX, safe_spot_fp8)?;
            (
                self.asset_symbol.clone(),
                quote_reserve,
                self.total_lp_assets,
                eqx_equiv,
            )
        };

        let total_swap_fee =
            DexPool::mul_div_u256(amount_in, VAULT_SWAP_FEE_BPS as u128, BPS_DENOMINATOR)?;
        let effective_in = amount_in
            .checked_sub(total_swap_fee)
            .ok_or_else(|| "Swap fee exceeds input".to_string())?;
        if effective_in == 0 {
            return Err("Effective input after fee is zero".to_string());
        }

        let denom = virtual_in
            .checked_add(effective_in)
            .ok_or_else(|| "Virtual reserve overflow".to_string())?;
        let net_amount_out = DexPool::mul_div_u256(effective_in, virtual_out, denom)?;
        if net_amount_out == 0 {
            return Err("Swap output rounds to zero".to_string());
        }

        let new_in = denom;
        let new_out = virtual_out
            .checked_sub(net_amount_out)
            .ok_or_else(|| "Virtual output reserve underflow".to_string())?;
        let spot_before_scaled = DexPool::mul_u128_wide(virtual_out, new_in);
        let spot_after_scaled = DexPool::mul_u128_wide(new_out, virtual_in);
        let price_impact_bps = DexPool::ratio_bps_u256(spot_after_scaled, spot_before_scaled);

        let protocol_share_bps = self.compute_protocol_share_bps(
            trade_vault_units,
            current_height,
            current_timestamp,
        );
        let lp_share_bps = (BPS_DENOMINATOR as u64).saturating_sub(protocol_share_bps);
        let (protocol_cut, lp_cut) =
            Self::split_fee_lp_favoring(total_swap_fee, protocol_share_bps)?;

        let fee_in_vault_units = if is_vault_input {
            total_swap_fee
        } else {
            DexPool::mul_div_u256(total_swap_fee, ATOMIC_UNITS_PER_EQX, safe_spot_fp8)?
        };

        Ok((
            VaultSwapQuote {
                input_asset: clean_input,
                output_asset,
                amount_in,
                net_amount_out,
                price_impact_bps,
                total_swap_fee,
                protocol_share_bps,
                lp_share_bps,
                protocol_cut,
                lp_cut,
            },
            trade_vault_units,
            fee_in_vault_units,
        ))
    }

    pub fn quote_swap(
        &self,
        input_asset: &str,
        amount_in: u128,
        spot_fp8: u128,
        current_height: u64,
        current_timestamp: u64,
    ) -> Result<VaultSwapQuote, String> {
        let (quote, _, _) = self.compute_quote_internal(
            input_asset,
            amount_in,
            spot_fp8,
            current_height,
            current_timestamp,
        )?;
        Ok(quote)
    }

    pub fn execute_swap(
        &mut self,
        input_asset: &str,
        amount_in: u128,
        spot_fp8: u128,
        current_height: u64,
        current_timestamp: u64,
    ) -> Result<VaultSwapQuote, String> {
        self.enforce_solvency()?;
        let (quote, trade_vault_units, fee_vault_units) = self.compute_quote_internal(
            input_asset,
            amount_in,
            spot_fp8,
            current_height,
            current_timestamp,
        )?;

        let (vault_protocol_cut, vault_lp_cut) =
            Self::split_fee_lp_favoring(fee_vault_units, quote.protocol_share_bps)?;

        let decayed_vol = self.effective_rolling_volume(current_height, current_timestamp);
        self.rolling_24h_volume = decayed_vol.saturating_add(trade_vault_units);
        self.last_volume_height = current_height;
        self.last_volume_timestamp = current_timestamp;

        self.total_lp_assets = self
            .total_lp_assets
            .checked_add(vault_lp_cut)
            .ok_or_else(|| "Vault total_lp_assets overflow".to_string())?;
        self.protocol_fee_accrued = self
            .protocol_fee_accrued
            .checked_add(vault_protocol_cut)
            .ok_or_else(|| "Vault protocol_fee_accrued overflow".to_string())?;
        self.actual_vault_balance = self
            .actual_vault_balance
            .checked_add(fee_vault_units)
            .ok_or_else(|| "Vault actual_vault_balance overflow".to_string())?;
        self.swap_count = self.swap_count.saturating_add(1);

        self.enforce_solvency()?;
        Ok(quote)
    }
}
