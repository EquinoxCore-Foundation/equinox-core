#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashMap};

use equinox_consensus::ATOMIC_UNITS_PER_EQX;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::dex_hooks::{
    FeeTierConfig, FeeTierPreset, HookPhase, HookRule, TestnetDexEngine, BPS_DENOMINATOR,
};

pub const MIN_LP_LOCK_BLOCKS: u64 = 100;
pub const VESTING_LOCK_30_DAYS_SECS: u64 = 30 * 86_400; // 2,592,000 seconds (30 days)
pub const DEFAULT_AUCTION_DURATION_SECS: u64 = 86_400; // 24 hours
pub const MAX_LAUNCH_NAME_LEN: usize = 64;
pub const MAX_LAUNCH_SYMBOL_LEN: usize = 16;
pub const MAX_COMMUNITY_FEE_BPS: u64 = 500;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchMode {
    CustomFairAuction,
    InstantCommunity,
}

impl LaunchMode {
    pub fn from_str(s: &str) -> Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "custom_fair_auction" | "fair_auction" | "auction" => Ok(Self::CustomFairAuction),
            "instant_community" | "instant" | "community" => Ok(Self::InstantCommunity),
            other => Err(format!(
                "Invalid launch mode '{}': expected 'custom_fair_auction' or 'instant_community'",
                other
            )),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::CustomFairAuction => "custom_fair_auction",
            Self::InstantCommunity => "instant_community",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchStatus {
    Upcoming,
    Active,
    Succeeded,
    Finalized,
    Failed,
    Cancelled,
}

impl LaunchStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Upcoming => "UPCOMING",
            Self::Active => "ACTIVE",
            Self::Succeeded => "SUCCEEDED",
            Self::Finalized => "FINALIZED",
            Self::Failed => "FAILED",
            Self::Cancelled => "CANCELLED",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContributorState {
    pub address: String,
    pub contributed_atomic: u128,
    pub claimed_tokens_atomic: u128,
    pub refunded: bool,
    pub last_contribute_height: u64,
}

impl ContributorState {
    pub fn to_json(&self) -> Value {
        json!({
            "address": self.address,
            "contributed_atomic": self.contributed_atomic.to_string(),
            "claimed_tokens_atomic": self.claimed_tokens_atomic.to_string(),
            "refunded": self.refunded,
            "last_contribute_height": self.last_contribute_height
        })
    }
}

#[derive(Debug, Clone)]
pub struct FairLaunchConfig {
    pub mode: LaunchMode,
    pub quote_asset: String,
    pub name: String,
    pub symbol: String,
    pub decimals: u8,
    pub creator: String,
    pub total_supply_atomic: u128,
    pub sale_allocation_atomic: u128,
    pub lp_allocation_atomic: u128,
    pub soft_cap_eqx_atomic: u128,
    pub hard_cap_eqx_atomic: u128,
    pub min_contribution_atomic: u128,
    pub max_contribution_atomic: u128,
    pub start_height: u64,
    pub end_height: u64,
    pub start_timestamp: u64,
    pub end_timestamp: u64,
    pub lp_lock_blocks: u64,
    pub vesting_lock_secs: u64,
    pub creator_fee_bps: u64,
    pub builder_fee_bps: u64,
    pub initial_eqx_liquidity_atomic: u128,
    pub anti_snipe_max_bps: u64,
    pub anti_snipe_cooldown_blocks: u64,
}

#[derive(Debug, Clone)]
pub struct FairLaunchCampaign {
    pub launch_id: String,
    pub mode: LaunchMode,
    pub quote_asset: String,
    pub name: String,
    pub symbol: String,
    pub decimals: u8,
    pub creator: String,
    pub total_supply_atomic: u128,
    pub sale_allocation_atomic: u128,
    pub lp_allocation_atomic: u128,
    pub soft_cap_eqx_atomic: u128,
    pub hard_cap_eqx_atomic: u128,
    pub min_contribution_atomic: u128,
    pub max_contribution_atomic: u128,
    pub start_height: u64,
    pub end_height: u64,
    pub start_timestamp: u64,
    pub end_timestamp: u64,
    pub lp_lock_blocks: u64,
    pub vesting_lock_secs: u64,
    pub vesting_unlock_timestamp: Option<u64>,
    pub creator_fee_bps: u64,
    pub builder_fee_bps: u64,
    pub anti_snipe_max_bps: u64,
    pub anti_snipe_cooldown_blocks: u64,
    pub lp_unlock_height: Option<u64>,
    pub pool_id: Option<String>,
    pub hook_id: Option<String>,
    pub lp_lock_holder: Option<String>,
    pub total_raised_atomic: u128,
    pub contributors: BTreeMap<String, ContributorState>,
    pub finalized: bool,
    pub cancelled: bool,
    pub created_height: u64,
    pub created_timestamp: u64,
}

impl FairLaunchCampaign {
    pub fn status(&self, current_height: u64, current_timestamp: u64) -> LaunchStatus {
        if self.cancelled {
            return LaunchStatus::Cancelled;
        }
        if self.finalized {
            return LaunchStatus::Finalized;
        }
        if current_height < self.start_height || current_timestamp < self.start_timestamp {
            return LaunchStatus::Upcoming;
        }
        if self.total_raised_atomic >= self.hard_cap_eqx_atomic {
            return LaunchStatus::Succeeded;
        }
        if current_height <= self.end_height && current_timestamp <= self.end_timestamp {
            return LaunchStatus::Active;
        }
        if self.total_raised_atomic >= self.soft_cap_eqx_atomic {
            LaunchStatus::Succeeded
        } else {
            LaunchStatus::Failed
        }
    }

