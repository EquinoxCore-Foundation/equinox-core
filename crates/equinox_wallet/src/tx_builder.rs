#![forbid(unsafe_code)]

use equinox_consensus::{ScriptVersion, MIN_UTXO_DUST_EQI};

use crate::WalletError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WalletUtxo {
    pub txid: [u8; 32],
    pub vout: u32,
    pub value_atomic: u128,
    pub script_hash160: [u8; 20],
    pub script_version: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedOutput {
    pub value_atomic: u128,
    pub script_hash160: [u8; 20],
    pub script_version: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuiltTxPlan {
    pub selected_inputs: Vec<WalletUtxo>,
    pub outputs: Vec<PlannedOutput>,
    pub total_input: u128,
    pub fee_atomic: u128,
    pub absorbed_dust_change: u128,
}

/// Evaluates whether remaining change should produce a change UTXO or be folded into the miner fee.
/// Never burns coins (`total_out + final_fee == total_input`), preserving `MAX_SUPPLY_EQI`.
pub fn compute_dust_safe_change(
    raw_change: u128,
    base_fee_atomic: u128,
) -> Result<(Option<u128>, u128, u128), WalletError> {
    if raw_change == 0 {
        return Ok((None, base_fee_atomic, 0));
    }
    if raw_change < MIN_UTXO_DUST_EQI {
        let final_fee = base_fee_atomic
            .checked_add(raw_change)
            .ok_or(WalletError::ArithmeticOverflow)?;
        Ok((None, final_fee, raw_change))
    } else {
        Ok((Some(raw_change), base_fee_atomic, 0))
    }
}

/// Builds a dust-safe, `ScriptVersion`-validated transfer plan where sub-dust change `< MIN_UTXO_DUST_EQI`
/// is folded into `fee_atomic` instead of creating unspendable dust UTXOs.
pub fn build_transfer_plan(
    available_utxos: &[WalletUtxo],
    recipient_hash160: [u8; 20],
    recipient_script_version: u8,
    send_amount_atomic: u128,
    change_hash160: [u8; 20],
    change_script_version: u8,
    base_fee_atomic: u128,
) -> Result<BuiltTxPlan, WalletError> {
    if ScriptVersion::from_u8(recipient_script_version).is_err()
        || ScriptVersion::from_u8(change_script_version).is_err()
    {
        return Err(WalletError::UnsupportedScriptVersion);
    }
    if send_amount_atomic < MIN_UTXO_DUST_EQI {
        return Err(WalletError::DustOutputRejected);
    }

    let required = send_amount_atomic
        .checked_add(base_fee_atomic)
        .ok_or(WalletError::ArithmeticOverflow)?;

    let mut selected = Vec::new();
    let mut total_input = 0u128;
    for utxo in available_utxos {
        if ScriptVersion::from_u8(utxo.script_version).is_err() {
            return Err(WalletError::UnsupportedScriptVersion);
        }
        selected.push(utxo.clone());
        total_input = total_input
            .checked_add(utxo.value_atomic)
            .ok_or(WalletError::ArithmeticOverflow)?;
        if total_input >= required {
            break;
        }
    }

    if total_input < required {
        return Err(WalletError::InsufficientFunds);
    }

    let raw_change = total_input
        .checked_sub(required)
        .ok_or(WalletError::ArithmeticOverflow)?;
    let (change_opt, final_fee, absorbed_dust_change) =
        compute_dust_safe_change(raw_change, base_fee_atomic)?;

    let mut outputs = vec![PlannedOutput {
        value_atomic: send_amount_atomic,
        script_hash160: recipient_hash160,
        script_version: recipient_script_version,
    }];
    if let Some(change_val) = change_opt {
        outputs.push(PlannedOutput {
            value_atomic: change_val,
            script_hash160: change_hash160,
            script_version: change_script_version,
        });
    }

    Ok(BuiltTxPlan {
        selected_inputs: selected,
        outputs,
        total_input,
        fee_atomic: final_fee,
        absorbed_dust_change,
    })
}
