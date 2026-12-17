# Equinox Core & Super Wallet — Security Audit Report

**Target Commit:** `d8462f53a6f488c7591c658093a0276ef02d6bb3` + follow-up remediation patches  
**Updated:** 2026-12-17  
**Scope:** Commit-focused review of all 45 modified/added files across the Equinox L1 Rust node (`src/`, `crates/`), Super Wallet Rust crates (`Equinox-Super-Wallet/crates/`), Desktop Tauri app (`Equinox-Super-Wallet/apps/desktop/`), and Flutter mobile wallet (`Equinox-Super-Wallet/apps/mobile_flutter/`), plus remediation of the 5 residual items identified in the initial audit.  
**Verification Context:**  
- **Rust (`equinox-core` workspace):** `cargo test --workspace` — **106 passed, 0 failed** (post-remediation).  
- **Rust (`equinox_node` crate):** `cargo test --manifest-path crates\equinox_node\Cargo.toml` — **37 passed, 0 failed** (post-remediation).  
- **Flutter (`mobile_flutter`):** User-confirmed `+80 tests, 0 analyze issues` passed prior to report generation (no Dart files modified in follow-up).

---

## Executive Summary

Commit `d8462f53` and the follow-up remediation patches resolve **all 20 identified security, cryptographic, financial-accounting, DoS, and cross-chain safety issues** spanning L1 consensus, post-quantum `SessionSpend` authorization, EVM native token bridge precompiles, HTTP x402 micropayments, DeFi/Launchpad math and signed hook management, P2P/RPC anti-DoS defenses, Tauri IPC & key-vault controls, desktop/mobile wallet XSS/TLS/auth flows, and Single-Coin Locked Receive QR enforcement.

All **5 previously unresolved / residual items** have now been **resolved and covered by regression tests**:
1. `src/token_registry.rs`: `auth_nonce_order` is now persisted (`#[serde(default)]`) and deterministically rebuilt on `load_from_disk` so `used_auth_nonces` never grows unboundedly after restart.
2. `src/rpc/rpc_server.rs`: Legacy RPC server now isolates `x402_session_tracker` from `session_tracker` and inserts into `x402_spent_nonces` only after `record_spend_by_id` succeeds.
3. `crates/equinox_node/src/runtime.rs` & `rpc_http.rs`: `x402_session_tracker` and `x402_spent_nonces` are persisted atomically to `.x402_sessions` / `.x402_nonces` with a bounded FIFO eviction cache (`BoundedX402NonceCache`, `MAX_X402_SPENT_NONCES = 100_000`).
4. `crates/equinox_node/src/dex_hooks.rs` & `rpc_defi.rs`: Hook registration (`eqx_registerSwapHook`), toggle (`eqx_setSwapHookEnabled`), and removal (`eqx_removeSwapHook`) now require and verify canonical Ed25519 owner signatures (`DOMAIN_SWAP_HOOK_AUTH_V1`), address ownership (`hash160(owner_pubkey) == owner_h160`), and anti-replay nonces.
5. `Equinox-Super-Wallet/apps/desktop/src/index.html`: Removed local `S.*` balance/height mutations in `addDeFiLiquidity`, `removeDeFiLiquidity`, `harvestDeFiYield`, `stakeMoreEqx`, `claimO1Dividend`, `mineBlockAction`, and `toggleBgMiner`, enforcing live RPC queries or `"Testnet/RPC required"` guards.

---

## Findings Overview

| ID | Title | Severity | Status | Primary Components |
|---|---|---|---|---|
| **EQX-01** | EVM Precompile Address Ownership Bypass & Transfer Replay | **CRITICAL** | Fixed (see EQX-10 for nonce persistence) | `src/evm_precompile.rs` |
| **EQX-02** | `SessionSpend` ML-DSA-44 Key Substitution & Multi-Grant Cap Bypass | **CRITICAL** | Fixed | `src/primitives/transaction.rs`, `src/consensus/validator.rs`, `crates/equinox_node/src/tx.rs` |
| **EQX-03** | Non-Monotonic `eval_height` Daily Spend Cap Reset | **CRITICAL** | Fixed | `src/crypto/pq_shield.rs`, `crates/equinox_crypto/src/session.rs` |
| **EQX-04** | Desktop Fabricated Deposits/Withdrawals, Offline Receipts & TOTP 2FA Auto-Bypass | **CRITICAL** | Fixed (Resolved) | `apps/desktop/src/js/{gateway,adapters,eqx-corporate-qr}.js`, `index.html` |
| **EQX-05** | x402 Empty Nonce Replay Bypass & On-Chain/Off-Chain Session Isolation | **HIGH** | Fixed (Resolved) | `src/rpc/rpc_server.rs`, `crates/equinox_node/src/{rpc_http,runtime}.rs` |
| **EQX-06** | DeFi Vesting Timestamp Spoofing, `decimals` Truncation, Fee Undercutting & Hook Exploits | **HIGH** | Fixed (Resolved) | `crates/equinox_node/src/{rpc_defi,dex_hooks,launchpad}.rs` |
| **EQX-07** | Tauri IPC Clock Spoofing, Empty-Session Lock, Foreign Deposit Credit & Recovery Brute-Force | **HIGH** | Fixed | `apps/desktop/src-tauri/src/lib.rs`, `crates/key-vault/src/lib.rs` |
| **EQX-08** | Duplicate Finalized Deposit Credit, Price-Improvement Lock Leak & Arithmetic Overflows | **HIGH** | Fixed | `Equinox-Super-Wallet/crates/{payment-ledger,production-exchange-core,signing-dex-mpc,hyperscale-engine,runtime-governance}` |
| **EQX-09** | ERC-4337 Paymaster Field Overwrite, Pre-Resolution Biometrics & Deep-Link Network Switch | **HIGH** | Fixed | `apps/mobile_flutter/lib/{eqx_erc4337_service,eqx_easy_pay_sheet,services/equinox_intent_service}.dart` |
| **EQX-10** | Token Registry Global Nonce Wipe & Post-Restart Unbounded Growth | **HIGH** | Fixed (Resolved) | `src/token_registry.rs` |
| **EQX-11** | Witness Malleability in Transaction ID (`txid`) Computation | **MEDIUM** | Fixed | `src/primitives/transaction.rs`, `crates/equinox_node/src/tx.rs` |
| **EQX-12** | P2P Pre-Handshake Processing, Slot Leaks, Slowloris & Broadcaster OOM | **MEDIUM** | Fixed | `src/main.rs`, `src/network/peer_manager.rs`, `crates/equinox_node/src/{p2p_tcp,runtime}.rs` |
| **EQX-13** | JSON-RPC Batch Rate-Limit Amplification & Unbounded HTTP Client Threads | **MEDIUM** | Fixed | `crates/equinox_rpc/src/router.rs`, `crates/equinox_node/src/rpc_http.rs` |
| **EQX-14** | Mempool Pre-Check Signature CPU DoS & Lack of Fee-Rate Eviction | **MEDIUM** | Fixed | `crates/equinox_node/src/mempool.rs` |
| **EQX-15** | RPC Endpoint TLS Downgrade & `@` Userinfo URL Injection | **MEDIUM** | Fixed (minor edge case) | `crates/signing-dex-mpc/src/lib.rs`, `apps/mobile_flutter/lib/services/network_controller.dart` |
| **EQX-16** | Google OAuth Callback CSRF State Ordering & Reflected HTML XSS | **MEDIUM** | Fixed | `apps/mobile_flutter/lib/services/google_oauth_client_io.dart` |
| **EQX-17** | Desktop Wallet DOM XSS in AI Chat, NFT Gallery, DEX Hooks & Ledgers | **MEDIUM** | Fixed | `apps/desktop/src/{index.html,js/dex-swap.js,js/eqx-corporate-qr.js}` |
| **EQX-18** | Mobile RPC Duplicate UTXOs, Inflated Locked Balance & Seed Zeroization | **MEDIUM** | Fixed (Dart VM caveat) | `apps/mobile_flutter/lib/services/equinox_rpc_service.dart` |
| **EQX-19** | Cross-Network / Cross-Asset Receive Mistake & Unguarded Inline Copy | **MEDIUM** | Fixed | `apps/mobile_flutter/lib/{eqx_clean_merchant_tab,eqx_clean_wallet_tab,eqx_multichain_sheet}.dart` |
| **EQX-20** | WAL Recovery, Faucet Persistence, Supply Cap, Truncation Clamping & Auto-Sealer Gating | **LOW / INFO** | Fixed | `crates/equinox_storage/src/engine.rs`, `crates/equinox_node/src/{runtime,rpc_http,miner,main}.rs`, `src/token_rpc.rs` |

