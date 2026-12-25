use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::atomic::{fence, Ordering};

use memmap2::{Mmap, MmapMut};

use crate::config::RecordKind;
use crate::RetraceError;

const SEG_MAGIC: &[u8; 8] = b"RTRC0001";
const REC_MAGIC: u32 = 0x5254_5246; // "RTRF"
const HEADER_SIZE: usize = 64;
const REC_HEADER_SIZE: usize = 32;
const SEG_NAMES: [&str; 2] = ["seg_0.rtr", "seg_1.rtr"];
/// Hard upper bound per rotating segment (64 MiB) to prevent oversized mmap DoS.
pub const MAX_SEGMENT_BYTES: usize = 64 * 1024 * 1024;
/// Hard upper bound on records decoded from a single segment to bound memory usage.
const MAX_RECORDS_PER_SEGMENT: usize = 200_000;

#[derive(Debug, Clone)]
pub struct StoredRecord {
    pub seq: u64,
    pub timestamp_ms: u64,
    pub kind: RecordKind,
    pub payload: Vec<u8>,
}

#[derive(Debug)]
pub struct RecoveryResult {
    pub records: Vec<StoredRecord>,
    pub recovered_segments: usize,
    pub skipped_corrupt_tail: bool,
}

/// Two-segment rotating memory-mapped ring buffer.
///
/// Writes go straight into kernel page cache via `mmap` (zero syscall per frame).
/// When the active segment fills up, the older segment is reset with `generation + 1`
/// and becomes active, preserving the just-filled segment intact for crash recovery.
pub struct RingStorage {
    dir: PathBuf,
    segment_size: usize,
    active_idx: usize,
    generation: u64,
    write_offset: usize,
    next_seq: u64,
    mmap: MmapMut,
}

impl RingStorage {
    pub fn open(dir: &Path, segment_size: usize) -> Result<Self, RetraceError> {
        let segment_size = segment_size.clamp(64 * 1024, MAX_SEGMENT_BYTES);
        fs::create_dir_all(dir)?;

        // Inspect existing segments so we continue monotonically after restart/crash.
        let mut best_idx = 0usize;
        let mut best_gen = 0u64;
        let mut best_is_empty = true;
        let mut highest_seq = 0u64;

        for (idx, name) in SEG_NAMES.iter().enumerate() {
            let p = dir.join(name);
            if let Ok((gen_id, recs, _)) = read_segment_file(&p) {
                if let Some(last) = recs.last() {
                    highest_seq = highest_seq.max(last.seq);
                }
                if gen_id > best_gen {
                    best_gen = gen_id;
                    best_idx = idx;
                    best_is_empty = recs.is_empty();
                }
            }
        }

        // Start a fresh active segment on open, keeping the previous non-empty segment
        // untouched so pre-crash history survives across restarts. If the newest segment
        // is already empty (e.g. rapid restart / crash loop before any frame was written),
        // reuse that empty slot rather than overwriting the older segment with history.
        let active_idx = if best_gen == 0 {
            0
        } else if best_is_empty {
            best_idx
        } else {
            1 - best_idx
        };
        let generation = best_gen + 1;
        let seg_path = dir.join(SEG_NAMES[active_idx]);
        let mmap = init_segment(&seg_path, segment_size, generation)?;
        mmap.flush_async().ok();

        Ok(Self {
            dir: dir.to_path_buf(),
            segment_size,
            active_idx,
            generation,
            write_offset: HEADER_SIZE,
            next_seq: highest_seq + 1,
            mmap,
        })
    }

    /// Returns `true` if appending `payload_len` bytes would trigger a segment rotation.
    pub fn would_rotate(&self, payload_len: usize) -> bool {
        let needed = align8(REC_HEADER_SIZE + payload_len);
        self.write_offset + needed + 4 > self.segment_size
    }

    /// Forces rotation to the alternate mmap segment.
    pub fn rotate(&mut self) -> Result<(), RetraceError> {
        self.mmap.flush_async().ok();
        self.active_idx = 1 - self.active_idx;
        self.generation += 1;
        let seg_path = self.dir.join(SEG_NAMES[self.active_idx]);
        self.mmap = init_segment(&seg_path, self.segment_size, self.generation)?;
        self.write_offset = HEADER_SIZE;
        Ok(())
    }

