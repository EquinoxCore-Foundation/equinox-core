#![forbid(unsafe_code)]

use core::cmp::Ordering;
use std::collections::BTreeMap;

pub const CHAIN_ID_MAINNET: u64 = 9333;
pub const CHAIN_ID_TESTNET: u64 = 9333;
/// Canonical smallest atomic unit of Equinox (`1 EQX = 100,000,000 eqi`, or `teqi` on Testnet).
pub const EQI_PER_EQX: u128 = 100_000_000;
pub const MAX_SUPPLY_EQI: u128 = 21_000_000 * EQI_PER_EQX;
pub const ATOMIC_UNITS_PER_EQX: u128 = EQI_PER_EQX;
pub const MAX_SUPPLY_ATOMIC: u128 = MAX_SUPPLY_EQI;
pub const GENESIS_PREMINE_ATOMIC: u128 = 2_000_000 * EQI_PER_EQX;
pub const MINEABLE_SUPPLY_ATOMIC: u128 = 19_000_000 * EQI_PER_EQX;
/// State-bloat protection floor: minimum spendable output value (`0.00001000 EQX` = `1,000 eqi`).
/// Preserves x402 micro-payments while blocking 1-eqi UTXO state-bloat spam.
pub const MIN_UTXO_DUST_EQI: u128 = 1_000;
pub const MIN_UTXO_DUST_ATOMIC: u128 = MIN_UTXO_DUST_EQI;

pub const DOMAIN_UTXO_EMPTY_V1: &[u8] = b"EQX_UTXO_EMPTY_V1";
pub const DOMAIN_UTXO_LEAF_V1: &[u8] = b"EQX_UTXO_LEAF_V1";
pub const DOMAIN_UTXO_NODE_V1: &[u8] = b"EQX_UTXO_NODE_V1";

/// Consensus script execution versions for post-quantum crypto-agility.
/// Versions `0` and `3..=255` MUST be fail-closed rejected in mempool & block consensus.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ScriptVersion {
    /// Classical Ed25519 (P2PKH, MultiSig, Timelock, Escrow).
    V1Ed25519 = 1,
    /// Hybrid Post-Quantum Ed25519 + NIST FIPS 204 ML-DSA-44.
    V2HybridPq = 2,
}

impl ScriptVersion {
    /// Strict fail-closed parser: rejects `0` and all reserved versions `3..=255`.
    pub const fn from_u8(version: u8) -> Result<Self, ConsensusError> {
        match version {
            1 => Ok(Self::V1Ed25519),
            2 => Ok(Self::V2HybridPq),
            other => Err(ConsensusError::UnsupportedScriptVersion(other)),
        }
    }

    pub const fn as_u8(self) -> u8 {
        self as u8
    }

    pub const fn is_supported(version: u8) -> bool {
        matches!(version, 1 | 2)
    }
}

/// Consensus block header committing deterministically to the post-block UTXO state (`utxo_root`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockHeader {
    pub version: u32,
    pub height: u64,
    pub prev_block_hash: [u8; 32],
    pub merkle_root: [u8; 32],
    pub utxo_root: [u8; 32],
    pub timestamp: u64,
    pub target_bits: u64,
    pub nonce: u64,
}

impl BlockHeader {
    /// Canonical header serialization committed to PoW sealing and header hashing.
    pub fn serialize_for_hash(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(132);
        out.extend_from_slice(&self.version.to_le_bytes());
        out.extend_from_slice(&self.height.to_le_bytes());
        out.extend_from_slice(&self.prev_block_hash);
        out.extend_from_slice(&self.merkle_root);
        out.extend_from_slice(&self.utxo_root);
        out.extend_from_slice(&self.timestamp.to_le_bytes());
        out.extend_from_slice(&self.target_bits.to_le_bytes());
        out.extend_from_slice(&self.nonce.to_le_bytes());
        out
    }

    pub fn header_hash(&self) -> [u8; 32] {
        *blake3::hash(&self.serialize_for_hash()).as_bytes()
    }
}

