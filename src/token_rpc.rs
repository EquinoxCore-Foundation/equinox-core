use std::path::Path;
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use serde_json::{json, Value};

use crate::config::{Network, NetworkConfig};
use crate::crypto::keys::{verify_signature, PublicKeyBytes, SignatureBytes};
use crate::token_auth::{build_deploy_message_with_network, build_transfer_message_with_network};
use crate::token_registry::NativeTokenRegistry;
use crate::wallet::address::{
    is_valid_address_for_network, verify_address_ownership_for_network,
};

static GLOBAL_TOKEN_REGISTRY: OnceLock<Mutex<NativeTokenRegistry>> = OnceLock::new();

/// Default persistence path for the native token registry.
#[cfg(not(test))]
const TOKEN_STATE_PATH: &str = "data/testnet/token_registry.json";

fn default_token_state_path() -> std::path::PathBuf {
    #[cfg(test)]
    {
        std::env::temp_dir().join("eqx_test_token_registry.json")
    }
    #[cfg(not(test))]
    {
        std::path::PathBuf::from(TOKEN_STATE_PATH)
    }
}

fn registry() -> &'static Mutex<NativeTokenRegistry> {
    GLOBAL_TOKEN_REGISTRY.get_or_init(|| {
        let reg = NativeTokenRegistry::load_from_disk(default_token_state_path())
            .unwrap_or_default();
        Mutex::new(reg)
    })
}

fn current_unix_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn decode_fixed_hex<const N: usize>(raw: &str, label: &str) -> Result<[u8; N], (i32, String)> {
    let trimmed = raw.trim();
    let clean = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
        .unwrap_or(trimmed);
    if clean.is_empty() {
        return Err((-32001, format!("Missing required {}", label)));
    }
    let bytes = hex::decode(clean)
        .map_err(|_| (-32602, format!("Invalid hex encoding for {}", label)))?;
    if bytes.len() != N {
        return Err((
            -32602,
            format!("{} must be exactly {} bytes (got {})", label, N, bytes.len()),
        ));
    }
    let mut out = [0u8; N];
    out.copy_from_slice(&bytes);
    Ok(out)
}

fn parse_u128_param(params: &Value, key: &str) -> Option<u128> {
    params.get(key).and_then(|v| {
        v.as_str()
            .and_then(|s| s.trim().parse::<u128>().ok())
            .or_else(|| v.as_u64().map(|n| n as u128))
    })
}

fn parse_u64_param(params: &Value, keys: &[&str]) -> Option<u64> {
    for &k in keys {
        if let Some(val) = params.get(k) {
            if let Some(n) = val
                .as_u64()
                .or_else(|| val.as_str().and_then(|s| s.trim().parse::<u64>().ok()))
            {
                return Some(n);
            }
        }
    }
    None
}

fn verify_signed_token_mutation(
    actor_address: &str,
    network: Network,
    params: &Value,
    canonical_msg: &[u8],
    nonce: u64,
    expiry: u64,
    reg: &NativeTokenRegistry,
) -> Result<(), (i32, String)> {
    if nonce == 0 {
        return Err((-32602, "Replay-resistant nonce must be greater than zero".to_string()));
    }
    let now = current_unix_secs();
    if expiry == 0 || now > expiry {
        return Err((-32001, "Signed token request has expired or missing valid expiry".to_string()));
    }

    let pubkey_hex = params
        .get("public_key")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let sig_hex = params
        .get("signature")
        .and_then(|v| v.as_str())
        .unwrap_or("");

    let pubkey: PublicKeyBytes = decode_fixed_hex(pubkey_hex, "public_key")?;
    let signature: SignatureBytes = decode_fixed_hex(sig_hex, "signature")?;

    let owns_actor = verify_address_ownership_for_network(actor_address, &pubkey, network)
        .map_err(|e| (-32602, e))?;
    if !owns_actor {
        return Err((
            -32001,
            "Unauthorized: public_key does not derive the expected actor address".to_string(),
        ));
    }

    if reg.is_auth_nonce_used(actor_address, nonce) {
        return Err((
            -32001,
            format!("Replay detected: nonce {} already consumed for {}", nonce, actor_address),
        ));
    }

    if !verify_signature(&pubkey, canonical_msg, &signature) {
        return Err((-32001, "Unauthorized: invalid Ed25519 token signature".to_string()));
    }

    Ok(())
}

