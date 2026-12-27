#![forbid(unsafe_code)]

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::types::{RollbackBatch, WriteBatch};
use crate::StorageError;

pub const WAL_MAGIC: [u8; 4] = *b"EQXW";
pub const DEX_DELTA_MAGIC: [u8; 4] = *b"EQXD";
pub const ROLLBACK_MAGIC: [u8; 4] = *b"EQXR";
pub const MAX_FRAME_BYTES: usize = 32 * 1024 * 1024; // 32 MiB hard limit per block batch

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WalRecord {
    Block(WriteBatch),
    DexDelta(WriteBatch),
    Rollback(RollbackBatch),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FrameKind {
    Block,
    DexDelta,
    Rollback,
}

pub struct WalFile {
    path: PathBuf,
    file: File,
}

impl WalFile {
    /// Opens WAL, validates every frame via CRC32, rejects incompatible/legacy format files cleanly,
    /// and auto-truncates any partial power-cut tail.
    pub fn open(path: impl AsRef<Path>) -> Result<(Self, Vec<WalRecord>, bool), StorageError> {
        let path_buf = path.as_ref().to_path_buf();
        let mut file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .open(&path_buf)?;

        let mut raw = Vec::new();
        file.read_to_end(&mut raw)?;

        let mut offset = 0usize;
        let mut records = Vec::new();

        while offset < raw.len() {
            if offset + 12 > raw.len() {
                if offset == 0 && raw.len() >= 4 {
                    let m = &raw[0..4];
                    if m != WAL_MAGIC && m != DEX_DELTA_MAGIC && m != ROLLBACK_MAGIC {
                        return Err(StorageError::UnsupportedFormatVersion(
                            "Unrecognized legacy WAL file magic; resync required".to_string(),
                        ));
                    }
                }
                break;
            }
            let magic = &raw[offset..offset + 4];
            let kind = if magic == WAL_MAGIC {
                FrameKind::Block
            } else if magic == DEX_DELTA_MAGIC {
                FrameKind::DexDelta
            } else if magic == ROLLBACK_MAGIC {
                FrameKind::Rollback
            } else {
                if offset == 0 {
                    return Err(StorageError::UnsupportedFormatVersion(
                        "Unrecognized or legacy WAL file format/magic; resync required".to_string(),
                    ));
                }
                break;
            };
            let len = u32::from_le_bytes([
                raw[offset + 4],
                raw[offset + 5],
                raw[offset + 6],
                raw[offset + 7],
            ]) as usize;
            let stored_crc = u32::from_le_bytes([
                raw[offset + 8],
                raw[offset + 9],
                raw[offset + 10],
                raw[offset + 11],
            ]);

            let Some(frame_end) = offset.checked_add(12).and_then(|n| n.checked_add(len)) else {
                break;
            };
            if len > MAX_FRAME_BYTES || frame_end > raw.len() {
                break;
            }
            let payload = &raw[offset + 12..frame_end];
            if crc32fast::hash(payload) != stored_crc {
                break;
            }
            // Checksum verified: if payload schema fails to decode, it is an incompatible/legacy WAL version
            // rather than a torn power-cut write — fail-closed instead of silently wiping history.
            match kind {
                FrameKind::Block => match WriteBatch::decode(payload) {
                    Ok(batch) => records.push(WalRecord::Block(batch)),
                    Err(_) => {
                        return Err(StorageError::UnsupportedFormatVersion(
                            "Incompatible WAL block record format/version; resync required"
                                .to_string(),
                        ));
                    }
                },
                FrameKind::DexDelta => match WriteBatch::decode(payload) {
                    Ok(batch) => records.push(WalRecord::DexDelta(batch)),
                    Err(_) => {
                        return Err(StorageError::UnsupportedFormatVersion(
                            "Incompatible WAL EQXD record format/version; resync required"
                                .to_string(),
                        ));
                    }
                },
                FrameKind::Rollback => match RollbackBatch::decode(payload) {
                    Ok(rb) => records.push(WalRecord::Rollback(rb)),
                    Err(_) => {
                        return Err(StorageError::UnsupportedFormatVersion(
                            "Incompatible WAL rollback record format/version; resync required"
                                .to_string(),
                        ));
                    }
                },
            }
            offset = frame_end;
        }

        let mut healed_corrupt_tail = false;
        if offset < raw.len() {
            file.set_len(offset as u64)?;
            file.sync_data()?;
            healed_corrupt_tail = true;
        }
        file.seek(SeekFrom::End(0))?;

        Ok((Self { path: path_buf, file }, records, healed_corrupt_tail))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn append_raw_frame(
        &mut self,
        magic: [u8; 4],
        payload: &[u8],
        sync_disk: bool,
    ) -> Result<(), StorageError> {
        if payload.len() > MAX_FRAME_BYTES {
            return Err(StorageError::FrameTooLarge);
        }
        let crc = crc32fast::hash(payload);

        let mut frame = Vec::with_capacity(12 + payload.len());
        frame.extend_from_slice(&magic);
        frame.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        frame.extend_from_slice(&crc.to_le_bytes());
        frame.extend_from_slice(payload);

        let start_len = self.file.seek(SeekFrom::End(0))?;
        let res = (|| -> Result<(), StorageError> {
            self.file.write_all(&frame)?;
            if sync_disk {
                self.file.sync_data()?;
            }
            Ok(())
        })();
        if let Err(e) = res {
            let _ = self.file.set_len(start_len);
            let _ = self.file.sync_data();
            return Err(e);
        }
        Ok(())
    }

    pub fn append_batch(&mut self, batch: &WriteBatch, sync_disk: bool) -> Result<(), StorageError> {
        let payload = batch.encode();
        self.append_raw_frame(WAL_MAGIC, &payload, sync_disk)
    }

    pub fn append_dex_delta(
        &mut self,
        spends: &[crate::types::OutPoint],
        creates: &[(crate::types::OutPoint, crate::types::UtxoEntry)],
        sync_disk: bool,
    ) -> Result<(), StorageError> {
        let batch = WriteBatch {
            height: 0,
            block_hash: [0u8; 32],
            spends: spends.to_vec(),
            creates: creates.to_vec(),
        };
        let payload = batch.encode();
        self.append_raw_frame(DEX_DELTA_MAGIC, &payload, sync_disk)
    }

    pub fn append_rollback(&mut self, rb: &RollbackBatch, sync_disk: bool) -> Result<(), StorageError> {
        let payload = rb.encode();
        self.append_raw_frame(ROLLBACK_MAGIC, &payload, sync_disk)
    }
}
