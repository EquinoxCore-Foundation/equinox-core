#![forbid(unsafe_code)]

use serde_json::{json, Value};

use crate::dex_hooks::{
    FeeTierConfig, FeeTierPreset, HookPhase, HookRule, TestnetDexEngine, BPS_DENOMINATOR,
    FEE_TIER_HIGH_VOLATILITY_BPS, FEE_TIER_STABLE_BPS, FEE_TIER_STANDARD_BPS,
    MAX_PROTOCOL_SHARE_BPS, MIN_PROTOCOL_SHARE_BPS, SPLIT_BUILDER_BPS, SPLIT_FOUNDER_BPS,
    SPLIT_LP_BPS, VAULT_SWAP_FEE_BPS, VAULT_WITHDRAW_COOLDOWN_BLOCKS,
};
use crate::genesis::from_hex;
use crate::launchpad::{
    FairLaunchConfig, LaunchMode, DEFAULT_AUCTION_DURATION_SECS, MIN_LP_LOCK_BLOCKS,
    VESTING_LOCK_30_DAYS_SECS,
};
use crate::runtime::{now_secs, NodeState};

pub fn is_testnet_defi_method(method: &str) -> bool {
    matches!(
        method,
        "eqx_getFeeTiers"
            | "eqx_setPoolFeeTier"
            | "eqx_createPool"
            | "eqx_getPoolInfo"
            | "eqx_getDexPoolInfo"
            | "eqx_getLiquidityRouterDepth"
            | "eqx_listPools"
            | "eqx_addLiquidity"
            | "eqx_pushDexLiquidity"
            | "eqx_removeLiquidity"
            | "eqx_registerSwapHook"
            | "eqx_listSwapHooks"
            | "eqx_setSwapHookEnabled"
            | "eqx_removeSwapHook"
            | "eqx_getSwapHookLogs"
            | "eqx_simulateSwapHook"
            | "eqx_getDexQuote"
            | "eqx_getSwapQuote"
            | "eqx_executeSwap"
            | "eqx_executeRouterSwap"
            | "eqx_getVaultStats"
            | "eqx_quoteVaultSwap"
            | "eqx_createLaunch"
            | "eqx_createFairLaunch"
            | "eqx_buyLaunch"
            | "eqx_contributeLaunch"
            | "eqx_contributeFairLaunch"
            | "eqx_finalizeLaunch"
            | "eqx_finalizeFairLaunch"
            | "eqx_claimLaunchTokens"
            | "eqx_claimLaunchpadTokens"
            | "eqx_refundLaunchpad"
            | "eqx_cancelFairLaunch"
            | "eqx_getLaunch"
            | "eqx_getLaunchInfo"
            | "eqx_getFairLaunch"
            | "eqx_getLaunches"
            | "eqx_listLaunches"
            | "eqx_listFairLaunches"
    )
}

fn ok_resp(id: &Value, result: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "result": result,
        "id": id
    })
}

fn err_resp(id: &Value, code: i32, message: impl Into<String>) -> Value {
    json!({
        "jsonrpc": "2.0",
        "error": { "code": code, "message": message.into() },
        "id": id
    })
}

fn param_obj(params: &Value) -> Option<&serde_json::Map<String, Value>> {
    match params {
        Value::Object(m) => Some(m),
        Value::Array(arr) => arr.first().and_then(|v| v.as_object()),
        _ => None,
    }
}

fn get_str_param(params: &Value, keys: &[&str], pos: Option<usize>) -> Option<String> {
    if let Some(map) = param_obj(params) {
        for &k in keys {
            if let Some(s) = map.get(k).and_then(|v| v.as_str()) {
                return Some(s.to_string());
            }
        }
    }
    if let (Some(idx), Some(arr)) = (pos, params.as_array()) {
        if let Some(s) = arr.get(idx).and_then(|v| v.as_str()) {
            return Some(s.to_string());
        }
    }
    None
}

fn value_to_u128(v: &Value) -> Option<u128> {
    v.as_u64()
        .map(|n| n as u128)
        .or_else(|| v.as_str().and_then(|s| s.trim().parse::<u128>().ok()))
}

fn get_u128_param(params: &Value, keys: &[&str], pos: Option<usize>) -> Option<u128> {
    if let Some(map) = param_obj(params) {
        for &k in keys {
            if let Some(val) = map.get(k).and_then(value_to_u128) {
                return Some(val);
            }
        }
    }
    if let (Some(idx), Some(arr)) = (pos, params.as_array()) {
        if let Some(val) = arr.get(idx).and_then(value_to_u128) {
            return Some(val);
        }
    }
    None
}

fn get_u64_param(params: &Value, keys: &[&str], pos: Option<usize>) -> Option<u64> {
    get_u128_param(params, keys, pos).and_then(|v| u64::try_from(v).ok())
}

fn get_bool_param(params: &Value, keys: &[&str], pos: Option<usize>) -> Option<bool> {
    if let Some(map) = param_obj(params) {
        for &k in keys {
            if let Some(b) = map.get(k).and_then(|v| v.as_bool()) {
                return Some(b);
            }
        }
    }
    if let (Some(idx), Some(arr)) = (pos, params.as_array()) {
        if let Some(b) = arr.get(idx).and_then(|v| v.as_bool()) {
            return Some(b);
        }
    }
    None
}

fn get_fixed_hex_param<const N: usize>(params: &Value, keys: &[&str]) -> Result<[u8; N], String> {
    let raw = get_str_param(params, keys, None)
        .ok_or_else(|| format!("Missing required hex field '{}'", keys[0]))?;
    let clean = raw
        .trim()
        .strip_prefix("0x")
        .or_else(|| raw.trim().strip_prefix("0X"))
        .unwrap_or(raw.trim());
    let bytes = from_hex(clean)?;
    bytes
        .try_into()
        .map_err(|_| format!("Field '{}' must decode to exactly {} bytes", keys[0], N))
}

fn parse_fee_config_from_params(
    params: &Value,
    default_preset: FeeTierPreset,
) -> Result<FeeTierConfig, String> {
    let dynamic_enabled =
        get_bool_param(params, &["dynamic_enabled", "dynamic"], None).unwrap_or(true);
    let tier_str = get_str_param(params, &["tier", "tier_name", "fee_tier"], None);

    if let Some(base) = get_u64_param(params, &["base_fee_bps", "fee_bps"], None) {
        let name = tier_str.unwrap_or_default();
        return FeeTierConfig::from_tier_bps(name, base, dynamic_enabled);
    }

    if let Some(ref t) = tier_str {
        let preset = FeeTierPreset::from_str_or_bps(t).ok_or_else(|| {
            format!(
                "Unsupported fee tier '{}': expected 'stable' (3 bps), 'standard' (30 bps), or 'high_volatility' (90 bps)",
                t
            )
        })?;
        return Ok(preset.default_config(dynamic_enabled));
    }

    Ok(default_preset.default_config(dynamic_enabled))
}

fn attach_provider_lp_info(
    pool_val: &mut Value,
    pool: &crate::dex_hooks::DexPool,
    provider: Option<&str>,
    tip_height: u64,
) {
    let Some(raw_provider) = provider.map(str::trim).filter(|p| !p.is_empty()) else {
        return;
    };
    let shares = pool.lp_balances.get(raw_provider).copied().unwrap_or(0);
    let lock_until = pool.lp_locks.get(raw_provider).copied().unwrap_or(0);
    let locked = lock_until > tip_height;
    if let Some(obj) = pool_val.as_object_mut() {
        obj.insert("provider".to_string(), json!(raw_provider));
        obj.insert("provider_lp_shares_atomic".to_string(), json!(shares.to_string()));
        obj.insert("provider_lock_until_height".to_string(), json!(lock_until));
        obj.insert("provider_lp_locked".to_string(), json!(locked));
    }
}