    pub fn clearing_price_eqx_fp8(&self) -> u128 {
        if self.sale_allocation_atomic == 0 || self.total_raised_atomic == 0 {
            return 0;
        }
        self.total_raised_atomic
            .saturating_mul(ATOMIC_UNITS_PER_EQX)
            / self.sale_allocation_atomic
    }

    pub fn progress_bps(&self) -> u64 {
        if self.hard_cap_eqx_atomic == 0 {
            return 0;
        }
        self.total_raised_atomic
            .saturating_mul(BPS_DENOMINATOR)
            .checked_div(self.hard_cap_eqx_atomic)
            .unwrap_or(0)
            .min(BPS_DENOMINATOR) as u64
    }

    pub fn allocated_tokens_for(&self, contributed_atomic: u128) -> u128 {
        if self.total_raised_atomic == 0 || contributed_atomic == 0 {
            return 0;
        }
        contributed_atomic
            .saturating_mul(self.sale_allocation_atomic)
            / self.total_raised_atomic
    }

    pub fn to_json(
        &self,
        current_height: u64,
        current_timestamp: u64,
        contributor_filter: Option<&str>,
    ) -> Value {
        let status = self.status(current_height, current_timestamp);
        let contributor_view = contributor_filter.and_then(|addr| {
            self.contributors.get(addr.trim()).map(|c| {
                let est_tokens = self.allocated_tokens_for(c.contributed_atomic);
                json!({
                    "address": c.address,
                    "contributed_atomic": c.contributed_atomic.to_string(),
                    "estimated_tokens_atomic": est_tokens.to_string(),
                    "claimed_tokens_atomic": c.claimed_tokens_atomic.to_string(),
                    "refunded": c.refunded,
                    "last_contribute_height": c.last_contribute_height
                })
            })
        });

        let prog_bps = self.progress_bps();
        let prog_pct = format!("{}.{:02}%", prog_bps / 100, prog_bps % 100);
        let raised_teqx = if self.quote_asset == "tEQX" {
            self.total_raised_atomic.to_string()
        } else {
            "0".to_string()
        };
        let raised_tusdt = if self.quote_asset == "tUSDT" {
            self.total_raised_atomic.to_string()
        } else {
            "0".to_string()
        };

        json!({
            "launch_id": self.launch_id,
            "mode": self.mode.as_str(),
            "quote_asset": self.quote_asset,
            "name": self.name,
            "symbol": self.symbol,
            "decimals": self.decimals,
            "creator": self.creator,
            "status": status.as_str(),
            "fair_launch_invariants": {
                "zero_insider_premine": true,
                "uniform_clearing_price": true,
                "anti_whale_per_wallet_cap": true,
                "lp_lock_blocks": self.lp_lock_blocks,
                "vesting_lock_secs": self.vesting_lock_secs
            },
            "fees": {
                "creator_fee_bps": self.creator_fee_bps,
                "builder_fee_bps": self.builder_fee_bps
            },
            "total_supply_atomic": self.total_supply_atomic.to_string(),
            "sale_allocation_atomic": self.sale_allocation_atomic.to_string(),
            "lp_allocation_atomic": self.lp_allocation_atomic.to_string(),
            "soft_cap_eqx_atomic": self.soft_cap_eqx_atomic.to_string(),
            "hard_cap_eqx_atomic": self.hard_cap_eqx_atomic.to_string(),
            "min_contribution_atomic": self.min_contribution_atomic.to_string(),
            "max_buy_cap_atomic": self.max_contribution_atomic.to_string(),
            "max_contribution_atomic": self.max_contribution_atomic.to_string(),
            "total_raised_atomic": self.total_raised_atomic.to_string(),
            "raised_teqx_atomic": raised_teqx,
            "raised_tusdt_atomic": raised_tusdt,
            "progress_bps": prog_bps,
            "progress_percent": prog_pct,
            "clearing_price_eqx_fp8": self.clearing_price_eqx_fp8().to_string(),
            "contributor_count": self.contributors.len(),
            "start_height": self.start_height,
            "end_height": self.end_height,
            "start_timestamp": self.start_timestamp,
            "end_timestamp": self.end_timestamp,
            "current_height": current_height,
            "current_timestamp": current_timestamp,
            "lp_unlock_height": self.lp_unlock_height,
            "vesting_unlock_timestamp": self.vesting_unlock_timestamp,
            "pool_id": self.pool_id,
            "hook_id": self.hook_id,
            "lp_lock_holder": self.lp_lock_holder,
            "finalized": self.finalized,
            "cancelled": self.cancelled,
            "created_height": self.created_height,
            "created_timestamp": self.created_timestamp,
            "contributor": contributor_view
        })
    }
}

#[derive(Clone)]
pub struct FairLaunchpadRegistry {
    pub launches: BTreeMap<String, FairLaunchCampaign>,
    pub symbol_index: HashMap<String, String>,
    launch_nonce: u64,
}

impl FairLaunchpadRegistry {
    pub fn new() -> Self {
        Self {
            launches: BTreeMap::new(),
            symbol_index: HashMap::new(),
            launch_nonce: 0,
        }
    }