    /// Appends a record directly into the active mmap segment.
    /// Writes payload and CRC before publishing the 4-byte `RTRF` magic so an abrupt
    /// SIGKILL/crash mid-write is safely detected and ignored on recovery.
    pub fn append(
        &mut self,
        kind: RecordKind,
        timestamp_ms: u64,
        payload: &[u8],
    ) -> Result<u64, RetraceError> {
        let needed = align8(REC_HEADER_SIZE + payload.len());
        if HEADER_SIZE + needed + 4 > self.segment_size {
            return Err(RetraceError::RecordTooLarge {
                needed,
                capacity: self.segment_size,
            });
        }
        if self.would_rotate(payload.len()) {
            self.rotate()?;
        }

        let seq = self.next_seq;
        self.next_seq += 1;

        let off = self.write_offset;
        let mut header_body = [0u8; 24];
        header_body[0..8].copy_from_slice(&seq.to_le_bytes());
        header_body[8..16].copy_from_slice(&timestamp_ms.to_le_bytes());
        header_body[16] = kind as u8;
        header_body[20..24].copy_from_slice(&(payload.len() as u32).to_le_bytes());

        let mut hasher = crc32fast::Hasher::new();
        hasher.update(&header_body);
        hasher.update(payload);
        let crc = hasher.finalize();

        // Clear next slot's magic marker first so old bytes can't look valid
        let next_off = off + needed;
        if next_off + 4 <= self.segment_size {
            self.mmap[next_off..next_off + 4].fill(0);
        }

        // Write fields + CRC + payload BEFORE writing REC_MAGIC
        self.mmap[off + 4..off + 28].copy_from_slice(&header_body);
        self.mmap[off + 28..off + 32].copy_from_slice(&crc.to_le_bytes());
        self.mmap[off + 32..off + 32 + payload.len()].copy_from_slice(payload);

        // Zero any alignment padding bytes
        let pad_start = off + 32 + payload.len();
        if pad_start < next_off {
            self.mmap[pad_start..next_off].fill(0);
        }

        // Release fence before committing magic bytes
        fence(Ordering::Release);
        self.mmap[off..off + 4].copy_from_slice(&REC_MAGIC.to_le_bytes());

        self.write_offset = next_off;
        Ok(seq)
    }

    /// Asynchronously nudges the OS kernel to flush dirty pages to disk.
    pub fn flush_async(&self) {
        let _ = self.mmap.flush_async();
    }

    /// Synchronously flushes active mmap pages (e.g. before explicit export).
    pub fn flush_sync(&self) -> Result<(), RetraceError> {
        self.mmap.flush()?;
        Ok(())
    }

    /// Reads and recovers all valid records across both rotating segments in chronological order.
    pub fn recover_all(&self) -> Result<RecoveryResult, RetraceError> {
        recover_directory(&self.dir)
    }

    /// Clears both segments (e.g., after successfully uploading a crash replay).
    pub fn clear(&mut self) -> Result<(), RetraceError> {
        for name in &SEG_NAMES {
            let p = self.dir.join(name);
            if p.exists() {
                let _ = fs::remove_file(&p);
            }
        }
        self.active_idx = 0;
        self.generation += 1;
        let seg_path = self.dir.join(SEG_NAMES[self.active_idx]);
        self.mmap = init_segment(&seg_path, self.segment_size, self.generation)?;
        self.write_offset = HEADER_SIZE;
        Ok(())
    }
}

/// Recovers all valid records from a Retrace storage directory (works standalone after a crash
/// or from `retrace-cli` on a desktop machine).
pub fn recover_directory(dir: &Path) -> Result<RecoveryResult, RetraceError> {
    let mut segments: Vec<(u64, Vec<StoredRecord>, bool)> = Vec::new();

    for name in &SEG_NAMES {
        let p = dir.join(name);
        if !p.exists() {
            continue;
        }
        if let Ok(parsed) = read_segment_file(&p) {
            segments.push(parsed);
        }
    }

    segments.sort_by_key(|(gen_id, _, _)| *gen_id);

    let recovered_segments = segments.len();
    let mut skipped_corrupt_tail = false;
    let mut records = Vec::new();
    for (_, mut seg_recs, corrupt) in segments {
        skipped_corrupt_tail |= corrupt;
        records.append(&mut seg_recs);
    }

    Ok(RecoveryResult {
        records,
        recovered_segments,
        skipped_corrupt_tail,
    })
}