pub fn dispatch_testnet_defi_rpc(
    method: &str,
    params: &Value,
    id: &Value,
    st: &mut NodeState,
) -> Value {
    if let Err(msg) = st.ensure_testnet_9333() {
        return err_resp(id, -32601, msg);
    }

    let chain_id = st.mode.chain_id();
    let network = st.mode.name();
    let tip_height = st.storage.tip_height();
    let mempool_len = st.mempool.len();
    let now_ts = now_secs();

    match method {
        // =========================================================================
        // 1. Dynamic Fee Tiers (3 / 30 / 90 bps) & 3-Way Split AMM Pools
        // =========================================================================
        "eqx_getFeeTiers" => {
            let pool_filter = get_str_param(params, &["pool_id"], Some(0));
            let mut pools_json = Vec::new();
            if let Some(pid) = pool_filter {
                let Some(pool) = st.dex.pools.get(pid.trim()) else {
                    return err_resp(id, -32004, format!("Pool '{}' not found", pid));
                };
                let eff = pool.fee_config.compute_effective_fee_bps(
                    pool.reserve_a / 100,
                    pool.reserve_a,
                    mempool_len,
                );
                pools_json.push(json!({
                    "pool_id": pool.pool_id,
                    "pair": format!("{}/{}", pool.token_a, pool.token_b),
                    "fee_tier": pool.fee_config.to_json(eff)
                }));
            } else {
                for pool in st.dex.pools.values() {
                    let eff = pool.fee_config.compute_effective_fee_bps(
                        pool.reserve_a / 100,
                        pool.reserve_a,
                        mempool_len,
                    );
                    pools_json.push(json!({
                        "pool_id": pool.pool_id,
                        "pair": format!("{}/{}", pool.token_a, pool.token_b),
                        "fee_tier": pool.fee_config.to_json(eff)
                    }));
                }
            }

            ok_resp(
                id,
                json!({
                    "chain_id": chain_id,
                    "network": network,
                    "supported_tiers": [
                        { "name": "stable", "fee_bps": FEE_TIER_STABLE_BPS, "description": "0.03% — Stable Pairs" },
                        { "name": "standard", "fee_bps": FEE_TIER_STANDARD_BPS, "description": "0.30% — Standard Pairs (Default)" },
                        { "name": "high_volatility", "fee_bps": FEE_TIER_HIGH_VOLATILITY_BPS, "description": "0.90% — High Volatility / New Launches" }
                    ],
                    "proportional_split": {
                        "lp_reserve_bps": SPLIT_LP_BPS as u64,
                        "builder_bps": SPLIT_BUILDER_BPS as u64,
                        "founder_treasury_bps": SPLIT_FOUNDER_BPS as u64,
                        "bps_denominator": BPS_DENOMINATOR as u64
                    },
                    "anti_whale_max_drain_bps": 500,
                    "mempool_pending_txns": mempool_len,
                    "pools": pools_json
                }),
            )
        }

        "eqx_setPoolFeeTier" => {
            let pool_id = get_str_param(params, &["pool_id"], Some(0))
                .unwrap_or_else(|| "EQX_USDT".to_string());
            let parsed_params = if param_obj(params).is_some() {
                params.clone()
            } else {
                let mut map = serde_json::Map::new();
                if let Some(arr) = params.as_array() {
                    if let Some(t) = arr.get(1) {
                        if t.is_string() {
                            map.insert("tier".to_string(), t.clone());
                        } else {
                            map.insert("base_fee_bps".to_string(), t.clone());
                        }
                    }
                    if let Some(d) = arr.get(2) {
                        map.insert("dynamic_enabled".to_string(), d.clone());
                    }
                }
                Value::Object(map)
            };

            let cfg = match parse_fee_config_from_params(&parsed_params, FeeTierPreset::Standard) {
                Ok(c) => c,
                Err(e) => return err_resp(id, -32602, e),
            };
            match st.dex.set_pool_fee_tier(&pool_id, cfg) {
                Ok(pool) => ok_resp(
                    id,
                    json!({
                        "ok": true,
                        "chain_id": chain_id,
                        "pool": pool.to_json(mempool_len)
                    }),
                ),
                Err(e) => err_resp(id, -32016, e),
            }
        }

        "eqx_createPool" => {
            let Some(token_a) = get_str_param(params, &["token_a"], Some(0)) else {
                return err_resp(id, -32602, "Missing token_a");
            };
            let Some(token_b) = get_str_param(params, &["token_b"], Some(1)) else {
                return err_resp(id, -32602, "Missing token_b");
            };
            let pool_id = get_str_param(params, &["pool_id"], None).unwrap_or_else(|| {
                format!(
                    "{}_{}",
                    token_a.trim().to_ascii_uppercase(),
                    token_b.trim().to_ascii_uppercase()
                )
            });

            let builder_address = get_str_param(params, &["builder_address"], None);
            if let Some(ref b) = builder_address {
                if st.decode_network_address(b.trim()).is_err() {
                    return err_resp(id, -32602, "Invalid Testnet builder_address");
                }
            }
            let founder_treasury_address =
                get_str_param(params, &["founder_treasury_address"], None);
            if let Some(ref f) = founder_treasury_address {
                if st.decode_network_address(f.trim()).is_err() {
                    return err_resp(id, -32602, "Invalid Testnet founder_treasury_address");
                }
            }

            let cfg = match parse_fee_config_from_params(params, FeeTierPreset::Standard) {
                Ok(c) => c,
                Err(e) => return err_resp(id, -32602, e),
            };
            if let Err(e) = st.dex.create_pool(
                &pool_id,
                &token_a,
                &token_b,
                cfg,
                builder_address,
                founder_treasury_address,
            ) {
                return err_resp(id, -32016, e);
            }

            let init_a =
                get_u128_param(params, &["amount_a_atomic", "amount_a"], None).unwrap_or(0);
            let init_b =
                get_u128_param(params, &["amount_b_atomic", "amount_b"], None).unwrap_or(0);
            if init_a > 0 || init_b > 0 {
                let provider = get_str_param(params, &["provider"], None)
                    .unwrap_or_else(|| st.miner_address.clone());
                if st.decode_network_address(&provider).is_err() {
                    st.dex.pools.remove(&pool_id);
                    return err_resp(id, -32602, "Invalid Testnet provider address");
                }
                if let Some(pool) = st.dex.pools.get_mut(&pool_id) {
                    if let Err(e) = pool.add_liquidity(&provider, init_a, init_b, None) {
                        st.dex.pools.remove(&pool_id);
                        return err_resp(id, -32016, e);
                    }
                }
            }

            let pool_json = st.dex.pools.get(&pool_id).unwrap().to_json(mempool_len);
            ok_resp(
                id,
                json!({
                    "ok": true,
                    "chain_id": chain_id,
                    "network": network,
                    "pool": pool_json
                }),
            )
        }

        "eqx_getPoolInfo" | "eqx_getDexPoolInfo" | "eqx_getLiquidityRouterDepth" => {
            let pool_id = get_str_param(params, &["pool_id"], Some(0))
                .unwrap_or_else(|| "EQX_USDT".to_string());
            let provider = get_str_param(params, &["provider", "address"], Some(1));
            let Some(pool) = st.dex.pools.get(pool_id.trim()) else {
                return err_resp(id, -32004, format!("Pool '{}' not found", pool_id));
            };
            let mut pool_val = pool.to_json(mempool_len);
            attach_provider_lp_info(&mut pool_val, pool, provider.as_deref(), tip_height);
            if let Some(obj) = pool_val.as_object_mut() {
                obj.insert("chain_id".to_string(), json!(chain_id));
                obj.insert("network".to_string(), json!(network));
                obj.insert("router_mode".to_string(), json!("TESTNET_DYNAMIC_AMM_V3"));
            }
            ok_resp(id, pool_val)
        }

        "eqx_listPools" => {
            let provider = get_str_param(params, &["provider", "address"], Some(0));
            let pools: Vec<Value> = st
                .dex
                .pools
                .values()
                .map(|p| {
                    let mut val = p.to_json(mempool_len);
                    attach_provider_lp_info(&mut val, p, provider.as_deref(), tip_height);
                    val
                })
                .collect();
            ok_resp(
                id,
                json!({
                    "chain_id": chain_id,
                    "network": network,
                    "count": pools.len(),
                    "pools": pools
                }),
            )
        }

        "eqx_addLiquidity" | "eqx_pushDexLiquidity" => {
            let Some(provider) = get_str_param(params, &["provider", "address"], Some(0)) else {
                return err_resp(id, -32602, "Missing provider address");
            };
            if st.decode_network_address(provider.trim()).is_err() {
                return err_resp(id, -32602, "Invalid Testnet provider address");
            }
            let amount_a =
                get_u128_param(params, &["amount_a_atomic", "amount_a"], Some(1)).unwrap_or(0);
            let amount_b =
                get_u128_param(params, &["amount_b_atomic", "amount_b"], Some(2)).unwrap_or(0);
            let pool_id = get_str_param(params, &["pool_id"], Some(3))
                .unwrap_or_else(|| "EQX_USDT".to_string());
            let lock_until = get_u64_param(params, &["lock_until_height"], None);

            let Some(pool) = st.dex.pools.get_mut(pool_id.trim()) else {
                return err_resp(id, -32004, format!("Pool '{}' not found", pool_id));
            };
            match pool.add_liquidity(provider.trim(), amount_a, amount_b, lock_until) {
                Ok(minted_lp) => ok_resp(
                    id,
                    json!({
                        "ok": true,
                        "status": "LIQUIDITY_COMMITTED",
                        "chain_id": chain_id,
                        "pool_id": pool.pool_id,
                        "provider": provider.trim(),
                        "minted_lp_shares": minted_lp.to_string(),
                        "reserve_a_atomic": pool.reserve_a.to_string(),
                        "reserve_b_atomic": pool.reserve_b.to_string(),
                        "total_lp_shares": pool.total_lp_shares.to_string()
                    }),
                ),
                Err(e) => err_resp(id, -32016, e),
            }
        }

        "eqx_removeLiquidity" => {
            let Some(provider) = get_str_param(params, &["provider", "address"], Some(0)) else {
                return err_resp(id, -32602, "Missing provider address");
            };
            let lp_shares =
                get_u128_param(params, &["lp_shares_atomic", "lp_shares"], Some(1)).unwrap_or(0);
            let pool_id = get_str_param(params, &["pool_id"], Some(2))
                .unwrap_or_else(|| "EQX_USDT".to_string());

            let Some(pool) = st.dex.pools.get_mut(pool_id.trim()) else {
                return err_resp(id, -32004, format!("Pool '{}' not found", pool_id));
            };
            match pool.remove_liquidity(provider.trim(), lp_shares, tip_height) {
                Ok((out_a, out_b)) => ok_resp(
                    id,
                    json!({
                        "ok": true,
                        "chain_id": chain_id,
                        "pool_id": pool.pool_id,
                        "provider": provider.trim(),
                        "withdrawn_a_atomic": out_a.to_string(),
                        "withdrawn_b_atomic": out_b.to_string(),
                        "reserve_a_atomic": pool.reserve_a.to_string(),
                        "reserve_b_atomic": pool.reserve_b.to_string()
                    }),
                ),
                Err(e) => err_resp(id, -32016, e),
            }
        }

        // =========================================================================
        // 2. Programmable Swap Hooks
        // =========================================================================
        "eqx_registerSwapHook" => {
            let Some(name) = get_str_param(params, &["name"], Some(0)) else {
                return err_resp(id, -32602, "Missing hook 'name'");
            };
            let pool_id = get_str_param(params, &["pool_id"], Some(1))
                .unwrap_or_else(|| "EQX_USDT".to_string());
            let Some(owner) = get_str_param(params, &["owner", "address"], Some(2)) else {
                return err_resp(id, -32602, "Missing hook 'owner' address");
            };
            let owner_h160 = match st.decode_network_address(owner.trim()) {
                Ok(h) => h,
                Err(_) => return err_resp(id, -32602, "Invalid Testnet hook owner address"),
            };
            let owner_pubkey = match get_fixed_hex_param::<32>(params, &["owner_pubkey"]) {
                Ok(pk) => pk,
                Err(e) => return err_resp(id, -32602, e),
            };
            let owner_signature = match get_fixed_hex_param::<64>(params, &["owner_signature"]) {
                Ok(sig) => sig,
                Err(e) => return err_resp(id, -32602, e),
            };
            let Some(nonce) = get_u64_param(params, &["nonce"], None) else {
                return err_resp(id, -32602, "Missing required u64 'nonce' for hook signature");
            };
            let phase_str = get_str_param(params, &["phase"], Some(3))
                .unwrap_or_else(|| "before_swap".to_string());
            let phase = match HookPhase::from_str(&phase_str) {
                Ok(p) => p,
                Err(e) => return err_resp(id, -32602, e),
            };
            let priority = get_u64_param(params, &["priority"], None).unwrap_or(10) as u32;
            let enabled = get_bool_param(params, &["enabled"], None).unwrap_or(true);
            let custom_hook_id = get_str_param(params, &["hook_id"], None);

            let rules_val = param_obj(params)
                .and_then(|m| m.get("rules"))
                .or_else(|| params.as_array().and_then(|a| a.get(4)));
            let rules_vec = match rules_val {
                Some(Value::Array(arr)) => {
                    let mut parsed = Vec::with_capacity(arr.len());
                    for item in arr {
                        match HookRule::from_json(item) {
                            Ok(r) => parsed.push(r),
                            Err(e) => return err_resp(id, -32602, e),
                        }
                    }
                    parsed
                }
                Some(single @ Value::Object(_)) => match HookRule::from_json(single) {
                    Ok(r) => vec![r],
                    Err(e) => return err_resp(id, -32602, e),
                },
                _ => {
                    return err_resp(
                        id,
                        -32602,
                        "Missing 'rules' array (or rule object) for programmable swap hook",
                    );
                }
            };

            match st.dex.register_swap_hook_authorized(
                &name,
                &pool_id,
                &owner,
                &owner_h160,
                &owner_pubkey,
                &owner_signature,
                nonce,
                chain_id,
                phase,
                priority,
                enabled,
                rules_vec,
                tip_height,
                custom_hook_id.as_deref(),
            ) {
                Ok(hook) => ok_resp(
                    id,
                    json!({
                        "ok": true,
                        "chain_id": chain_id,
                        "hook": hook.to_json()
                    }),
                ),
                Err(e) => err_resp(id, -32018, e),
            }
        }

        "eqx_listSwapHooks" => {
            let pool_filter = get_str_param(params, &["pool_id"], Some(0));
            let phase_filter = match get_str_param(params, &["phase"], Some(1)) {
                Some(p) => match HookPhase::from_str(&p) {
                    Ok(parsed) => Some(parsed),
                    Err(e) => return err_resp(id, -32602, e),
                },
                None => None,
            };
            let hooks: Vec<Value> = st
                .dex
                .hooks
                .values()
                .filter(|h| {
                    pool_filter
                        .as_ref()
                        .map(|p| h.pool_id == p.trim())
                        .unwrap_or(true)
                })
                .filter(|h| phase_filter.map(|ph| h.phase.matches(ph)).unwrap_or(true))
                .map(|h| h.to_json())
                .collect();
            ok_resp(
                id,
                json!({
                    "chain_id": chain_id,
                    "built_in_hooks": ["standard", "anti_whale_2pct", "auto_dca", "@<handle>.eqx"],
                    "count": hooks.len(),
                    "hooks": hooks
                }),
            )
        }

        "eqx_setSwapHookEnabled" => {
            let Some(hook_id) = get_str_param(params, &["hook_id"], Some(0)) else {
                return err_resp(id, -32602, "Missing hook_id");
            };
            let Some(enabled) = get_bool_param(params, &["enabled"], Some(1)) else {
                return err_resp(id, -32602, "Missing boolean 'enabled'");
            };
            let owner_pubkey = match get_fixed_hex_param::<32>(params, &["owner_pubkey"]) {
                Ok(pk) => pk,
                Err(e) => return err_resp(id, -32602, e),
            };
            let owner_signature = match get_fixed_hex_param::<64>(params, &["owner_signature"]) {
                Ok(sig) => sig,
                Err(e) => return err_resp(id, -32602, e),
            };
            let Some(nonce) = get_u64_param(params, &["nonce"], None) else {
                return err_resp(id, -32602, "Missing required u64 'nonce' for hook signature");
            };
            let Some(hook_owner) = st.dex.hooks.get(hook_id.trim()).map(|h| h.owner.clone()) else {
                return err_resp(id, -32004, format!("Swap hook '{}' not found", hook_id));
            };
            let Ok(expected_owner_h160) = st.decode_network_address(hook_owner.trim()) else {
                return err_resp(id, -32010, "Stored hook owner address is invalid");
            };
            match st.dex.set_hook_enabled(
                &hook_id,
                enabled,
                &expected_owner_h160,
                &owner_pubkey,
                &owner_signature,
                nonce,
                chain_id,
            ) {
                Ok(hook) => ok_resp(
                    id,
                    json!({
                        "ok": true,
                        "chain_id": chain_id,
                        "hook": hook.to_json()
                    }),
                ),
                Err(e) => err_resp(id, -32010, e),
            }
        }

        "eqx_removeSwapHook" => {
            let Some(hook_id) = get_str_param(params, &["hook_id"], Some(0)) else {
                return err_resp(id, -32602, "Missing hook_id");
            };
            let owner_pubkey = match get_fixed_hex_param::<32>(params, &["owner_pubkey"]) {
                Ok(pk) => pk,
                Err(e) => return err_resp(id, -32602, e),
            };
            let owner_signature = match get_fixed_hex_param::<64>(params, &["owner_signature"]) {
                Ok(sig) => sig,
                Err(e) => return err_resp(id, -32602, e),
            };
            let Some(nonce) = get_u64_param(params, &["nonce"], None) else {
                return err_resp(id, -32602, "Missing required u64 'nonce' for hook signature");
            };
            let Some(hook_owner) = st.dex.hooks.get(hook_id.trim()).map(|h| h.owner.clone()) else {
                return err_resp(id, -32004, format!("Swap hook '{}' not found", hook_id));
            };
            let Ok(expected_owner_h160) = st.decode_network_address(hook_owner.trim()) else {
                return err_resp(id, -32010, "Stored hook owner address is invalid");
            };
            match st.dex.remove_hook(
                &hook_id,
                &expected_owner_h160,
                &owner_pubkey,
                &owner_signature,
                nonce,
                chain_id,
            ) {
                Ok(hook) => ok_resp(
                    id,
                    json!({
                        "ok": true,
                        "chain_id": chain_id,
                        "removed_hook_id": hook.hook_id
                    }),
                ),
                Err(e) => err_resp(id, -32010, e),
            }
        }

        "eqx_getSwapHookLogs" => {
            let pool_filter = get_str_param(params, &["pool_id"], Some(0));
            let limit = get_u64_param(params, &["limit"], Some(1))
                .unwrap_or(25)
                .min(100) as usize;
            let logs: Vec<Value> = st
                .dex
                .hook_logs
                .iter()
                .rev()
                .filter(|l| {
                    pool_filter
                        .as_ref()
                        .map(|p| l.pool_id == p.trim())
                        .unwrap_or(true)
                })
                .take(limit)
                .map(|l| l.to_json())
                .collect();
            ok_resp(
                id,
                json!({
                    "chain_id": chain_id,
                    "count": logs.len(),
                    "logs": logs
                }),
            )
        }

        "eqx_simulateSwapHook" | "eqx_getDexQuote" | "eqx_getSwapQuote" => {
            let input_token = get_str_param(params, &["input_token", "token_in"], Some(0))
                .unwrap_or_else(|| "EQX".to_string());
            let amount_in = get_u128_param(
                params,
                &["amount_in_atomic", "amount_in", "amount"],
                Some(1),
            )
            .unwrap_or(0);
            let pool_id = get_str_param(params, &["pool_id"], Some(2))
                .unwrap_or_else(|| "EQX_USDT".to_string());
            let hook_id = get_str_param(params, &["hook_id"], Some(3))
                .unwrap_or_else(|| "standard".to_string());
            let trader = get_str_param(params, &["trader", "address"], Some(4)).unwrap_or_default();
            let min_out =
                get_u128_param(params, &["min_output_atomic", "min_out"], Some(5)).unwrap_or(0);
            let fee_tier_bps = get_u64_param(params, &["fee_tier_bps", "base_fee_bps"], None);

            let resolved_builder = if hook_id.trim().starts_with('@') {
                st.resolve_name(hook_id.trim())
                    .ok()
                    .flatten()
                    .map(|r| r.owner_address.clone())
            } else {
                None
            };

            match st.dex.simulate_swap_with_fee_tier(
                &pool_id,
                &input_token,
                amount_in,
                min_out,
                &trader,
                &hook_id,
                fee_tier_bps,
                tip_height,
                now_ts,
                mempool_len,
            ) {
                Ok(sim) => ok_resp(
                    id,
                    json!({
                        "chain_id": chain_id,
                        "pool_id": sim.pool_id,
                        "hook_id": sim.hook_id,
                        "auto_dca": sim.auto_dca,
                        "resolved_hook_owner": resolved_builder,
                        "input_token": sim.input_token,
                        "output_token": sim.output_token,
                        "allowed": sim.allowed,
                        "revert_reason": sim.revert_reason,
                        "base_dynamic_fee_bps": sim.base_dynamic_fee_bps,
                        "effective_fee_bps": sim.effective_fee_bps,
                        "amount_in_atomic": sim.amount_in_atomic.to_string(),
                        "estimated_output_atomic": sim.amount_out_atomic.to_string(),
                        "total_fee_atomic": sim.total_fee_atomic.to_string(),
                        "fee_split": {
                            "lp_fee_atomic": sim.lp_fee_atomic.to_string(),
                            "builder_fee_atomic": sim.builder_fee_atomic.to_string(),
                            "founder_fee_atomic": sim.founder_fee_atomic.to_string(),
                            "builder_address": sim.builder_address,
                            "founder_treasury_address": sim.founder_treasury_address
                        },
                        "rebate_atomic": sim.rebate_atomic.to_string(),
                        "price_impact_bps": sim.price_impact_bps,
                        "reserve_drain_bps": sim.reserve_drain_bps,
                        "triggered_hooks": sim.triggered_hooks,
                        "emitted_events": sim.emitted_events
                    }),
                ),
                Err(e) => err_resp(id, -32015, e),
            }
        }

        "eqx_executeSwap" | "eqx_executeRouterSwap" => {
            let Some(input_token) = get_str_param(params, &["input_token", "token_in"], Some(0))
            else {
                return err_resp(id, -32602, "Missing input_token parameter");
            };
            let amount_in = get_u128_param(
                params,
                &["amount_in_atomic", "amount_in", "amount"],
                Some(1),
            )
            .unwrap_or(0);
            let min_out =
                get_u128_param(params, &["min_output_atomic", "min_out"], Some(2)).unwrap_or(1);
            let pool_id = get_str_param(params, &["pool_id"], Some(3))
                .unwrap_or_else(|| "EQX_USDT".to_string());
            let hook_id = get_str_param(params, &["hook_id"], Some(4))
                .unwrap_or_else(|| "standard".to_string());
            let trader = get_str_param(params, &["trader", "address"], Some(5)).unwrap_or_default();
            let fee_tier_bps = get_u64_param(params, &["fee_tier_bps", "base_fee_bps"], None);

            if !trader.trim().is_empty() && st.decode_network_address(trader.trim()).is_err() {
                return err_resp(id, -32602, "Invalid Testnet trader address");
            }

            let resolved_builder = if hook_id.trim().starts_with('@') {
                st.resolve_name(hook_id.trim())
                    .ok()
                    .flatten()
                    .map(|r| r.owner_address.clone())
            } else {
                None
            };

            match st.dex.execute_swap_with_fee_tier(
                &pool_id,
                &input_token,
                amount_in,
                min_out,
                &trader,
                &hook_id,
                fee_tier_bps,
                tip_height,
                now_ts,
                mempool_len,
            ) {
                Ok(sim) => {
                    let pool = st.dex.pools.get(&sim.pool_id).unwrap();
                    ok_resp(
                        id,
                        json!({
                            "ok": true,
                            "status": "SWAP_EXECUTED",
                            "chain_id": chain_id,
                            "pool_id": sim.pool_id,
                            "hook_id": sim.hook_id,
                            "auto_dca": sim.auto_dca,
                            "auto_dca_count": pool.auto_dca_count,
                            "resolved_hook_owner": resolved_builder,
                            "input_token": sim.input_token,
                            "output_token": sim.output_token,
                            "amount_in_atomic": sim.amount_in_atomic.to_string(),
                            "amount_out_atomic": sim.amount_out_atomic.to_string(),
                            "base_dynamic_fee_bps": sim.base_dynamic_fee_bps,
                            "effective_fee_bps": sim.effective_fee_bps,
                            "total_fee_atomic": sim.total_fee_atomic.to_string(),
                            "fee_split": {
                                "lp_fee_atomic": sim.lp_fee_atomic.to_string(),
                                "builder_fee_atomic": sim.builder_fee_atomic.to_string(),
                                "founder_fee_atomic": sim.founder_fee_atomic.to_string(),
                                "builder_address": sim.builder_address,
                                "founder_treasury_address": sim.founder_treasury_address
                            },
                            "rebate_atomic": sim.rebate_atomic.to_string(),
                            "price_impact_bps": sim.price_impact_bps,
                            "reserve_drain_bps": sim.reserve_drain_bps,
                            "triggered_hooks": sim.triggered_hooks,
                            "emitted_events": sim.emitted_events,
                            "new_reserve_a_atomic": pool.reserve_a.to_string(),
                            "new_reserve_b_atomic": pool.reserve_b.to_string(),
                            "volatility_ema_bps": pool.fee_config.volatility_ema_bps
                        }),
                    )
                }
                Err(e) => err_resp(id, -32017, e),
            }
        }

        // =========================================================================
        // 2b. Single-Sided Community Liquidity Vault (Read-Only Quote & Stats)
        // =========================================================================
        "eqx_getVaultStats" => {
            let stats = st.dex.community_vault.stats_snapshot(tip_height, now_ts);
            ok_resp(
                id,
                json!({
                    "chain_id": chain_id,
                    "network": network,
                    "asset_symbol": stats.asset_symbol,
                    "tvl": stats.total_lp_assets.to_string(),
                    "tvl_atomic": stats.total_lp_assets.to_string(),
                    "total_lp_assets_atomic": stats.total_lp_assets.to_string(),
                    "total_shares": stats.total_shares.to_string(),
                    "total_shares_atomic": stats.total_shares.to_string(),
                    "nav_fp8": stats.nav_fp8.to_string(),
                    "rolling_24h_volume": stats.rolling_24h_volume.to_string(),
                    "rolling_24h_volume_atomic": stats.rolling_24h_volume.to_string(),
                    "protocol_share_bps": stats.protocol_share_bps,
                    "lp_share_bps": stats.lp_share_bps,
                    "protocol_fee_accrued_atomic": stats.protocol_fee_accrued.to_string(),
                    "actual_vault_balance_atomic": stats.actual_vault_balance.to_string(),
                    "guarded_cap": stats.max_tvl_cap.map(|c| c.to_string()),
                    "guarded_cap_atomic": stats.max_tvl_cap.map(|c| c.to_string()),
                    "paused": stats.paused,
                    "cooldown_blocks": VAULT_WITHDRAW_COOLDOWN_BLOCKS,
                    "swap_fee_bps": VAULT_SWAP_FEE_BPS,
                    "min_protocol_share_bps": MIN_PROTOCOL_SHARE_BPS,
                    "max_protocol_share_bps": MAX_PROTOCOL_SHARE_BPS,
                    "treasury_address": st.dex.community_vault.treasury_address,
                    "admin_control": "immutable_algorithmic"
                }),
            )
        }

        "eqx_quoteVaultSwap" => {
            let Some(input_asset) =
                get_str_param(params, &["input_asset", "input_token", "asset", "token_in"], Some(0))
            else {
                return err_resp(id, -32602, "Missing input_asset parameter");
            };
            let amount_in = get_u128_param(
                params,
                &["amount_in_atomic", "amount_atomic", "amount_in", "amount"],
                Some(1),
            )
            .unwrap_or(0);

            match st
                .dex
                .quote_vault_swap(&input_asset, amount_in, tip_height, now_ts)
            {
                Ok(q) => ok_resp(
                    id,
                    json!({
                        "chain_id": chain_id,
                        "network": network,
                        "input_asset": q.input_asset,
                        "output_asset": q.output_asset,
                        "amount_in_atomic": q.amount_in.to_string(),
                        "net_amount_out": q.net_amount_out.to_string(),
                        "net_amount_out_atomic": q.net_amount_out.to_string(),
                        "price_impact_bps": q.price_impact_bps,
                        "total_swap_fee": q.total_swap_fee.to_string(),
                        "total_swap_fee_atomic": q.total_swap_fee.to_string(),
                        "protocol_share_bps": q.protocol_share_bps,
                        "lp_share_bps": q.lp_share_bps,
                        "protocol_cut_atomic": q.protocol_cut.to_string(),
                        "lp_cut_atomic": q.lp_cut.to_string()
                    }),
                ),
                Err(e) => err_resp(id, -32018, e),
            }
        }

        // =========================================================================
        // 3. Fair Launchpad Engine (Anti-Dump Token Launch)
        // =========================================================================
        "eqx_createLaunch" | "eqx_createFairLaunch" => {
            let mode_str = get_str_param(params, &["mode", "launch_mode"], None)
                .unwrap_or_else(|| "custom_fair_auction".to_string());
            let mode = match LaunchMode::from_str(&mode_str) {
                Ok(m) => m,
                Err(e) => return err_resp(id, -32602, e),
            };
            let quote_asset = get_str_param(params, &["quote_asset", "raise_asset"], None)
                .unwrap_or_else(|| "tEQX".to_string());
            let Some(name) = get_str_param(params, &["name"], Some(0)) else {
                return err_resp(id, -32602, "Missing launch 'name'");
            };
            let Some(symbol) = get_str_param(params, &["symbol"], Some(1)) else {
                return err_resp(id, -32602, "Missing launch 'symbol'");
            };
            let Some(creator) = get_str_param(params, &["creator", "address"], Some(2)) else {
                return err_resp(id, -32602, "Missing launch 'creator' address");
            };
            if st.decode_network_address(creator.trim()).is_err() {
                return err_resp(id, -32602, "Invalid Testnet creator address");
            }

            let Some(total_supply_atomic) =
                get_u128_param(params, &["total_supply_atomic", "total_supply"], None)
            else {
                return err_resp(id, -32602, "Missing total_supply_atomic");
            };
            let lp_allocation_atomic =
                get_u128_param(params, &["lp_allocation_atomic", "lp_allocation"], None)
                    .unwrap_or_else(|| {
                        if mode == LaunchMode::InstantCommunity {
                            total_supply_atomic
                        } else {
                            0
                        }
                    });
            let sale_allocation_atomic =
                get_u128_param(params, &["sale_allocation_atomic", "sale_allocation"], None)
                    .unwrap_or_else(|| total_supply_atomic.saturating_sub(lp_allocation_atomic));

            let soft_cap_eqx_atomic =
                get_u128_param(params, &["soft_cap_eqx_atomic", "soft_cap"], None).unwrap_or(0);
            let hard_cap_eqx_atomic =
                get_u128_param(params, &["hard_cap_eqx_atomic", "hard_cap"], None).unwrap_or(0);
            let min_contribution_atomic =
                get_u128_param(params, &["min_contribution_atomic"], None).unwrap_or(1);
            let max_contribution_atomic = get_u128_param(
                params,
                &["max_buy_cap_atomic", "max_contribution_atomic"],
                None,
            )
            .unwrap_or(hard_cap_eqx_atomic);

            let start_height =
                get_u64_param(params, &["start_height"], None).unwrap_or(tip_height);
            let end_height = get_u64_param(params, &["end_height"], None)
                .unwrap_or(start_height.saturating_add(100));

            let start_timestamp =
                get_u64_param(params, &["start_timestamp"], None).unwrap_or(now_ts);
            let duration_secs = get_u64_param(params, &["duration_secs"], None)
                .unwrap_or(DEFAULT_AUCTION_DURATION_SECS);
            let end_timestamp = get_u64_param(params, &["end_timestamp"], None)
                .unwrap_or(start_timestamp.saturating_add(duration_secs));

            let decimals_u64 = get_u64_param(params, &["decimals"], None).unwrap_or(8);
            if decimals_u64 > 18 {
                return err_resp(id, -32602, "decimals must be between 0 and 18");
            }
            let decimals = decimals_u64 as u8;
            let lp_lock_blocks =
                get_u64_param(params, &["lp_lock_blocks"], None).unwrap_or(MIN_LP_LOCK_BLOCKS);
            let vesting_lock_secs = get_u64_param(params, &["vesting_lock_secs"], None)
                .unwrap_or(VESTING_LOCK_30_DAYS_SECS);
            let creator_fee_bps = get_u64_param(params, &["creator_fee_bps"], None).unwrap_or(0);
            let builder_fee_bps = get_u64_param(params, &["builder_fee_bps"], None).unwrap_or(0);
            let initial_eqx_liquidity_atomic = get_u128_param(
                params,
                &["initial_eqx_liquidity_atomic", "initial_eqx_atomic"],
                None,
            )
            .unwrap_or(0);
            let anti_snipe_max_bps =
                get_u64_param(params, &["anti_snipe_max_bps"], None).unwrap_or(500);
            let anti_snipe_cooldown_blocks =
                get_u64_param(params, &["anti_snipe_cooldown_blocks"], None).unwrap_or(1);

            let cfg = FairLaunchConfig {
                mode,
                quote_asset,
                name,
                symbol,
                decimals,
                creator,
                total_supply_atomic,
                sale_allocation_atomic,
                lp_allocation_atomic,
                soft_cap_eqx_atomic,
                hard_cap_eqx_atomic,
                min_contribution_atomic,
                max_contribution_atomic,
                start_height,
                end_height,
                start_timestamp,
                end_timestamp,
                lp_lock_blocks,
                vesting_lock_secs,
                creator_fee_bps,
                builder_fee_bps,
                initial_eqx_liquidity_atomic,
                anti_snipe_max_bps,
                anti_snipe_cooldown_blocks,
            };

            match st
                .launchpad
                .create_launch(cfg, &mut st.dex, tip_height, now_ts)
            {
                Ok(campaign) => {
                    let pool_json = campaign
                        .pool_id
                        .as_ref()
                        .and_then(|pid| st.dex.pools.get(pid))
                        .map(|p| p.to_json(mempool_len));
                    ok_resp(
                        id,
                        json!({
                            "ok": true,
                            "chain_id": chain_id,
                            "launch": campaign.to_json(tip_height, now_ts, None),
                            "pool": pool_json
                        }),
                    )
                }
                Err(e) => err_resp(id, -32602, e),
            }
        }

        "eqx_buyLaunch" | "eqx_contributeLaunch" | "eqx_contributeFairLaunch" => {
            let Some(launch_id) = get_str_param(params, &["launch_id"], Some(0)) else {
                return err_resp(id, -32602, "Missing launch_id");
            };
            let Some(contributor) =
                get_str_param(params, &["contributor", "buyer", "address"], Some(1))
            else {
                return err_resp(id, -32602, "Missing contributor address");
            };
            if st.decode_network_address(contributor.trim()).is_err() {
                return err_resp(id, -32602, "Invalid Testnet contributor address");
            }
            let Some(amount_atomic) =
                get_u128_param(params, &["amount_atomic", "amount"], Some(2))
            else {
                return err_resp(id, -32602, "Missing contribution amount_atomic");
            };

            match st.launchpad.contribute(
                &launch_id,
                &contributor,
                amount_atomic,
                &mut st.dex,
                tip_height,
                now_ts,
            ) {
                Ok((campaign, contrib_state, auto_seeded_pool)) => {
                    let pool_json = if auto_seeded_pool {
                        campaign
                            .pool_id
                            .as_ref()
                            .and_then(|pid| st.dex.pools.get(pid))
                            .map(|p| p.to_json(mempool_len))
                    } else {
                        None
                    };
                    ok_resp(
                        id,
                        json!({
                            "ok": true,
                            "chain_id": chain_id,
                            "launch_id": campaign.launch_id,
                            "quote_asset": campaign.quote_asset,
                            "status": campaign.status(tip_height, now_ts).as_str(),
                            "total_raised_atomic": campaign.total_raised_atomic.to_string(),
                            "progress_bps": campaign.progress_bps(),
                            "auto_seeded_pool": auto_seeded_pool,
                            "pool_id": campaign.pool_id,
                            "pool": pool_json,
                            "contributor": contrib_state.to_json()
                        }),
                    )
                }
                Err(e) => err_resp(id, -32019, e),
            }
        }

        "eqx_finalizeLaunch" | "eqx_finalizeFairLaunch" => {
            let Some(launch_id) = get_str_param(params, &["launch_id"], Some(0)) else {
                return err_resp(id, -32602, "Missing launch_id");
            };
            let custom_fee = if get_str_param(params, &["tier", "fee_tier"], None).is_some()
                || get_u64_param(params, &["base_fee_bps", "fee_bps"], None).is_some()
            {
                match parse_fee_config_from_params(params, FeeTierPreset::HighVolatility) {
                    Ok(c) => Some(c),
                    Err(e) => return err_resp(id, -32602, e),
                }
            } else {
                None
            };

            match st
                .launchpad
                .finalize(&launch_id, &mut st.dex, tip_height, now_ts, custom_fee)
            {
                Ok(campaign) => {
                    let pool_json = campaign
                        .pool_id
                        .as_ref()
                        .and_then(|pid| st.dex.pools.get(pid))
                        .map(|p| p.to_json(mempool_len));
                    ok_resp(
                        id,
                        json!({
                            "ok": true,
                            "chain_id": chain_id,
                            "launch": campaign.to_json(tip_height, now_ts, None),
                            "pool": pool_json
                        }),
                    )
                }
                Err(e) => err_resp(id, -32019, e),
            }
        }

        "eqx_claimLaunchTokens" | "eqx_claimLaunchpadTokens" => {
            let Some(launch_id) = get_str_param(params, &["launch_id"], Some(0)) else {
                return err_resp(id, -32602, "Missing launch_id");
            };
            let Some(contributor) = get_str_param(params, &["contributor", "address"], Some(1))
            else {
                return err_resp(id, -32602, "Missing contributor address");
            };
            if st.decode_network_address(contributor.trim()).is_err() {
                return err_resp(id, -32602, "Invalid Testnet contributor address");
            }
            // Security: always evaluate vesting unlock against trusted node timestamp,
            // never an attacker-supplied `current_timestamp` RPC parameter.
            let eval_ts = now_ts;
            match st
                .launchpad
                .claim_tokens(&launch_id, &contributor, eval_ts)
            {
                Ok((tokens, campaign)) => ok_resp(
                    id,
                    json!({
                        "ok": true,
                        "chain_id": chain_id,
                        "launch_id": campaign.launch_id,
                        "symbol": campaign.symbol,
                        "contributor": contributor.trim(),
                        "claimed_tokens_atomic": tokens.to_string(),
                        "clearing_price_eqx_fp8": campaign.clearing_price_eqx_fp8().to_string()
                    }),
                ),
                Err(e) => err_resp(id, -32019, e),
            }
        }

        "eqx_refundLaunchpad" => {
            let Some(launch_id) = get_str_param(params, &["launch_id"], Some(0)) else {
                return err_resp(id, -32602, "Missing launch_id");
            };
            let Some(contributor) = get_str_param(params, &["contributor", "address"], Some(1))
            else {
                return err_resp(id, -32602, "Missing contributor address");
            };
            if st.decode_network_address(contributor.trim()).is_err() {
                return err_resp(id, -32602, "Invalid Testnet contributor address");
            }
            match st
                .launchpad
                .refund(&launch_id, &contributor, tip_height, now_ts)
            {
                Ok((refunded_atomic, campaign)) => ok_resp(
                    id,
                    json!({
                        "ok": true,
                        "chain_id": chain_id,
                        "launch_id": campaign.launch_id,
                        "contributor": contributor.trim(),
                        "refunded_eqx_atomic": refunded_atomic.to_string(),
                        "status": campaign.status(tip_height, now_ts).as_str()
                    }),
                ),
                Err(e) => err_resp(id, -32019, e),
            }
        }

        "eqx_cancelFairLaunch" => {
            let Some(launch_id) = get_str_param(params, &["launch_id"], Some(0)) else {
                return err_resp(id, -32602, "Missing launch_id");
            };
            let Some(creator) = get_str_param(params, &["creator", "address"], Some(1)) else {
                return err_resp(id, -32602, "Missing creator address");
            };
            match st
                .launchpad
                .cancel(&launch_id, &creator, tip_height, now_ts)
            {
                Ok(campaign) => ok_resp(
                    id,
                    json!({
                        "ok": true,
                        "chain_id": chain_id,
                        "launch": campaign.to_json(tip_height, now_ts, None)
                    }),
                ),
                Err(e) => err_resp(id, -32019, e),
            }
        }

        "eqx_getLaunch" | "eqx_getLaunchInfo" | "eqx_getFairLaunch" => {
            let Some(launch_id) = get_str_param(params, &["launch_id"], Some(0)) else {
                return err_resp(id, -32602, "Missing launch_id");
            };
            let contributor = get_str_param(params, &["contributor", "address"], Some(1));
            let Some(campaign) = st.launchpad.launches.get(launch_id.trim()) else {
                return err_resp(id, -32004, format!("Fair launch '{}' not found", launch_id));
            };
            ok_resp(
                id,
                json!({
                    "chain_id": chain_id,
                    "launch": campaign.to_json(tip_height, now_ts, contributor.as_deref())
                }),
            )
        }

        "eqx_getLaunches" | "eqx_listLaunches" | "eqx_listFairLaunches" => {
            let status_filter = get_str_param(params, &["status"], Some(0))
                .map(|s| s.trim().to_ascii_uppercase());
            let mut active_count: usize = 0;
            let mut completed_count: usize = 0;
            let mut total_raised_teqx_atomic: u128 = 0;
            let mut total_raised_tusdt_atomic: u128 = 0;

            let launches: Vec<Value> = st
                .launchpad
                .launches
                .values()
                .filter(|c| {
                    let st_str = c.status(tip_height, now_ts).as_str();
                    status_filter
                        .as_ref()
                        .map(|f| st_str == f.as_str())
                        .unwrap_or(true)
                })
                .map(|c| {
                    let status = c.status(tip_height, now_ts);
                    match status {
                        crate::launchpad::LaunchStatus::Active
                        | crate::launchpad::LaunchStatus::Upcoming => {
                            active_count += 1;
                        }
                        crate::launchpad::LaunchStatus::Succeeded
                        | crate::launchpad::LaunchStatus::Finalized => {
                            completed_count += 1;
                        }
                        crate::launchpad::LaunchStatus::Failed
                        | crate::launchpad::LaunchStatus::Cancelled => {}
                    }
                    if c.quote_asset == "tUSDT" {
                        total_raised_tusdt_atomic =
                            total_raised_tusdt_atomic.saturating_add(c.total_raised_atomic);
                    } else {
                        total_raised_teqx_atomic =
                            total_raised_teqx_atomic.saturating_add(c.total_raised_atomic);
                    }
                    c.to_json(tip_height, now_ts, None)
                })
                .collect();
            ok_resp(
                id,
                json!({
                    "chain_id": chain_id,
                    "network": network,
                    "count": launches.len(),
                    "active_count": active_count,
                    "completed_count": completed_count,
                    "total_raised_teqx_atomic": total_raised_teqx_atomic.to_string(),
                    "total_raised_tusdt_atomic": total_raised_tusdt_atomic.to_string(),
                    "launches": launches
                }),
            )
        }

        _ => err_resp(id, -32601, format!("Method not found: {}", method)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::env;
    use std::fs;
    use std::sync::{Arc, Mutex};
    use std::time::{SystemTime, UNIX_EPOCH};

    use equinox_consensus::ATOMIC_UNITS_PER_EQX;
    use equinox_crypto::address::{encode_address_for_network, AddressNetwork};
    use equinox_crypto::signer::SecretSeed;

    use crate::rpc_http::route_http_request;
    use crate::runtime::{NetworkMode, NodeState, PeerBroadcaster, SharedNode};

    fn test_node(label: &str) -> (SharedNode, Arc<PeerBroadcaster>, std::path::PathBuf) {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let wal = env::temp_dir().join(format!("eqx_rpc_defi_{}_{}.wal", label, nanos));
        let state = NodeState::bootstrap(NetworkMode::Testnet, &wal, None).unwrap();
        (Arc::new(Mutex::new(state)), PeerBroadcaster::new(), wal)
    }

    fn cleanup(wal: &std::path::Path) {
        let _ = fs::remove_file(wal);
        let _ = fs::remove_file(wal.with_extension("blocks"));
    }

    fn call_rpc(node: &SharedNode, bc: &Arc<PeerBroadcaster>, payload: Value) -> Value {
        let body = payload.to_string();
        let (_, resp_str, _) = route_http_request(
            "POST / HTTP/1.1\r\nHost: localhost\r\n\r\n",
            body.as_bytes(),
            node,
            bc,
        );
        serde_json::from_str(&resp_str).unwrap()
    }

    fn testnet_addr() -> String {
        let seed = SecretSeed::generate();
        encode_address_for_network(&seed.public_key_bytes(), AddressNetwork::Testnet)
    }

    #[test]
    fn test_dynamic_fee_tiers_3_30_90_three_way_split_and_5pct_circuit_breaker() {
        let (node, bc, wal) = test_node("fee_tiers_split");

        // 1. Verify the 3 supported tiers (3, 30, 90 bps) & 3-way split metadata
        let tiers = call_rpc(
            &node,
            &bc,
            json!({"jsonrpc":"2.0","method":"eqx_getFeeTiers","params":{},"id":1}),
        );
        assert_eq!(tiers["result"]["chain_id"], 9333);
        let supported = tiers["result"]["supported_tiers"].as_array().unwrap();
        assert_eq!(supported.len(), 3);
        assert_eq!(supported[0]["fee_bps"], 3);
        assert_eq!(supported[1]["fee_bps"], 30);
        assert_eq!(supported[2]["fee_bps"], 90);
        assert_eq!(tiers["result"]["proportional_split"]["lp_reserve_bps"], 5000);
        assert_eq!(tiers["result"]["proportional_split"]["builder_bps"], 3333);
        assert_eq!(
            tiers["result"]["proportional_split"]["founder_treasury_bps"],
            1667
        );

        // 2. Reject unsupported fee tier (e.g., 15 bps)
        let bad_tier = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_setPoolFeeTier",
                "params":{"pool_id":"EQX_USDT","base_fee_bps":15},
                "id":2
            }),
        );
        assert!(bad_tier["error"].is_object());

        // 3. Execute swap at standard 30 bps and verify exact 50% / 33.33% / 16.67% 3-way split
        let trader = testnet_addr();
        let amt_in = 1_000 * ATOMIC_UNITS_PER_EQX;
        let swap_res = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_executeSwap",
                "params":{
                    "pool_id":"EQX_USDT",
                    "input_token":"EQX",
                    "amount_in_atomic": amt_in.to_string(),
                    "min_output_atomic": 1,
                    "hook_id": "standard",
                    "trader": trader
                },
                "id":3
            }),
        );
        assert_eq!(swap_res["result"]["ok"], true);
        assert_eq!(swap_res["result"]["effective_fee_bps"], 30);
        let total_fee: u128 = swap_res["result"]["total_fee_atomic"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        let lp_fee: u128 = swap_res["result"]["fee_split"]["lp_fee_atomic"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        let builder_fee: u128 = swap_res["result"]["fee_split"]["builder_fee_atomic"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        let founder_fee: u128 = swap_res["result"]["fee_split"]["founder_fee_atomic"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        assert_eq!(lp_fee + builder_fee + founder_fee, total_fee);
        assert_eq!(lp_fee, total_fee * 5000 / 10_000);
        assert_eq!(builder_fee, total_fee * 3333 / 10_000);
        assert_eq!(founder_fee, total_fee - lp_fee - builder_fee);

        // 4. Anti-Whale 5% Circuit Breaker rejects draining > 5% of pool reserve
        let whale_swap = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_executeSwap",
                "params":{
                    "pool_id":"EQX_USDT",
                    "input_token":"EQX",
                    "amount_in_atomic": (15_000 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "min_output_atomic": 1,
                    "hook_id": "standard",
                    "trader": trader
                },
                "id":4
            }),
        );
        assert!(whale_swap["error"].is_object());
        assert!(whale_swap["error"]["message"]
            .as_str()
            .unwrap()
            .contains("5% of pool reserve"));

        // 5. Switch tier to stable (3 bps) and high_volatility (90 bps)
        let set_stable = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_setPoolFeeTier",
                "params":{"pool_id":"EQX_USDT","tier":"stable","dynamic_enabled":false},
                "id":5
            }),
        );
        assert_eq!(
            set_stable["result"]["pool"]["fee_tier"]["effective_fee_bps"],
            3
        );
        let set_hv = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_setPoolFeeTier",
                "params":{"pool_id":"EQX_USDT","base_fee_bps":90,"dynamic_enabled":true},
                "id":6
            }),
        );
        assert_eq!(
            set_hv["result"]["pool"]["fee_tier"]["effective_fee_bps"],
            90
        );

        // 6. Verify eqx_getSwapQuote accepts fee_tier_bps (3, 30, 90) and hook_id
        let quote_stable = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_getSwapQuote",
                "params":{
                    "pool_id":"EQX_USDT",
                    "input_token":"EQX",
                    "amount_in_atomic": (100 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "fee_tier_bps": 3,
                    "hook_id":"standard"
                },
                "id":7
            }),
        );
        assert_eq!(quote_stable["result"]["allowed"], true);
        assert_eq!(quote_stable["result"]["effective_fee_bps"], 3);

        cleanup(&wal);
    }

    #[test]
    fn test_programmable_swap_hooks_builtin_custom_and_liquidity_rpcs() {
        let (node, bc, wal) = test_node("swap_hooks");
        let trader = testnet_addr();
        let lp_provider_seed = SecretSeed::generate();
        let lp_provider = encode_address_for_network(
            &lp_provider_seed.public_key_bytes(),
            AddressNetwork::Testnet,
        );

        // 1. Test "anti_whale_2pct" hook: blocks trade with > 2% price impact, allows <= 2%
        let sim_over_2pct = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_getDexQuote",
                "params":{
                    "pool_id":"EQX_USDT",
                    "input_token":"EQX",
                    "amount_in_atomic": (2_000 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "hook_id":"anti_whale_2pct",
                    "trader": trader
                },
                "id":1
            }),
        );
        assert_eq!(sim_over_2pct["result"]["allowed"], false);
        assert!(sim_over_2pct["result"]["revert_reason"]
            .as_str()
            .unwrap()
            .contains("anti_whale_2pct"));

        let exec_under_2pct = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_executeSwap",
                "params":{
                    "pool_id":"EQX_USDT",
                    "input_token":"EQX",
                    "amount_in_atomic": (500 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "min_output_atomic": 1,
                    "hook_id":"anti_whale_2pct",
                    "trader": trader
                },
                "id":2
            }),
        );
        assert_eq!(exec_under_2pct["result"]["ok"], true);
        assert_eq!(exec_under_2pct["result"]["hook_id"], "anti_whale_2pct");

        // 2. Test "auto_dca" hook flag & execution counter
        let dca_res = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_executeSwap",
                "params":{
                    "pool_id":"EQX_USDT",
                    "input_token":"EQX",
                    "amount_in_atomic": (50 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "min_output_atomic": 1,
                    "hook_id":"auto_dca",
                    "trader": trader
                },
                "id":3
            }),
        );
        assert_eq!(dca_res["result"]["ok"], true);
        assert_eq!(dca_res["result"]["auto_dca"], true);
        assert_eq!(dca_res["result"]["auto_dca_count"], 1);

        // 3. Test custom "@builder.eqx" hook handle (signed by owner)
        let reg_payload = TestnetDexEngine::hook_register_payload(
            9333,
            "EQX_USDT",
            "Builder VIP Rebate",
            &lp_provider,
            HookPhase::Both,
            Some("@builder.eqx"),
            1,
        );
        let reg_sig = lp_provider_seed.sign_domain(crate::dex_hooks::DOMAIN_SWAP_HOOK_AUTH_V1, &reg_payload);
        let reg_builder = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_registerSwapHook",
                "params":{
                    "name":"Builder VIP Rebate",
                    "pool_id":"EQX_USDT",
                    "hook_id":"@builder.eqx",
                    "owner": lp_provider,
                    "owner_pubkey": crate::genesis::to_hex(&lp_provider_seed.public_key_bytes()),
                    "owner_signature": crate::genesis::to_hex(&reg_sig),
                    "nonce": 1,
                    "phase":"both",
                    "rules":[
                        { "type": "protocol_cashback_bps", "rebate_bps": 1500 },
                        { "type": "emit_event", "tag": "builder_routed" }
                    ]
                },
                "id":4
            }),
        );
        assert_eq!(reg_builder["result"]["ok"], true);
        assert_eq!(reg_builder["result"]["hook"]["hook_id"], "@builder.eqx");

        let builder_swap = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_executeSwap",
                "params":{
                    "pool_id":"EQX_USDT",
                    "input_token":"EQX",
                    "amount_in_atomic": (100 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "min_output_atomic": 1,
                    "hook_id":"@builder.eqx",
                    "trader": trader
                },
                "id":5
            }),
        );
        assert_eq!(builder_swap["result"]["ok"], true);
        assert_eq!(builder_swap["result"]["hook_id"], "@builder.eqx");
        assert!(
            builder_swap["result"]["rebate_atomic"]
                .as_str()
                .unwrap()
                .parse::<u128>()
                .unwrap()
                > 0
        );

        // 4. Test eqx_addLiquidity and eqx_removeLiquidity
        let add_lp = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_addLiquidity",
                "params":{
                    "pool_id":"EQX_USDT",
                    "provider": lp_provider,
                    "amount_a_atomic": (1_000 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "amount_b_atomic": (500 * ATOMIC_UNITS_PER_EQX).to_string()
                },
                "id":6
            }),
        );
        assert_eq!(add_lp["result"]["ok"], true);
        let minted_shares = add_lp["result"]["minted_lp_shares"]
            .as_str()
            .unwrap()
            .to_string();

        // Verify eqx_getPoolInfo and eqx_listPools report provider LP balance when queried
        let pool_info_lp = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_getPoolInfo",
                "params":{"pool_id":"EQX_USDT","provider": lp_provider},
                "id":61
            }),
        );
        assert_eq!(pool_info_lp["result"]["provider_lp_shares_atomic"], minted_shares);
        assert_eq!(pool_info_lp["result"]["provider_lp_locked"], false);

        let rm_lp = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_removeLiquidity",
                "params":{
                    "pool_id":"EQX_USDT",
                    "provider": lp_provider,
                    "lp_shares_atomic": minted_shares
                },
                "id":7
            }),
        );
        assert_eq!(rm_lp["result"]["ok"], true);

        cleanup(&wal);
    }

    #[test]
    fn test_fair_launchpad_custom_auction_30d_vesting_and_instant_community() {
        let (node, bc, wal) = test_node("launchpad_modes");
        let creator = testnet_addr();
        let alice = testnet_addr();
        let bob = testnet_addr();

        // 1. Mode A: custom_fair_auction with wallet max_buy_cap & 30-day vesting lock
        let auction = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_createLaunch",
                "params":{
                    "mode":"custom_fair_auction",
                    "name":"Equinox AI Auction",
                    "symbol":"EQAI",
                    "creator": creator,
                    "total_supply_atomic": (1_000_000 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "sale_allocation_atomic": (700_000 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "lp_allocation_atomic": (300_000 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "soft_cap_eqx_atomic": (100 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "hard_cap_eqx_atomic": (300 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "min_contribution_atomic": (10 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "max_buy_cap_atomic": (200 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "duration_secs": 3600,
                    "lp_lock_blocks": 250
                },
                "id":1
            }),
        );
        assert_eq!(auction["result"]["ok"], true);
        assert_eq!(auction["result"]["launch"]["mode"], "custom_fair_auction");
        assert_eq!(
            auction["result"]["launch"]["fair_launch_invariants"]["vesting_lock_secs"],
            VESTING_LOCK_30_DAYS_SECS
        );
        let lid_auction = auction["result"]["launch"]["launch_id"]
            .as_str()
            .unwrap()
            .to_string();

        // Exceeding wallet max_buy_cap_atomic rejected
        let over_cap = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_buyLaunch",
                "params":{"launch_id": lid_auction, "contributor": alice, "amount_atomic": (250 * ATOMIC_UNITS_PER_EQX).to_string()},
                "id":2
            }),
        );
        assert!(over_cap["error"].is_object());

        // Reach hard cap via eqx_contributeLaunch -> automatically seeds 0.90% (90 bps) AMM pool
        let c_alice = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_contributeLaunch",
                "params":{"launch_id": lid_auction, "contributor": alice, "amount_atomic": (200 * ATOMIC_UNITS_PER_EQX).to_string()},
                "id":3
            }),
        );
        assert_eq!(c_alice["result"]["auto_seeded_pool"], false);
        assert_eq!(c_alice["result"]["status"], "ACTIVE");

        let fin = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_contributeLaunch",
                "params":{"launch_id": lid_auction, "contributor": bob, "amount_atomic": (100 * ATOMIC_UNITS_PER_EQX).to_string()},
                "id":4
            }),
        );
        assert_eq!(fin["result"]["ok"], true);
        assert_eq!(fin["result"]["auto_seeded_pool"], true);
        assert_eq!(fin["result"]["status"], "FINALIZED");
        assert_eq!(fin["result"]["pool"]["pool_id"], "EQAI_EQX");
        assert_eq!(fin["result"]["pool"]["fee_tier"]["base_fee_bps"], 90);

        let info_auction = call_rpc(
            &node,
            &bc,
            json!({"jsonrpc":"2.0","method":"eqx_getLaunchInfo","params":{"launch_id": lid_auction},"id":5}),
        );
        let unlock_ts = info_auction["result"]["launch"]["vesting_unlock_timestamp"]
            .as_u64()
            .unwrap();

        // 30-day vesting lock blocks immediate claim, allows claim after 30 days
        let early_claim = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_claimLaunchTokens",
                "params":{"launch_id": lid_auction, "contributor": bob},
                "id":6
            }),
        );
        assert!(early_claim["error"].is_object());
        assert!(early_claim["error"]["message"]
            .as_str()
            .unwrap()
            .contains("30-day vesting lock"));

        // Spoofing `current_timestamp` over RPC must NOT bypass the 30-day vesting lock.
        let spoofed_claim = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_claimLaunchTokens",
                "params":{"launch_id": lid_auction, "contributor": bob, "current_timestamp": unlock_ts},
                "id":7
            }),
        );
        assert!(spoofed_claim["error"].is_object());
        assert!(spoofed_claim["error"]["message"]
            .as_str()
            .unwrap()
            .contains("30-day vesting lock"));

        // Direct engine claim at `unlock_ts` succeeds once chain time reaches unlock.
        let (claimed_tokens, _) = node
            .lock()
            .unwrap()
            .launchpad
            .claim_tokens(&lid_auction, &bob, unlock_ts)
            .expect("claim at unlock_ts");
        assert!(claimed_tokens > 0);

        // 2. Mode B: instant_community with creator_fee_bps & builder_fee_bps + auto LP lock
        let instant = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_createLaunch",
                "params":{
                    "mode":"instant_community",
                    "name":"Equinox Meme",
                    "symbol":"EQMX",
                    "creator": creator,
                    "total_supply_atomic": (1_000_000 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "lp_allocation_atomic": (1_000_000 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "initial_eqx_liquidity_atomic": (500 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "creator_fee_bps": 50,
                    "builder_fee_bps": 25,
                    "lp_lock_blocks": 500
                },
                "id":8
            }),
        );
        assert_eq!(instant["result"]["ok"], true);
        assert_eq!(instant["result"]["launch"]["mode"], "instant_community");
        assert_eq!(instant["result"]["launch"]["status"], "FINALIZED");
        assert_eq!(instant["result"]["launch"]["fees"]["creator_fee_bps"], 50);
        assert_eq!(instant["result"]["launch"]["fees"]["builder_fee_bps"], 25);
        assert_eq!(instant["result"]["pool"]["pool_id"], "EQMX_EQX");
        assert_eq!(
            instant["result"]["pool"]["fee_tier"]["base_fee_bps"],
            90
        );

        let lock_holder = instant["result"]["launch"]["lp_lock_holder"]
            .as_str()
            .unwrap()
            .to_string();
        let locked_withdraw = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_removeLiquidity",
                "params":{"pool_id":"EQMX_EQX","provider":lock_holder,"lp_shares_atomic":"1000"},
                "id":9
            }),
        );
        assert!(locked_withdraw["error"].is_object());
        assert!(locked_withdraw["error"]["message"]
            .as_str()
            .unwrap()
            .contains("locked until block"));

        // 3. Query launch info via eqx_getLaunchInfo and list all launches via eqx_getLaunches
        let lid_instant = instant["result"]["launch"]["launch_id"]
            .as_str()
            .unwrap()
            .to_string();
        let info = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_getLaunchInfo",
                "params":{"launch_id": lid_instant},
                "id":10
            }),
        );
        assert_eq!(info["result"]["launch"]["symbol"], "EQMX");

        // Also create an active tUSDT-denominated launch to verify eqx_getLaunches aggregates both running & completed
        call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_createLaunch",
                "params":{
                    "mode":"custom_fair_auction",
                    "quote_asset":"tUSDT",
                    "name":"Equinox Stable Launch",
                    "symbol":"EQST",
                    "creator": creator,
                    "total_supply_atomic": (500_000 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "sale_allocation_atomic": (350_000 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "lp_allocation_atomic": (150_000 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "soft_cap_eqx_atomic": (100 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "hard_cap_eqx_atomic": (400 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "max_buy_cap_atomic": (200 * ATOMIC_UNITS_PER_EQX).to_string()
                },
                "id":11
            }),
        );
        let launches_list = call_rpc(
            &node,
            &bc,
            json!({"jsonrpc":"2.0","method":"eqx_getLaunches","params":{},"id":12}),
        );
        assert_eq!(launches_list["result"]["count"], 3);
        assert_eq!(launches_list["result"]["active_count"], 1);
        assert_eq!(launches_list["result"]["completed_count"], 2);
        assert_eq!(
            launches_list["result"]["total_raised_teqx_atomic"],
            (800 * ATOMIC_UNITS_PER_EQX).to_string()
        );

        cleanup(&wal);
    }

    #[test]
    fn test_testnet_9333_only_guard_blocks_non_testnet_mode() {
        let (node, bc, wal) = test_node("guard_mode");
        {
            let mut st = node.lock().unwrap();
            st.mode = NetworkMode::Mainnet;
            assert!(!st.is_testnet_9333());
        }

        for method in [
            "eqx_getFeeTiers",
            "eqx_setPoolFeeTier",
            "eqx_addLiquidity",
            "eqx_removeLiquidity",
            "eqx_registerSwapHook",
            "eqx_executeSwap",
            "eqx_createLaunch",
            "eqx_contributeLaunch",
            "eqx_getLaunches",
            "eqx_buyLaunch",
            "eqx_getLaunchInfo",
        ] {
            let res = call_rpc(
                &node,
                &bc,
                json!({"jsonrpc":"2.0","method":method,"params":{},"id":99}),
            );
            assert_eq!(
                res["error"]["code"], -32601,
                "method {} should be disabled outside Testnet",
                method
            );
        }

        cleanup(&wal);
    }

    #[test]
    fn test_security_audit_defi_math_hooks_and_fee_guards() {
        use crate::dex_hooks::{
            DexPool, FeeTierConfig, HookPhase, HookRule, BPS_DENOMINATOR, DOMAIN_SWAP_HOOK_AUTH_V1,
        };
        use crate::genesis::to_hex;
        use equinox_crypto::address::{encode_address_for_network, AddressNetwork};
        use equinox_crypto::signer::SecretSeed;

        let (node, bc, wal) = test_node("audit_defi_sec");
        let creator_seed = SecretSeed::generate();
        let creator =
            encode_address_for_network(&creator_seed.public_key_bytes(), AddressNetwork::Testnet);
        let attacker_seed = SecretSeed::generate();
        let trader =
            encode_address_for_network(&SecretSeed::generate().public_key_bytes(), AddressNetwork::Testnet);

        // 1. eqx_createLaunch rejects decimals > 18 (prevents u8 truncation wrap).
        let bad_dec = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_createLaunch",
                "params":{
                    "mode":"instant_community",
                    "name":"BadDec",
                    "symbol":"BDEC",
                    "decimals": 256,
                    "creator": creator,
                    "total_supply_atomic": "1000000000000",
                    "lp_allocation_atomic": "1000000000000",
                    "initial_eqx_liquidity_atomic": (100 * ATOMIC_UNITS_PER_EQX).to_string()
                },
                "id":1
            }),
        );
        assert!(bad_dec["error"].is_object());

        // 2. Register a pool at 30 bps and ensure eqx_executeSwap cannot undercut base_fee_bps via fee_tier_bps=3.
        let low_fee_exec = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_executeSwap",
                "params":{
                    "input_token":"EQX",
                    "amount_in_atomic": (10 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "min_output_atomic": "1",
                    "pool_id":"EQX_USDT",
                    "fee_tier_bps": 3,
                    "trader": trader
                },
                "id":2
            }),
        );
        assert!(low_fee_exec["error"].is_object());
        assert!(low_fee_exec["error"]["message"]
            .as_str()
            .unwrap()
            .contains("undercut pool base_fee_bps"));

        // 3. eqx_registerSwapHook requires valid owner Ed25519 signature, rejects hijack/unsigned/replay,
        //    and enforces owner Ed25519 signatures on eqx_setSwapHookEnabled & eqx_removeSwapHook.
        let unsigned_reg = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_registerSwapHook",
                "params":{
                    "hook_id":"@guard_hook.eqx",
                    "pool_id":"EQX_USDT",
                    "name":"DenylistGuard",
                    "owner": creator,
                    "phase":"before_swap",
                    "rules":[{"type":"address_denylist","addresses":[creator]}]
                },
                "id":30
            }),
        );
        assert!(unsigned_reg["error"].is_object());

        let reg_payload = TestnetDexEngine::hook_register_payload(
            9333,
            "EQX_USDT",
            "DenylistGuard",
            &creator,
            HookPhase::BeforeSwap,
            Some("@guard_hook.eqx"),
            10,
        );
        let reg_sig = creator_seed.sign_domain(DOMAIN_SWAP_HOOK_AUTH_V1, &reg_payload);
        let reg1 = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_registerSwapHook",
                "params":{
                    "hook_id":"@guard_hook.eqx",
                    "pool_id":"EQX_USDT",
                    "name":"DenylistGuard",
                    "owner": creator,
                    "owner_pubkey": to_hex(&creator_seed.public_key_bytes()),
                    "owner_signature": to_hex(&reg_sig),
                    "nonce": 10,
                    "phase":"before_swap",
                    "rules":[{"type":"address_denylist","addresses":[creator]}]
                },
                "id":3
            }),
        );
        assert_eq!(reg1["result"]["ok"], true);

        let hijack_payload = TestnetDexEngine::hook_register_payload(
            9333,
            "EQX_USDT",
            "Hijack",
            &creator,
            HookPhase::BeforeSwap,
            Some("@guard_hook.eqx"),
            11,
        );
        let hijack_sig = creator_seed.sign_domain(DOMAIN_SWAP_HOOK_AUTH_V1, &hijack_payload);
        let reg_dup = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_registerSwapHook",
                "params":{
                    "hook_id":"@guard_hook.eqx",
                    "pool_id":"EQX_USDT",
                    "name":"Hijack",
                    "owner": creator,
                    "owner_pubkey": to_hex(&creator_seed.public_key_bytes()),
                    "owner_signature": to_hex(&hijack_sig),
                    "nonce": 11,
                    "phase":"before_swap",
                    "rules":[]
                },
                "id":4
            }),
        );
        assert!(reg_dup["error"].is_object());

        // Foreign key attempting to toggle or remove @guard_hook.eqx must be rejected
        let rogue_toggle_payload =
            TestnetDexEngine::hook_toggle_payload(9333, "@guard_hook.eqx", false, 1);
        let rogue_toggle_sig =
            attacker_seed.sign_domain(DOMAIN_SWAP_HOOK_AUTH_V1, &rogue_toggle_payload);
        let rogue_toggle = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_setSwapHookEnabled",
                "params":{
                    "hook_id":"@guard_hook.eqx",
                    "enabled": false,
                    "owner_pubkey": to_hex(&attacker_seed.public_key_bytes()),
                    "owner_signature": to_hex(&rogue_toggle_sig),
                    "nonce": 1
                },
                "id":31
            }),
        );
        assert!(rogue_toggle["error"].is_object());

        let rogue_remove_payload =
            TestnetDexEngine::hook_remove_payload(9333, "@guard_hook.eqx", 2);
        let rogue_remove_sig =
            attacker_seed.sign_domain(DOMAIN_SWAP_HOOK_AUTH_V1, &rogue_remove_payload);
        let rogue_remove = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_removeSwapHook",
                "params":{
                    "hook_id":"@guard_hook.eqx",
                    "owner_pubkey": to_hex(&attacker_seed.public_key_bytes()),
                    "owner_signature": to_hex(&rogue_remove_sig),
                    "nonce": 2
                },
                "id":32
            }),
        );
        assert!(rogue_remove["error"].is_object());

        // Owner signed toggle & remove succeed; replaying the toggle nonce fails
        let owner_toggle_payload =
            TestnetDexEngine::hook_toggle_payload(9333, "@guard_hook.eqx", false, 12);
        let owner_toggle_sig =
            creator_seed.sign_domain(DOMAIN_SWAP_HOOK_AUTH_V1, &owner_toggle_payload);
        let toggle_req = json!({
            "jsonrpc":"2.0",
            "method":"eqx_setSwapHookEnabled",
            "params":{
                "hook_id":"@guard_hook.eqx",
                "enabled": false,
                "owner_pubkey": to_hex(&creator_seed.public_key_bytes()),
                "owner_signature": to_hex(&owner_toggle_sig),
                "nonce": 12
            },
            "id":33
        });
        assert_eq!(call_rpc(&node, &bc, toggle_req.clone())["result"]["ok"], true);
        assert!(call_rpc(&node, &bc, toggle_req)["error"].is_object());

        let owner_remove_payload =
            TestnetDexEngine::hook_remove_payload(9333, "@guard_hook.eqx", 13);
        let owner_remove_sig =
            creator_seed.sign_domain(DOMAIN_SWAP_HOOK_AUTH_V1, &owner_remove_payload);
        let owner_remove = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_removeSwapHook",
                "params":{
                    "hook_id":"@guard_hook.eqx",
                    "owner_pubkey": to_hex(&creator_seed.public_key_bytes()),
                    "owner_signature": to_hex(&owner_remove_sig),
                    "nonce": 13
                },
                "id":34
            }),
        );
        assert_eq!(owner_remove["result"]["ok"], true);

        // Re-register signed @guard_hook.eqx for the anon_bypass test below
        let reg2_payload = TestnetDexEngine::hook_register_payload(
            9333,
            "EQX_USDT",
            "DenylistGuard",
            &creator,
            HookPhase::BeforeSwap,
            Some("@guard_hook.eqx"),
            14,
        );
        let reg2_sig = creator_seed.sign_domain(DOMAIN_SWAP_HOOK_AUTH_V1, &reg2_payload);
        assert_eq!(
            call_rpc(
                &node,
                &bc,
                json!({
                    "jsonrpc":"2.0",
                    "method":"eqx_registerSwapHook",
                    "params":{
                        "hook_id":"@guard_hook.eqx",
                        "pool_id":"EQX_USDT",
                        "name":"DenylistGuard",
                        "owner": creator,
                        "owner_pubkey": to_hex(&creator_seed.public_key_bytes()),
                        "owner_signature": to_hex(&reg2_sig),
                        "nonce": 14,
                        "phase":"before_swap",
                        "rules":[{"type":"address_denylist","addresses":[creator]}]
                    },
                    "id":35
                })
            )["result"]["ok"],
            true
        );

        let anon_bypass = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_executeSwap",
                "params":{
                    "input_token":"EQX",
                    "amount_in_atomic": (10 * ATOMIC_UNITS_PER_EQX).to_string(),
                    "min_output_atomic": "1",
                    "pool_id":"EQX_USDT",
                    "hook_id":"@guard_hook.eqx",
                    "trader": ""
                },
                "id":5
            }),
        );
        assert!(anon_bypass["error"].is_object());

        {
            let mut st = node.lock().unwrap();
            let fee_cfg = FeeTierConfig::from_tier_bps("BIG18".to_string(), 30, false).unwrap();
            let mut pool = DexPool::new(
                "BIG18_EQX".to_string(),
                "BIG18".to_string(),
                "EQX".to_string(),
                fee_cfg,
                String::new(),
                String::new(),
            )
            .unwrap();
            // 18-decimal token (1e27 atomic) vs tiny EQX reserve -> old u128 mul & fp8 spot truncated to 0.
            let huge_tok: u128 = 1_000_000_000u128 * 1_000_000_000_000_000_000u128;
            let small_eqx: u128 = 100 * ATOMIC_UNITS_PER_EQX;
            pool.add_liquidity(&creator, huge_tok, small_eqx, None).unwrap();
            let quote = pool.compute_quote_with_fee("BIG18", huge_tok / 100, 30).unwrap();
            assert!(quote.amount_out > 0);
            assert!(quote.price_impact_bps >= 90, "extreme reserve ratio must still measure price impact");

            // ProtocolCashbackBps stacking across two hooks must cap at total_fee_atomic.
            let _ = st.dex.register_swap_hook(
                "CB1",
                "EQX_USDT",
                &creator,
                HookPhase::AfterSwap,
                1,
                true,
                vec![HookRule::ProtocolCashbackBps { rebate_bps: 2_500 }],
                1,
                Some("hook_cashback_1"),
            )
            .unwrap();
            let _ = st.dex.register_swap_hook(
                "CB2",
                "EQX_USDT",
                &creator,
                HookPhase::AfterSwap,
                2,
                true,
                vec![HookRule::ProtocolCashbackBps { rebate_bps: 2_500 }],
                1,
                Some("hook_cashback_2"),
            )
            .unwrap();
            // Even max per-hook cashback = 2500 bps * 2; verify cap <= total_fee_atomic (10_000 bps).
            let sim = st
                .dex
                .simulate_swap_with_fee_tier(
                    "EQX_USDT",
                    "EQX",
                    10 * ATOMIC_UNITS_PER_EQX,
                    1,
                    &trader,
                    "standard",
                    None,
                    10,
                    100,
                    0,
                )
                .unwrap();
            let _ = BPS_DENOMINATOR;
            assert!(sim.rebate_atomic <= sim.total_fee_atomic);
        }

        cleanup(&wal);
    }

    #[test]
    fn test_vault_algorithmic_fee_share_bounds_and_impact_boost() {
        use crate::dex_hooks::CommunityLiquidityVault;

        let mut vault = CommunityLiquidityVault::new(
            "EQX".to_string(),
            testnet_addr(),
            None,
        );
        let lp = testnet_addr();
        let tvl = 100_000 * ATOMIC_UNITS_PER_EQX;
        vault.deposit(&lp, tvl, 10).unwrap();

        // Low volume + tiny trade -> exactly MIN_PROTOCOL_SHARE_BPS (100 bps)
        let low_bps = vault.compute_protocol_share_bps(10 * ATOMIC_UNITS_PER_EQX, 10, 1_000);
        assert_eq!(low_bps, MIN_PROTOCOL_SHARE_BPS);
        assert_eq!(low_bps, 100);

        // Large single trade (>=10% of TVL) on zero volume -> 100 + 100 impact boost = 200 bps
        let large_trade_low_vol = vault.compute_protocol_share_bps(tvl / 10, 10, 1_000);
        assert_eq!(large_trade_low_vol, 200);

        // Saturate rolling 24h volume >= post-swap total_lp_assets -> base reaches 400 bps
        let q1 = vault
            .execute_swap("EQX", tvl, ATOMIC_UNITS_PER_EQX, 10, 1_000)
            .unwrap();
        assert!(q1.protocol_share_bps <= MAX_PROTOCOL_SHARE_BPS);
        let q2 = vault
            .execute_swap("EQX", tvl, ATOMIC_UNITS_PER_EQX, 10, 1_000)
            .unwrap();
        assert!(q2.protocol_share_bps <= MAX_PROTOCOL_SHARE_BPS);

        // Max volume + large trade + extreme amount -> strictly clamped at MAX_PROTOCOL_SHARE_BPS (500 bps)
        let max_bps = vault.compute_protocol_share_bps(vault.total_lp_assets, 10, 1_000);
        assert_eq!(max_bps, MAX_PROTOCOL_SHARE_BPS);
        assert_eq!(max_bps, 500);

        let extreme_bps = vault.compute_protocol_share_bps(u128::MAX / 2, 10, 1_000);
        assert_eq!(extreme_bps, MAX_PROTOCOL_SHARE_BPS);
    }

    #[test]
    fn test_vault_rolling_volume_ewma_decay_returns_to_100_bps() {
        use crate::dex_hooks::{CommunityLiquidityVault, VAULT_ROLLING_WINDOW_SECS};

        let mut vault = CommunityLiquidityVault::new(
            "EQX".to_string(),
            testnet_addr(),
            None,
        );
        let lp = testnet_addr();
        let tvl = 100_000 * ATOMIC_UNITS_PER_EQX;
        vault.deposit(&lp, tvl, 10).unwrap();

        // Generate > 100% TVL volume at height=10, timestamp=1_000
        vault
            .execute_swap("EQX", tvl, ATOMIC_UNITS_PER_EQX, 10, 1_000)
            .unwrap();
        vault
            .execute_swap("EQX", tvl / 2, ATOMIC_UNITS_PER_EQX, 10, 1_000)
            .unwrap();
        let peak_bps = vault.compute_protocol_share_bps(0, 10, 1_000);
        assert_eq!(peak_bps, 400);

        // After 12 hours (half window) -> volume decays by 50%, base drops smoothly to ~250 bps
        let half_window_bps =
            vault.compute_protocol_share_bps(0, 10, 1_000 + VAULT_ROLLING_WINDOW_SECS / 2);
        assert!(
            half_window_bps > MIN_PROTOCOL_SHARE_BPS && half_window_bps < peak_bps,
            "expected decayed share between 100 and 400 bps, got {}",
            half_window_bps
        );

        // After full 24h window -> rolling volume decays to 0 and share returns to 100 bps
        let full_decay_ts = 1_000 + VAULT_ROLLING_WINDOW_SECS;
        assert_eq!(vault.effective_rolling_volume(10, full_decay_ts), 0);
        assert_eq!(
            vault.compute_protocol_share_bps(0, 10, full_decay_ts),
            MIN_PROTOCOL_SHARE_BPS
        );

        // Block-height-only decay (timestamp unchanged, height advances >= 8,640 blocks) also resets to 100 bps
        assert_eq!(vault.effective_rolling_volume(10 + 8_640, 1_000), 0);
        assert_eq!(
            vault.compute_protocol_share_bps(0, 10 + 8_640, 1_000),
            MIN_PROTOCOL_SHARE_BPS
        );
    }

    #[test]
    fn test_vault_first_depositor_inflation_attack_defeated() {
        use crate::dex_hooks::CommunityLiquidityVault;

        let mut vault = CommunityLiquidityVault::new(
            "EQX".to_string(),
            testnet_addr(),
            None,
        );
        let attacker = testnet_addr();
        let victim = testnet_addr();

        // 1. Attacker deposits 1 atomic unit as first depositor -> receives VIRTUAL_SHARES_OFFSET shares
        let attacker_shares = vault.deposit(&attacker, 1, 1).unwrap();
        assert_eq!(attacker_shares, 1_000_000);

        // 2. Attacker donates 100,000 EQX to inflate share price
        let donation = 100_000 * ATOMIC_UNITS_PER_EQX;
        vault.donate_assets(donation).unwrap();

        // 3. Tiny dust deposit that would round to 0 shares is rejected cleanly (never steals victim funds)
        let dust_err = vault.deposit(&victim, 1, 2);
        assert!(dust_err.is_err());

        // 4. Victim deposits 50,000 EQX -> still receives fair non-zero shares
        let victim_deposit = 50_000 * ATOMIC_UNITS_PER_EQX;
        let victim_shares = vault.deposit(&victim, victim_deposit, 2).unwrap();
        assert!(victim_shares > 0);

        // 5. After 20-block cooldown, victim redeems >= 99.9% of deposit; attacker loses heavily on donation
        let victim_out = vault.redeem(&victim, victim_shares, 22).unwrap();
        assert!(
            victim_out >= victim_deposit - (victim_deposit / 1_000),
            "victim lost value to inflation attack: deposited {} got {}",
            victim_deposit,
            victim_out
        );

        let attacker_out = vault.redeem(&attacker, attacker_shares, 22).unwrap();
        let attacker_spent = 1 + donation;
        assert!(
            attacker_out < attacker_spent / 2 + ATOMIC_UNITS_PER_EQX,
            "attacker profited or escaped unscathed: spent {} got {}",
            attacker_spent,
            attacker_out
        );
    }

    #[test]
    fn test_vault_cooldown_guarded_cap_and_solvency_auto_pause() {
        use crate::dex_hooks::CommunityLiquidityVault;

        let cap = 1_000 * ATOMIC_UNITS_PER_EQX;
        let mut vault = CommunityLiquidityVault::new(
            "EQX".to_string(),
            testnet_addr(),
            Some(cap),
        );
        let lp = testnet_addr();

        // Guarded Launch Cap: deposit exceeding cap is blocked
        let over_cap = vault.deposit(&lp, cap + 1, 100);
        assert!(over_cap.is_err());

        // Deposit within cap succeeds
        let shares = vault.deposit(&lp, 500 * ATOMIC_UNITS_PER_EQX, 100).unwrap();

        // Second deposit pushing total over cap is blocked
        let second_over_cap = vault.deposit(&lp, 500 * ATOMIC_UNITS_PER_EQX + 1, 101);
        assert!(second_over_cap.is_err());

        // 20-block JIT/Flash-Deposit Cooldown enforcement
        assert!(vault.redeem(&lp, shares, 100).is_err());
        assert!(vault.redeem(&lp, shares, 119).is_err());
        let redeemed = vault.redeem(&lp, shares / 2, 120).unwrap();
        assert!(redeemed > 0);

        // Solvency Invariant: total_lp_assets + protocol_fee_accrued > actual_vault_balance -> auto-PAUSE
        let insolvent_ok = vault.sync_actual_vault_balance(vault.total_lp_assets - 1);
        assert!(!insolvent_ok);
        assert!(vault.paused);
        assert!(vault.deposit(&lp, 10 * ATOMIC_UNITS_PER_EQX, 121).is_err());
        assert!(vault.redeem(&lp, shares / 2, 125).is_err());
        assert!(vault
            .quote_swap("EQX", 10 * ATOMIC_UNITS_PER_EQX, ATOMIC_UNITS_PER_EQX, 125, 1_000)
            .is_err());
    }

    #[test]
    fn test_vault_zero_admin_drain_auto_compounding_and_lp_favoring_dust_rounding() {
        use crate::dex_hooks::CommunityLiquidityVault;

        let treasury = testnet_addr();
        let attacker = testnet_addr();
        let lp = testnet_addr();
        let mut vault = CommunityLiquidityVault::new(
            "EQX".to_string(),
            treasury.clone(),
            None,
        );

        vault.deposit(&lp, 100_000 * ATOMIC_UNITS_PER_EQX, 1).unwrap();
        let nav_before = vault.nav_fp8();
        let shares_before = vault.total_shares;

        // Execute swap -> lp_cut auto-compounds into total_lp_assets while total_shares stays unchanged
        let quote = vault
            .execute_swap("EQX", 1_000 * ATOMIC_UNITS_PER_EQX, ATOMIC_UNITS_PER_EQX, 2, 500)
            .unwrap();
        assert!(quote.lp_cut > 0);
        assert!(quote.protocol_cut > 0);
        assert_eq!(vault.total_shares, shares_before);
        assert!(vault.nav_fp8() > nav_before);

        let lp_assets_before_claim = vault.total_lp_assets;
        let accrued_before_claim = vault.protocol_fee_accrued;

        // Non-treasury cannot claim
        assert!(vault.claim_protocol_fees(&attacker, None).is_err());
        // Treasury cannot claim more than protocol_fee_accrued (cannot touch LP funds)
        assert!(vault
            .claim_protocol_fees(&treasury, Some(accrued_before_claim + 1))
            .is_err());
        assert_eq!(vault.total_lp_assets, lp_assets_before_claim);

        // Valid treasury claim leaves total_lp_assets 100% untouched
        let claimed = vault.claim_protocol_fees(&treasury, None).unwrap();
        assert_eq!(claimed, accrued_before_claim);
        assert_eq!(vault.protocol_fee_accrued, 0);
        assert_eq!(vault.total_lp_assets, lp_assets_before_claim);
        assert!(vault.check_solvency());

        // LP-favoring dust rounding: protocol_cut is floored and all dust goes to lp_cut
        let (p1, l1) = CommunityLiquidityVault::split_fee_lp_favoring(1, 500).unwrap();
        assert_eq!(p1, 0);
        assert_eq!(l1, 1);

        let (p2, l2) = CommunityLiquidityVault::split_fee_lp_favoring(199, 100).unwrap();
        assert_eq!(p2, 1); // floor(199 * 100 / 10_000) = 1
        assert_eq!(l2, 198); // 199 - 1 = 198
        assert_eq!(p2 + l2, 199);

        let (p3, l3) = CommunityLiquidityVault::split_fee_lp_favoring(10_007, 333).unwrap();
        assert_eq!(p3, 333); // floor(10007 * 333 / 10_000) = 333
        assert_eq!(l3, 10_007 - 333);
        assert_eq!(p3 + l3, 10_007);
    }

    #[test]
    fn test_vault_stats_and_quote_vault_swap_rpcs() {
        let (node, bc, wal) = test_node("vault_rpcs");

        let stats = call_rpc(
            &node,
            &bc,
            json!({"jsonrpc":"2.0","method":"eqx_getVaultStats","params":{},"id":101}),
        );
        assert_eq!(stats["result"]["chain_id"], 9333);
        assert_eq!(stats["result"]["asset_symbol"], "EQX");
        assert_eq!(
            stats["result"]["tvl_atomic"],
            (100_000 * ATOMIC_UNITS_PER_EQX).to_string()
        );
        assert!(stats["result"]["total_shares_atomic"]
            .as_str()
            .unwrap()
            .parse::<u128>()
            .unwrap()
            > 0);
        assert!(stats["result"]["nav_fp8"]
            .as_str()
            .unwrap()
            .parse::<u128>()
            .unwrap()
            > 0);
        let p_bps = stats["result"]["protocol_share_bps"].as_u64().unwrap();
        let l_bps = stats["result"]["lp_share_bps"].as_u64().unwrap();
        assert!((100..=500).contains(&p_bps));
        assert_eq!(p_bps + l_bps, 10_000);
        assert_eq!(stats["result"]["paused"], false);
        assert_eq!(
            stats["result"]["guarded_cap_atomic"],
            (10_000_000 * ATOMIC_UNITS_PER_EQX).to_string()
        );
        assert_eq!(stats["result"]["admin_control"], "immutable_algorithmic");

        // Read-only quote for EQX input
        let quote_eqx = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_quoteVaultSwap",
                "params":{
                    "input_asset":"EQX",
                    "amount_in_atomic": (1_000 * ATOMIC_UNITS_PER_EQX).to_string()
                },
                "id":102
            }),
        );
        assert_eq!(quote_eqx["result"]["input_asset"], "EQX");
        assert_eq!(quote_eqx["result"]["output_asset"], "USDT");
        assert!(quote_eqx["result"]["net_amount_out"]
            .as_str()
            .unwrap()
            .parse::<u128>()
            .unwrap()
            > 0);
        assert!(quote_eqx["result"]["total_swap_fee"]
            .as_str()
            .unwrap()
            .parse::<u128>()
            .unwrap()
            > 0);
        assert!(quote_eqx["result"]["price_impact_bps"].as_u64().unwrap() > 0);
        let q_bps = quote_eqx["result"]["protocol_share_bps"].as_u64().unwrap();
        assert!((100..=500).contains(&q_bps));

        // Read-only quote for USDT input
        let quote_usdt = call_rpc(
            &node,
            &bc,
            json!({
                "jsonrpc":"2.0",
                "method":"eqx_quoteVaultSwap",
                "params":{
                    "input_asset":"USDT",
                    "amount_in_atomic": (500 * ATOMIC_UNITS_PER_EQX).to_string()
                },
                "id":103
            }),
        );
        assert_eq!(quote_usdt["result"]["input_asset"], "USDT");
        assert_eq!(quote_usdt["result"]["output_asset"], "EQX");
        assert!(quote_usdt["result"]["net_amount_out"]
            .as_str()
            .unwrap()
            .parse::<u128>()
            .unwrap()
            > 0);

        // Read-only quote must NOT mutate rolling_24h_volume or TVL
        let stats_after = call_rpc(
            &node,
            &bc,
            json!({"jsonrpc":"2.0","method":"eqx_getVaultStats","params":{},"id":104}),
        );
        assert_eq!(
            stats_after["result"]["rolling_24h_volume_atomic"],
            stats["result"]["rolling_24h_volume_atomic"]
        );
        assert_eq!(
            stats_after["result"]["tvl_atomic"],
            stats["result"]["tvl_atomic"]
        );

        // Execute vault swap through TestnetDexEngine and confirm stats reflect updated TVL & volume
        {
            let mut st = node.lock().unwrap();
            let executed = st
                .dex
                .execute_vault_swap("EQX", 2_000 * ATOMIC_UNITS_PER_EQX, 10, 5_000)
                .unwrap();
            assert!(executed.lp_cut > 0);
            assert!(st.dex.community_vault.rolling_24h_volume > 0);
        }

        cleanup(&wal);
    }
}