/// Encodes an outpoint in canonical `(txid, vout_be_bytes)` order for deterministic sorting & hashing.
pub fn encode_outpoint_canonical(txid: &[u8; 32], vout: u32) -> [u8; 36] {
    let mut out = [0u8; 36];
    out[..32].copy_from_slice(txid);
    out[32..36].copy_from_slice(&vout.to_be_bytes());
    out
}

/// 100% deterministic BLAKE3 UTXO commitment root independent of HashMap iteration order.
/// Sorts every UTXO canonically by `(txid, vout_be_bytes)` via `BTreeMap` before Merkle reduction.
pub fn compute_utxo_root<I, B>(utxo_set: I) -> [u8; 32]
where
    I: IntoIterator<Item = ([u8; 32], u32, B)>,
    B: AsRef<[u8]>,
{
    let mut sorted: BTreeMap<([u8; 32], [u8; 4]), B> = BTreeMap::new();
    for (txid, vout, output_canonical_bytes) in utxo_set {
        sorted.insert((txid, vout.to_be_bytes()), output_canonical_bytes);
    }
    if sorted.is_empty() {
        return *blake3::hash(DOMAIN_UTXO_EMPTY_V1).as_bytes();
    }

    let mut level: Vec<[u8; 32]> = Vec::with_capacity(sorted.len());
    for ((txid, vout_be), output_bytes) in sorted {
        let mut hasher = blake3::Hasher::new();
        hasher.update(DOMAIN_UTXO_LEAF_V1);
        hasher.update(&txid);
        hasher.update(&vout_be);
        hasher.update(output_bytes.as_ref());
        level.push(*hasher.finalize().as_bytes());
    }

    while level.len() > 1 {
        let mut next_level = Vec::with_capacity(level.len().div_ceil(2));
        for chunk in level.chunks(2) {
            let left = chunk[0];
            let right = if chunk.len() == 2 { chunk[1] } else { chunk[0] };
            let mut hasher = blake3::Hasher::new();
            hasher.update(DOMAIN_UTXO_NODE_V1);
            hasher.update(&left);
            hasher.update(&right);
            next_level.push(*hasher.finalize().as_bytes());
        }
        level = next_level;
    }

    level[0]
}

/// Returns the canonical atomic unit symbol (`"teqi"` on Testnet, `"eqi"` on Mainnet).
pub const fn atomic_unit_symbol(is_testnet: bool) -> &'static str {
    if is_testnet {
        "teqi"
    } else {
        "eqi"
    }
}

/// Returns the canonical whole-coin ticker (`"tEQX"` on Testnet, `"EQX"` on Mainnet).
pub const fn coin_symbol(is_testnet: bool) -> &'static str {
    if is_testnet {
        "tEQX"
    } else {
        "EQX"
    }
}

/// Formats an integer `u128` `eqi` amount as an exact 8-decimal `EQX` string using pure integer arithmetic.
pub fn format_eqi_as_eqx(eqi: u128) -> String {
    let whole = eqi / EQI_PER_EQX;
    let frac = eqi % EQI_PER_EQX;
    format!("{whole}.{frac:08}")
}

/// Formats a `u128` integer with thousands comma separators (e.g. `1000` -> `"1,000"`).
pub fn format_u128_with_commas(value: u128) -> String {
    let digits = value.to_string();
    let len = digits.len();
    let mut out = String::with_capacity(len + len / 3);
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}

/// Formats an integer `eqi` amount with its unit label (`"1,000 teqi"` or `"1,000 eqi"`).
pub fn format_eqi_with_unit(eqi: u128, is_testnet: bool) -> String {
    format!(
        "{} {}",
        format_u128_with_commas(eqi),
        atomic_unit_symbol(is_testnet)
    )
}

/// Formats an integer `eqi` amount in dual display: e.g. `"0.00001000 tEQX (1,000 teqi)"`.
pub fn format_dual_eqx_eqi(eqi: u128, is_testnet: bool) -> String {
    format!(
        "{} {} ({})",
        format_eqi_as_eqx(eqi),
        coin_symbol(is_testnet),
        format_eqi_with_unit(eqi, is_testnet)
    )
}