---

## Detailed Findings

### EQX-01 — EVM Precompile Address Ownership Bypass & Transfer Replay
- **Severity:** **CRITICAL**
- **Status:** Fixed
- **Files & Lines:**
  - `src/evm_precompile.rs#L93-L115`
  - `src/evm_precompile.rs#L225-L240` (regression test)
- **Exploit Scenario:**
  1. Previously, `native_token_precompile` gated `verify_address_ownership(from, &pubkey_bytes)` inside `if crate::wallet::address::is_valid_address(from)`. An attacker could supply a non-standard `from` string paired with any arbitrary Ed25519 keypair they controlled, bypassing ownership verification and transferring tokens from a non-standard/bridge address key.
  2. Furthermore, the precompile never checked or recorded `used_auth_nonces`, allowing an attacker to replay any valid signed bridge transfer calldata repeatedly to drain the sender's native token balance.
- **Implemented Fix:**
  - Removed the `is_valid_address(from)` conditional guard; `verify_address_ownership(from, &pubkey_bytes)` is now executed unconditionally (`src/evm_precompile.rs#L93-L99`).
  - Inside `with_registry(...)`, added `reg.is_auth_nonce_used(from, nonce)` check prior to `reg.transfer(...)` and `reg.record_auth_nonce(from, nonce)` on success (`src/evm_precompile.rs#L105-L114`).
- **Unresolved:** None in `evm_precompile.rs` (see **EQX-10** regarding `NativeTokenRegistry` nonce eviction after disk reload).

---

### EQX-02 — `SessionSpend` ML-DSA-44 Key Substitution & Multi-Grant Cap Bypass
- **Severity:** **CRITICAL**
- **Status:** Fixed
- **Files & Lines:**
  - `src/primitives/transaction.rs#L537-L545`, `src/primitives/transaction.rs#L604-L608`, `src/primitives/transaction.rs#L685-L699`
  - `src/consensus/validator.rs#L496-L525`, `src/consensus/validator.rs#L1154-L1184` (regression test)
  - `crates/equinox_node/src/tx.rs#L449-L456`, `crates/equinox_node/src/tx.rs#L685-L690`, `crates/equinox_node/src/tx.rs#L950-L964`
  - `crates/equinox_node/src/rpc_http.rs#L2029-L2067` (regression test)
- **Exploit Scenario:**
  1. **PQ Key Substitution:** Both `HybridTransactionV3::sign_session` and `SignedTransaction::sign_session_v3_transfer` previously had the agent's Ed25519 key sign the raw `msg` / `sighash` without committing to `mldsa44_pubkey`. An attacker intercepting a `SessionSpend` transaction could strip the legitimate ML-DSA-44 public key and signature and substitute their own rogue `mldsa44_pubkey` and valid `mldsa44_signature` over the same `msg`/`sighash`, bypassing post-quantum key continuity without invalidating `agent_signature`.
  2. **Multi-Grant Accounting Bypass:** `ConsensusValidator::apply_v3_hybrid_transaction` (`src/consensus/validator.rs`) captured only the first `SessionKeyGrant` into `active_grant` (`if active_grant.is_none()`) while summing `session_in_sum` across all `SessionSpend` inputs, allowing multiple distinct grants to be mixed in one transaction while only charging one grant's spend tracker.
- **Implemented Fix:**
  - Added `HybridTransactionV3::session_spend_binding_payload(msg, mldsa44_pubkey)` (`EQX_V3_SESSION_PQ_BIND_V1`) and `SignedTransaction::session_spend_signing_digest(sighash, mldsa44_pubkey)` (`EQX_SESSION_SPEND_PQ_BIND_V1`) so both the Ed25519 `agent_signature` and ML-DSA-44 signature commit to `mldsa44_pubkey`.
  - Updated `ConsensusValidator::apply_v3_hybrid_transaction` (`src/consensus/validator.rs#L512-L525`) to reject any transaction containing inputs with more than one distinct `grant.session_id()`.
- **Unresolved:** None for L1 `SessionSpend`.

---

