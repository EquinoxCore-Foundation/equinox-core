# Equinox Core (`equinox-core`) & Gateway (`equinox_gateway`) Security Audit Report

**Scope:** `equinox-core` (root L1 engine), `crates/equinox_consensus`, `crates/equinox_crypto`, `crates/equinox_storage`, `crates/equinox_network`, `crates/equinox_wallet`, `crates/equinox_rpc`, `crates/equinox_node`, and `crates/equinox_gateway`.  
**Supply Invariant Audited:** `MAX_SUPPLY_EQI` = `21,000,000 EQX` (`2,100,000,000,000,000` atomic units / `eqi` / `teqi`).

---

## Executive Summary

A full red-team security audit was executed across consensus & supply invariants, UTXO/WAL/flat-file crash recovery, P2P network isolation & DoS boundaries, JSON-RPC / Gateway API surfaces, DeFi AMM & liquidity endpoints, and cryptographic domain separation / key handling. Eight vulnerabilities (3 Critical/High, 4 Medium, 1 Low) were identified, patched with minimal consensus-safe Rust changes, verified via newly added adversarial regression tests, and confirmed across the full workspace. All **222** Rust tests across the root crate and all 8 workspace sub-crates pass **100%** offline (`0` failures).

---

## Findings & Remediations by Severity

### Critical & High Severity