/// Parses a human-readable decimal `EQX`/`tEQX` string (up to 8 fractional digits) into `u128` `eqi`
/// using pure checked integer arithmetic (never `f64`).
pub fn parse_eqx_to_eqi(input: &str) -> Result<u128, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("Amount string cannot be empty".to_string());
    }
    if trimmed.starts_with('-') || trimmed.starts_with('+') {
        return Err("Amount must be an unsigned decimal without sign prefix".to_string());
    }
    let mut parts = trimmed.split('.');
    let whole_str = parts.next().unwrap_or("");
    let frac_str = parts.next();
    if parts.next().is_some() {
        return Err("Invalid decimal format: multiple '.' separators".to_string());
    }
    if whole_str.is_empty() || !whole_str.bytes().all(|b| b.is_ascii_digit()) {
        return Err("Invalid whole-number part in EQX amount".to_string());
    }
    let whole: u128 = whole_str
        .parse()
        .map_err(|_| "Whole-number EQX amount overflows u128".to_string())?;
    let frac: u128 = match frac_str {
        None => 0,
        Some(f) => {
            if f.is_empty() || f.len() > 8 || !f.bytes().all(|b| b.is_ascii_digit()) {
                return Err("Fractional EQX part must contain 1..=8 ASCII digits".to_string());
            }
            let mut padded = [b'0'; 8];
            padded[..f.len()].copy_from_slice(f.as_bytes());
            let padded_str = core::str::from_utf8(&padded).map_err(|_| "Invalid UTF-8".to_string())?;
            padded_str
                .parse::<u128>()
                .map_err(|_| "Fractional EQX parse error".to_string())?
        }
    };
    whole
        .checked_mul(EQI_PER_EQX)
        .and_then(|w| w.checked_add(frac))
        .ok_or_else(|| "Total eqi amount overflows u128".to_string())
}
pub const TARGET_BLOCK_SPACING_SECS: i128 = 15;
pub const ASERT_HALF_LIFE_SECS: i128 = 14_400; // 4 hours (960 blocks)
pub const EMISSION_SPEED_FACTOR: u128 = 13_345_740; // ~4.4-year smooth half-life -> ~120-year full tail
pub const MEDIAN_TIME_PAST_WINDOW: usize = 11;
pub const MAX_FUTURE_BLOCK_TIME_SECS: u64 = 120;

/// Computes Median-Time-Past (MTP-11) over the most recent up to 11 block timestamps.
pub fn compute_median_time_past(recent_timestamps: &[u64]) -> u64 {
    if recent_timestamps.is_empty() {
        return 0;
    }
    let take_count = recent_timestamps.len().min(MEDIAN_TIME_PAST_WINDOW);
    let mut window: Vec<u64> = recent_timestamps.iter().rev().take(take_count).copied().collect();
    window.sort_unstable();
    window[window.len() / 2]
}