fn reject_symlink(path: &Path) -> Result<(), RetraceError> {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if meta.file_type().is_symlink() {
            return Err(RetraceError::CorruptData(format!(
                "refusing to follow symlink segment: {}",
                path.display()
            )));
        }
    }
    Ok(())
}

fn init_segment(path: &Path, size: usize, generation: u64) -> Result<MmapMut, RetraceError> {
    reject_symlink(path)?;
    let mut opts = OpenOptions::new();
    opts.read(true).write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts.open(path)?;
    file.set_len(size as u64)?;

    // SAFETY: We exclusively own this newly created/truncated regular segment file in our app directory.
    let mut mmap = unsafe { MmapMut::map_mut(&file)? };
    mmap[0..8].copy_from_slice(SEG_MAGIC);
    mmap[8..16].copy_from_slice(&generation.to_le_bytes());
    mmap[16..24].copy_from_slice(&(size as u64).to_le_bytes());
    mmap[24..HEADER_SIZE].fill(0);
    // Clear first record magic slot so an empty segment terminates cleanly on scan
    if size >= HEADER_SIZE + 4 {
        mmap[HEADER_SIZE..HEADER_SIZE + 4].fill(0);
    }
    Ok(mmap)
}

fn read_segment_file(path: &Path) -> Result<(u64, Vec<StoredRecord>, bool), RetraceError> {
    reject_symlink(path)?;
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(RetraceError::CorruptData("segment is not a regular file".into()));
    }
    if (meta.len() as usize) < HEADER_SIZE {
        return Err(RetraceError::CorruptData("segment smaller than header".into()));
    }
    if meta.len() > MAX_SEGMENT_BYTES as u64 {
        return Err(RetraceError::CorruptData(format!(
            "segment size {} exceeds maximum allowed {} bytes",
            meta.len(),
            MAX_SEGMENT_BYTES
        )));
    }
    // SAFETY: Read-only mmap of a bounded regular file for sequential CRC-verified scanning.
    let mmap = unsafe { Mmap::map(&file)? };
    if &mmap[0..8] != SEG_MAGIC {
        return Err(RetraceError::CorruptData("bad segment magic".into()));
    }
    let generation = u64::from_le_bytes(mmap[8..16].try_into().unwrap());
    let cap = (u64::from_le_bytes(mmap[16..24].try_into().unwrap()) as usize).min(mmap.len());

    let mut records = Vec::new();
    let mut off = HEADER_SIZE;
    let mut skipped_corrupt_tail = false;

    while off + REC_HEADER_SIZE <= cap {
        if records.len() >= MAX_RECORDS_PER_SEGMENT {
            skipped_corrupt_tail = true;
            break;
        }
        let magic = u32::from_le_bytes(mmap[off..off + 4].try_into().unwrap());
        if magic == 0 {
            // Normal clean end-of-log sentinel
            break;
        }
        if magic != REC_MAGIC {
            skipped_corrupt_tail = true;
            break;
        }

        let header_body = &mmap[off + 4..off + 28];
        let seq = u64::from_le_bytes(header_body[0..8].try_into().unwrap());
        let timestamp_ms = u64::from_le_bytes(header_body[8..16].try_into().unwrap());
        let Some(kind) = RecordKind::from_u8(header_body[16]) else {
            skipped_corrupt_tail = true;
            break;
        };
        let payload_len = u32::from_le_bytes(header_body[20..24].try_into().unwrap()) as usize;
        let stored_crc = u32::from_le_bytes(mmap[off + 28..off + 32].try_into().unwrap());

        let payload_end = match off.checked_add(REC_HEADER_SIZE).and_then(|v| v.checked_add(payload_len)) {
            Some(end) if end <= cap => end,
            _ => {
                skipped_corrupt_tail = true;
                break;
            }
        };

        let payload = &mmap[off + REC_HEADER_SIZE..payload_end];
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(header_body);
        hasher.update(payload);
        if hasher.finalize() != stored_crc {
            skipped_corrupt_tail = true;
            break;
        }

        records.push(StoredRecord {
            seq,
            timestamp_ms,
            kind,
            payload: payload.to_vec(),
        });

        off += align8(REC_HEADER_SIZE + payload_len);
    }

    Ok((generation, records, skipped_corrupt_tail))
}

#[inline]
fn align8(n: usize) -> usize {
    (n + 7) & !7
}