    pub fn create_launch(
        &mut self,
        cfg: FairLaunchConfig,
        dex: &mut TestnetDexEngine,
        current_height: u64,
        current_timestamp: u64,
    ) -> Result<FairLaunchCampaign, String> {
        let name = cfg.name.trim().to_string();
        if name.is_empty() || name.len() > MAX_LAUNCH_NAME_LEN {
            return Err(format!(
                "Launch name must be 1..={} characters",
                MAX_LAUNCH_NAME_LEN
            ));
        }

        let quote_asset = match cfg.quote_asset.trim().to_ascii_uppercase().as_str() {
            "" | "TEQX" | "EQX" => "tEQX".to_string(),
            "TUSDT" | "USDT" => "tUSDT".to_string(),
            other => {
                return Err(format!(
                    "Unsupported quote_asset '{}': expected 'tEQX' or 'tUSDT'",
                    other
                ));
            }
        };

        let symbol = cfg.symbol.trim().to_ascii_uppercase();
        if symbol.is_empty()
            || symbol.len() > MAX_LAUNCH_SYMBOL_LEN
            || !symbol.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return Err(format!(
                "Launch symbol must be 1..={} alphanumeric/underscore characters",
                MAX_LAUNCH_SYMBOL_LEN
            ));
        }
        if matches!(symbol.as_str(), "EQX" | "USDT") {
            return Err(format!("Symbol '{}' is reserved", symbol));
        }
        if self.symbol_index.contains_key(&symbol) {
            return Err(format!(
                "Fair launch symbol '{}' already exists on Testnet",
                symbol
            ));
        }
        if cfg.decimals > 18 {
            return Err("Token decimals must be <= 18".to_string());
        }
        if cfg.total_supply_atomic == 0 || cfg.lp_allocation_atomic == 0 {
            return Err("Total supply and LP allocation must be > 0".to_string());
        }
        let sum_alloc = cfg
            .sale_allocation_atomic
            .checked_add(cfg.lp_allocation_atomic)
            .ok_or_else(|| "Allocation sum overflow".to_string())?;
        if sum_alloc != cfg.total_supply_atomic {
            return Err(
                "Fair launch requires sale_allocation_atomic + lp_allocation_atomic == total_supply_atomic (0% insider premine)"
                    .to_string(),
            );
        }
        if cfg.lp_lock_blocks < MIN_LP_LOCK_BLOCKS {
            return Err(format!(
                "Fair launch requires lp_lock_blocks >= {}",
                MIN_LP_LOCK_BLOCKS
            ));
        }
        if cfg.anti_snipe_max_bps == 0 || cfg.anti_snipe_max_bps > 10_000 {
            return Err("anti_snipe_max_bps must be in 1..=10000".to_string());
        }
        if cfg.creator_fee_bps.saturating_add(cfg.builder_fee_bps) > MAX_COMMUNITY_FEE_BPS {
            return Err(format!(
                "Combined creator_fee_bps + builder_fee_bps exceeds max {} bps",
                MAX_COMMUNITY_FEE_BPS
            ));
        }

