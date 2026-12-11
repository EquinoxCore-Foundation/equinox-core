use std::sync::{Mutex, OnceLock};
use revm::primitives::{Address, U256};
use serde_json::{json, Value};
use crate::config::{Network, NetworkConfig};
use crate::evm_engine::EquinoxEvmEngine;

/// Maximum gas limit permitted for `eqx_evmDeploy` and `eth_call` RPC requests.
pub const MAX_EVM_DEPLOY_GAS_LIMIT: u64 = crate::evm_engine::MAX_EVM_DEPLOY_GAS_LIMIT;
/// Maximum EVM contract bytecode size (24,576 bytes) per EIP-170.
pub const MAX_EVM_BYTECODE_SIZE: usize = crate::evm_engine::MAX_EVM_BYTECODE_SIZE;

static GLOBAL_EVM: OnceLock<Mutex<EquinoxEvmEngine>> = OnceLock::new();

fn evm_engine() -> &'static Mutex<EquinoxEvmEngine> {
    GLOBAL_EVM.get_or_init(|| Mutex::new(EquinoxEvmEngine::new(9333)))
}

fn decode_hex(s: &str) -> Result<Vec<u8>, String> {
    let trimmed = s.trim();
    let clean = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if !clean.is_ascii() {
        return Err("Invalid non-ASCII hex character".into());
    }
    if clean.is_empty() {
        return Ok(Vec::new());
    }
    if clean.len() % 2 != 0 {
        return Err("Odd-length hex string".to_string());
    }
    clean
        .as_bytes()
        .chunks(2)
        .map(|pair| {
            let hex_pair = std::str::from_utf8(pair)
                .map_err(|_| "Invalid non-ASCII hex character".to_string())?;
            u8::from_str_radix(hex_pair, 16)
                .map_err(|_| "Invalid hex character".to_string())
        })
        .collect()
}

fn encode_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(2 + bytes.len() * 2);
    out.push_str("0x");
    for b in bytes {
        out.push_str(&format!("{:02x}", b));
    }
    out
}

fn parse_address(s: &str) -> Result<Address, String> {
    let bytes = decode_hex(s)?;
    if bytes.len() != 20 {
        return Err("Address must be 20 bytes".to_string());
    }
    Ok(Address::from_slice(&bytes))
}