### EQX-03 — Non-Monotonic `eval_height` Daily Spend Cap Reset in `SessionSpendTracker`
- **Severity:** **CRITICAL**
- **Status:** Fixed
- **Files & Lines:**
  - `src/crypto/pq_shield.rs#L420-L422`
  - `crates/equinox_crypto/src/session.rs#L210-L216`, `crates/equinox_crypto/src/session.rs#L316-L319`, `crates/equinox_crypto/src/session.rs#L344-L347`, `crates/equinox_crypto/src/session.rs#L370-L376`, `crates/equinox_crypto/src/session.rs#L403-L452`
  - `crates/equinox_node/src/runtime.rs#L502-L508`, `crates/equinox_node/src/runtime.rs#L1046-L1048`
- **Exploit Scenario:**
  - Previously, `SessionSpendTracker` reset `spent_today = 0` whenever `rec.current_day_index != day_idx` and `effective_spent_today` returned `0` whenever `day_idx != self.current_day_index`. If `eval_height` regressed to an earlier day index (e.g., via reorg, RPC query, or out-of-order evaluation), `spent_today` was wiped to `0` and `current_day_index` moved backward, allowing an agent to repeatedly reset and exceed `max_spend_per_day`. Additionally, `equinox_node` lacked disk persistence for `session_tracker`, losing spent caps on restart.
- **Implemented Fix:**
  - Explicitly rejects `day_idx < rec.current_day_index` with a non-monotonic `eval_height` error (`src/crypto/pq_shield.rs#L420-L422`, `crates/equinox_crypto/src/session.rs#L370-L376`).
  - Only rolls over `spent_today = 0` when `day_idx > rec.current_day_index`, and returns `self.spent_today` when `day_idx <= self.current_day_index` (`session.rs#L212`).
  - Added binary snapshot serialization (`encode_bytes` / `decode_bytes` with `EQXSESS1` header and checked length) and persisted `session_tracker` atomically to `.sessions` in `NodeState::commit_mined_block` (`runtime.rs#L1046-L1048`).
- **Unresolved:** None. (Follow-up fix in `crates/equinox_node/src/runtime.rs#L597-L600` also persists `x402_session_tracker` across restarts.)

---

### EQX-04 — Desktop Fabricated Deposits/Withdrawals, Offline Receipts & TOTP 2FA Auto-Bypass
- **Severity:** **CRITICAL**
- **Status:** Fixed (Resolved)
- **Files & Lines:**
  - `Equinox-Super-Wallet/apps/desktop/src/js/gateway.js#L60-L73`
  - `Equinox-Super-Wallet/apps/desktop/src/js/adapters.js#L9-L21`
  - `Equinox-Super-Wallet/apps/desktop/src/js/eqx-corporate-qr.js#L543-L547`, `Equinox-Super-Wallet/apps/desktop/src/js/eqx-corporate-qr.js#L650-L698`
  - `Equinox-Super-Wallet/apps/desktop/src/index.html#L1459-L1466`, `Equinox-Super-Wallet/apps/desktop/src/index.html#L1967-L2029`
- **Exploit Scenario:**
  1. `gateway.js` contained a standalone fallback (`if (!verified && cleanTx.length >= 64)`) that marked any 64-character string as `verified = true` via local SHA-256d hashing, allowing forged merchant invoice settlement without on-chain confirmation.
  2. `adapters.js` (`detectOrIndexPayment`) fabricated synthetic `TxHash` and `Confirmations` offline and cached them as `Valid: true`.
  3. `eqx-corporate-qr.js` replaced the user's 2FA TOTP input with a read-only `"AUTO-SIGNED (HD VAULT)"` string, bypassing 2FA entirely, and generated fake `Math.random()` transaction hashes while deducting local balances.
  4. `index.html` (`processSingleClickDeposit` and legacy simulated handlers `addDeFiLiquidity`, `removeDeFiLiquidity`, `harvestDeFiYield`, `stakeMoreEqx`, `claimO1Dividend`, `mineBlockAction`, `toggleBgMiner`) fabricated deposits/rewards/mined blocks and mutated local `S.*` balances without an on-chain transaction.
- **Implemented Fix:**
  - Removed the offline `cleanTx.length >= 64` verification bypass in `gateway.js`.
  - Disabled synthetic receipt generation in `adapters.js` (now returns `Valid: false`, `Confirmations: 0` requiring live RPC confirmation).
  - Removed `"AUTO-SIGNED (HD VAULT)"` auto-bypass in `eqx-corporate-qr.js`, enforced `/^\d{6,8}$/` TOTP input, and blocked `Math.random()` txid fabrication/balance deduction unless a real `preValidated && txHash` is returned (directing users to Tauri IPC Vault).
  - Replaced fake deposit balance crediting in `index.html` with a passive live-RPC monitoring status message, and removed all local `S.eqx`/`S.staked`/`S.div`/`S.height`/`S.minted` mutations in `addDeFiLiquidity`, `removeDeFiLiquidity`, `harvestDeFiYield`, `stakeMoreEqx`, `claimO1Dividend`, `mineBlockAction`, and `toggleBgMiner` (`index.html#L1967-L2029`), replacing them with live `eqx_getChainInfo` queries and `"Testnet/RPC required"` guards.
- **Unresolved:** None. (Note: `eqx-corporate-qr.js#L698` only updates local display state if a real `txHash` is returned, while `eqx_swiftPreValidate` never returns `txid`/`tx_hash` and directs signing to Tauri IPC Vault.)

---

### EQX-05 — x402 Empty Nonce Replay Bypass & On-Chain/Off-Chain Session Isolation
- **Severity:** **HIGH**
- **Status:** Fixed (Resolved)
- **Files & Lines:**
  - `src/rpc/rpc_server.rs#L125-L127`, `src/rpc/rpc_server.rs#L213-L215`, `src/rpc/rpc_server.rs#L1397`, `src/rpc/rpc_server.rs#L1467-L1495`, `src/rpc/rpc_server.rs#L2015-L2085`
  - `crates/equinox_node/src/rpc_http.rs#L261-L295`, `crates/equinox_node/src/rpc_http.rs#L428-L436`, `crates/equinox_node/src/rpc_http.rs#L527`, `crates/equinox_node/src/rpc_http.rs#L599-L645`
  - `crates/equinox_node/src/runtime.rs#L136-L242`, `crates/equinox_node/src/runtime.rs#L267-L270`, `crates/equinox_node/src/runtime.rs#L597-L600`, `crates/equinox_node/src/runtime.rs#L1200-L1212`
