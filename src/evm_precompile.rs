use std::sync::Arc;
use revm::{
    precompile::{Precompile, PrecompileError, PrecompileOutput, PrecompileResult},
    primitives::{Address, Bytes, U256},
    ContextPrecompile,
};
use crate::token_rpc::with_registry;

/// Fixed EVM Precompile Address: 0x0000000000000000000000000000000000000800
pub const NATIVE_TOKEN_PRECOMPILE_ADDR: Address = Address::new([
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x08, 0x00,
]);

const GAS_BALANCE_OF: u64 = 2_000;
const GAS_TRANSFER: u64 = 5_000;

fn read_str<'a>(data: &'a [u8], cursor: &mut usize) -> Result<&'a str, PrecompileError> {
    if *cursor >= data.len() {
        return Err(PrecompileError::Other("Unexpected EOF reading length".into()));
    }
    let len = data[*cursor] as usize;
    *cursor += 1;
    if *cursor + len > data.len() {
        return Err(PrecompileError::Other("Unexpected EOF reading string".into()));
    }
    let s = std::str::from_utf8(&data[*cursor..*cursor + len])
        .map_err(|_| PrecompileError::Other("Invalid UTF-8 in precompile input".into()))?;
    *cursor += len;
    Ok(s)
}

/// Precompile ABI:
/// - Opcode 0x01 (balanceOf): [0x01][asset_len][asset_id][owner_len][owner] -> 32-byte BE u256 balance
/// - Opcode 0x02 (transfer):  [0x02][asset_len][asset_id][from_len][from][to_len][to][16-byte BE u128 amount] -> 32-byte BE 1
pub fn native_token_precompile(input: &Bytes, gas_limit: u64) -> PrecompileResult {
    let data = input.as_ref();
    if data.is_empty() {
        return Err(PrecompileError::Other("Empty precompile input".into()).into());
    }

    let op = data[0];
    let mut cursor = 1;

    match op {
        0x01 => {
            if gas_limit < GAS_BALANCE_OF {
                return Err(PrecompileError::OutOfGas.into());
            }
            let asset_id = read_str(data, &mut cursor)?;
            let owner = read_str(data, &mut cursor)?;

            let bal = with_registry(|reg| reg.balance_of(asset_id, owner))
                .map_err(|e| PrecompileError::Other(e))?;

            let out = U256::from(bal).to_be_bytes::<32>();
            Ok(PrecompileOutput::new(GAS_BALANCE_OF, Bytes::copy_from_slice(&out)))
        }
        0x02 => {
            if gas_limit < GAS_TRANSFER {
                return Err(PrecompileError::OutOfGas.into());
            }
            let asset_id = read_str(data, &mut cursor)?;
            let from = read_str(data, &mut cursor)?;
            let to = read_str(data, &mut cursor)?;

            if cursor + 16 > data.len() {
                return Err(PrecompileError::Other("Missing 16-byte amount".into()).into());
            }
            let mut amt_bytes = [0u8; 16];
            amt_bytes.copy_from_slice(&data[cursor..cursor + 16]);
            let amount = u128::from_be_bytes(amt_bytes);
            cursor += 16;

            // Security Hardening: Bridge Transfer requires valid Ed25519 signature & ownership authentication
            if cursor + 32 + 64 + 8 > data.len() {
                return Err(PrecompileError::Other(
                    "Unauthorized transfer: missing Ed25519 signature payload (pubkey, sig, nonce)".into(),
                ).into());
            }

            let mut pubkey_bytes = [0u8; 32];
            pubkey_bytes.copy_from_slice(&data[cursor..cursor + 32]);
            cursor += 32;

            let mut sig_bytes = [0u8; 64];
            sig_bytes.copy_from_slice(&data[cursor..cursor + 64]);
            cursor += 64;

            let mut nonce_bytes = [0u8; 8];
            nonce_bytes.copy_from_slice(&data[cursor..cursor + 8]);
            let nonce = u64::from_be_bytes(nonce_bytes);

            if !crate::wallet::address::verify_address_ownership(from, &pubkey_bytes)
                .unwrap_or(false)
            {
                return Err(PrecompileError::Other(
                    "Unauthorized sender: public key does not own valid sender address".into(),
                ).into());
            }

            let msg = crate::token_auth::build_transfer_message(asset_id, from, to, amount, nonce);
            crate::token_auth::verify_ed25519_signature(&pubkey_bytes, &msg, &sig_bytes)
                .map_err(|e| PrecompileError::Other(format!("Invalid bridge transfer signature: {}", e)))?;

            let res = with_registry(|reg| {
                if reg.is_auth_nonce_used(from, nonce) {
                    return Err("Replay attack prevented: bridge transfer nonce already used".to_string());
                }
                reg.transfer(asset_id, from, to, amount)
                    .map_err(|e| format!("Native transfer failed: {:?}", e))?;
                reg.record_auth_nonce(from, nonce);
                Ok(())
            })
            .map_err(|e| PrecompileError::Other(e))?;

            match res {
                Ok(()) => {
                    let out = U256::from(1u64).to_be_bytes::<32>();
                    Ok(PrecompileOutput::new(GAS_TRANSFER, Bytes::copy_from_slice(&out)))
                }
                Err(e) => Err(PrecompileError::Other(e).into()),
            }
        }
        _ => Err(PrecompileError::Other("Unknown precompile opcode".into()).into()),
    }
}

