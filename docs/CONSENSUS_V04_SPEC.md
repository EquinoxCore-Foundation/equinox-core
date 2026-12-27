# Equinox Core — Consensus v0.4 Specification

This document summarizes the deterministic state-commitment, script versioning, and anti-dust consensus rules enforced across `equinox_consensus`, `equinox_crypto`, `equinox_storage`, `equinox_wallet`, `equinox_node`, `equinox_rpc`, `equinox_network`, `equinox_gateway`, and the root L1 core (`src/`).

---

## 1. Deterministic Post-Block `utxo_root` (BLAKE3 Merkle Commitment)

Every block header commits to the **post-block** UTXO set via a 32-byte BLAKE3 Merkle root (`utxo_root`), computed **after** applying all block transactions (including coinbase outputs) and **before** PoW sealing / state commit.

### Domain Separation Tags
| Tag | Constant | Purpose |
| :--- | :--- | :--- |
| Empty UTXO set | `b"EQX_UTXO_EMPTY_V1"` | Leaf-free root: `BLAKE3("EQX_UTXO_EMPTY_V1")` |
| UTXO leaf | `b"EQX_UTXO_LEAF_V1"` | `BLAKE3("EQX_UTXO_LEAF_V1" \|\| txid[32] \|\| vout.to_be_bytes()[4] \|\| canonical_utxo_bytes)` |
| Internal node | `b"EQX_UTXO_NODE_V1"` | `BLAKE3("EQX_UTXO_NODE_V1" \|\| left[32] \|\| right[32])` |

### Canonical Ordering & Odd-Node Rule
1. Every live `(OutPoint, UtxoEntry/TxOutput)` is inserted into a `BTreeMap` keyed by `(txid: [u8; 32], vout.to_be_bytes(): [u8; 4])` so the commitment is 100% independent of `HashMap` iteration order or insertion order.
2. Leaves are reduced pairwise bottom-up; if a level has an odd number of nodes, the trailing node is duplicated (`right = left`) before hashing with `EQX_UTXO_NODE_V1`.
3. Block producers and auto-sealers compute `utxo_root` over the staged post-block UTXO set prior to PoW mining; validators and P2P sync reject any block whose header `utxo_root` differs from the deterministic post-block `compute_utxo_root` (constant-time equality), penalizing the peer and leaving state rolled back.

---

## 2. `ScriptVersion` Table & Fail-Closed Domain Isolation

`ScriptVersion` binds every UTXO and signing pre-image to an explicit execution version:

| Value | Variant | Cryptographic Scheme | Status |
| :---: | :--- | :--- | :--- |
| `0` | Reserved / Invalid | — | **Fail-closed rejected** (decode, mempool, block, storage) |
| `1` | `ScriptVersion::V1Ed25519` | Classical Ed25519 (`P2PKH`, `MultiSig`, `Timelock`, `Escrow`) | **Active** |
| `2` | `ScriptVersion::V2HybridPq` | Hybrid Ed25519 + NIST FIPS 204 ML-DSA-44 (`HybridP2PKH`) | **Active** |
| `3..=255` | Unassigned / Future | — | **Fail-closed rejected** (decode, mempool, block, storage) |

- **Signing Domain Separation:** The 1-byte `ScriptVersion` is embedded directly in the domain-separated signing pre-image (`domain_hash_with_script_version`).
- **Cross-Version Replay Guard:** A `V1Ed25519` proof cannot spend a `V2HybridPq` UTXO, and a `V2HybridPq` proof cannot spend a `V1Ed25519` UTXO.

---

## 3. Anti-Dust Rule (`MIN_UTXO_DUST_EQI`) & Supply Conservation

| Parameter | Value | Meaning |
| :--- | :--- | :--- |
| `EQI_PER_EQX` | `100_000_000` | Atomic units (`eqi` / `teqi`) per `1 EQX` |
| `MIN_UTXO_DUST_EQI` | `1_000` | Minimum spendable output value (`0.00001000 EQX`) |
| `MAX_SUPPLY_EQI` | `2_100_000_000_000_000` | Hard supply cap (`21,000,000 EQX`) |

1. **Consensus & Mempool Enforcement:** Any lock/spendable `TxOutput` with `value < MIN_UTXO_DUST_EQI` (`< 1,000 eqi`) is rejected before entering the mempool, during transaction decoding, and during block validation. (Zero-value `OP_RETURN` `DataAnchor` outputs remain permitted because they do not enter the UTXO set.)
2. **Wallet Sub-Dust Change Folding:** When constructing a transaction whose raw change satisfies `0 < raw_change < MIN_UTXO_DUST_EQI`, the wallet folds `raw_change` into `fee_atomic` instead of emitting a dust output (`total_outputs + fee_atomic == total_inputs`), preventing coin burn and preserving the `MAX_SUPPLY_EQI` accounting invariant.

---

## 4. Storage Versioning & Read-Only RPC Exposure

- **Storage Format Guards:** `.wal` (`EQXW` / `EQXD` / `EQXR` with 46-byte `UtxoEntry`), `.blocks` (`EQXB` with 174-byte post-`utxo_root` `FullBlock` header), and `blk00000.dat` return explicit format/version mismatch errors on legacy/incompatible files rather than panicking or silently wiping data, while continuing to auto-heal torn crash tails at EOF.
- **Read-Only Telemetry:** `/health`, `eqx_getChainInfo`, `eqx_getBlockByHeight`, and `getblockheader` / `eqx_getBlockHeader` expose `utxo_root` (hex), `min_utxo_dust_eqi`, and `script_versions` (`[1, 2]`) read-only for EquinoxScan and wallets.
