#![forbid(unsafe_code)]

pub mod cache;
pub mod engine;
pub mod types;
pub mod wal;

use std::io;
use crate::types::OutPoint;

#[derive(Debug)]
pub enum StorageError {
    Io(io::Error),
    CorruptEncoding,
    UnsupportedFormatVersion(String),
    FrameTooLarge,
    CorruptSnapshot,
    HeightMismatch { expected: u64, got: u64 },
    MissingUtxo(OutPoint),
    DoubleSpendInBlock(OutPoint),
    DuplicateOutput(OutPoint),
}

impl From<io::Error> for StorageError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::UtxoStorageEngine;
    use crate::types::{OutPoint, UtxoEntry, WriteBatch};
    use std::fs::{self, OpenOptions};
    use std::io::Write;
    use std::path::PathBuf;
    use std::time::{Instant, SystemTime, UNIX_EPOCH};

    fn temp_path(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("eqx_storage_{}_{}.dat", tag, nanos))
    }

    fn make_op(id: u32) -> OutPoint {
        let mut txid = [0u8; 32];
        txid[0..4].copy_from_slice(&id.to_le_bytes());
        OutPoint { txid, vout: 0 }
    }

    fn make_entry(val: u128, height: u64) -> UtxoEntry {
        UtxoEntry {
            value_atomic: val,
            script_hash160: [0x21u8; 20],
            height,
            is_coinbase: height == 0,
            script_version: equinox_consensus::ScriptVersion::V1Ed25519 as u8,
        }
    }

    #[test]
    fn test_atomic_rollback_on_double_spend() {
        let wal = temp_path("atomic");
        let mut eng = UtxoStorageEngine::open(&wal, 64, true).unwrap();

        let op1 = make_op(1);
        let op2 = make_op(2);
        let genesis = WriteBatch {
            height: 0,
            block_hash: [1u8; 32],
            spends: vec![],
            creates: vec![(op1, make_entry(500, 0)), (op2, make_entry(500, 0))],
        };
        eng.apply_block_batch(&genesis).unwrap();

        // Malicious block tries to double-spend op1 in the same block
        let bad_block = WriteBatch {
            height: 1,
            block_hash: [2u8; 32],
            spends: vec![op1, op1],
            creates: vec![(make_op(99), make_entry(1000, 1))],
        };
        assert!(matches!(
            eng.apply_block_batch(&bad_block),
            Err(StorageError::DoubleSpendInBlock(_))
        ));

        // State must remain completely untouched at height 0
        assert_eq!(eng.tip_height(), 0);
        assert_eq!(eng.utxo_count(), 2);
        assert!(eng.get_utxo(&op1).is_some());
        assert!(eng.get_utxo(&make_op(99)).is_none());

        let _ = fs::remove_file(wal);
    }

    #[test]
    fn test_wal_power_cut_crash_recovery_and_truncation() {
        let wal = temp_path("crash");
        {
            let mut eng = UtxoStorageEngine::open(&wal, 64, true).unwrap();
            eng.apply_block_batch(&WriteBatch {
                height: 0,
                block_hash: [10u8; 32],
                spends: vec![],
                creates: vec![(make_op(1), make_entry(1_000_000, 0))],
            })
            .unwrap();
            eng.apply_block_batch(&WriteBatch {
                height: 1,
                block_hash: [11u8; 32],
                spends: vec![make_op(1)],
                creates: vec![(make_op(2), make_entry(999_000, 1))],
            })
            .unwrap();
        }

        // Simulate power loss corrupting trailing bytes at EOF
        {
            let mut f = OpenOptions::new().append(true).open(&wal).unwrap();
            f.write_all(b"EQXW\x99\x00\x00\x00CORRUPTED_PARTIAL_WRITE").unwrap();
            f.sync_data().unwrap();
        }

        // Re-open engine: must auto-heal tail and recover exact height 1 state
        let mut recovered = UtxoStorageEngine::open(&wal, 64, true).unwrap();
        assert!(recovered.healed_tail_on_open());
        assert_eq!(recovered.tip_height(), 1);
        assert!(recovered.get_utxo(&make_op(1)).is_none());
        assert_eq!(recovered.get_utxo(&make_op(2)).unwrap().value_atomic, 999_000);

        let _ = fs::remove_file(wal);
    }

    #[test]
    fn test_bounded_lru_cache_prevents_ram_leak() {
        let wal = temp_path("lru");
        let mut eng = UtxoStorageEngine::open(&wal, 50, false).unwrap();

        let creates: Vec<_> = (0..500u32)
            .map(|i| (make_op(i), make_entry(100 + i as u128, 0)))
            .collect();
        eng.apply_block_batch(&WriteBatch {
            height: 0,
            block_hash: [3u8; 32],
            spends: vec![],
            creates,
        })
        .unwrap();

        // Backing store has all 500 UTXOs, but hot LRU cache strictly capped at 50
        assert_eq!(eng.utxo_count(), 500);
        assert_eq!(eng.cache_len(), 50);

        // Fetching evicted item #0 still works cleanly without exceeding cap
        assert_eq!(eng.get_utxo(&make_op(0)).unwrap().value_atomic, 100);
        assert_eq!(eng.cache_len(), 50);

        let _ = fs::remove_file(wal);
    }

    #[test]
    fn test_deterministic_snapshot_export_and_verify() {
        let wal = temp_path("snap_wal");
        let snap = temp_path("snap_file");
        let mut eng = UtxoStorageEngine::open(&wal, 128, false).unwrap();

        eng.apply_block_batch(&WriteBatch {
            height: 0,
            block_hash: [42u8; 32],
            spends: vec![],
            creates: vec![
                (make_op(7), make_entry(700, 0)),
                (make_op(3), make_entry(300, 0)),
            ],
        })
        .unwrap();

        let exported_root = eng.export_snapshot(&snap).unwrap();
        let (verified_root, tip_h, count) = UtxoStorageEngine::verify_snapshot(&snap).unwrap();
        assert_eq!(exported_root, verified_root);
        assert_eq!(tip_h, 0);
        assert_eq!(count, 2);

        let _ = fs::remove_file(wal);
        let _ = fs::remove_file(snap);
    }

    #[test]
    fn test_high_iops_10000_utxo_stress_benchmark() {
        let wal = temp_path("iops");
        let mut eng = UtxoStorageEngine::open(&wal, 2_048, false).unwrap();

        let start = Instant::now();
        let mut next_id = 0u32;
        // 100 blocks x 100 outputs = 10,000 UTXOs created and verified
        for h in 0..100u64 {
            let mut creates = Vec::with_capacity(100);
            for _ in 0..100 {
                creates.push((make_op(next_id), make_entry(1_000, h)));
                next_id += 1;
            }
            eng.apply_block_batch(&WriteBatch {
                height: h,
                block_hash: [h as u8; 32],
                spends: vec![],
                creates,
            })
            .unwrap();
        }
        let elapsed = start.elapsed();
        assert_eq!(eng.utxo_count(), 10_000);
        assert!(eng.cache_len() <= 2_048);
        assert!(elapsed.as_secs() < 5);

        let _ = fs::remove_file(wal);
    }

    #[test]
    fn test_redteam_p2_wal_partial_write_and_corrupt_snapshot_recovery() {
        let wal = temp_path("redteam_wal");
        let snap = temp_path("redteam_snap");
        {
            let mut eng = UtxoStorageEngine::open(&wal, 128, true).unwrap();
            eng.apply_block_batch(&WriteBatch {
                height: 0,
                block_hash: [7u8; 32],
                spends: vec![],
                creates: vec![(make_op(1), make_entry(500, 0))],
            })
            .unwrap();
            eng.export_snapshot(&snap).unwrap();
        }

        // Flip checksum bit inside exported snapshot -> must fail verification
        let mut snap_bytes = fs::read(&snap).unwrap();
        let last = snap_bytes.len() - 1;
        snap_bytes[last] ^= 0xFF;
        fs::write(&snap, &snap_bytes).unwrap();
        assert!(UtxoStorageEngine::verify_snapshot(&snap).is_err());

        // Simulate crash mid-write in WAL: partial garbage header + corrupt CRC frame
        {
            let mut f = fs::OpenOptions::new().append(true).open(&wal).unwrap();
            std::io::Write::write_all(&mut f, b"EQXW\x08\x00\x00\x00\xFF\xFF\xFF\xFFabcd").unwrap();
        }
        let mut reopened = UtxoStorageEngine::open(&wal, 128, true).unwrap();
        assert!(reopened.healed_tail_on_open());
        assert_eq!(reopened.utxo_count(), 1);
        assert_eq!(reopened.get_utxo(&make_op(1)).unwrap().value_atomic, 500);

        let _ = fs::remove_file(wal);
        let _ = fs::remove_file(snap);
    }

    #[test]
    fn test_compute_utxo_root_order_independent_and_script_version_fail_closed() {
        let wal1 = temp_path("root1");
        let wal2 = temp_path("root2");
        let mut eng1 = UtxoStorageEngine::open(&wal1, 64, false).unwrap();
        let mut eng2 = UtxoStorageEngine::open(&wal2, 64, false).unwrap();

        let empty_root = eng1.compute_utxo_root();
        assert_eq!(
            empty_root,
            equinox_consensus::compute_utxo_root(std::iter::empty::<([u8; 32], u32, &[u8])>())
        );

        let items = vec![
            (make_op(10), make_entry(1_000, 0)),
            (make_op(2), make_entry(2_000, 0)),
            (make_op(99), make_entry(3_000, 0)),
        ];
        eng1.apply_block_batch(&WriteBatch {
            height: 0,
            block_hash: [1u8; 32],
            spends: vec![],
            creates: items.clone(),
        })
        .unwrap();
        eng2.apply_block_batch(&WriteBatch {
            height: 0,
            block_hash: [1u8; 32],
            spends: vec![],
            creates: items.into_iter().rev().collect(),
        })
        .unwrap();
        assert_eq!(eng1.compute_utxo_root(), eng2.compute_utxo_root());

        // Unsupported script_version (0 and 3) MUST fail-closed on decode
        let mut raw = Vec::new();
        make_entry(1_000, 0).encode(&mut raw);
        let mut bad0 = raw.clone();
        bad0[45] = 0;
        assert!(matches!(
            UtxoEntry::decode(&bad0),
            Err(StorageError::CorruptEncoding)
        ));
        let mut bad3 = raw;
        bad3[45] = 3;
        assert!(matches!(
            UtxoEntry::decode(&bad3),
            Err(StorageError::CorruptEncoding)
        ));

        let _ = fs::remove_file(wal1);
        let _ = fs::remove_file(wal2);
    }

    #[test]
    fn test_legacy_wal_format_returns_clear_version_error_without_panic() {
        // 1. Unrecognized magic at offset 0 returns UnsupportedFormatVersion and does NOT wipe file
        let wal_bad_magic = temp_path("legacy_magic");
        fs::write(&wal_bad_magic, b"OLD_WAL_V0_DATA_BYTES").unwrap();
        let res = UtxoStorageEngine::open(&wal_bad_magic, 64, false);
        assert!(matches!(res, Err(StorageError::UnsupportedFormatVersion(_))));
        assert_eq!(fs::read(&wal_bad_magic).unwrap(), b"OLD_WAL_V0_DATA_BYTES");
        let _ = fs::remove_file(&wal_bad_magic);

        // 2. Valid EQXW header + valid CRC32 but legacy 45-byte UtxoEntry payload (missing script_version)
        let wal_legacy_entry = temp_path("legacy_entry");
        let mut legacy_payload = Vec::new();
        legacy_payload.extend_from_slice(&0u64.to_le_bytes()); // height
        legacy_payload.extend_from_slice(&[0x11u8; 32]); // block_hash
        legacy_payload.extend_from_slice(&0u32.to_le_bytes()); // 0 spends
        legacy_payload.extend_from_slice(&1u32.to_le_bytes()); // 1 create
        legacy_payload.extend_from_slice(&[0x22u8; 32]); // txid
        legacy_payload.extend_from_slice(&0u32.to_le_bytes()); // vout
        // 45-byte legacy UtxoEntry (16 + 20 + 8 + 1 = 45 bytes, no script_version)
        legacy_payload.extend_from_slice(&1_000u128.to_le_bytes());
        legacy_payload.extend_from_slice(&[0x33u8; 20]);
        legacy_payload.extend_from_slice(&0u64.to_le_bytes());
        legacy_payload.push(1);
        let crc = crc32fast::hash(&legacy_payload);
        let mut frame = Vec::new();
        frame.extend_from_slice(&crate::wal::WAL_MAGIC);
        frame.extend_from_slice(&(legacy_payload.len() as u32).to_le_bytes());
        frame.extend_from_slice(&crc.to_le_bytes());
        frame.extend_from_slice(&legacy_payload);
        fs::write(&wal_legacy_entry, &frame).unwrap();

        let res2 = UtxoStorageEngine::open(&wal_legacy_entry, 64, false);
        assert!(matches!(res2, Err(StorageError::UnsupportedFormatVersion(_))));
        assert_eq!(fs::read(&wal_legacy_entry).unwrap(), frame);
        let _ = fs::remove_file(&wal_legacy_entry);
    }

    #[test]
    fn test_preview_utxo_root_and_rollback_eqxr_replay() {
        use crate::types::RollbackBatch;

        let wal = temp_path("preview_rollback");
        let mut eng = UtxoStorageEngine::open(&wal, 64, true).unwrap();

        let op0 = make_op(1);
        let e0 = make_entry(5_000, 0);
        eng.apply_block_batch(&WriteBatch {
            height: 0,
            block_hash: [0x10u8; 32],
            spends: vec![],
            creates: vec![(op0, e0)],
        })
        .unwrap();
        let root0 = eng.compute_utxo_root();

        let op1 = make_op(2);
        let e1 = make_entry(4_000, 1);
        let preview_root1 = eng.preview_utxo_root(&[op0], &[(op1, e1)]).unwrap();
        // Storage must remain untouched after preview
        assert_eq!(eng.compute_utxo_root(), root0);
        assert!(eng.get_utxo(&op0).is_some());

        eng.apply_block_batch(&WriteBatch {
            height: 1,
            block_hash: [0x11u8; 32],
            spends: vec![op0],
            creates: vec![(op1, e1)],
        })
        .unwrap();
        assert_eq!(eng.compute_utxo_root(), preview_root1);

        // Rollback block 1 via EQXR frame
        eng.rollback_to_tip(&RollbackBatch {
            target_height: 0,
            target_hash: [0x10u8; 32],
            removals: vec![op1],
            restores: vec![(op0, e0)],
        })
        .unwrap();
        assert_eq!(eng.tip_height(), 0);
        assert_eq!(eng.compute_utxo_root(), root0);
        drop(eng);

        // Re-open WAL: replaying EQXW(0) -> EQXW(1) -> EQXR(0) restores exact root0
        let reopened = UtxoStorageEngine::open(&wal, 64, true).unwrap();
        assert_eq!(reopened.tip_height(), 0);
        assert_eq!(reopened.compute_utxo_root(), root0);

        let _ = fs::remove_file(&wal);
    }
}