/// Registers the Equinox Native Token Bridge precompile inside any revm Handler.
pub fn register_equinox_precompiles<EXT, DB: revm::Database>(
    handler: &mut revm::Handler<'_, revm::Context<EXT, DB>, EXT, DB>,
) {
    let prev = handler.pre_execution.load_precompiles.clone();
    handler.pre_execution.load_precompiles = Arc::new(move || {
        let mut precompiles = prev();
        precompiles.extend([(
            NATIVE_TOKEN_PRECOMPILE_ADDR,
            ContextPrecompile::Ordinary(Precompile::Standard(native_token_precompile)),
        )]);
        precompiles
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use revm::{
        db::InMemoryDB,
        primitives::{ExecutionResult, Output, TransactTo},
        Evm,
    };

    fn encode_balance_call(asset_id: &str, owner: &str) -> Vec<u8> {
        let mut buf = vec![0x01];
        buf.push(asset_id.len() as u8);
        buf.extend_from_slice(asset_id.as_bytes());
        buf.push(owner.len() as u8);
        buf.extend_from_slice(owner.as_bytes());
        buf
    }

    fn encode_transfer_call(
        asset_id: &str,
        from: &str,
        to: &str,
        amount: u128,
        pubkey: &[u8; 32],
        sig: &[u8; 64],
        nonce: u64,
    ) -> Vec<u8> {
        let mut buf = vec![0x02];
        buf.push(asset_id.len() as u8);
        buf.extend_from_slice(asset_id.as_bytes());
        buf.push(from.len() as u8);
        buf.extend_from_slice(from.as_bytes());
        buf.push(to.len() as u8);
        buf.extend_from_slice(to.as_bytes());
        buf.extend_from_slice(&amount.to_be_bytes());
        buf.extend_from_slice(pubkey);
        buf.extend_from_slice(sig);
        buf.extend_from_slice(&nonce.to_be_bytes());
        buf
    }

    #[test]
    fn test_evm_precompile_bridge_reads_and_transfers_native_token() {
        use ed25519_dalek::{Signer, SigningKey};

        let signing_key = SigningKey::from_bytes(&[0x77u8; 32]);
        let pubkey = signing_key.verifying_key().to_bytes();
        let from_addr = crate::wallet::address::pubkey_to_address(&pubkey);

        // 1. Deploy a native UTXO token in NativeTokenRegistry
        let asset_id = with_registry(|reg| {
            let id = match reg.deploy_token(
                from_addr.clone(),
                "Bridge Token".to_string(),
                "BRG".to_string(),
                6,
                1_000_000,
                99,
            ) {
                Ok(m) => m.asset_id,
                Err(_) => reg.ticker_index.get("BRG").cloned().unwrap(),
            };
            // Ensure test creator has sufficient balance even if ticker was already registered
            reg.balances.insert((id.clone(), from_addr.clone()), 1_000_000);
            id
        })
        .expect("registry lock");

        let nonce = 101u64
            .wrapping_add(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs());
        let msg = crate::token_auth::build_transfer_message(&asset_id, &from_addr, "eqx1evm_user", 100_000, nonce);
        let sig = signing_key.sign(&msg).to_bytes();

        // 2. Call Precompile 0x0800 from inside revm to transfer 100_000 tokens with valid signature
        let mut db = InMemoryDB::default();
        let caller = Address::from([0x33; 20]);
        let transfer_input = encode_transfer_call(
            &asset_id,
            &from_addr,
            "eqx1evm_user",
            100_000,
            &pubkey,
            &sig,
            nonce,
        );

        {
            let mut evm = Evm::builder()
                .with_db(&mut db)
                .append_handler_register(register_equinox_precompiles)
                .modify_tx_env(|tx| {
                    tx.caller = caller;
                    tx.transact_to = TransactTo::Call(NATIVE_TOKEN_PRECOMPILE_ADDR);
                    tx.data = Bytes::from(transfer_input.clone());
                    tx.gas_limit = 100_000;
                })
                .build();

            let res = evm.transact_commit().expect("evm transfer call");
            assert!(matches!(res, ExecutionResult::Success { .. }), "Unexpected EVM res: {:?}", res);
        }

        // Security regression: replaying the exact same transfer payload/nonce must be rejected!
        {
            let mut evm = Evm::builder()
                .with_db(&mut db)
                .append_handler_register(register_equinox_precompiles)
                .modify_tx_env(|tx| {
                    tx.caller = caller;
                    tx.transact_to = TransactTo::Call(NATIVE_TOKEN_PRECOMPILE_ADDR);
                    tx.data = Bytes::from(transfer_input);
                    tx.gas_limit = 100_000;
                })
                .build();

            let replay_res = evm.transact_commit().expect("evm replay call");
            assert!(matches!(replay_res, ExecutionResult::Halt { .. } | ExecutionResult::Revert { .. }));
        }

        // 3. Call Precompile 0x0800 from inside revm to read eqx1evm_user balance
        let bal_input = encode_balance_call(&asset_id, "eqx1evm_user");
        let mut evm = Evm::builder()
            .with_db(&mut db)
            .append_handler_register(register_equinox_precompiles)
            .modify_tx_env(|tx| {
                tx.caller = caller;
                tx.transact_to = TransactTo::Call(NATIVE_TOKEN_PRECOMPILE_ADDR);
                tx.data = Bytes::from(bal_input);
                tx.gas_limit = 100_000;
            })
            .build();

        let res = evm.transact_commit().expect("evm balance call");
        match res {
            ExecutionResult::Success { output: Output::Call(bytes), .. } => {
                let bal = U256::from_be_slice(&bytes);
                assert!(bal >= U256::from(100_000u64));
            }
            other => panic!("Expected success output, got {:?}", other),
        }
    }

    #[test]
    fn test_evm_precompile_bridge_rejects_unauthorized_transfer() {
        use ed25519_dalek::SigningKey;

        let asset_id = with_registry(|reg| {
            let id = match reg.deploy_token(
                "eqx1victim".to_string(),
                "Victim Coin".to_string(),
                "VIC".to_string(),
                6,
                500_000,
                1,
            ) {
                Ok(m) => m.asset_id,
                Err(_) => reg.ticker_index.get("VIC").cloned().unwrap(),
            };
            reg.balances.insert((id.clone(), "eqx1victim".to_string()), 500_000);
            id
        })
        .expect("registry lock");

        let mut db = InMemoryDB::default();
        let caller = Address::from([0x99; 20]);

        // Attempt 1: Raw transfer call missing Ed25519 authentication payload completely
        let mut raw_unauth = vec![0x02];
        raw_unauth.push(asset_id.len() as u8);
        raw_unauth.extend_from_slice(asset_id.as_bytes());
        raw_unauth.push("eqx1victim".len() as u8);
        raw_unauth.extend_from_slice("eqx1victim".as_bytes());
        raw_unauth.push("eqx1attacker".len() as u8);
        raw_unauth.extend_from_slice("eqx1attacker".as_bytes());
        raw_unauth.extend_from_slice(&50_000u128.to_be_bytes());

        {
            let mut evm = Evm::builder()
                .with_db(&mut db)
                .append_handler_register(register_equinox_precompiles)
                .modify_tx_env(|tx| {
                    tx.caller = caller;
                    tx.transact_to = TransactTo::Call(NATIVE_TOKEN_PRECOMPILE_ADDR);
                    tx.data = Bytes::from(raw_unauth);
                    tx.gas_limit = 100_000;
                })
                .build();

            let res = evm.transact_commit().expect("evm call");
            assert!(matches!(res, ExecutionResult::Halt { .. } | ExecutionResult::Revert { .. }));
        }

        // Attempt 2: Transfer with forged / tampered signature
        let attacker_key = SigningKey::from_bytes(&[0x66u8; 32]);
        let pubkey = attacker_key.verifying_key().to_bytes();
        let bad_sig = [0x55u8; 64];
        let forged_call = encode_transfer_call(
            &asset_id,
            "eqx1victim",
            "eqx1attacker",
            50_000,
            &pubkey,
            &bad_sig,
            1,
        );

        {
            let mut evm = Evm::builder()
                .with_db(&mut db)
                .append_handler_register(register_equinox_precompiles)
                .modify_tx_env(|tx| {
                    tx.caller = caller;
                    tx.transact_to = TransactTo::Call(NATIVE_TOKEN_PRECOMPILE_ADDR);
                    tx.data = Bytes::from(forged_call);
                    tx.gas_limit = 100_000;
                })
                .build();

            let res = evm.transact_commit().expect("evm call");
            assert!(matches!(res, ExecutionResult::Halt { .. } | ExecutionResult::Revert { .. }));
        }

        // Verify victim balance is 100% untouched
        let victim_bal = with_registry(|reg| reg.balance_of(&asset_id, "eqx1victim")).unwrap();
        assert_eq!(victim_bal, 500_000);
    }
}