/// Handles eqx_evmFund, eqx_evmDeploy, and standard Ethereum eth_call using explicit `NetworkConfig` and EVM state.
pub fn handle_evm_rpc_with_config(
    method: &str,
    params: &Value,
    config: &NetworkConfig,
    eng: &mut EquinoxEvmEngine,
) -> Option<Result<Value, (i32, String)>> {
    match method {
        "eqx_evmFund" => {
            if !config.is_faucet_enabled() {
                return Some(Err((
                    -32601,
                    "eqx_evmFund is strictly disabled on mainnet (faucet_enabled == false)"
                        .to_string(),
                )));
            }

            let addr_str = params.get("address").and_then(|v| v.as_str()).unwrap_or("");
            let amount_wei = params
                .get("amount_wei")
                .and_then(|v| {
                    v.as_str()
                        .and_then(|s| s.parse::<u128>().ok())
                        .or_else(|| v.as_u64().map(|n| n as u128))
                })
                .unwrap_or(10_000_000_000_000_000_000);

            let addr = match parse_address(addr_str) {
                Ok(a) => a,
                Err(e) => return Some(Err((-32602, format!("Invalid params: {}", e)))),
            };
            eng.fund_account(addr, U256::from(amount_wei));
            Some(Ok(json!({
                "ok": true,
                "address": encode_hex(addr.as_slice()),
                "credited_wei": amount_wei.to_string(),
                "chain_id": config.chain_id
            })))
        }
        "eqx_evmDeploy" => {
            let Some(caller_str) = params
                .get("from")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            else {
                return Some(Err((
                    -32602,
                    "Invalid params: 'from' address is required".to_string(),
                )));
            };
            let bytecode_str = params.get("bytecode").and_then(|v| v.as_str()).unwrap_or("");
            let gas_limit = match params.get("gas_limit") {
                None | Some(Value::Null) => MAX_EVM_DEPLOY_GAS_LIMIT,
                Some(v) => match v.as_u64() {
                    Some(g) => g,
                    None => {
                        return Some(Err((
                            -32602,
                            "Invalid params: 'gas_limit' must be an unsigned integer".to_string(),
                        )));
                    }
                },
            };
            if gas_limit == 0 || gas_limit > MAX_EVM_DEPLOY_GAS_LIMIT {
                return Some(Err((
                    -32602,
                    format!(
                        "Invalid params: gas_limit {} must be between 1 and {}",
                        gas_limit, MAX_EVM_DEPLOY_GAS_LIMIT
                    ),
                )));
            }

            let caller = match parse_address(caller_str) {
                Ok(a) => a,
                Err(e) => return Some(Err((-32602, format!("Invalid params: {}", e)))),
            };
            let bytecode = match decode_hex(bytecode_str) {
                Ok(b) if b.is_empty() => {
                    return Some(Err((-32602, "Invalid params: Empty bytecode".to_string())));
                }
                Ok(b) if b.len() > MAX_EVM_BYTECODE_SIZE => {
                    return Some(Err((
                        -32602,
                        format!(
                            "Invalid params: bytecode size {} exceeds EIP-170 maximum of {} bytes",
                            b.len(),
                            MAX_EVM_BYTECODE_SIZE
                        ),
                    )));
                }
                Ok(b) => b,
                Err(e) => return Some(Err((-32602, format!("Invalid params: {}", e)))),
            };
            match eng.deploy_contract(caller, bytecode, gas_limit) {
                Ok((contract_addr, gas_used)) => Some(Ok(json!({
                    "ok": true,
                    "contract_address": encode_hex(contract_addr.as_slice()),
                    "gas_used": gas_used
                }))),
                Err(e) => Some(Ok(json!({"ok": false, "error": e}))),
            }
        }
        "eth_call" => {
            // Supports both standard Ethereum array params [callObj, "latest"] and direct object params
            let call_obj = if params.is_array() {
                params.get(0).unwrap_or(&Value::Null)
            } else {
                params
            };

            let to_str = call_obj.get("to").and_then(|v| v.as_str()).unwrap_or("");
            let data_str = call_obj
                .get("data")
                .or_else(|| call_obj.get("input"))
                .and_then(|v| v.as_str())
                .unwrap_or("0x");

            let caller = match call_obj
                .get("from")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|s| !s.is_empty())
            {
                Some(addr_str) => match parse_address(addr_str) {
                    Ok(a) => a,
                    Err(e) => return Some(Err((-32602, format!("Invalid params: {}", e)))),
                },
                None => Address::ZERO,
            };
            let contract = match parse_address(to_str) {
                Ok(a) => a,
                Err(e) => return Some(Err((-32602, format!("Invalid params: {}", e)))),
            };
            let calldata = match decode_hex(data_str) {
                Ok(d) => d,
                Err(e) => return Some(Err((-32602, format!("Invalid params: {}", e)))),
            };

            match eng.call_contract(caller, contract, calldata, U256::ZERO, MAX_EVM_DEPLOY_GAS_LIMIT) {
                Ok((ret_bytes, _gas_used)) => Some(Ok(Value::String(encode_hex(&ret_bytes)))),
                Err(e) => Some(Ok(json!({"ok": false, "error": e}))),
            }
        }
        _ => None,
    }
}

