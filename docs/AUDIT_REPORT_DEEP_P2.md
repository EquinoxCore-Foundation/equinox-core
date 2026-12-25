# Equinox Core — Deep Core Red-Team Audit Report (Phase 2)

> **Audit Scope:** Consensus, Chain Reorg & Supply Conservation, P2P Networking (Slowloris / Amplification / Eclipse / Noise_XX), Storage Crash Recovery (`.wal` / `.blocks` / Snapshots) & Cryptography Secret Hygiene, plus 600-Operation Randomized Invariant Stress Testing.  
> **Verification Baseline:** `232/232` Rust tests passing (`0` failed, `0` ignored) across all 9 workspace manifests via `cargo test --offline`.

---

## 1. Executive Summary

Acting as an adversarial Red-Team researcher against Equinox's core Layer-1 subsystems, we subjected consensus validation, fork choice / live reorgs, timelock boundaries (`unlock_height - 1`, `unlock_height`, `u64::MAX`), P2P Wire/Noise_XX handlers, flat-file / WAL crash recovery, and post-quantum / wallet secret zeroization to targeted exploits and a **600-operation randomized invariant state-machine test**.

Most critically, the randomized state-machine stress test uncovered a **Critical WAL Persistence / Node-Bricking Crash-Recovery Defect (`P2-01`)** in `equinox_storage`, where Testnet DeFi UTXO mutations (`apply_testnet_dex_utxo_delta`) were applied solely in RAM while later blocks spending those DEX UTXOs were persisted to `.wal`—causing `MissingUtxo` crashes on node restart. Alongside this Critical issue, we identified and fixed **2 High**, **2 Medium**, and **1 Low** severity vulnerabilities with minimal, consensus-safe surgical patches.

---

## 2. Red-Team Findings & Fixes by Severity