        match cfg.mode {
            LaunchMode::CustomFairAuction => {
                if cfg.sale_allocation_atomic == 0 {
                    return Err("custom_fair_auction requires sale_allocation_atomic > 0".to_string());
                }
                if cfg.soft_cap_eqx_atomic == 0 || cfg.soft_cap_eqx_atomic > cfg.hard_cap_eqx_atomic
                {
                    return Err(
                        "Invalid soft_cap_eqx_atomic / hard_cap_eqx_atomic bounds".to_string()
                    );
                }
                if cfg.min_contribution_atomic == 0
                    || cfg.min_contribution_atomic > cfg.max_contribution_atomic
                    || cfg.max_contribution_atomic > cfg.hard_cap_eqx_atomic
                {
                    return Err(
                        "Invalid min_contribution_atomic / max_buy_cap_atomic bounds".to_string(),
                    );
                }
                if cfg.end_height < cfg.start_height || cfg.end_timestamp < cfg.start_timestamp {
                    return Err("Launch end time/height must be >= start time/height".to_string());
                }
            }
            LaunchMode::InstantCommunity => {
                if cfg.initial_eqx_liquidity_atomic == 0 {
                    return Err(
                        "instant_community mode requires initial_eqx_liquidity_atomic > 0"
                            .to_string(),
                    );
                }
            }
        }

        self.launch_nonce = self.launch_nonce.saturating_add(1);
        let mut h = Sha256::new();
        h.update(b"EQX_FAIR_LAUNCHPAD_V1");
        h.update(&self.launch_nonce.to_le_bytes());
        h.update(symbol.as_bytes());
        h.update(cfg.creator.trim().as_bytes());
        let digest: [u8; 32] = h.finalize().into();
        let launch_id = format!(
            "launch_{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
            digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7]
        );

        let vesting_secs = match cfg.mode {
            LaunchMode::CustomFairAuction => cfg.vesting_lock_secs.max(VESTING_LOCK_30_DAYS_SECS),
            LaunchMode::InstantCommunity => 0,
        };