- **Exploit Scenario:**
  1. `eqx_verifyX402Payment` previously allowed an empty `nonce`, skipping `x402_spent_nonces` tracking and enabling unlimited replay of a signed x402 payment payload.
  2. `equinox_node` and `src/rpc/rpc_server.rs` shared a single `session_tracker` between L1 consensus `SessionSpend` transactions and off-chain HTTP x402 micropayments; additionally `rpc_server.rs` inserted into `x402_spent_nonces` before `record_spend_by_id`, burning nonces on failed spends, and `equinox_node` kept `x402_session_tracker` / `x402_spent_nonces` ephemeral and unbounded in memory.
- **Implemented Fix:**
  - Both `src/rpc/rpc_server.rs` and `crates/equinox_node/src/rpc_http.rs` require non-empty `nonce` values and isolate off-chain x402 state in `x402_session_tracker`.
  - `src/rpc/rpc_server.rs#L1478-L1495` now checks `x402_spent_nonces.contains(&nkey)` before `record_spend_by_id`, and inserts `nkey` only inside the `Ok((rem_day, rem_total))` branch.
  - `crates/equinox_node/src/runtime.rs#L136-L242` introduced `BoundedX402NonceCache` (`MAX_X402_SPENT_NONCES = 100_000`) with FIFO eviction, binary `.x402_sessions` / `.x402_nonces` flat-file encoding, and atomic write-temp+fsync+rename persistence (`persist_x402_state` at `#L1200-L1212`), called from `rpc_http.rs` on grant creation and x402 settlement and reloaded on `NodeState::bootstrap`.
- **Unresolved:** None.

---

### EQX-06 — DeFi Vesting Timestamp Spoofing, `decimals` Truncation, Fee Undercutting & Hook Exploits
- **Severity:** **HIGH**
- **Status:** Fixed (Resolved)
- **Files & Lines:**
  - `crates/equinox_node/src/rpc_defi.rs#L501-L588`, `rpc_defi.rs#L623-L709`, `rpc_defi.rs#L885-L889`, `rpc_defi.rs#L1065-L1070`, `rpc_defi.rs#L1550-L2175`
  - `crates/equinox_node/src/dex_hooks.rs#L632-L722`, `dex_hooks.rs#L763-L766`, `dex_hooks.rs#L888-L953`, `dex_hooks.rs#L1168-L1314`, `dex_hooks.rs#L1403-L1468`, `dex_hooks.rs#L1566-L1570`, `dex_hooks.rs#L1663-L1672`
  - `crates/equinox_node/src/launchpad.rs#L525-L538`, `launchpad.rs#L738-L743`
- **Exploit Scenario:**
  1. **Vesting Bypass:** `eqx_claimLaunchTokens` accepted an arbitrary `current_timestamp` RPC parameter, allowing callers to bypass the 30-day vesting lock.
  2. **Decimals Truncation:** `eqx_createLaunch` cast `decimals` (`u64`) directly `as u8` (e.g., `256` wrapped to `0`).
  3. **Fee Undercutting:** `eqx_executeSwap` allowed callers to pass `fee_tier_bps` lower than `pool.fee_config.base_fee_bps`.
  4. **Hook Hijacking, Unauthenticated Hook Control & Bypass:** `register_swap_hook` overwrote existing hooks sharing a custom `hook_id`; `eqx_registerSwapHook`, `eqx_setSwapHookEnabled`, and `eqx_removeSwapHook` lacked owner Ed25519 signature verification; `AddressDenylist` and `CooldownBlocks` were skipped on empty `trader`; stacked `ProtocolCashbackBps` hooks could exceed 100% of fees.
  5. **Extreme-Ratio Precision / Overflow & Zombie Pool:** 18-decimal reserves overflowed `u128` products or truncated `spot_price_fp8` to `0`; failed `add_liquidity` during launchpad finalization left a zombie empty pool.
- **Implemented Fix:**
  - Enforced trusted node `now_ts` in `eqx_claimLaunchTokens`, rejected `decimals > 18`, rejected `override_bps < base_fee_bps`, rejected duplicate `hook_id`, required non-empty `trader` for denylist/cooldown hooks, capped cumulative `total_rebate_atomic` at `quote.total_fee_atomic`, implemented 256-bit `mul_div_u256`/`ratio_bps_u256`, and rolled back failed launchpad pools.
  - Added canonical Ed25519 owner signature verification (`DOMAIN_SWAP_HOOK_AUTH_V1`), `hash160(owner_pubkey) == expected_owner_h160` ownership enforcement, and bounded anti-replay nonces (`MAX_HOOK_AUTH_NONCES = 100_000`) across `register_swap_hook_authorized`, `set_hook_enabled`, and `remove_hook` (`dex_hooks.rs#L1168-L1314`, `#L1403-L1468`; `rpc_defi.rs#L501-L709`).
- **Unresolved:** None.

---

### EQX-07 — Tauri IPC Clock Spoofing, Empty-Session Lock, Foreign Deposit Credit & Recovery Brute-Force
- **Severity:** **HIGH**
- **Status:** Fixed
- **Files & Lines:**
  - `Equinox-Super-Wallet/apps/desktop/src-tauri/src/lib.rs#L46-L54`, `src-tauri/src/lib.rs#L338`, `src-tauri/src/lib.rs#L361-L374`, `src-tauri/src/lib.rs#L386`, `src-tauri/src/lib.rs#L447`, `src-tauri/src/lib.rs#L496`, `src-tauri/src/lib.rs#L566`, `src-tauri/src/lib.rs#L592-L663`, `src-tauri/src/lib.rs#L678`, `src-tauri/src/lib.rs#L1274-L1328` (regression test)
  - `Equinox-Super-Wallet/crates/key-vault/src/lib.rs#L732-L751`, `crates/key-vault/src/lib.rs#L985-L990` (regression test)
- **Exploit Scenario:**
  1. IPC handlers accepted caller-supplied `req.current_unix` in production builds, allowing a compromised frontend/WebView to freeze or rewind time to defeat session expiration or lockouts.
  2. `lock_vault_session` only verified session ownership if `!session_id.is_empty()`, allowing an attacker without the active `session_id` to pass `""` and forcibly lock the vault.
  3. `verify_onchain_deposit_receipt` accepted any caller-supplied `expected_recipient` / `expected_deposit_address` / `expected_recipient_owner` without verifying ownership against `ticket.addresses`, allowing deposits to unrelated third-party addresses to be credited to the user's ledger.
  4. `ProductionVaultSessionManager::unlock_with_recovery_code` bypassed `locked_until_unix` / `backoff_until_unix` checks and did not call `self.record_failure(current_unix)` on bad passwords, enabling unlimited brute-forcing of the vault password/recovery codes.