| ID | Severity | Component | Vulnerability & Exploit Condition | File(s) & Lines | Fix Applied | Regression / Proof |
|---|---|---|---|---|---|---|
| **P2-01** | **Critical** | Storage / WAL Crash Recovery (`equinox_storage`) | **Non-Durable DEX UTXO Deltas Brick Node on Crash Recovery:** `UtxoStorageEngine::apply_testnet_dex_utxo_delta` mutated `utxo_set` solely in RAM without writing a durable WAL record. When any later mined block spent a UTXO produced by a DEX swap or LP withdrawal and wrote `WriteBatch` to `.wal`, restarting `NodeState::bootstrap` failed with `StorageError::MissingUtxo`. | [wal.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_storage/src/wal.rs#L10-L135), [engine.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_storage/src/engine.rs#L43-L202) | Introduced `DEX_DELTA_MAGIC` (`EQXD`) WAL framing (`WalRecord::DexDelta`) alongside `WAL_MAGIC` (`EQXW`). `apply_testnet_dex_utxo_delta` durably logs `EQXD` with CRC32 + partial-write tail truncation before mutating memory, and `open_with_seed_utxos` replays block & DeFi deltas in exact chronological order. | `runtime::tests::test_redteam_p2_500_op_randomized_invariant_stress_and_crash_recovery` |
| **P2-02** | **High** | P2P Networking (`equinox_node/src/p2p_tcp.rs`) | **P2P Outbound Sync Bandwidth Amplification (~15,000x–37,500x):** `PeerRateLimiter` throttled only *inbound* bytes (`1 MiB/s`). Sending tiny `GetBlocks { max_count: 25 }` (~19 B) or `GetMempool` frames at 30 msgs/sec forced the node to serialize, Noise-encrypt, and transmit up to `1.5 MiB` per request (`>45 MB/s` outbound flood). | [p2p_tcp.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/p2p_tcp.rs#L221-L520) | Added per-peer `outbound_sync_budget: TokenBucket` (`4 MiB` burst, `2 MiB/s` sustained) gating `WireMessage::GetBlocks` and `WireMessage::GetMempool` responses; quota exhaustion logs `Misbehavior::RateLimitExceeded` and drops the abusive peer. | `p2p_tcp::tests::test_redteam_p2_amplification_malformed_and_cross_network_noise` |
| **P2-03** | **High** | Consensus / Live Reorg (`src/main.rs`) | **Unverified Mempool Re-Injection After Branch Rollback:** During `apply_synced_block_atomically` live chain reorgs, disconnected branch transactions were re-inserted into the mempool via `st.mempool.add_transaction`, bypassing verification against the winning branch's `utxo_set` and height—allowing transactions spending disconnected-only coinbases or winning-branch-spent UTXOs back into mempool. | [main.rs](file:///E:/equinox-core%200.2/equinox-core/src/main.rs#L992-L999) | Switched reorg mempool re-insertion to `st.mempool.add_transaction_verified(tx, &st.utxo_set, new_tip.height.saturating_add(1))`, rejecting orphaned/double-spent UTXO txs atomically. | `tests::test_live_chain_reorg_rollback_and_replay_with_undo_data` |
| **P2-04** | **Medium** | Consensus / Header Sync (`src/consensus/fork_choice.rs`) | **MTP-11 Time-Warp Header Staging Bypass:** `ForkResolver::insert_validated_candidate_header` only verified `header.timestamp >= parent.timestamp` rather than `> MTP-11`, enabling `BlockSyncEngine::process_incoming_headers` to stage time-warp side-fork headers prior to full-block validation. | [fork_choice.rs](file:///E:/equinox-core%200.2/equinox-core/src/consensus/fork_choice.rs#L238-L250) | Enforced `header.timestamp > compute_median_time_past(&recent_hdrs)` directly inside `insert_validated_candidate_header` before staging any header in `blocks_by_hash`. | `consensus::validator::tests::test_redteam_p2_consensus_headers_timelock_u64max_supply_and_reorg_guard` |
| **P2-05** | **Medium** | Cryptography Memory Hygiene (`pq_shield.rs`, `pq.rs`) | **Un-Zeroized ML-DSA-44 Stack Key Copy:** `MlDsa44KeyPair::sign_domain` copied the 2,560-byte ML-DSA-44 secret key into a fixed stack array (`sk_arr`) without calling `zeroize()` after key instantiation, leaving sensitive post-quantum key material on the stack frame. | [pq_shield.rs](file:///E:/equinox-core%200.2/equinox-core/src/crypto/pq_shield.rs#L211-L220), [pq.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_crypto/src/pq.rs#L65-L75) | Changed `sk_arr` to mutable and invoked `sk_arr.zeroize()` immediately after `PrivateKey::try_from_bytes`. | Audited across `KeyPair`, `SecretSeed`, `HDWallet`, `Slip10Key`, `WalletManager`, `NodeStaticKey`, `cipher.rs`, `mnemonic.rs`. |
| **P2-06** | **Low** | Storage / Session Persistence Ordering (`runtime.rs`, `wal.rs`) | **Disk Commit Ordering & WAL Partial-Write Rollback:** `apply_verified_block` persisted `.sessions` *after* `.blocks`/`.wal` commit (risking RAM/disk skew on I/O failure); `WalFile::append_batch` lacked in-session `set_len(start_len)` truncation if a partial write failed mid-flush. | [runtime.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_node/src/runtime.rs#L1139-L1158), [wal.rs](file:///E:/equinox-core%200.2/equinox-core/crates/equinox_storage/src/wal.rs#L105-L120) | Persisted `staged_sessions` atomically *before* `.blocks`/`.wal` writes, and added `start_len` truncate rollback in `WalFile::append_frame` on write/fsync errors. | `equinox_storage::tests::test_redteam_p2_wal_partial_write_and_corrupt_snapshot_recovery` |

---

## 3. Domain Audit Verification Summary

1. **Consensus, Reorg & Supply Conservation:**
   - **Headers / Timestamps / Difficulty:** Verified `validate_block_timestamp` enforces both strictly-greater-than `MTP-11` (`time-warp` blocked) and `+120s` future drift (`MAX_FUTURE_BLOCK_TIME_SECS`); verified ASERT integer 256-bit difficulty enforcement across `pow.rs` & `fork_choice.rs`.
   - **Supply & Coinbase Inflation:** `TokenomicsEngine::verify_block_conservation_of_value` and `NodeState::apply_verified_block` enforce `checked_*` u64/u128 arithmetic, reject `+1 eqi` over-minting above allowed subsidy + collected fees, and lock total supply at `<= 21,000,000 EQX` (`MAX_SUPPLY_EQI`).
   - **Timelocks & Vault Edges:** Verified `unlock_height - 1` rejects, exact `unlock_height` unlocks, `unlock_height == 0` script condition rejected (`LockCondition::validate`), and `u64::MAX` stays permanently locked across both `UtxoSet` and `equinox_node::script`.
2. **P2P Network Hardening (Slowloris, Eclipse, Framing, Handshake):**
   - **Slowloris:** `read_framed_blocking` & `read_framed_poll` enforce 10-second `read_exact_with_deadline` per frame, `10s` pre-Version handshake deadline, `60s` idle timeout, and `MAX_INBOUND_THREADS = 64` + `SlotGuard` RAII cleanup.
   - **Eclipse:** `ConnectionSlotManager` enforces `max_outbound = 8`, `max_inbound = 42`, `max_inbound_per_ip = 2`, `max_inbound_per_subnet = 3` (`/16` IPv4 / `/32` IPv6), and concentrates eviction on unauthenticated/multi-subnet peers (`PeerManager` also enforces `MAX_PEERS_PER_SUBNET = 3`).
   - **Noise_XX & Wire Isolation:** Verified `MAINNET_PROLOGUE` vs `TESTNET_NOISE_PROLOGUE` fails Noise_XX MAC authentication on step 2 and penalizes peer; verified `WIRE_MAGIC`, `PROTOCOL_VERSION`, `chain_id`, and `MAX_SYNC_PAYLOAD_BYTES` reject malformed/oversized frames cleanly with zero panics.
3. **Storage & Crypto Security:**
   - Verified `FlatFileStorage` (`blk*.dat` CRC/SHA256d), `WalFile` (`EQXW`/`EQXD` CRC32), `.blocks` (`EQXB` CRC32), and atomic `.tmp -> fsync -> rename` snapshots self-heal partial tail writes and reject bit-flipped checksums cleanly.
   - Verified no weak RNGs (`thread_rng` / `StdRng`) exist (`OsRng` everywhere), no secret values are formatted into `Debug`, `Display`, or log macros, and Bearer/admin/checksum comparisons use `subtle::ConstantTimeEq`.

---

## 4. 600-Op Randomized Invariant Stress Test & Workspace Results

- **Stress Test (`runtime::tests::test_redteam_p2_500_op_randomized_invariant_stress_and_crash_recovery`):**
  - Executed **600 deterministically seeded pseudo-random operations** mixing valid P2PKH transfers, `Timelock` spends (`unlock_height - 1`, `unlock_height`, `u64::MAX`), adversarial wrong-key/wrong-`chain_id`/zero-value/double-spend TX injections, mined blocks, signed AMM `add_liquidity`/`remove_liquidity`/`swap`, cross-user DeFi burn attempts, expired Launchpad payloads, followed by simulated mid-file `.wal` & `.blocks` crash truncation + garbage tail append + full node restart.
  - **Invariants verified at all 600/600 steps:** `circulating_supply <= MAX_SUPPLY_ATOMIC`, zero-value UTXOs never created, `k_after >= k_before` preserved on all AMM swaps, zero phantom funds or double-spends, zero panics, and clean post-crash node recovery.

### Final Offline Test Run Across All 9 Workspace Manifests

| Crate | Manifest | Observed Result |
|---|---|---|
| `equinox-core` | `Cargo.toml` | **115 passed, 0 failed, 0 ignored** (`BypassSandbox: true` for local TCP tests) |
| `equinox_node` | `crates/equinox_node/Cargo.toml` | **57 passed, 0 failed, 0 ignored** (`BypassSandbox: true` for local TCP tests) |
| `equinox_gateway` | `crates/equinox_gateway/Cargo.toml` | **26 passed, 0 failed, 0 ignored** (`18` lib unit + `8` integration) |
| `equinox_consensus` | `crates/equinox_consensus/Cargo.toml` | **5 passed, 0 failed, 0 ignored** (sandboxed) |
| `equinox_crypto` | `crates/equinox_crypto/Cargo.toml` | **6 passed, 0 failed, 0 ignored** (sandboxed) |
| `equinox_network` | `crates/equinox_network/Cargo.toml` | **8 passed, 0 failed, 0 ignored** (sandboxed) |
| `equinox_rpc` | `crates/equinox_rpc/Cargo.toml` | **5 passed, 0 failed, 0 ignored** (sandboxed) |
| `equinox_storage` | `crates/equinox_storage/Cargo.toml` | **6 passed, 0 failed, 0 ignored** (sandboxed) |
| `equinox_wallet` | `crates/equinox_wallet/Cargo.toml` | **4 passed, 0 failed, 0 ignored** (sandboxed) |
| **Workspace Total** | **All 9 Manifests** | **232 passed, 0 failed, 0 ignored (100% Pass)** |