        let mut campaign = FairLaunchCampaign {
            launch_id: launch_id.clone(),
            mode: cfg.mode,
            quote_asset,
            name,
            symbol: symbol.clone(),
            decimals: cfg.decimals,
            creator: cfg.creator.trim().to_string(),
            total_supply_atomic: cfg.total_supply_atomic,
            sale_allocation_atomic: cfg.sale_allocation_atomic,
            lp_allocation_atomic: cfg.lp_allocation_atomic,
            soft_cap_eqx_atomic: cfg.soft_cap_eqx_atomic,
            hard_cap_eqx_atomic: cfg.hard_cap_eqx_atomic,
            min_contribution_atomic: cfg.min_contribution_atomic,
            max_contribution_atomic: cfg.max_contribution_atomic,
            start_height: cfg.start_height,
            end_height: cfg.end_height,
            start_timestamp: cfg.start_timestamp,
            end_timestamp: cfg.end_timestamp,
            lp_lock_blocks: cfg.lp_lock_blocks,
            vesting_lock_secs: vesting_secs,
            vesting_unlock_timestamp: if cfg.mode == LaunchMode::CustomFairAuction {
                Some(cfg.end_timestamp.saturating_add(vesting_secs))
            } else {
                None
            },
            creator_fee_bps: cfg.creator_fee_bps,
            builder_fee_bps: cfg.builder_fee_bps,
            anti_snipe_max_bps: cfg.anti_snipe_max_bps,
            anti_snipe_cooldown_blocks: cfg.anti_snipe_cooldown_blocks,
            lp_unlock_height: None,
            pool_id: None,
            hook_id: None,
            lp_lock_holder: None,
            total_raised_atomic: 0,
            contributors: BTreeMap::new(),
            finalized: false,
            cancelled: false,
            created_height: current_height,
            created_timestamp: current_timestamp,
        };

        // For instant_community mode: immediately seed & lock LP pool with HighVolatility (90 bps) tier + anti-snipe hook!
        if cfg.mode == LaunchMode::InstantCommunity {
            campaign.total_raised_atomic = cfg.initial_eqx_liquidity_atomic;
            Self::seed_locked_pool_and_hook(
                &mut campaign,
                dex,
                current_height,
                Some(FeeTierPreset::HighVolatility.default_config(true)),
            )?;
            campaign.finalized = true;
        }