/// Handles eqx_evmFund, eqx_evmDeploy, and standard Ethereum eth_call.
pub fn handle_evm_rpc(method: &str, params: &Value) -> Option<Value> {
    let net = std::env::var("EQUINOX_NETWORK")
        .ok()
        .and_then(|v| Network::from_str_name(&v).ok())
        .unwrap_or(Network::Testnet);
    let config = NetworkConfig::for_network(net);
    let mut eng = match evm_engine().lock() {
        Ok(g) => g,
        Err(_) => return Some(json!({"ok": false, "error": "EVM lock poisoned"})),
    };
    match handle_evm_rpc_with_config(method, params, &config, &mut eng) {
        Some(Ok(v)) => Some(v),
        Some(Err((_code, msg))) => Some(json!({"ok": false, "error": msg})),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_evm_rpc_deploy_and_eth_call() {
        let caller = "0x2222222222222222222222222222222222222222";
        let fund = handle_evm_rpc("eqx_evmFund", &json!({ "address": caller })).unwrap();
        assert_eq!(fund["ok"], true);

        let deploy = handle_evm_rpc(
            "eqx_evmDeploy",
            &json!({
                "from": caller,
                "bytecode": "0x69602a60005260206000f3600052600a6016f3"
            }),
        )
        .unwrap();
        assert_eq!(deploy["ok"], true);
        let contract_addr = deploy["contract_address"].as_str().unwrap();

        let call_res = handle_evm_rpc(
            "eth_call",
            &json!([{ "from": caller, "to": contract_addr, "data": "0x" }, "latest"]),
        )
        .unwrap();
        let hex_out = call_res.as_str().expect("eth_call should return hex string");
        assert!(hex_out.ends_with("2a"));

        // Omitting 'from' in eth_call defaults to Address::ZERO cleanly
        let call_zero_from = handle_evm_rpc(
            "eth_call",
            &json!([{ "to": contract_addr, "data": "0x" }, "latest"]),
        )
        .unwrap();
        assert!(call_zero_from
            .as_str()
            .expect("eth_call with omitted from should succeed")
            .ends_with("2a"));
    }

    #[test]
    fn test_evm_deploy_requires_from_param() {
        let testnet = NetworkConfig::testnet();
        let mut testnet_evm = EquinoxEvmEngine::new(testnet.chain_id);
        let err = handle_evm_rpc_with_config(
            "eqx_evmDeploy",
            &json!({ "bytecode": "0x69602a60005260206000f3600052600a6016f3" }),
            &testnet,
            &mut testnet_evm,
        )
        .unwrap()
        .unwrap_err();
        assert_eq!(err.0, -32602);
        assert!(err.1.contains("from"));
    }

    #[test]
    fn test_evm_rpc_with_config_blocks_mainnet_faucet() {
        let mainnet = NetworkConfig::mainnet();
        let testnet = NetworkConfig::testnet();
        let mut mainnet_evm = EquinoxEvmEngine::new(mainnet.chain_id);
        let mut testnet_evm = EquinoxEvmEngine::new(testnet.chain_id);
        let caller = "0x3333333333333333333333333333333333333333";

        let main_res = handle_evm_rpc_with_config(
            "eqx_evmFund",
            &json!({ "address": caller }),
            &mainnet,
            &mut mainnet_evm,
        )
        .unwrap();
        assert!(main_res.is_err());

        let test_res = handle_evm_rpc_with_config(
            "eqx_evmFund",
            &json!({ "address": caller }),
            &testnet,
            &mut testnet_evm,
        )
        .unwrap()
        .unwrap();
        assert_eq!(test_res["ok"], true);
    }

    #[test]
    fn test_evm_rpc_non_ascii_hex_rejected_without_panic() {
        let testnet = NetworkConfig::testnet();
        let mut eng = EquinoxEvmEngine::new(testnet.chain_id);
        let valid_addr = "0x4444444444444444444444444444444444444444";

        let fund_err = handle_evm_rpc_with_config(
            "eqx_evmFund",
            &json!({ "address": "€€" }),
            &testnet,
            &mut eng,
        )
        .unwrap()
        .unwrap_err();
        assert_eq!(fund_err.0, -32602);
        assert!(fund_err.1.contains("Invalid non-ASCII hex character"));

        let deploy_from_err = handle_evm_rpc_with_config(
            "eqx_evmDeploy",
            &json!({ "from": "€€", "bytecode": "0x6000" }),
            &testnet,
            &mut eng,
        )
        .unwrap()
        .unwrap_err();
        assert_eq!(deploy_from_err.0, -32602);
        assert!(deploy_from_err.1.contains("Invalid non-ASCII hex character"));

        let deploy_bytecode_err = handle_evm_rpc_with_config(
            "eqx_evmDeploy",
            &json!({ "from": valid_addr, "bytecode": "€€" }),
            &testnet,
            &mut eng,
        )
        .unwrap()
        .unwrap_err();
        assert_eq!(deploy_bytecode_err.0, -32602);
        assert!(deploy_bytecode_err.1.contains("Invalid non-ASCII hex character"));

        let call_to_err = handle_evm_rpc_with_config(
            "eth_call",
            &json!([{ "from": valid_addr, "to": "€€", "data": "0x" }, "latest"]),
            &testnet,
            &mut eng,
        )
        .unwrap()
        .unwrap_err();
        assert_eq!(call_to_err.0, -32602);
        assert!(call_to_err.1.contains("Invalid non-ASCII hex character"));

        let call_data_err = handle_evm_rpc_with_config(
            "eth_call",
            &json!([{ "from": valid_addr, "to": valid_addr, "data": "€€" }, "latest"]),
            &testnet,
            &mut eng,
        )
        .unwrap()
        .unwrap_err();
        assert_eq!(call_data_err.0, -32602);
        assert!(call_data_err.1.contains("Invalid non-ASCII hex character"));
    }

    #[test]
    fn test_evm_deploy_rejects_unbounded_gas_limit_and_oversized_bytecode() {
        let testnet = NetworkConfig::testnet();
        let mut eng = EquinoxEvmEngine::new(testnet.chain_id);
        let caller = "0x5555555555555555555555555555555555555555";

        // Infinite loop (JUMPDEST; PUSH1 0; JUMP) with gas_limit = u64::MAX
        let inf_loop_err = handle_evm_rpc_with_config(
            "eqx_evmDeploy",
            &json!({
                "from": caller,
                "bytecode": "0x5b600056",
                "gas_limit": u64::MAX
            }),
            &testnet,
            &mut eng,
        )
        .unwrap()
        .unwrap_err();
        assert_eq!(inf_loop_err.0, -32602);

        // 1 GiB memory expansion with gas_limit = u64::MAX
        let mem_bomb_err = handle_evm_rpc_with_config(
            "eqx_evmDeploy",
            &json!({
                "from": caller,
                "bytecode": "0x600064004000000052",
                "gas_limit": u64::MAX
            }),
            &testnet,
            &mut eng,
        )
        .unwrap()
        .unwrap_err();
        assert_eq!(mem_bomb_err.0, -32602);

        // gas_limit = 0 and gas_limit = MAX_EVM_DEPLOY_GAS_LIMIT + 1
        let zero_gas_err = handle_evm_rpc_with_config(
            "eqx_evmDeploy",
            &json!({
                "from": caller,
                "bytecode": "0x5b600056",
                "gas_limit": 0
            }),
            &testnet,
            &mut eng,
        )
        .unwrap()
        .unwrap_err();
        assert_eq!(zero_gas_err.0, -32602);

        let over_cap_err = handle_evm_rpc_with_config(
            "eqx_evmDeploy",
            &json!({
                "from": caller,
                "bytecode": "0x5b600056",
                "gas_limit": MAX_EVM_DEPLOY_GAS_LIMIT + 1
            }),
            &testnet,
            &mut eng,
        )
        .unwrap()
        .unwrap_err();
        assert_eq!(over_cap_err.0, -32602);

        // Confirm deploy_contract was never invoked (journal untouched)
        assert!(eng.journal.is_empty());

        // EIP-170 oversized bytecode (> 24,576 bytes) rejected with -32602
        let oversized_hex = format!("0x{}", "00".repeat(MAX_EVM_BYTECODE_SIZE + 1));
        let size_err = handle_evm_rpc_with_config(
            "eqx_evmDeploy",
            &json!({
                "from": caller,
                "bytecode": oversized_hex
            }),
            &testnet,
            &mut eng,
        )
        .unwrap()
        .unwrap_err();
        assert_eq!(size_err.0, -32602);

        // Defense-in-depth directly on EquinoxEvmEngine::deploy_contract
        let direct_err = eng
            .deploy_contract(Address::from([0x55; 20]), vec![0x5b, 0x60, 0x00, 0x56], u64::MAX)
            .unwrap_err();
        assert!(direct_err.contains("gas_limit"));
    }
}