#### [C-01 / Issue #19] Unauthenticated DeFi RPC Mints LP Shares, Burns Victim LP Positions & Bypasses UTXO/Balance Settlement
- **Location:** [dex_hooks.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/dex_hooks.rs), [rpc_defi.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/rpc_defi.rs), [runtime.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/runtime.rs), [rpc_http.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/rpc_http.rs), [main.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/main.rs), [engine.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_storage/src/engine.rs), [signer.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_crypto/src/signer.rs), [rpc_server.rs](file:///E:/equinox-core%200.2/equinox-core/src/rpc/rpc_server.rs)
- **Exploit / Failure Condition:**
  1. DeFi mutation endpoints (`eqx_addLiquidity`, `eqx_pushDexLiquidity`, `eqx_removeLiquidity`, `eqx_executeSwap`, `eqx_executeRouterSwap`, `eqx_createPool`, and `eqx_setPoolFeeTier`) accepted unauthenticated JSON-RPC requests without Ed25519 signatures, replay-safe nonces, or expiry timestamps—allowing any caller to mint LP shares, execute swaps without owning the trader key, burn a victim provider's LP position (`REMOVE_VICTIM_LP_UNSIGNED` / cross-user burn), or alter pool fee tiers.
  2. Pool reserve updates in `DexPool` / `LiquidityPool` did not debit or credit actual account UTXOs (`UtxoStorageEngine` / `UtxoSet`) or token balances, allowing zero-balance accounts to mint LP shares and move pool reserves.
  3. `crates/equinox_node/src/rpc_http.rs` previously emitted `Access-Control-Allow-Origin: *`, did not enforce `Content-Type: application/json` on `POST`, and permitted non-loopback binds (e.g., `0.0.0.0:18545`) without Bearer token authentication or an Origin allowlist.
- **Fix:**
  - **Mandatory Ed25519 Signed DeFi Mutations:** Added domain-separated (`DOMAIN_DEFI_AUTH_V1 = b"EQX_DEFI_AUTH_V1"`, root `EQX_DEFI_AUTH_V1:`) canonical payload builders and strict Ed25519 verification (`verify_canonical` / `verify_signature`) + `hash160(owner_pubkey) == expected_actor_h160` ownership checks + bounded replay-safe nonces (`nonce > 0`) + expiry (`now <= expiry`) across `eqx_addLiquidity`, `eqx_pushDexLiquidity`, `eqx_removeLiquidity`, `eqx_executeSwap`, `eqx_executeRouterSwap`, `eqx_createPool`, and `eqx_setPoolFeeTier` (enforcing `pool.owner` authorization on fee-tier updates).
  - **Atomic Balance + Reserve Settlement:** Implemented check-stage-commit atomic debit/credit of native `EQX`/`tEQX` UTXOs (`UtxoStorageEngine::apply_testnet_dex_utxo_delta` + `NodeState::execute_dex_*` and `RpcServer::apply_root_dex_balances`) and non-EQX DEX token balances (`TestnetDexEngine::token_balances` / `RpcSharedState::dex_token_balances`) with checked `u128` arithmetic (`checked_add` / `checked_sub`). Insufficient balance rejects cleanly before mutating any UTXO, balance, pool reserve, LP share, or auth nonce.
  - **HTTP RPC Hardening (`rpc_http.rs` + `main.rs`):** Matched `src/rpc/rpc_server.rs` security controls—added `validate_bind_policy` rejecting non-loopback binds without a non-empty Bearer token (`--rpc-bearer-token` / `EQX_RPC_BEARER_TOKEN`), constant-time `Authorization: Bearer` enforcement (`constant_time_eq`), strict `is_origin_allowlisted` (`EQX_RPC_ALLOWED_ORIGINS` + loopback/Tauri origins, no wildcard `*`), loopback `Host` header DNS-rebinding protection, and `Content-Type: application/json` (`415 Unsupported Media Type`) enforcement on `POST`.
- **Adversarial Regression Tests:**
  - `rpc_defi::tests::test_issue_19_unsigned_defi_rpcs_and_cross_user_lp_burn_rejected` (`ADD_LIQUIDITY_UNSIGNED`, `REMOVE_VICTIM_LP_UNSIGNED`, `EXECUTE_SWAP_UNSIGNED`, unsigned/unauthorized `createPool` & `setPoolFeeTier`, cross-user LP burn, forged pubkey/sig, replay nonce, expired signature)
  - `rpc_defi::tests::test_issue_19_atomic_balance_reserve_mutation_and_insufficient_balance_rollback` (insufficient balance rejection without reserve/LP mutation + atomic UTXO/token debit & credit)
  - `rpc_http::tests::test_issue_19_non_loopback_http_bind_origin_allowlist_and_bearer_auth` (non-loopback bind policy, `401` missing/wrong Bearer, `403` cross-site Origin, `415` `text/plain`, `200` valid signed request)
  - `rpc::rpc_server::tests::test_issue_19_root_rpc_signed_defi_and_atomic_balance_guard` (root crate unsigned rejection, cross-user burn rejection, insufficient balance rollback, atomic signed roundtrip)

#### [H-01] Crash-Recovery Desync Between `.wal` and `.blocks` (Startup Lockout & Orphaned Block Append)
- **Location:** [runtime.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/runtime.rs#L315-L406), [runtime.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/runtime.rs#L667-L689), [runtime.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/runtime.rs#L1126-L1140)
- **Exploit / Failure Condition:** Previously, `NodeState::apply_verified_block` committed the UTXO batch to `.wal` (`self.storage.apply_block_batch`) *before* calling `append_saved_block(&self.blocks_path, &block)`. An unclean shutdown or disk error between `.wal` commit and `.blocks` append left `tip_h > replayed_h`, causing `NodeState::bootstrap` to abort startup with `"Block store height behind WAL tip"`. Conversely, writing `.blocks` first without height-bounded truncation allowed an uncommitted block frame at `height > tip_h` (or at `tip_h == 0`) to survive reboot and break sequential replay on subsequent restarts.
- **Fix:**
  - Replaced `load_saved_blocks` with `load_and_heal_saved_blocks(path, max_height)` ([runtime.rs#L315](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/runtime.rs#L315)) which validates CRC32 + `FullBlock::decode_bytes`, stops at `blk.height > max_height`, and truncates corrupt tails or uncommitted frames back to `committed_end_offset` + `sync_data()`.
  - Executed `load_and_heal_saved_blocks(&blocks_path, tip_h)` unconditionally in `NodeState::bootstrap` (both `tip_h == 0` and `tip_h > 0`) at [runtime.rs#L667](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/runtime.rs#L667).
  - Updated `apply_verified_block` ([runtime.rs#L1128-L1140](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/runtime.rs#L1128-L1140)) to append the `.blocks` frame before `.wal` commit and call `truncate_saved_blocks_to(&self.blocks_path, prev_blocks_len)` if `apply_block_batch` fails; replaced `saturating_add` with `checked_add` for `total_fees` and `miner_total` ([runtime.rs#L1069](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/runtime.rs#L1069)).
- **Adversarial Regression Test:** `runtime::tests::test_adversarial_crash_recovery_blocks_ahead_of_wal_heals_cleanly` (verifies uncommitted Block #2 + partial tail in `.blocks` ahead of `.wal` tip #1 self-heals on reboot and preserves exact state).

#### [H-02] Bridge Settlement Confirmation Bypass via Unsigned `finality_tag`, Auth/Rate-Limit Gaps & Spoofed `X-Forwarded-For`
- **Location:** [bridge.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_gateway/src/bridge.rs#L596-L607), [server.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_gateway/src/server.rs#L213-L231), [server.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_gateway/src/server.rs#L448-L591), [server.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_gateway/src/server.rs#L700-L711)
- **Exploit Condition:**
  1. In `BridgeHub::attest_and_settle`, `tag_finalized || req.confirmations >= required_confs` allowed any HTTP caller submitting unattested JSON `"finality_tag": "finalized"` alongside `confirmations: 1` (even when `attestation_signing_bytes` did not sign `finality_tag`) to bypass `required_confs` and settle unconfirmed deposits.
  2. `client_ip_from_headers_or_conn` unconditionally trusted `X-Forwarded-For`, allowing callers to rotate fake IPs on every request to bypass per-IP rate limiting and evict legitimate rate-limit buckets.
  3. `/api/v1/quorum/status`, `/bridge/*`, and `/ws` did not enforce `GatewaySecurityGuard::check_api_key` or per-IP rate limiting when `GATEWAY_API_KEYS` or `rate_limit_per_min` were enabled.
  4. `BridgeHub::create_intent` keyed replay protection solely on `(src_id, dst_id, nonce)` without `source_address`, letting any user block nonces globally across all accounts on a chain pair.
- **Fix:**
  - Enforced `tag_ok && req.confirmations >= required_confs` unconditionally in [bridge.rs#L596-L607](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_gateway/src/bridge.rs#L596-L607) so `finality_tag` never waives required confirmations.
  - Scoped `replay_key` in `create_intent` with normalized `source_address` ([bridge.rs#L431-L437](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_gateway/src/bridge.rs#L431-L437)).
  - Disabled default `X-Forwarded-For` trust unless explicitly enabled via `EQUINOX_TRUST_PROXY_HEADERS=1|true` ([server.rs#L213-L231](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_gateway/src/server.rs#L213-L231)), using socket `ConnectInfo<SocketAddr>` IP instead.
  - Added shared `enforce_gateway_guard` ([server.rs#L448-L470](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_gateway/src/server.rs#L448-L470)) across `/api/v1/quorum/status`, `/api/v1/quorum/probe`, `/bridge/routes`, `/bridge/quote`, `/bridge/intent`, `/bridge/attest`, `/bridge/status/{intent_id}`, and `/ws` ([server.rs#L472-L591](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_gateway/src/server.rs#L472-L591), [server.rs#L700-L711](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_gateway/src/server.rs#L700-L711)).
- **Adversarial Regression Test:** `test_h_adversarial_bridge_finality_bypass_xff_spoofing_and_api_key_guard` in [gateway_integration.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_gateway/tests/gateway_integration.rs).

---

### Medium Severity

#### [M-01] Missing Per-Output and Total Output `MAX_SUPPLY_ATOMIC` Bound in `SignedTransaction::verify_structure_and_outputs`
- **Location:** [tx.rs#L5](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/tx.rs#L5), [tx.rs#L783-L815](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/tx.rs#L783-L815)
- **Exploit Condition:** Unlike `src/primitives/transaction.rs`, `equinox_node::tx::SignedTransaction::verify_structure_and_outputs` (called on decode, mempool submission, and block validation) checked zero-value `Lock` outputs but did not enforce `out.value_atomic <= MAX_SUPPLY_ATOMIC` or `checked_add` cumulative sum `<= MAX_SUPPLY_ATOMIC`, allowing `u128::MAX` overflow outputs to decode cleanly prior to UTXO lookup.
- **Fix:** Added `MAX_SUPPLY_ATOMIC` per-output bound and `checked_add` total output check against `MAX_SUPPLY_ATOMIC` inside `verify_structure_and_outputs`.
- **Adversarial Regression Test:** `tx::tests::test_adversarial_supply_cap_overflow_and_zero_value_spam_rejected` ([tx.rs#L1163-L1247](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/tx.rs#L1163-L1247)).

#### [M-02] Shared `CHAIN_ID = 9333` Hijacked Mainnet Token RPC Calls to Testnet
- **Location:** [token_rpc.rs#L351-L368](file:///E:/equinox-core%200.2/equinox-core/src/token_rpc.rs#L351-L368)
- **Exploit Condition:** `handle_token_rpc_with_registry` switched `Network::Mainnet` to `Network::Testnet` whenever `params["chain_id"] == TESTNET_CHAIN_ID`. Because Mainnet and Testnet both intentionally use `chain_id = 9333` for RPC parity, any Mainnet caller passing `"chain_id": 9333` was routed to `Network::Testnet`, rejecting Mainnet `eqx...` addresses and permitting `teqx...` Testnet addresses.
- **Fix:** Removed `chain_id == TESTNET_CHAIN_ID` routing; routed via explicit `"network"` parameter (`"testnet"`/`"teqx"`), defaulting cleanly to `Network::Mainnet`.
- **Adversarial Regression Test:** `token_rpc::tests::test_adversarial_chain_id_9333_does_not_hijack_mainnet_to_testnet` ([token_rpc.rs#L671-L699](file:///E:/equinox-core%200.2/equinox-core/src/token_rpc.rs#L671-L699)).

#### [M-03] Non-Deterministic `f64` Arithmetic in REST `/api/v1/tickers`
- **Location:** [rpc_server.rs#L779-L798](file:///E:/equinox-core%200.2/equinox-core/src/rpc/rpc_server.rs#L779-L798)
- **Exploit / Risk Condition:** `reserve_a` and `reserve_b` were cast to `f64` to compute spot price and liquidity, risking precision loss above `2^53` atomic units (~90,071 EQX) and floating-point formatting variance across platforms.
- **Fix:** Replaced `f64` calculations with exact `u128` fixed-point division/remainder formatting (`price_micro`, `liquidity_cents`).
- **Adversarial Regression Test:** `rpc::rpc_server::tests::test_adversarial_tickers_fixed_point_determinism`.

#### [M-04] Unvalidated `protocol_version` on Noise_XX P2P `Version` Handshake
- **Location:** [p2p_tcp.rs#L345-L357](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/p2p_tcp.rs#L345-L357), [p2p_tcp.rs#L767-L781](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/p2p_tcp.rs#L767-L781)
- **Exploit Condition:** Inbound and outbound P2P `Version` handlers verified `chain_id` and Noise chain-specific prologue (`MAINNET_PROLOGUE` vs `TESTNET_NOISE_PROLOGUE`), but ignored `protocol_version`, permitting incompatible protocol peers to remain connected in sync loops.
- **Fix:** Rejected mismatched `protocol_version != PROTOCOL_VERSION` on both inbound (with `BanManager::record_offense(..., Misbehavior::MalformedFrame)`) and outbound handshakes.
- **Adversarial Regression Test:** `p2p_tcp::tests::test_adversarial_protocol_version_mismatch_is_rejected_and_penalized`.

---

### Low Severity

#### [L-01] Block `#0` (Genesis) Unavailable via `eqx_getBlockByHeight(0)` After 50 Sealed Blocks
- **Location:** [runtime.rs#L283](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/runtime.rs#L283), [rpc_http.rs#L1183-L1199](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/rpc_http.rs#L1183-L1199)
- **Condition:** `eqx_getBlockByHeight(0)` looked up Block `#0` in `recent_blocks`, which caps at 50 entries and evicts height 0 once Block `#50` is sealed.
- **Fix:** Persisted `pub genesis_summary: BlockSummary` directly on `NodeState` and served height `0` from `st.genesis_summary`.
- **Adversarial Regression Test:** `runtime::tests::test_adversarial_genesis_summary_retained_past_50_blocks`.

---

## Security Domains Explicitly Verified Clean

- **Double-Spend & Consensus Rollback:** Duplicate `OutPoint` / key-image spends within a tx, across mempool txs, and across confirmed blocks fail cleanly ([runtime.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/runtime.rs), `BlockUndoData` reorg tests & `test_adversarial_double_spend_same_tx_and_across_blocks_rejected`). `BTreeMap` / sorted structures protect consensus ordering; timestamps enforce `MTP-11` and bounded future drift.
- **P2P Framing, Network Isolation & Limits:** Distinct `magic_bytes`, ports, Bech32/prefix rules (`eqx` vs `teqx`), genesis timestamps/vaults, and Noise prologues drop mismatched-network peers on initial handshake; Noise frames cap at `MAX_NOISE_PACKET_BYTES`, HTTP RPC enforces `MAX_HTTP_BYTES` (256 KiB), rejects duplicate `Content-Length` / `Transfer-Encoding` smuggling, and rejects bincode `u64::MAX` vector OOM bombs.
- **Cryptography & Constant-Time Checks:** `SecretSeed` (CSPRNG + `zeroize`) and `subtle::ConstantTimeEq` / `constant_time_eq` are used across address checksums, HMAC/bearer/API-key checks, PoW/state roots, and Ed25519 + ML-DSA-44 verification; sighashes bind distinct domain tags (`EQX_TX_SIGHASH_V2` / `EQX_TX_SIGHASH_V3` / `DOMAIN_TX_MAINNET` / `DOMAIN_PQ_HYBRID_TX_V3`) and `chain_id`.

---

## Verification Results

### 1. Workspace Unit & Integration Tests (`cargo test --offline`)

> Note: On Windows, sandboxed runs deny local TCP bind/connect (`os error 10013` / `PermissionDenied`); non-TCP library crates ran inside the standard sandbox, and TCP-binding crates ran with sandbox TCP exemption. All runs below were executed **after the final code edit**.

| Crate / Manifest | Suite / Scope | Passed | Failed | Result |
|---|---|---:|---:|---|
| Root `Cargo.toml` (`equinox-core`) | Unit tests (`src/main.rs`) | 111 | 0 | **PASS** |
| `crates/equinox_consensus` | Unit tests | 5 | 0 | **PASS** |
| `crates/equinox_crypto` | Unit tests | 6 | 0 | **PASS** |
| `crates/equinox_storage` | Unit tests | 5 | 0 | **PASS** |
| `crates/equinox_network` | Unit tests | 8 | 0 | **PASS** |
| `crates/equinox_wallet` | Unit tests | 4 | 0 | **PASS** |
| `crates/equinox_rpc` | Unit tests | 4 | 0 | **PASS** |
| `crates/equinox_node` | Unit + P2P + RPC tests | 54 | 0 | **PASS** |
| `crates/equinox_gateway` | Lib unit (17) + Integration (8) | 25 | 0 | **PASS** |
| **Total** | **All 9 workspace manifests** | **222** | **0** | **100% PASS** |

### 2. A-to-Z Live `equinox_node` Daemon Smoke-Test (Temp Data Directory)

Executed against compiled `crates/equinox_node/target/debug/equinox_node.exe` (`run --testnet --auto-seal`) driven over live HTTP JSON-RPC (`127.0.0.1:62778` / P2P `62779`) inside an isolated temporary data directory:

1. **Boot & Genesis / Hard-Cap Verification:** Verified `eqx_getChainInfo` (`chain_id = 9333`, `height = 0`), `eqx_getBlockByHeight(0)`, `eqx_getSupplyInfo` (`max_supply_atomic = 2100000000000000`), and REST `GET /api/v1/total_supply` (`21000000.00000000`).
2. **Transaction Submission & Block Confirmation:** Funded Alice via `eqx_faucet` (`1,000,000,000` teqi), built & signed canonical Ed25519 v2 UTXO transaction paying `400,000,000` teqi to Bob, `599,990,000` teqi change to Alice, and `10,000` eqi/teqi fee, submitted via `eqx_sendRawTransaction` (`txid`: `e7efd423346eec74abfab80d1b8aed7823b6154487bddda7ec80b3cd3ad79933`), and verified `CONFIRMED` in Block `#1` with exact confirmed balances (`Bob = 400000000`, `Alice = 599990000`).
3. **Adversarial Double-Spend & Malformed RPC Rejection:** Resubmitted the spent tx and crafted a fresh signed tx re-spending the spent faucet `OutPoint` (both rejected with JSON-RPC errors), verified `{malformed_json` returned JSON-RPC error, and verified HTTP duplicate `Content-Length` smuggling probe returned `400 Bad Request`.
4. **Shutdown, Restart & Persistence Verification:** Stopped the daemon, restarted a fresh `equinox_node.exe` process on the same temporary `.wal`/`.blocks` directory (`127.0.0.1` new ephemeral ports), and verified `height >= 1`, `Bob = 400000000`, `Alice = 599990000`, and both `eqx_getAddressUtxos` records matched 100%.
5. **Cleanup:** Terminated all temporary `equinox_node` child processes and removed all temporary data directories cleanly.