- **Implemented Fix:**
  - Added `resolve_trusted_unix` (`#[cfg(not(test))]` always uses `current_unix_secs()`, ignoring `req_unix`).
  - Required non-empty matching `session_id` and active session state in `lock_vault_session`.
  - Validated deposit recipient addresses against `ticket.addresses.eth_erc20`, `btc_native_segwit`, and `sol_mainnet` (`lib.rs#L592-L651`).
  - Enforced lockout, exponential backoff, and `record_failure` on decryption error in `unlock_with_recovery_code` (`key-vault/src/lib.rs#L732-L745`).
- **Unresolved:** None.

---

### EQX-08 — Duplicate Finalized Deposit Credit, Price-Improvement Lock Leak & Arithmetic Overflows
- **Severity:** **HIGH**
- **Status:** Fixed
- **Files & Lines:**
  - `Equinox-Super-Wallet/crates/payment-ledger/src/lib.rs#L309-L311`, `payment-ledger/src/lib.rs#L367-L370`, `payment-ledger/src/lib.rs#L709-L728`
  - `Equinox-Super-Wallet/crates/production-exchange-core/src/lib.rs#L237-L243`, `production-exchange-core/src/lib.rs#L291-L310`
  - `Equinox-Super-Wallet/crates/signing-dex-mpc/src/lib.rs#L625-L699`, `signing-dex-mpc/src/lib.rs#L809-L961`
  - `Equinox-Super-Wallet/crates/hyperscale-engine/src/lib.rs#L53-L70`
  - `Equinox-Super-Wallet/crates/runtime-governance/src/lib.rs#L463-L497`
- **Exploit Scenario:**
  1. `SqliteAcidPaymentLedger` could insert duplicate `'CREDIT'` ledger entries for the same `event_id` on repeated finalization calls; `log.log_index_hex` was truncated via `as u32`; confirmation calculation used unchecked subtraction/addition.
  2. `SovereignExchangeAndIndexer` locked `required_usdt_atomic` at the buyer's limit price, but on a price-improved fill only subtracted `trade_usdt` from `locked_in_orders`, permanently stranding the difference in locked funds; small orders could also round `required_usdt_atomic` to `0`.
  3. `OnChainDexRouter`, `AtomicOrderBook`, `HyperscaleShardEngine`, and `ProtocolGovernanceEngine` used unchecked `*`/`+`/`-`, `saturating_*` on AMM `k` invariants, or `u128 as i128` casts, risking silent overflow/wraparound or invariant bypasses under extreme values.
- **Implemented Fix:**
  - Added `SELECT COUNT(*) ... WHERE event_id = ?1 AND direction = 'CREDIT'` idempotency guard and `u32::try_from` / `saturating_*` in `payment-ledger`.
  - Refunded `unlock.saturating_sub(trade_usdt)` to `available` and rejected `required_usdt_atomic == 0` in `production-exchange-core`.
  - Replaced unsafe arithmetic/casts with `checked_*` and `try_from` across `signing-dex-mpc`, `hyperscale-engine`, and `runtime-governance`.
- **Unresolved:** None.

---

### EQX-09 — ERC-4337 Paymaster Field Overwrite, Pre-Resolution Biometrics & Deep-Link Network Switch
- **Severity:** **HIGH**
- **Status:** Fixed
- **Files & Lines:**
  - `Equinox-Super-Wallet/apps/mobile_flutter/lib/eqx_erc4337_service.dart#L268-L283`
  - `Equinox-Super-Wallet/apps/mobile_flutter/lib/eqx_easy_pay_sheet.dart#L242-L261`
  - `Equinox-Super-Wallet/apps/mobile_flutter/lib/services/equinox_intent_service.dart#L618-L622`
- **Exploit Scenario:**
  1. `userOp.addAll(sponsored)` allowed a malicious paymaster/bundler response to overwrite `sender`, `callData`, `nonce`, or `signature` inside the `UserOperation`.
  2. `eqx_easy_pay_sheet.dart` prompted biometric confirmation *before* resolving `@name.eqx` handles or fetching live fees, preventing the user from seeing the true destination address/fee in the OS biometric prompt.
  3. `EquinoxDeepLinkController._activateIntent` automatically switched the active wallet network between Testnet and Mainnet from an untrusted `equinox://` URI's `networkHint`, enabling social-engineering/cross-network fund loss.
- **Implemented Fix:**
  - Restricted paymaster merge to an explicit 7-key whitelist (`paymaster`, `paymasterData`, `paymasterVerificationGasLimit`, `paymasterPostOpGasLimit`, `callGasLimit`, `verificationGasLimit`, `preVerificationGas`).
  - Resolved `@name.eqx` and fee *before* `BiometricService.authenticateIfEnabled(...)` and included both in the prompt text.
  - Removed `applyNetworkHintIfNeeded` from `_activateIntent` (verified by `test/security_audit_regressions_test.dart#L77-L91`).
- **Unresolved:** None.

---

### EQX-10 — Token Registry Global Nonce Wipe & Post-Restart Unbounded Growth
- **Severity:** **HIGH**
- **Status:** Fixed (Resolved)
- **Files & Lines:**
  - `src/token_registry.rs#L48-L53`, `src/token_registry.rs#L215-L266`, `src/token_registry.rs#L397-L420`, `src/token_registry.rs#L627-L685`
- **Exploit Scenario:**
  - Previously, `record_auth_nonce` executed `self.used_auth_nonces.clear()` once `len() >= 100_000`, allowing an attacker to erase all historical replay protection across all actors. Initially, `auth_nonce_order` had `#[serde(skip)]`, which left `auth_nonce_order` empty after a disk reload so post-restart eviction would stop at `else { break; }`.
- **Implemented Fix:**
  - Removed `#[serde(skip)]` and added `#[serde(default)]` so `auth_nonce_order` persists to disk alongside `used_auth_nonces` (`src/token_registry.rs#L49-L52`).
  - Added `rebuild_auth_nonce_order_if_needed()` (`#L215-L240`) invoked on `load_from_disk` (`#L398`, `#L415`) and `record_auth_nonce_with_cap` (`#L253-L255`) so even legacy JSON files deterministically rebuild `auth_nonce_order` and never grow unboundedly past `MAX_AUTH_NONCES = 1_000_000`.