/// Handles `eqx_deployToken`, `eqx_transferToken`, `eqx_getTokenBalance`, and `eqx_listTokens`
/// with strict Ed25519 signature, address ownership, network isolation, and replay-resistant nonce/expiry verification.
pub fn handle_token_rpc_with_network(
    method: &str,
    params: &Value,
    reg: &mut NativeTokenRegistry,
    save_path: Option<&Path>,
    network: Network,
) -> Option<Result<Value, (i32, String)>> {
    match method {
        "eqx_deployToken" => {
            let creator = params
                .get("creator")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("")
                .to_string();
            if !is_valid_address_for_network(&creator, network) {
                return Some(Err((
                    -32602,
                    format!(
                        "Invalid creator address '{}' for network {}",
                        creator,
                        network.as_str()
                    ),
                )));
            }

            let name = params
                .get("name")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("")
                .to_string();
            let ticker = params
                .get("ticker")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("")
                .to_string();
            let decimals = match params.get("decimals").and_then(|v| v.as_u64()) {
                Some(d) if d <= 18 => d as u8,
                Some(_) => {
                    return Some(Err((-32602, "Token decimals must be <= 18".to_string())));
                }
                None => 6,
            };
            let total_supply = parse_u128_param(params, "total_supply").unwrap_or(0);
            let Some(nonce) = parse_u64_param(params, &["nonce"]) else {
                return Some(Err((-32602, "Missing required integer nonce".to_string())));
            };
            let Some(expiry) = parse_u64_param(params, &["expiry", "expiry_unix"]) else {
                return Some(Err((-32602, "Missing required integer expiry".to_string())));
            };

            let canonical_msg = build_deploy_message_with_network(
                network,
                NetworkConfig::for_network(network).chain_id,
                &creator,
                &name,
                &ticker,
                decimals,
                total_supply,
                nonce,
                expiry,
            );

            if let Err(err) = verify_signed_token_mutation(
                &creator,
                network,
                params,
                &canonical_msg,
                nonce,
                expiry,
                reg,
            ) {
                return Some(Err(err));
            }

            let meta = match reg.deploy_token(
                creator.clone(),
                name,
                ticker,
                decimals,
                total_supply,
                nonce,
            ) {
                Ok(meta) => meta,
                Err(e) => return Some(Err((-32602, format!("{:?}", e)))),
            };
            let _ = reg.record_auth_nonce(&creator, nonce);
            if let Some(p) = save_path {
                let _ = reg.save_to_disk(p);
            }
            Some(Ok(json!({
                "ok": true,
                "asset_id": meta.asset_id,
                "name": meta.name,
                "ticker": meta.ticker,
                "decimals": meta.decimals,
                "total_supply": meta.total_supply.to_string(),
                "mintable": meta.mintable,
                "freezable": meta.freezable
            })))
        }
        "eqx_transferToken" => {
            let asset_id = params
                .get("asset_id")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("");
            let from = params
                .get("from")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("");
            let to = params
                .get("to")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .unwrap_or("");

            if !is_valid_address_for_network(from, network) {
                return Some(Err((
                    -32602,
                    format!(
                        "Invalid sender address '{}' for network {}",
                        from,
                        network.as_str()
                    ),
                )));
            }
            if !is_valid_address_for_network(to, network) {
                return Some(Err((
                    -32602,
                    format!(
                        "Invalid recipient address '{}' for network {}",
                        to,
                        network.as_str()
                    ),
                )));
            }

            let amount = parse_u128_param(params, "amount").unwrap_or(0);
            let Some(nonce) = parse_u64_param(params, &["nonce"]) else {
                return Some(Err((-32602, "Missing required integer nonce".to_string())));
            };
            let Some(expiry) = parse_u64_param(params, &["expiry", "expiry_unix"]) else {
                return Some(Err((-32602, "Missing required integer expiry".to_string())));
            };

            let canonical_msg = build_transfer_message_with_network(
                network,
                NetworkConfig::for_network(network).chain_id,
                asset_id,
                from,
                to,
                amount,
                nonce,
                expiry,
            );

            if let Err(err) = verify_signed_token_mutation(
                from,
                network,
                params,
                &canonical_msg,
                nonce,
                expiry,
                reg,
            ) {
                return Some(Err(err));
            }

            if let Err(e) = reg.transfer(asset_id, from, to, amount) {
                return Some(Err((-32602, format!("{:?}", e))));
            }
            let _ = reg.record_auth_nonce(from, nonce);
            if let Some(p) = save_path {
                let _ = reg.save_to_disk(p);
            }
            Some(Ok(json!({"ok": true})))
        }
        "eqx_getTokenBalance" => {
            let asset_id = params.get("asset_id").and_then(|v| v.as_str()).unwrap_or("");
            let owner = params.get("owner").and_then(|v| v.as_str()).unwrap_or("");

            let bal = reg.balance_of(asset_id, owner);
            Some(Ok(json!({
                "ok": true,
                "asset_id": asset_id,
                "owner": owner,
                "balance": bal.to_string()
            })))
        }
        "eqx_listTokens" => {
            let list: Vec<Value> = reg
                .assets
                .values()
                .map(|m| {
                    json!({
                        "asset_id": m.asset_id,
                        "name": m.name,
                        "ticker": m.ticker,
                        "decimals": m.decimals,
                        "total_supply": m.total_supply.to_string(),
                        "creator": m.creator,
                        "mintable": m.mintable,
                        "freezable": m.freezable
                    })
                })
                .collect();

            Some(Ok(json!({"ok": true, "tokens": list})))
        }
        _ => None,
    }
}

