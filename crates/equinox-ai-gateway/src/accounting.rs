use thiserror::Error;

pub const BPS_DENOMINATOR: u128 = 10_000;
pub const TOKENS_PER_MILLION: u128 = 1_000_000;
pub const MAX_PROTOCOL_FEE_BPS: u16 = 300;
pub const MAX_APP_FEE_BPS: u16 = 1_000;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum AccountingError {
    #[error("protocol fee bps {0} exceeds max {MAX_PROTOCOL_FEE_BPS}")]
    ProtocolFeeTooHigh(u16),
    #[error("app fee bps {0} exceeds max {MAX_APP_FEE_BPS}")]
    AppFeeTooHigh(u16),
    #[error("integer arithmetic overflow")]
    Overflow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RevenueSplit {
    pub total_eqi: u64,
    pub provider_share_eqi: u64,
    pub app_share_eqi: u64,
    pub protocol_share_eqi: u64,
}

/// Calculates total inference cost in EQI using 100% integer arithmetic with ceiling division
/// so not even a single token leaks for free when prices are non-zero.
pub fn calculate_token_cost_eqi(
    prompt_tokens: u64,
    completion_tokens: u64,
    price_input_eqi_per_1m: u64,
    price_output_eqi_per_1m: u64,
) -> Result<u64, AccountingError> {
    let input_num = (prompt_tokens as u128)
        .checked_mul(price_input_eqi_per_1m as u128)
        .ok_or(AccountingError::Overflow)?;
    let output_num = (completion_tokens as u128)
        .checked_mul(price_output_eqi_per_1m as u128)
        .ok_or(AccountingError::Overflow)?;
    let total_num = input_num
        .checked_add(output_num)
        .ok_or(AccountingError::Overflow)?;

    let cost_u128 = total_num.div_ceil(TOKENS_PER_MILLION);
    u64::try_from(cost_u128).map_err(|_| AccountingError::Overflow)
}

/// Computes the 3-way revenue split (Provider + App Reseller + Equinox Treasury) using pure
/// integer arithmetic. Enforces the strict invariant:
/// `provider_share_eqi + app_share_eqi + protocol_share_eqi == total_eqi`.
pub fn compute_revenue_split(
    total_eqi: u64,
    protocol_fee_bps: u16,
    app_fee_bps: u16,
) -> Result<RevenueSplit, AccountingError> {
    if protocol_fee_bps > MAX_PROTOCOL_FEE_BPS {
        return Err(AccountingError::ProtocolFeeTooHigh(protocol_fee_bps));
    }
    if app_fee_bps > MAX_APP_FEE_BPS {
        return Err(AccountingError::AppFeeTooHigh(app_fee_bps));
    }

    let total = total_eqi as u128;
    let protocol_share = total
        .checked_mul(protocol_fee_bps as u128)
        .ok_or(AccountingError::Overflow)?
        .checked_div(BPS_DENOMINATOR)
        .ok_or(AccountingError::Overflow)?;

    let app_share = total
        .checked_mul(app_fee_bps as u128)
        .ok_or(AccountingError::Overflow)?
        .checked_div(BPS_DENOMINATOR)
        .ok_or(AccountingError::Overflow)?;

    let fee_sum = protocol_share
        .checked_add(app_share)
        .ok_or(AccountingError::Overflow)?;
    let provider_share = total
        .checked_sub(fee_sum)
        .ok_or(AccountingError::Overflow)?;

    let provider_share_eqi =
        u64::try_from(provider_share).map_err(|_| AccountingError::Overflow)?;
    let app_share_eqi = u64::try_from(app_share).map_err(|_| AccountingError::Overflow)?;
    let protocol_share_eqi =
        u64::try_from(protocol_share).map_err(|_| AccountingError::Overflow)?;

    debug_assert_eq!(
        (provider_share_eqi as u128) + (app_share_eqi as u128) + (protocol_share_eqi as u128),
        total
    );

    Ok(RevenueSplit {
        total_eqi,
        provider_share_eqi,
        app_share_eqi,
        protocol_share_eqi,
    })
}

/// Conservatively estimates prompt tokens from UTF-8 byte length using integer ceiling division
/// (~3 bytes per token + per-message framing overhead).
pub fn estimate_prompt_tokens(messages_text_bytes: u64, message_count: u64) -> u64 {
    let text_tokens = messages_text_bytes.div_ceil(3);
    let framing_overhead = message_count.saturating_mul(8).saturating_add(16);
    text_tokens.saturating_add(framing_overhead)
}

/// Conservatively estimates completion tokens from UTF-8 byte length when an upstream streaming
/// response omits usage metrics.
pub fn estimate_completion_tokens_from_bytes(bytes: u64) -> u64 {
    if bytes == 0 {
        0
    } else {
        bytes.div_ceil(3)
    }
}

/// Validates an Equinox payout/owner address format (alphanumeric/Base58/`eqx1`/`0x` style,
/// 20..=128 chars, no whitespace or control characters).
pub fn validate_equinox_address(addr: &str) -> bool {
    let trimmed = addr.trim();
    if trimmed.len() != addr.len() || trimmed.len() < 20 || trimmed.len() > 128 {
        return false;
    }
    if let Some(hex_part) = trimmed.strip_prefix("0x") {
        return hex_part.len() >= 40
            && hex_part.len() <= 64
            && hex_part.bytes().all(|b| b.is_ascii_hexdigit());
    }
    if trimmed.starts_with("eqx1") || trimmed.starts_with("teqx1") {
        return trimmed.bytes().all(|b| b.is_ascii_alphanumeric());
    }
    // Fallback Base58 check for standard Equinox UTXO addresses
    bs58::decode(trimmed).into_vec().is_ok()
}