- **Unresolved:** None.

---

### EQX-11 — Witness Malleability in Transaction ID (`txid`) Computation
- **Severity:** **MEDIUM**
- **Status:** Fixed
- **Files & Lines:**
  - `src/primitives/transaction.rs#L533-L535`
  - `crates/equinox_node/src/tx.rs#L418-L447`
- **Exploit Scenario:**
  - `txid()` hashed full serialized transaction bytes including signatures/witnesses (`bincode::serialize(self)` / `self.encode_bytes()`), allowing third parties to alter witness bytes (e.g., ECDSA/PQ signature malleability or `SessionSpend` witness changes) to mutate `txid` and disrupt mempool/wallet transaction tracking.
- **Implemented Fix:**
  - `HybridTransactionV3::txid` now hashes `self.signing_message()` (`TX_V3_SIGNING_DOMAIN`); `SignedTransaction::txid` hashes only version, `chain_id`, input outpoints, and outputs (excluding all unlock proofs/witnesses). Verified in `rpc_http.rs#L2049-L2066`.
- **Unresolved:** None.

---

### EQX-12 — P2P Pre-Handshake Processing, Slot Leaks, Slowloris & Broadcaster OOM
- **Severity:** **MEDIUM**
- **Status:** Fixed
- **Files & Lines:**
  - `src/main.rs#L841-L847`, `src/main.rs#L1170-L1236`
  - `src/network/peer_manager.rs#L327-L329`
  - `crates/equinox_node/src/p2p_tcp.rs#L85-L149`, `p2p_tcp.rs#L237-L250`, `p2p_tcp.rs#L378-L390`, `p2p_tcp.rs#L417-L426`, `p2p_tcp.rs#L453-L505`, `p2p_tcp.rs#L643-L667`
  - `crates/equinox_node/src/runtime.rs#L99-L141`
- **Exploit Scenario:**
  - Unauthenticated peers in `src/main.rs` could send arbitrary `P2PMessage` variants before `Version`, leak inbound slots on premature connection drops, and exhaust RAM via unbounded side-fork blocks in `known_blocks_by_hash`.
  - In `equinox_node`, slow-drip peers (Slowloris) could hold framing reads open indefinitely; banned IPs were not rejected on accept; unbounded thread creation and unbounded `mpsc::channel()` in `PeerBroadcaster` allowed memory/thread exhaustion; peers sending invalid signatures or malformed `TxData` frames were never penalized.
- **Implemented Fix:**
  - Enforced `handshake_done` check before non-handshake messages (`src/main.rs#L1206-L1216`), added RAII `InboundSlotGuard` + `PeerManager::remove_peer`, and capped `known_blocks_by_hash` at `4096`.
  - Added `MAX_INBOUND_THREADS = 64` + `banlist.is_banned` on accept, `read_exact_with_deadline` (10s Slowloris guard), write-failure disconnects, `Misbehavior::InvalidSignature` / `MalformedFrame` bans, and bounded `PeerBroadcaster` with `sync_channel(256)` + `try_send`.
- **Unresolved:** None.

---

### EQX-13 — JSON-RPC Batch Rate-Limit Amplification & Unbounded HTTP Client Threads
- **Severity:** **MEDIUM**
- **Status:** Fixed
- **Files & Lines:**
  - `crates/equinox_rpc/src/router.rs#L100-L147`
  - `crates/equinox_node/src/rpc_http.rs#L1568-L1586`
- **Exploit Scenario:**
  - `RpcRouter::handle_json` consumed only 1 rate-limit token per HTTP request regardless of JSON-RPC batch size (up to 20 calls), allowing 20x rate-limit amplification. `spawn_rpc_server` in `equinox_node` spawned an OS thread per TCP accept with no concurrency cap.
- **Implemented Fix:**
  - Charged 1 token per item inside batch arrays (`for _ in 0..items.len()`), plus rate-limit enforcement on invalid-JSON and empty-batch branches (`router.rs#L103-L146`).
  - Added `MAX_HTTP_CLIENTS = 128` concurrency limit in `rpc_http.rs#L1568-L1586`.
- **Unresolved:** None.

---

### EQX-14 — Mempool Pre-Check Signature CPU DoS & Lack of Fee-Rate Eviction
- **Severity:** **MEDIUM**
- **Status:** Fixed
- **Files & Lines:**
  - `crates/equinox_node/src/mempool.rs#L92-L246`
- **Exploit Scenario:**
  - `Mempool::validate_and_insert` verified expensive Ed25519/ML-DSA-44 proofs inside the input loop before checking output totals or minimum fees, enabling CPU exhaustion with zero-fee/invalid transactions. Once full (`max_txs`), any new transaction was rejected regardless of fee rate, allowing low-fee mempool pinning.
- **Implemented Fix:**
  - Deferred `tx.verify_input_proof(...)` until after structural, UTXO existence, overflow, and fee checks pass (`mempool.rs#L199-L203`).
  - Added fee-rate-based eviction of the lowest fee-rate entry when `pending.len() >= max_txs` (`#L224-L246`).
- **Unresolved:** None.

---

### EQX-15 — RPC Endpoint TLS Downgrade & `@` Userinfo URL Injection
- **Severity:** **MEDIUM**
- **Status:** Fixed (minor edge case)
- **Files & Lines:**
  - `Equinox-Super-Wallet/crates/signing-dex-mpc/src/lib.rs#L1152-L1178`, `signing-dex-mpc/src/lib.rs#L1347-L1352` (regression test)
  - `Equinox-Super-Wallet/apps/mobile_flutter/lib/services/network_controller.dart#L126-L170`
  - `Equinox-Super-Wallet/apps/mobile_flutter/test/security_audit_regressions_test.dart#L50-L75` (regression test)
- **Exploit Scenario:**
  - Prefix checks (`starts_with("http://127.0.0.1:")` / `starts_with("http://localhost:")`) allowed URLs such as `http://127.0.0.1:@attacker.example:8545` to pass validation while routing plaintext HTTP traffic to `attacker.example`. Mobile `normalizeRpcUrl` also preserved plaintext `http://` for remote URLs.