/// Validates a candidate block timestamp against MTP-11 lower bound and future-drift upper bound.
pub fn validate_block_timestamp(
    new_block_timestamp: u64,
    recent_timestamps: &[u64],
    current_network_time: u64,
) -> Result<(), String> {
    let max_allowed_future = current_network_time
        .checked_add(MAX_FUTURE_BLOCK_TIME_SECS)
        .unwrap_or(u64::MAX);
    if new_block_timestamp > max_allowed_future {
        return Err(format!(
            "Block timestamp ({}) exceeds maximum future drift ({})",
            new_block_timestamp, max_allowed_future
        ));
    }
    if !recent_timestamps.is_empty() {
        let mtp = compute_median_time_past(recent_timestamps);
        if new_block_timestamp <= mtp {
            return Err(format!(
                "Time-warp attack rejected: timestamp ({}) must be strictly > MTP-11 ({})",
                new_block_timestamp, mtp
            ));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConsensusError {
    InvalidHeightOrder,
    InvalidHalfLife,
    InvalidValidatorSet,
    ReorgPastFinalizedCheckpoint {
        attempted_height: u64,
        finalized_height: u64,
    },
    SupplyCapViolation,
    UnsupportedScriptVersion(u8),
    DustOutputViolation {
        amount: u128,
        min_dust: u128,
    },
}

/// Deterministic 256-bit unsigned integer (little-endian limbs) for PoW target arithmetic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct U256(pub [u64; 4]);

impl U256 {
    pub const ZERO: Self = Self([0, 0, 0, 0]);
    pub const ONE: Self = Self([1, 0, 0, 0]);
    pub const MAX: Self = Self([u64::MAX, u64::MAX, u64::MAX, u64::MAX]);

    pub fn from_be_bytes(bytes: [u8; 32]) -> Self {
        let mut limbs = [0u64; 4];
        limbs[3] = u64::from_be_bytes([
            bytes[0], bytes[1], bytes[2], bytes[3], bytes[4], bytes[5], bytes[6], bytes[7],
        ]);
        limbs[2] = u64::from_be_bytes([
            bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
        ]);
        limbs[1] = u64::from_be_bytes([
            bytes[16], bytes[17], bytes[18], bytes[19], bytes[20], bytes[21], bytes[22], bytes[23],
        ]);
        limbs[0] = u64::from_be_bytes([
            bytes[24], bytes[25], bytes[26], bytes[27], bytes[28], bytes[29], bytes[30], bytes[31],
        ]);
        Self(limbs)
    }

    pub fn from_u128(val: u128) -> Self {
        Self([val as u64, (val >> 64) as u64, 0, 0])
    }

    /// Overflow-free 256-bit x 64-bit -> 320-bit wide product.
    pub fn mul_u64_wide(self, rhs: u64) -> [u64; 5] {
        let mut out = [0u64; 5];
        let mut carry = 0u128;
        for i in 0..4 {
            let prod = (self.0[i] as u128) * (rhs as u128) + carry;
            out[i] = prod as u64;
            carry = prod >> 64;
        }
        out[4] = carry as u64;
        out
    }

    pub fn meets_target(hash_be: [u8; 32], target: U256) -> bool {
        Self::from_be_bytes(hash_be) <= target
    }
}

impl Ord for U256 {
    fn cmp(&self, other: &Self) -> Ordering {
        for i in (0..4).rev() {
            match self.0[i].cmp(&other.0[i]) {
                Ordering::Equal => continue,
                non_eq => return non_eq,
            }
        }
        Ordering::Equal
    }
}

impl PartialOrd for U256 {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

fn shift_wide_clamped(wide: [u64; 5], net_shift: i128, min_t: U256, max_t: U256) -> U256 {
    if wide == [0; 5] {
        return min_t;
    }
    if net_shift >= 256 {
        return max_t;
    }
    if net_shift <= -320 {
        return min_t;
    }

    let candidate = if net_shift < 0 {
        let s = (-net_shift) as u32;
        let limb_shift = (s / 64) as usize;
        let bit_shift = s % 64;
        let mut res = [0u64; 5];
        for i in 0..5 {
            if i + limb_shift < 5 {
                res[i] = wide[i + limb_shift] >> bit_shift;
                if bit_shift > 0 && i + limb_shift + 1 < 5 {
                    res[i] |= wide[i + limb_shift + 1] << (64 - bit_shift);
                }
            }
        }
        if res[4] != 0 {
            return max_t;
        }
        U256([res[0], res[1], res[2], res[3]])
    } else {
        if wide[4] != 0 {
            return max_t;
        }
        let s = net_shift as u32;
        if s > 0 {
            for bit_idx in (256 - s)..256 {
                let limb = (bit_idx / 64) as usize;
                let offset = bit_idx % 64;
                if ((wide[limb] >> offset) & 1) != 0 {
                    return max_t;
                }
            }
        }
        let limb_shift = (s / 64) as usize;
        let bit_shift = s % 64;
        let mut res = [0u64; 4];
        for i in (0..4).rev() {
            if i >= limb_shift {
                res[i] = wide[i - limb_shift] << bit_shift;
                if bit_shift > 0 && i > limb_shift {
                    res[i] |= wide[i - limb_shift - 1] >> (64 - bit_shift);
                }
            }
        }
        U256(res)
    };

    if candidate < min_t {
        min_t
    } else if candidate > max_t {
        max_t
    } else {
        candidate
    }
}

#[derive(Debug, Clone, Copy)]
pub struct AsertConfig {
    pub target_spacing_secs: i128,
    pub half_life_secs: i128,
    pub min_target: U256,
    pub max_target: U256,
}

impl Default for AsertConfig {
    fn default() -> Self {
        Self {
            target_spacing_secs: TARGET_BLOCK_SPACING_SECS,
            half_life_secs: ASERT_HALF_LIFE_SECS,
            min_target: U256::ONE,
            // Safe initial mainnet boundary (highest 16 bits zeroed)
            max_target: U256([u64::MAX, u64::MAX, u64::MAX, 0x0000_FFFF_FFFF_FFFF]),
        }
    }
}

impl AsertConfig {
    /// Exact integer ASERT3-2d difficulty retargeting (zero floating-point).
    pub fn calculate_next_target(
        &self,
        anchor_height: u64,
        anchor_timestamp: u64,
        anchor_target: U256,
        parent_height: u64,
        parent_timestamp: u64,
    ) -> Result<U256, ConsensusError> {
        if self.half_life_secs <= 0 {
            return Err(ConsensusError::InvalidHalfLife);
        }
        if parent_height < anchor_height {
            return Err(ConsensusError::InvalidHeightOrder);
        }

        let height_diff = (parent_height - anchor_height) as i128;
        let time_diff = (parent_timestamp as i128) - (anchor_timestamp as i128);
        let ideal_time = (height_diff + 1).saturating_mul(self.target_spacing_secs);
        let delta = time_diff.saturating_sub(ideal_time);

        let exponent = delta.saturating_mul(65_536) / self.half_life_secs;
        let shifts = exponent >> 16; // Arithmetic floor shift
        let frac = (exponent - (shifts << 16)) as u128; // Guaranteed 0..65536

        // Cubic minimax polynomial approximation for 2^(frac / 65536) * 65536
        let x = frac;
        let x2 = x * x;
        let x3 = x2 * x;
        let poly = 195_766_423_245_049u128 * x
            + 971_821_376u128 * x2
            + 5_127u128 * x3
            + (1u128 << 47);
        let factor = 65_536u128 + (poly >> 48);

        let wide = anchor_target.mul_u64_wide(factor as u64);
        let net_shift = shifts - 16;
        Ok(shift_wide_clamped(wide, net_shift, self.min_target, self.max_target))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockRewardSplit {
    pub total_subsidy: u128,
    pub miner_reward: u128,
    pub dao_treasury_reward: u128,
}

/// Strictly hard-capped 120-year smooth geometric emission (90% PoW Miner / 10% DAO Treasury).
pub fn calculate_block_subsidy(already_mined_atomic: u128) -> Result<BlockRewardSplit, ConsensusError> {
    let remaining = MINEABLE_SUPPLY_ATOMIC
        .checked_sub(already_mined_atomic)
        .ok_or(ConsensusError::SupplyCapViolation)?;
    if remaining == 0 {
        return Ok(BlockRewardSplit {
            total_subsidy: 0,
            miner_reward: 0,
            dao_treasury_reward: 0,
        });
    }

    let raw = remaining / EMISSION_SPEED_FACTOR;
    let total_subsidy = if raw == 0 { 1 } else { raw }.min(remaining);
    let dao_treasury_reward = total_subsidy / 10;
    let miner_reward = total_subsidy
        .checked_sub(dao_treasury_reward)
        .ok_or(ConsensusError::SupplyCapViolation)?;

    Ok(BlockRewardSplit {
        total_subsidy,
        miner_reward,
        dao_treasury_reward,
    })
}

/// BFT Finality Guard preventing deep 51% chain reorganizations past finalized checkpoints.
#[derive(Debug, Clone, Copy)]
pub struct BftFinalityGuard {
    pub finalized_height: u64,
    pub finalized_hash: [u8; 32],
    pub quorum_bps: u16, // 6667 = 66.67% (> 2/3 Byzantine supermajority)
}

impl BftFinalityGuard {
    pub fn new(genesis_hash: [u8; 32]) -> Self {
        Self {
            finalized_height: 0,
            finalized_hash: genesis_hash,
            quorum_bps: 6667,
        }
    }

    pub fn verify_supermajority(
        &self,
        valid_unique_sigs: usize,
        total_validators: usize,
    ) -> Result<bool, ConsensusError> {
        if total_validators == 0 || valid_unique_sigs > total_validators {
            return Err(ConsensusError::InvalidValidatorSet);
        }
        let lhs = (valid_unique_sigs as u128)
            .checked_mul(10_000)
            .ok_or(ConsensusError::InvalidValidatorSet)?;
        let rhs = (total_validators as u128)
            .checked_mul(self.quorum_bps as u128)
            .ok_or(ConsensusError::InvalidValidatorSet)?;
        Ok(lhs >= rhs)
    }

    pub fn commit_checkpoint(
        &mut self,
        new_height: u64,
        new_hash: [u8; 32],
        valid_unique_sigs: usize,
        total_validators: usize,
    ) -> Result<bool, ConsensusError> {
        if new_height <= self.finalized_height {
            return Ok(false);
        }
        if self.verify_supermajority(valid_unique_sigs, total_validators)? {
            self.finalized_height = new_height;
            self.finalized_hash = new_hash;
            return Ok(true);
        }
        Ok(false)
    }

    pub fn validate_reorg_base(&self, fork_common_ancestor_height: u64) -> Result<(), ConsensusError> {
        if fork_common_ancestor_height < self.finalized_height {
            return Err(ConsensusError::ReorgPastFinalizedCheckpoint {
                attempted_height: fork_common_ancestor_height,
                finalized_height: self.finalized_height,
            });
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_asert_exact_steady_state() {
        let cfg = AsertConfig::default();
        let anchor = U256([0, 0, 0, 0x0000_1000_0000_0000]);
        // Exact 15s block time -> target must stay identical
        let next = cfg.calculate_next_target(0, 1_000_000, anchor, 0, 1_000_015).unwrap();
        assert_eq!(next, anchor);
    }

    #[test]
    fn test_asert_doubles_and_halves_on_halflife() {
        let cfg = AsertConfig::default();
        let anchor = U256([0, 0, 0, 0x0000_1000_0000_0000]);

        // 1 half-life slower -> target doubles (difficulty halves)
        let slower = cfg
            .calculate_next_target(0, 1_000_000, anchor, 0, 1_000_015 + ASERT_HALF_LIFE_SECS as u64)
            .unwrap();
        assert_eq!(slower, U256([0, 0, 0, 0x0000_2000_0000_0000]));

        // 1 half-life faster -> target halves (difficulty doubles)
        let faster = cfg
            .calculate_next_target(0, 1_000_000, anchor, 1000, 1_000_000 + (1001 * 15) - ASERT_HALF_LIFE_SECS as u64)
            .unwrap();
        assert_eq!(faster, U256([0, 0, 0, 0x0000_0800_0000_0000]));
    }

    #[test]
    fn test_emission_never_exceeds_hard_cap() {
        let mut mined = 0u128;
        let first = calculate_block_subsidy(mined).unwrap();
        assert_eq!(first.miner_reward + first.dao_treasury_reward, first.total_subsidy);
        assert!(first.total_subsidy > 100_000_000); // > 1 EQX initially

        // Simulate near end-of-supply boundary
        mined = MINEABLE_SUPPLY_ATOMIC - 5;
        for _ in 0..5 {
            let split = calculate_block_subsidy(mined).unwrap();
            mined += split.total_subsidy;
        }
        assert_eq!(mined, MINEABLE_SUPPLY_ATOMIC);
        let after_cap = calculate_block_subsidy(mined).unwrap();
        assert_eq!(after_cap.total_subsidy, 0);
        assert_eq!(GENESIS_PREMINE_ATOMIC + mined, MAX_SUPPLY_ATOMIC);
    }

    #[test]
    fn test_bft_finality_blocks_deep_51_percent_reorg() {
        let mut guard = BftFinalityGuard::new([0u8; 32]);
        // 6 of 10 is 60% -> must NOT finalize
        assert!(!guard.commit_checkpoint(100, [7u8; 32], 6, 10).unwrap());
        // 7 of 10 is 70% (>= 66.67%) -> MUST finalize
        assert!(guard.commit_checkpoint(100, [7u8; 32], 7, 10).unwrap());
        assert_eq!(guard.finalized_height, 100);
        // Any reorg attempt below height 100 must be rejected
        assert!(guard.validate_reorg_base(99).is_err());
        assert!(guard.validate_reorg_base(100).is_ok());
    }

    #[test]
    fn test_eqi_constants_and_integer_formatting_and_parsing() {
        assert_eq!(EQI_PER_EQX, 100_000_000);
        assert_eq!(MAX_SUPPLY_EQI, 2_100_000_000_000_000);
        assert_eq!(ATOMIC_UNITS_PER_EQX, EQI_PER_EQX);
        assert_eq!(MAX_SUPPLY_ATOMIC, MAX_SUPPLY_EQI);

        assert_eq!(atomic_unit_symbol(false), "eqi");
        assert_eq!(atomic_unit_symbol(true), "teqi");
        assert_eq!(format_eqi_as_eqx(1_000), "0.00001000");
        assert_eq!(
            format_dual_eqx_eqi(1_000, true),
            "0.00001000 tEQX (1,000 teqi)"
        );
        assert_eq!(
            format_dual_eqx_eqi(EQI_PER_EQX, false),
            "1.00000000 EQX (100,000,000 eqi)"
        );

        assert_eq!(parse_eqx_to_eqi("0.00001000").unwrap(), 1_000);
        assert_eq!(parse_eqx_to_eqi("1").unwrap(), EQI_PER_EQX);
        assert_eq!(parse_eqx_to_eqi("21000000").unwrap(), MAX_SUPPLY_EQI);
        assert!(parse_eqx_to_eqi("-1").is_err());
        assert!(parse_eqx_to_eqi("1.123456789").is_err());
    }

    #[test]
    fn test_compute_utxo_root_deterministic_and_header_binding() {
        let empty = compute_utxo_root(core::iter::empty::<([u8; 32], u32, &[u8])>());
        assert_eq!(empty, *blake3::hash(DOMAIN_UTXO_EMPTY_V1).as_bytes());

        let tx_a = [0x11u8; 32];
        let tx_b = [0x22u8; 32];
        let out_1 = b"output_payload_1".to_vec();
        let out_2 = b"output_payload_2".to_vec();
        let out_3 = b"output_payload_3".to_vec();

        let root_fwd = compute_utxo_root([
            (tx_a, 0u32, out_1.as_slice()),
            (tx_a, 1u32, out_2.as_slice()),
            (tx_b, 0u32, out_3.as_slice()),
        ]);
        let root_rev = compute_utxo_root([
            (tx_b, 0u32, out_3.as_slice()),
            (tx_a, 1u32, out_2.as_slice()),
            (tx_a, 0u32, out_1.as_slice()),
        ]);
        assert_eq!(root_fwd, root_rev);

        let mut hdr = BlockHeader {
            version: 1,
            height: 0,
            prev_block_hash: [0u8; 32],
            merkle_root: [0xAAu8; 32],
            utxo_root: root_fwd,
            timestamp: (u32::MAX as u64) + 1_000_000_000, // post-2106 100+ year timestamp
            target_bits: 1,
            nonce: 0,
        };
        let h1 = hdr.header_hash();
        hdr.utxo_root[0] ^= 0x01;
        assert_ne!(h1, hdr.header_hash());
    }

    #[test]
    fn test_script_version_fail_closed_and_100yr_timestamp() {
        assert_eq!(ScriptVersion::from_u8(1), Ok(ScriptVersion::V1Ed25519));
        assert_eq!(ScriptVersion::from_u8(2), Ok(ScriptVersion::V2HybridPq));
        assert_eq!(
            ScriptVersion::from_u8(0),
            Err(ConsensusError::UnsupportedScriptVersion(0))
        );
        for v in 3..=u8::MAX {
            assert_eq!(
                ScriptVersion::from_u8(v),
                Err(ConsensusError::UnsupportedScriptVersion(v))
            );
        }

        // Verify post-2106 u64 timestamp validation without u32 truncation
        let t_future = (u32::MAX as u64) + 86_400;
        assert!(validate_block_timestamp(t_future, &[t_future - 15], t_future).is_ok());
        assert!(validate_block_timestamp(t_future - 20, &[t_future - 15], t_future).is_err());
        assert_eq!(MIN_UTXO_DUST_EQI, 1_000);
    }
}