        self.symbol_index.insert(symbol, launch_id.clone());
        self.launches.insert(launch_id, campaign.clone());
        Ok(campaign)
    }

    fn seed_locked_pool_and_hook(
        campaign: &mut FairLaunchCampaign,
        dex: &mut TestnetDexEngine,
        current_height: u64,
        fee_config: Option<FeeTierConfig>,
    ) -> Result<(), String> {
        let quote_sym = if campaign.quote_asset == "tUSDT" {
            "USDT"
        } else {
            "EQX"
        };
        let pool_id = format!("{}_{}", campaign.symbol, quote_sym);
        let cfg =
            fee_config.unwrap_or_else(|| FeeTierPreset::HighVolatility.default_config(true));
        dex.create_pool(
            &pool_id,
            &campaign.symbol,
            quote_sym,
            cfg,
            Some(campaign.creator.clone()),
            None,
        )?;

        let unlock_height = current_height.saturating_add(campaign.lp_lock_blocks);
        let lock_holder = format!("LAUNCHPAD_LP_LOCK:{}", campaign.launch_id);
        let pool = match dex.pools.get_mut(&pool_id) {
            Some(p) => p,
            None => return Err(format!("Pool '{}' missing after creation", pool_id)),
        };
        let lock_res = pool.add_liquidity(
            &lock_holder,
            campaign.lp_allocation_atomic,
            campaign.total_raised_atomic,
            Some(unlock_height),
        );
        if let Err(err) = lock_res {
            dex.pools.remove(&pool_id);
            return Err(err);
        }

        let mut rules = vec![
            HookRule::MaxTradeSizeBps {
                max_pool_bps: campaign.anti_snipe_max_bps,
            },
            HookRule::EmitEvent {
                tag: format!("fair_launch_{}", campaign.symbol),
            },
        ];
        if campaign.anti_snipe_cooldown_blocks > 0 {
            rules.push(HookRule::CooldownBlocks {
                min_blocks: campaign.anti_snipe_cooldown_blocks,
            });
        }
        let hook = dex.register_swap_hook(
            &format!("{} FairLaunch Guard", campaign.symbol),
            &pool_id,
            &campaign.creator,
            HookPhase::BeforeSwap,
            1,
            true,
            rules,
            current_height,
            None,
        )?;

        campaign.lp_unlock_height = Some(unlock_height);
        campaign.pool_id = Some(pool_id);
        campaign.hook_id = Some(hook.hook_id);
        campaign.lp_lock_holder = Some(lock_holder);
        Ok(())
    }

    pub fn contribute(
        &mut self,
        launch_id: &str,
        contributor_addr: &str,
        amount_atomic: u128,
        dex: &mut TestnetDexEngine,
        current_height: u64,
        current_timestamp: u64,
    ) -> Result<(&FairLaunchCampaign, ContributorState, bool), String> {
        let lid = launch_id.trim();
        let campaign = self
            .launches
            .get_mut(lid)
            .ok_or_else(|| format!("Fair launch '{}' not found", lid))?;
        if campaign.mode == LaunchMode::InstantCommunity {
            return Err(
                "instant_community launch is already live on DEX pool; trade directly via eqx_executeSwap"
                    .to_string(),
            );
        }
        let status = campaign.status(current_height, current_timestamp);
        if status != LaunchStatus::Active {
            return Err(format!(
                "Fair launch '{}' is {} and not accepting contributions",
                lid,
                status.as_str()
            ));
        }
        if amount_atomic < campaign.min_contribution_atomic {
            return Err(format!(
                "Contribution {} is below min_contribution_atomic {}",
                amount_atomic, campaign.min_contribution_atomic
            ));
        }

        let clean_addr = contributor_addr.trim().to_string();
        let existing_contrib = campaign
            .contributors
            .get(&clean_addr)
            .map(|c| c.contributed_atomic)
            .unwrap_or(0);
        let new_user_total = existing_contrib
            .checked_add(amount_atomic)
            .ok_or_else(|| "Contributor total overflow".to_string())?;
        if new_user_total > campaign.max_contribution_atomic {
            return Err(format!(
                "Contribution would exceed anti-whale max_buy_cap_atomic ({})",
                campaign.max_contribution_atomic
            ));
        }

        let new_total_raised = campaign
            .total_raised_atomic
            .checked_add(amount_atomic)
            .ok_or_else(|| "Total raised overflow".to_string())?;
        if new_total_raised > campaign.hard_cap_eqx_atomic {
            return Err(format!(
                "Contribution would exceed hard_cap_eqx_atomic ({})",
                campaign.hard_cap_eqx_atomic
            ));
        }

        campaign.total_raised_atomic = new_total_raised;
        let entry = campaign
            .contributors
            .entry(clean_addr.clone())
            .or_insert_with(|| ContributorState {
                address: clean_addr,
                contributed_atomic: 0,
                claimed_tokens_atomic: 0,
                refunded: false,
                last_contribute_height: current_height,
            });
        entry.contributed_atomic = new_user_total;
        entry.last_contribute_height = current_height;
        let snap = entry.clone();

        // Automatically seed a 0.90% (90 bps) AMM pool when target (hard cap) is reached
        let mut auto_seeded_pool = false;
        if campaign.total_raised_atomic >= campaign.hard_cap_eqx_atomic && !campaign.finalized {
            Self::seed_locked_pool_and_hook(
                campaign,
                dex,
                current_height,
                Some(FeeTierPreset::HighVolatility.default_config(true)),
            )?;
            campaign.finalized = true;
            if campaign.mode == LaunchMode::CustomFairAuction {
                campaign.vesting_unlock_timestamp =
                    Some(current_timestamp.saturating_add(campaign.vesting_lock_secs));
            }
            auto_seeded_pool = true;
        }

        Ok((self.launches.get(lid).unwrap(), snap, auto_seeded_pool))
    }

    pub fn finalize(
        &mut self,
        launch_id: &str,
        dex: &mut TestnetDexEngine,
        current_height: u64,
        current_timestamp: u64,
        fee_config: Option<FeeTierConfig>,
    ) -> Result<&FairLaunchCampaign, String> {
        let lid = launch_id.trim();
        let campaign = self
            .launches
            .get_mut(lid)
            .ok_or_else(|| format!("Fair launch '{}' not found", lid))?;
        let status = campaign.status(current_height, current_timestamp);
        if status != LaunchStatus::Succeeded {
            return Err(format!(
                "Fair launch '{}' cannot be finalized in status {}",
                lid,
                status.as_str()
            ));
        }

        Self::seed_locked_pool_and_hook(campaign, dex, current_height, fee_config)?;
        campaign.finalized = true;
        if campaign.mode == LaunchMode::CustomFairAuction {
            campaign.vesting_unlock_timestamp =
                Some(current_timestamp.saturating_add(campaign.vesting_lock_secs));
        }

        Ok(self.launches.get(lid).unwrap())
    }

    pub fn claim_tokens(
        &mut self,
        launch_id: &str,
        contributor_addr: &str,
        current_timestamp: u64,
    ) -> Result<(u128, &FairLaunchCampaign), String> {
        let lid = launch_id.trim();
        let clean_addr = contributor_addr.trim();
        let campaign = self
            .launches
            .get_mut(lid)
            .ok_or_else(|| format!("Fair launch '{}' not found", lid))?;
        if !campaign.finalized {
            return Err(format!("Fair launch '{}' is not finalized yet", lid));
        }
        if let Some(unlock_ts) = campaign.vesting_unlock_timestamp {
            if current_timestamp < unlock_ts {
                return Err(format!(
                    "30-day vesting lock active until timestamp {} (current {})",
                    unlock_ts, current_timestamp
                ));
            }
        }

        let total_raised = campaign.total_raised_atomic;
        let sale_alloc = campaign.sale_allocation_atomic;
        let entry = campaign
            .contributors
            .get_mut(clean_addr)
            .ok_or_else(|| format!("Address '{}' did not contribute to '{}'", clean_addr, lid))?;
        if entry.claimed_tokens_atomic > 0 {
            return Err("Tokens already claimed for this contributor".to_string());
        }
        if entry.refunded || entry.contributed_atomic == 0 {
            return Err("No claimable contribution found".to_string());
        }

        let tokens = crate::dex_hooks::DexPool::mul_div_u256(
            entry.contributed_atomic,
            sale_alloc,
            total_raised,
        )
        .map_err(|e| format!("Claim calculation overflow: {}", e))?;
        if tokens == 0 {
            return Err("Calculated token allocation rounded to zero".to_string());
        }
        entry.claimed_tokens_atomic = tokens;
        Ok((tokens, self.launches.get(lid).unwrap()))
    }

    pub fn refund(
        &mut self,
        launch_id: &str,
        contributor_addr: &str,
        current_height: u64,
        current_timestamp: u64,
    ) -> Result<(u128, &FairLaunchCampaign), String> {
        let lid = launch_id.trim();
        let clean_addr = contributor_addr.trim();
        let campaign = self
            .launches
            .get_mut(lid)
            .ok_or_else(|| format!("Fair launch '{}' not found", lid))?;
        let status = campaign.status(current_height, current_timestamp);
        if status != LaunchStatus::Failed && status != LaunchStatus::Cancelled {
            return Err(format!(
                "Refund unavailable while launch '{}' is {}",
                lid,
                status.as_str()
            ));
        }

        let entry = campaign
            .contributors
            .get_mut(clean_addr)
            .ok_or_else(|| format!("Address '{}' did not contribute to '{}'", clean_addr, lid))?;
        if entry.refunded {
            return Err("Contribution already refunded".to_string());
        }
        let amount = entry.contributed_atomic;
        if amount == 0 {
            return Err("Zero refundable balance".to_string());
        }
        entry.refunded = true;
        Ok((amount, self.launches.get(lid).unwrap()))
    }

    pub fn cancel(
        &mut self,
        launch_id: &str,
        caller: &str,
        current_height: u64,
        current_timestamp: u64,
    ) -> Result<&FairLaunchCampaign, String> {
        let lid = launch_id.trim();
        let campaign = self
            .launches
            .get_mut(lid)
            .ok_or_else(|| format!("Fair launch '{}' not found", lid))?;
        if campaign.creator != caller.trim() {
            return Err("Only launch creator can cancel".to_string());
        }
        if campaign.finalized || campaign.cancelled {
            return Err("Launch already finalized or cancelled".to_string());
        }
        let status = campaign.status(current_height, current_timestamp);
        if status == LaunchStatus::Succeeded {
            return Err("Cannot cancel a launch that already met soft cap".to_string());
        }
        campaign.cancelled = true;
        self.symbol_index.remove(&campaign.symbol);
        Ok(self.launches.get(lid).unwrap())
    }
}