/// Backward-compatible wrapper defaulting to Mainnet (or explicit `network` param if supplied).
/// Note: Mainnet and Testnet both share chain_id 9333 for RPC parity, so `chain_id` alone MUST NOT switch to Testnet.
pub fn handle_token_rpc_with_registry(
    method: &str,
    params: &Value,
    reg: &mut NativeTokenRegistry,
    save_path: Option<&Path>,
) -> Option<Value> {
    let network = match params
        .get("network")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("testnet") | Some("teqx") => Network::Testnet,
        _ => Network::Mainnet,
    };
    handle_token_rpc_with_network(method, params, reg, save_path, network).map(|res| match res {
        Ok(val) => val,
        Err((_code, err)) => json!({"ok": false, "error": err}),
    })
}

/// Handles eqx_deployToken, eqx_transferToken, eqx_getTokenBalance, and eqx_listTokens.
/// Returns Some(json_result) if handled, or None if the method belongs to another handler.
pub fn handle_token_rpc(method: &str, params: &Value) -> Option<Value> {
    let mut reg = match registry().lock() {
        Ok(g) => g,
        Err(_) => return Some(json!({"error": "Registry lock poisoned"})),
    };
    handle_token_rpc_with_registry(method, params, &mut reg, None)
}

/// Shared accessor allowing EVM Precompile Bridge to read/mutate NativeTokenRegistry atomically.
pub fn with_registry<F, R>(f: F) -> Result<R, String>
where
    F: FnOnce(&mut NativeTokenRegistry) -> R,
{
    let mut guard = registry().lock().map_err(|_| "Registry lock poisoned".to_string())?;
    let out = f(&mut guard);
    let _ = guard.save_to_disk(default_token_state_path());
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::NetworkConfig;
    use crate::crypto::keys::KeyPair;
    use crate::wallet::address::pubkey_to_address_for_network;

    fn sign_deploy_params(
        kp: &KeyPair,
        net_cfg: &NetworkConfig,
        name: &str,
        ticker: &str,
        decimals: u8,
        total_supply: u128,
        nonce: u64,
        expiry: u64,
    ) -> Value {
        let creator = pubkey_to_address_for_network(&kp.public_key(), net_cfg);
        let msg = build_deploy_message_with_network(
            net_cfg.network,
            net_cfg.chain_id,
            &creator,
            name,
            ticker,
            decimals,
            total_supply,
            nonce,
            expiry,
        );
        let sig = kp.sign(&msg);
        json!({
            "creator": creator,
            "name": name,
            "ticker": ticker,
            "decimals": decimals,
            "total_supply": total_supply.to_string(),
            "nonce": nonce,
            "expiry": expiry,
            "chain_id": net_cfg.chain_id,
            "public_key": hex::encode(kp.public_key()),
            "signature": hex::encode(sig)
        })
    }

    fn sign_transfer_params(
        kp: &KeyPair,
        net_cfg: &NetworkConfig,
        asset_id: &str,
        from: &str,
        to: &str,
        amount: u128,
        nonce: u64,
        expiry: u64,
    ) -> Value {
        let msg = build_transfer_message_with_network(
            net_cfg.network,
            net_cfg.chain_id,
            asset_id,
            from,
            to,
            amount,
            nonce,
            expiry,
        );
        let sig = kp.sign(&msg);
        json!({
            "asset_id": asset_id,
            "from": from,
            "to": to,
            "amount": amount.to_string(),
            "nonce": nonce,
            "expiry": expiry,
            "chain_id": net_cfg.chain_id,
            "public_key": hex::encode(kp.public_key()),
            "signature": hex::encode(sig)
        })
    }

    #[test]
    fn test_token_rpc_lifecycle() {
        let net_cfg = NetworkConfig::mainnet();
        let alice = KeyPair::from_secret_bytes([0x11u8; 32]);
        let bob = KeyPair::from_secret_bytes([0x22u8; 32]);
        let alice_addr = pubkey_to_address_for_network(&alice.public_key(), &net_cfg);
        let bob_addr = pubkey_to_address_for_network(&bob.public_key(), &net_cfg);
        let expiry = current_unix_secs() + 300;

        let mut reg = NativeTokenRegistry::new();

        let deploy_params =
            sign_deploy_params(&alice, &net_cfg, "Bengal Coin", "BGL", 6, 500_000, 7, expiry);
        let deploy = handle_token_rpc_with_network(
            "eqx_deployToken",
            &deploy_params,
            &mut reg,
            None,
            Network::Mainnet,
        )
        .unwrap()
        .expect("signed deploy must succeed");
        assert_eq!(deploy["ok"], true);
        let asset_id = deploy["asset_id"].as_str().unwrap().to_string();

        let tx_params = sign_transfer_params(
            &alice,
            &net_cfg,
            &asset_id,
            &alice_addr,
            &bob_addr,
            125_000,
            8,
            expiry,
        );
        let tx = handle_token_rpc_with_network(
            "eqx_transferToken",
            &tx_params,
            &mut reg,
            None,
            Network::Mainnet,
        )
        .unwrap()
        .expect("signed transfer must succeed");
        assert_eq!(tx["ok"], true);

        let bal = handle_token_rpc_with_network(
            "eqx_getTokenBalance",
            &json!({ "asset_id": asset_id, "owner": bob_addr }),
            &mut reg,
            None,
            Network::Mainnet,
        )
        .unwrap()
        .unwrap();
        assert_eq!(bal["balance"], "125000");

        // Replay of exact same transfer (nonce 8) must fail
        let replay = handle_token_rpc_with_network(
            "eqx_transferToken",
            &tx_params,
            &mut reg,
            None,
            Network::Mainnet,
        )
        .unwrap();
        assert!(replay.is_err());
    }

    #[test]
    fn test_unsigned_wrong_key_expired_and_invalid_address_token_rpc_rejected() {
        let net_cfg = NetworkConfig::mainnet();
        let testnet_cfg = NetworkConfig::testnet();
        let alice = KeyPair::from_secret_bytes([0x31u8; 32]);
        let attacker = KeyPair::from_secret_bytes([0x99u8; 32]);
        let bob = KeyPair::from_secret_bytes([0x41u8; 32]);
        let alice_addr = pubkey_to_address_for_network(&alice.public_key(), &net_cfg);
        let bob_addr = pubkey_to_address_for_network(&bob.public_key(), &net_cfg);
        let testnet_bob = pubkey_to_address_for_network(&bob.public_key(), &testnet_cfg);
        let expiry = current_unix_secs() + 300;

        let mut reg = NativeTokenRegistry::new();

        // 1. Unsigned deploy must be rejected without touching registry
        let unsigned_deploy = json!({
            "creator": alice_addr,
            "name": "Fake Coin",
            "ticker": "FAKE",
            "decimals": 6,
            "total_supply": "1000",
            "nonce": 1,
            "expiry": expiry
        });
        assert!(handle_token_rpc_with_network(
            "eqx_deployToken",
            &unsigned_deploy,
            &mut reg,
            None,
            Network::Mainnet,
        )
        .unwrap()
        .is_err());
        assert!(reg.assets.is_empty());

        // 2. Deploy signed by attacker claiming Alice's creator address must be rejected
        let msg = build_deploy_message_with_network(
            Network::Mainnet,
            net_cfg.chain_id,
            &alice_addr,
            "Fake",
            "FAKE",
            6,
            1000,
            1,
            expiry,
        );
        let forged_deploy = json!({
            "creator": alice_addr,
            "name": "Fake",
            "ticker": "FAKE",
            "decimals": 6,
            "total_supply": "1000",
            "nonce": 1,
            "expiry": expiry,
            "public_key": hex::encode(attacker.public_key()),
            "signature": hex::encode(attacker.sign(&msg))
        });
        assert!(handle_token_rpc_with_network(
            "eqx_deployToken",
            &forged_deploy,
            &mut reg,
            None,
            Network::Mainnet,
        )
        .unwrap()
        .is_err());

        // 3. Legitimate deploy succeeds
        let valid_deploy =
            sign_deploy_params(&alice, &net_cfg, "Real Token", "REAL", 6, 500_000, 1, expiry);
        let deploy_ok = handle_token_rpc_with_network(
            "eqx_deployToken",
            &valid_deploy,
            &mut reg,
            None,
            Network::Mainnet,
        )
        .unwrap()
        .unwrap();
        let asset_id = deploy_ok["asset_id"].as_str().unwrap().to_string();

        // 4. Unsigned transfer rejected
        let unsigned_tx = json!({
            "asset_id": asset_id,
            "from": alice_addr,
            "to": bob_addr,
            "amount": "100",
            "nonce": 2,
            "expiry": expiry
        });
        assert!(handle_token_rpc_with_network(
            "eqx_transferToken",
            &unsigned_tx,
            &mut reg,
            None,
            Network::Mainnet,
        )
        .unwrap()
        .is_err());

        // 5. Transfer signed by wrong keypair rejected
        let wrong_key_tx =
            sign_transfer_params(&attacker, &net_cfg, &asset_id, &alice_addr, &bob_addr, 100, 2, expiry);
        assert!(handle_token_rpc_with_network(
            "eqx_transferToken",
            &wrong_key_tx,
            &mut reg,
            None,
            Network::Mainnet,
        )
        .unwrap()
        .is_err());

        // 6. Expired request rejected
        let expired_tx =
            sign_transfer_params(&alice, &net_cfg, &asset_id, &alice_addr, &bob_addr, 100, 3, 1);
        assert!(handle_token_rpc_with_network(
            "eqx_transferToken",
            &expired_tx,
            &mut reg,
            None,
            Network::Mainnet,
        )
        .unwrap()
        .is_err());

        // 7. Cross-network recipient address (teqx... on Mainnet) rejected before touching balances
        let cross_net_tx = sign_transfer_params(
            &alice,
            &net_cfg,
            &asset_id,
            &alice_addr,
            &testnet_bob,
            100,
            4,
            expiry,
        );
        assert!(handle_token_rpc_with_network(
            "eqx_transferToken",
            &cross_net_tx,
            &mut reg,
            None,
            Network::Mainnet,
        )
        .unwrap()
        .is_err());
        assert_eq!(reg.balance_of(&asset_id, &alice_addr), 500_000);
    }

    #[test]
    fn test_adversarial_chain_id_9333_does_not_hijack_mainnet_to_testnet() {
        let mainnet_cfg = NetworkConfig::mainnet();
        let alice = KeyPair::from_secret_bytes([0x51u8; 32]);
        let expiry = current_unix_secs() + 300;
        let deploy = sign_deploy_params(
            &alice,
            &mainnet_cfg,
            "MainnetAsset",
            "MAIN",
            6,
            1_000_000,
            1,
            expiry,
        );
        let mut with_shared_chain_id = deploy.as_object().unwrap().clone();
        with_shared_chain_id.insert("chain_id".to_string(), json!(9333));
        let params = serde_json::Value::Object(with_shared_chain_id);

        let mut reg = NativeTokenRegistry::new();
        let res = handle_token_rpc_with_registry("eqx_deployToken", &params, &mut reg, None)
            .expect("handled");
        assert_eq!(
            res.get("ok").and_then(|v| v.as_bool()),
            Some(true),
            "chain_id 9333 must NOT hijack Mainnet wrapper to Testnet: {:?}",
            res
        );
        assert_eq!(reg.assets.len(), 1);
    }

    #[test]
    fn test_adversarial_cross_network_replay_unprefixed_address() {
        use crate::wallet::address::pubkey_to_address;

        let kp = KeyPair::from_secret_bytes([0x61u8; 32]);
        // Legacy unprefixed E... address is accepted on BOTH Mainnet & Testnet, so
        // network MUST be cryptographically bound into the signed message.
        let legacy_addr = pubkey_to_address(&kp.public_key());
        let expiry = current_unix_secs() + 300;
        let testnet_msg = build_deploy_message_with_network(
            Network::Testnet,
            9333,
            &legacy_addr,
            "CrossNet",
            "CNET",
            6,
            1_000_000,
            1,
            expiry,
        );
        let testnet_signed_params = json!({
            "creator": legacy_addr,
            "name": "CrossNet",
            "ticker": "CNET",
            "decimals": 6,
            "total_supply": "1000000",
            "nonce": 1,
            "expiry": expiry,
            "chain_id": 9333,
            "public_key": hex::encode(kp.public_key()),
            "signature": hex::encode(kp.sign(&testnet_signed_msg_helper(&testnet_msg)))
        });

        let mut mainnet_reg = NativeTokenRegistry::new();
        let replay_res = handle_token_rpc_with_network(
            "eqx_deployToken",
            &testnet_signed_params,
            &mut mainnet_reg,
            None,
            Network::Mainnet,
        )
        .unwrap();
        assert!(
            replay_res.is_err(),
            "Testnet-signed token deploy must NEVER replay on Mainnet even for legacy E... address"
        );
        assert!(mainnet_reg.assets.is_empty());
    }

    fn testnet_signed_msg_helper(v: &[u8]) -> &[u8] {
        v
    }
}