- **Implemented Fix:**
  - Extracted URL authority and rejected any URL containing `@` userinfo in both Rust (`RpcSecurityGuard::validate_endpoint_url`) and Dart (`EquinoxNetworkConfig.normalizeRpcUrl`), upgrading remote non-loopback `http://` URLs to `https://` in Dart.
- **Unresolved:** Minor edge case in `network_controller.dart#L164-L169`: bare IPv4 strings without scheme or port (e.g., `192.168.1.5`) match `RegExp(r'^\d{1,3}(\.\d{1,3}){3}$')` as `isLocalHost`; safe when `fallback` uses `https://` (default), though checking `_isLoopbackHost` only is stricter.

---

### EQX-16 — Google OAuth Callback CSRF State Ordering & Reflected HTML XSS
- **Severity:** **MEDIUM**
- **Status:** Fixed
- **Files & Lines:**
  - `Equinox-Super-Wallet/apps/mobile_flutter/lib/services/google_oauth_client_io.dart#L141-L219`
- **Exploit Scenario:**
  - `_awaitCallbackCode` checked `error` before verifying `state == expectedState` and reflected raw `error` text into HTML via `_writeHtmlResponse` without HTML escaping, enabling CSRF error injection and reflected HTML/XSS on the loopback callback listener.
- **Implemented Fix:**
  - Validated `state != expectedState` first (`#L142-L155`), removed `($error)` from the user-facing HTML error message (`#L163`), and HTML-escaped `message` in `_writeHtmlResponse` (`#L198-L207`).
- **Unresolved:** None.

---

### EQX-17 — Desktop Wallet DOM XSS in AI Chat, NFT Gallery, DEX Hooks & Ledgers
- **Severity:** **MEDIUM**
- **Status:** Fixed
- **Files & Lines:**
  - `Equinox-Super-Wallet/apps/desktop/src/index.html#L1810-L1819`, `index.html#L1972-L1988`
  - `Equinox-Super-Wallet/apps/desktop/src/js/dex-swap.js#L342`, `dex-swap.js#L414-L448`
  - `Equinox-Super-Wallet/apps/desktop/src/js/eqx-corporate-qr.js#L723-L756`, `eqx-corporate-qr.js#L854-L860`
- **Exploit Scenario:**
  - Unescaped user/RPC inputs (`q`, `nftName`, `q.input_token`, `h.hook_id` inside inline `onclick="..."`, and `vault.withdrawals` / `vault.deposits` fields) were interpolated into `innerHTML`, risking script execution in the Tauri WebView.
- **Implemented Fix:**
  - Replaced `innerHTML` concatenation in `index.html` with `document.createElement`, `textContent`, and `addEventListener`.
  - Applied `escapeHtml` / `escHtml` across `dex-swap.js` and `eqx-corporate-qr.js`, and replaced inline `onclick` attributes on DEX hook buttons with `data-hook-action` / `data-hook-id` delegated click listeners.
- **Unresolved:** None observed in the patched rendering paths.

---

### EQX-18 — Mobile RPC Duplicate UTXOs, Inflated Locked Balance & Seed Zeroization
- **Severity:** **MEDIUM**
- **Status:** Fixed (Dart VM caveat)
- **Files & Lines:**
  - `Equinox-Super-Wallet/apps/mobile_flutter/lib/services/equinox_rpc_service.dart#L164-L182`, `equinox_rpc_service.dart#L795-L815`, `equinox_rpc_service.dart#L878-L989`
  - `Equinox-Super-Wallet/apps/mobile_flutter/test/security_audit_regressions_test.dart#L12-L48` (regression test)
- **Exploit Scenario:**
  - `parseBalanceEqx` selected the numeric maximum across `balance_atomic`, `spendable_atomic`, and `total_atomic`, over-reporting spendable funds when `total_atomic` included locked coins. `getUtxos` accepted duplicate `(txid, vout)` entries from RPC responses, risking invalid double-input transactions. `sendEquinoxTransfer` did not wipe `kp.seed32` after signing or on error.
- **Implemented Fix:**
  - Prioritized `spendable_atomic` -> `balance_atomic` -> `total_atomic` in `parseBalanceEqx`; deduplicated `(txid.toLowerCase(), vout)` in `getUtxos`; wrapped `sendEquinoxTransfer` in `try { ... } finally { kp.seed32.fillRange(0, kp.seed32.length, 0); }`.
- **Unresolved:** Standard Dart VM limitation: `mnemonic` passed as a Dart `String` is immutable and cannot be deterministically zeroized in memory.

---

### EQX-19 — Cross-Network / Cross-Asset Receive Mistake & Unguarded Inline Copy
- **Severity:** **MEDIUM**
- **Status:** Fixed
- **Files & Lines:**
  - `Equinox-Super-Wallet/apps/mobile_flutter/lib/eqx_clean_merchant_tab.dart#L19-L331`, `eqx_clean_merchant_tab.dart#L380-L506`, `eqx_clean_merchant_tab.dart#L680-L880`
  - `Equinox-Super-Wallet/apps/mobile_flutter/lib/eqx_clean_wallet_tab.dart#L630-L632`, `eqx_clean_wallet_tab.dart#L2156-L2161`
  - `Equinox-Super-Wallet/apps/mobile_flutter/lib/eqx_multichain_sheet.dart#L72-L150`
  - `Equinox-Super-Wallet/apps/mobile_flutter/test/single_coin_locked_receive_test.dart` (regression test suite)
- **Exploit Scenario:**
  - Opening Receive exposed inline `ChoiceChip` coin switchers inside the QR modal and unguarded inline `Copy Address` buttons in `EqxMultiChainSheet`, allowing users to accidentally switch assets or copy an address for the wrong network (e.g., Arbitrum USDT vs Ethereum USDT vs BSC USDT) and permanently lose deposits.
- **Implemented Fix:**
  - Introduced `ReceiveAssetCatalog` with strict per-asset address format validation (`isValidAddressForAsset`), removed inline `Copy Address` from `EqxMultiChainSheet`, eliminated `ChoiceChip` switching in Single-Coin Locked mode, and required explicit asset selection in the generic Receive tab before displaying a QR code.
- **Unresolved:** None.

---

### EQX-20 — WAL Recovery, Faucet Persistence, Supply Cap, Truncation Clamping & Auto-Sealer Gating
- **Severity:** **LOW / INFORMATIONAL**
- **Status:** Fixed
- **Files & Lines:**
  - `crates/equinox_storage/src/engine.rs#L34-L70`, `engine.rs#L127-L158`
  - `crates/equinox_node/src/runtime.rs#L281-L370`, `runtime.rs#L414-L445`, `runtime.rs#L530-L571`, `runtime.rs#L936-L941`, `runtime.rs#L1044-L1052`, `runtime.rs#L1118-L1135`
  - `crates/equinox_node/src/rpc_http.rs#L797-L801`, `rpc_http.rs#L881`, `rpc_http.rs#L900-L903`
  - `crates/equinox_node/src/miner.rs#L14-L130`, `crates/equinox_node/src/main.rs#L392-L423`
  - `src/token_rpc.rs#L359`
- **Summary of Changes:**
  - Added `open_with_seed_utxos` and WAL replay batch validation (`validate_batch_in_memory`) in `equinox_storage`, plus atomic temp+fsync+rename persistence (`atomic_write_file`) for `.sessions` and `.faucet` records, authoritative UTXO balance reconstruction on restart, and strict sequential `.blocks` verification against WAL tip.
  - Fixed Mainnet/Testnet supply cap validation to check `GENESIS_PREMINE_ATOMIC + already_mined_atomic + split.total_subsidy <= MAX_SUPPLY_ATOMIC` (`runtime.rs#L936-L941`).
  - Replaced unsafe `as u64` truncations on `u128` RPC responses with `.min(u64::MAX as u128) as u64` (`rpc_http.rs`).
  - Gated the Testnet Auto-Block Sealer strictly on `NetworkMode::Testnet` (`chain_id == 9333`), added MTP-11 timestamp clamping and expired/invalid mempool tx pruning, and replaced hardcoded `19333` in `src/token_rpc.rs#L359` with `crate::config::TESTNET_CHAIN_ID`.
- **Unresolved:** None (minor code-hygiene note: `open_with_seed_utxos` gates seed UTXO loading on `!sync_on_commit` rather than an explicit `allow_seed_utxos` boolean).

---

## Regression Tests Added in Commit `d8462f53` & Follow-Up Remediation

- **L1 & Token Bridge:** `src/evm_precompile.rs#L225-L240` (bridge replay rejection), `src/consensus/validator.rs#L1154-L1184` (non-monotonic day regression & ML-DSA-44 key swap), `src/token_registry.rs#L627-L685` (`test_auth_nonce_order_persists_and_rebuilds_deterministically`), `src/rpc/rpc_server.rs#L2015-L2085` (`test_x402_isolated_tracker_and_nonce_only_inserted_on_success`).
- **Crypto & Node:** `crates/equinox_crypto/src/session.rs#L522-L547` (day regression & snapshot roundtrip), `crates/equinox_node/src/runtime.rs#L1640-L1677` (`test_bounded_x402_nonce_cache_fifo_eviction_and_snapshot_roundtrip`), `crates/equinox_node/src/rpc_http.rs#L1990-L2095` (witness-free txid, PQ key swap, empty x402 nonce, WAL recovery, x402 persistence & post-restart replay rejection), `crates/equinox_node/src/rpc_defi.rs#L1528-L1551` & `#L1955-L2175` (vesting spoof, decimals > 18, fee undercut, hook hijack, signed hook register/toggle/remove & rogue/replay rejection, empty-trader bypass, 18-decimal ratio math, cashback cap), `crates/equinox_node/src/miner.rs#L351-L631` (auto-sealer, expired tx pruning, MTP burst).
- **Wallet Crates & Tauri IPC:** `Equinox-Super-Wallet/crates/key-vault/src/lib.rs#L985-L990` (recovery-code lockout/backoff), `Equinox-Super-Wallet/crates/signing-dex-mpc/src/lib.rs#L1347-L1352` (`@` userinfo RPC guard), `Equinox-Super-Wallet/apps/desktop/src-tauri/src/lib.rs#L1274-L1328` (empty session lock & foreign deposit rejection).
- **Flutter Mobile:** `Equinox-Super-Wallet/apps/mobile_flutter/test/security_audit_regressions_test.dart` and `Equinox-Super-Wallet/apps/mobile_flutter/test/single_coin_locked_receive_test.dart`.

---

## Unresolved & Residual Items (All Resolved)

| Priority | File & Line | Status | Resolution Summary |
|---|---|---|---|
| **High** | `src/token_registry.rs#L49-L52`, `#L215-L266` | **Resolved** | Persisted `auth_nonce_order` (`#[serde(default)]`) and added `rebuild_auth_nonce_order_if_needed()` on load/insert; verified by `test_auth_nonce_order_persists_and_rebuilds_deterministically`. |
| **High** | `src/rpc/rpc_server.rs#L125-L127`, `#L1467-L1495` | **Resolved** | Isolated `x402_session_tracker` in `RpcSharedState` and inserted into `x402_spent_nonces` only after `record_spend_by_id` succeeds; verified by `test_x402_isolated_tracker_and_nonce_only_inserted_on_success`. |
| **Medium** | `crates/equinox_node/src/runtime.rs#L136-L242`, `#L597-L600`, `#L1200-L1212` | **Resolved** | Replaced unbounded `HashSet` with `BoundedX402NonceCache` (`MAX_X402_SPENT_NONCES = 100_000`) and added atomic flat-file persistence (`.x402_sessions` / `.x402_nonces`); verified by `test_bounded_x402_nonce_cache_fifo_eviction_and_snapshot_roundtrip` and `test_security_audit_l1_session_txid_x402_and_wal_recovery`. |
| **Medium** | `crates/equinox_node/src/dex_hooks.rs#L1168-L1314`, `#L1403-L1468`, `rpc_defi.rs#L501-L709` | **Resolved** | Enforced canonical Ed25519 owner signature verification (`DOMAIN_SWAP_HOOK_AUTH_V1`), address ownership (`hash160(owner_pubkey) == owner_h160`), and replay-protected nonces for hook registration, toggle, and removal; verified in `test_security_audit_defi_math_hooks_and_fee_guards`. |
| **Low** | `Equinox-Super-Wallet/apps/desktop/src/index.html#L1967-L2029` | **Resolved** | Eliminated local `S.*` balance/height mutations in `addDeFiLiquidity`, `removeDeFiLiquidity`, `harvestDeFiYield`, `stakeMoreEqx`, `claimO1Dividend`, `mineBlockAction`, and `toggleBgMiner`, enforcing live RPC queries and `"Testnet/RPC required"` guards. |
