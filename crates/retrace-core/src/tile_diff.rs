use crate::config::RecordKind;
use crate::RetraceError;

/// Maximum decoded frame dimension accepted from untrusted `.rtr` replay segments.
pub const MAX_DECODED_DIM: u32 = 4096;
/// Maximum uncompressed record size (32 MiB) to defeat LZ4 decompression OOM bombs.
pub const MAX_UNCOMPRESSED_RECORD_BYTES: usize = 32 * 1024 * 1024;

fn decompress_bounded(payload: &[u8]) -> Result<Vec<u8>, RetraceError> {
    if payload.len() < 4 {
        return Err(RetraceError::CorruptData(
            "compressed payload shorter than 4-byte length prefix".into(),
        ));
    }
    let uncompressed_len = u32::from_le_bytes(payload[0..4].try_into().unwrap()) as usize;
    if uncompressed_len > MAX_UNCOMPRESSED_RECORD_BYTES {
        return Err(RetraceError::CorruptData(format!(
            "uncompressed record size {uncompressed_len} exceeds safety limit {MAX_UNCOMPRESSED_RECORD_BYTES}"
        )));
    }
    lz4_flex::block::decompress(&payload[4..], uncompressed_len)
        .map_err(|e| RetraceError::CorruptData(format!("lz4 decompress: {e}")))
}

/// Metadata for an encoded frame whose compressed bytes live inside [`TileEncoder`]'s scratch buffer.
#[derive(Debug, Clone, Copy)]
pub struct EncodedMeta {
    pub kind: RecordKind,
    pub dirty_tiles: u32,
    pub total_tiles: u32,
    pub payload_len: usize,
}

/// Dirty bounding box `(x0, y0, x1, y1)` in pixel coordinates (`x1`/`y1` exclusive).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DirtyRect {
    pub x0: u32,
    pub y0: u32,
    pub x1: u32,
    pub y1: u32,
}

impl DirtyRect {
    pub fn full(width: u32, height: u32) -> Self {
        Self {
            x0: 0,
            y0: 0,
            x1: width,
            y1: height,
        }
    }

    pub fn union(&mut self, other: DirtyRect) {
        self.x0 = self.x0.min(other.x0);
        self.y0 = self.y0.min(other.y0);
        self.x1 = self.x1.max(other.x1);
        self.y1 = self.y1.max(other.y1);
    }
}

/// Zero-allocation tile diff & LZ4 encoder.
/// Reuses `dirty_coords`, `raw_scratch`, and `lz4_scratch` across every frame so the hot path
/// performs zero heap allocations once warmed up.
#[derive(Default)]
pub struct TileEncoder {
    dirty_coords: Vec<(u16, u16)>,
    raw_scratch: Vec<u8>,
    lz4_scratch: Vec<u8>,
}

impl TileEncoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the compressed payload bytes produced by the most recent [`encode`] call.
    #[inline]
    pub fn payload(&self, meta: EncodedMeta) -> &[u8] {
        &self.lz4_scratch[..meta.payload_len]
    }

    /// Compares `curr_rgb` against `prev_rgb` in `tile_size x tile_size` blocks and writes
    /// the LZ4-compressed keyframe or dirty-tile delta into internal scratch memory.
    pub fn encode(
        &mut self,
        curr_rgb: &[u8],
        prev_rgb: Option<&[u8]>,
        width: u32,
        height: u32,
        tile_size: u32,
        force_keyframe: bool,
    ) -> EncodedMeta {
        let ts = tile_size.max(8) as usize;
        let w = width as usize;
        let h = height as usize;
        let tiles_x = w.div_ceil(ts);
        let tiles_y = h.div_ceil(ts);
        let total_tiles = (tiles_x * tiles_y) as u32;

        if force_keyframe || prev_rgb.is_none_or(|p| p.len() != curr_rgb.len()) {
            return self.encode_keyframe(curr_rgb, width, height, total_tiles);
        }

        let prev = prev_rgb.unwrap();

        // Single vectorized memcmp fast-exit: skip tile loop entirely if frame is 100% identical!
        if curr_rgb == prev {
            return EncodedMeta {
                kind: RecordKind::HeartbeatSkip,
                dirty_tiles: 0,
                total_tiles,
                payload_len: 0,
            };
        }

        self.dirty_coords.clear();
        for ty in 0..tiles_y {
            let y0 = ty * ts;
            let y1 = (y0 + ts).min(h);
            for tx in 0..tiles_x {
                let x0 = tx * ts;
                let x1 = (x0 + ts).min(w);
                let row_bytes = (x1 - x0) * 3;

                let mut changed = false;
                for y in y0..y1 {
                    let off = (y * w + x0) * 3;
                    if curr_rgb[off..off + row_bytes] != prev[off..off + row_bytes] {
                        changed = true;
                        break;
                    }
                }
                if changed {
                    self.dirty_coords.push((tx as u16, ty as u16));
                }
            }
        }

        if self.dirty_coords.is_empty() {
            return EncodedMeta {
                kind: RecordKind::HeartbeatSkip,
                dirty_tiles: 0,
                total_tiles,
                payload_len: 0,
            };
        }

        // If >= 75% of tiles changed (e.g. screen navigation), emit a keyframe directly.
        if (self.dirty_coords.len() as u32) * 100 >= total_tiles * 75 {
            return self.encode_keyframe(curr_rgb, width, height, total_tiles);
        }

        self.raw_scratch.clear();
        self.raw_scratch.extend_from_slice(&(width as u16).to_le_bytes());
        self.raw_scratch.extend_from_slice(&(height as u16).to_le_bytes());
        self.raw_scratch.push(ts as u8);
        self.raw_scratch
            .extend_from_slice(&(self.dirty_coords.len() as u16).to_le_bytes());

        for &(tx, ty) in &self.dirty_coords {
            self.raw_scratch.extend_from_slice(&tx.to_le_bytes());
            self.raw_scratch.extend_from_slice(&ty.to_le_bytes());
            let x0 = (tx as usize) * ts;
            let y0 = (ty as usize) * ts;
            let x1 = (x0 + ts).min(w);
            let y1 = (y0 + ts).min(h);
            let row_bytes = (x1 - x0) * 3;
            for y in y0..y1 {
                let off = (y * w + x0) * 3;
                self.raw_scratch
                    .extend_from_slice(&curr_rgb[off..off + row_bytes]);
            }
        }

        let payload_len = self.compress_raw_into_lz4();
        EncodedMeta {
            kind: RecordKind::Delta,
            dirty_tiles: self.dirty_coords.len() as u32,
            total_tiles,
            payload_len,
        }
    }

    fn encode_keyframe(
        &mut self,
        curr_rgb: &[u8],
        width: u32,
        height: u32,
        total_tiles: u32,
    ) -> EncodedMeta {
        self.raw_scratch.clear();
        self.raw_scratch.reserve(4 + curr_rgb.len());
        self.raw_scratch.extend_from_slice(&(width as u16).to_le_bytes());
        self.raw_scratch.extend_from_slice(&(height as u16).to_le_bytes());
        self.raw_scratch.extend_from_slice(curr_rgb);
        let payload_len = self.compress_raw_into_lz4();
        EncodedMeta {
            kind: RecordKind::Keyframe,
            dirty_tiles: total_tiles,
            total_tiles,
            payload_len,
        }
    }

    /// Compresses `self.raw_scratch` into `self.lz4_scratch` with the 4-byte LE uncompressed
    /// size prefix (wire-compatible with `lz4_flex::block::decompress_size_prepended`) with 0 allocs.
    fn compress_raw_into_lz4(&mut self) -> usize {
        let raw_len = self.raw_scratch.len();
        let max_compressed = lz4_flex::block::get_maximum_output_size(raw_len);
        let needed = 4 + max_compressed;
        if self.lz4_scratch.len() < needed {
            self.lz4_scratch.resize(needed, 0);
        }
        self.lz4_scratch[0..4].copy_from_slice(&(raw_len as u32).to_le_bytes());
        let written = lz4_flex::block::compress_into(&self.raw_scratch, &mut self.lz4_scratch[4..])
            .expect("lz4 output buffer sized to maximum bound");
        4 + written
    }
}

/// Decodes a keyframe or dirty-tile delta payload into `canvas_rgb` and returns `(dirty_rect)`.
pub fn decode_frame_into_canvas(
    kind: RecordKind,
    payload: &[u8],
    canvas_rgb: &mut Vec<u8>,
    canvas_w: &mut u32,
    canvas_h: &mut u32,
) -> Result<Option<DirtyRect>, RetraceError> {
    match kind {
        RecordKind::Keyframe => {
            let raw = decompress_bounded(payload)?;
            if raw.len() < 4 {
                return Err(RetraceError::CorruptData("keyframe header too short".into()));
            }
            let w = u16::from_le_bytes([raw[0], raw[1]]) as u32;
            let h = u16::from_le_bytes([raw[2], raw[3]]) as u32;
            if w < 2 || h < 2 || w > MAX_DECODED_DIM || h > MAX_DECODED_DIM {
                return Err(RetraceError::CorruptData(format!(
                    "keyframe dimensions {w}x{h} outside allowed 2..={MAX_DECODED_DIM} bounds"
                )));
            }
            let expected = (w as usize)
                .checked_mul(h as usize)
                .and_then(|px| px.checked_mul(3))
                .ok_or_else(|| RetraceError::CorruptData("keyframe size overflow".into()))?;
            if raw.len() != 4 + expected {
                return Err(RetraceError::CorruptData(format!(
                    "keyframe size mismatch: got {}, expected {}",
                    raw.len() - 4,
                    expected
                )));
            }
            *canvas_w = w;
            *canvas_h = h;
            canvas_rgb.clear();
            canvas_rgb.extend_from_slice(&raw[4..]);
            Ok(Some(DirtyRect::full(w, h)))
        }
        RecordKind::Delta => {
            let raw = decompress_bounded(payload)?;
            if raw.len() < 7 {
                return Err(RetraceError::CorruptData("delta header too short".into()));
            }
            let w = u16::from_le_bytes([raw[0], raw[1]]) as u32;
            let h = u16::from_le_bytes([raw[2], raw[3]]) as u32;
            let ts = raw[4] as usize;
            let num_tiles = u16::from_le_bytes([raw[5], raw[6]]) as usize;
            let expected_canvas = (w as usize)
                .checked_mul(h as usize)
                .and_then(|px| px.checked_mul(3));
            if w != *canvas_w || h != *canvas_h || expected_canvas != Some(canvas_rgb.len()) {
                return Ok(None);
            }
            if ts == 0 {
                return Err(RetraceError::CorruptData("tile_size is 0".into()));
            }

            let mut cursor = 7usize;
            let mut min_x = w;
            let mut min_y = h;
            let mut max_x = 0u32;
            let mut max_y = 0u32;

            for _ in 0..num_tiles {
                if cursor + 4 > raw.len() {
                    return Err(RetraceError::CorruptData("truncated tile coord".into()));
                }
                let tx = u16::from_le_bytes([raw[cursor], raw[cursor + 1]]) as usize;
                let ty = u16::from_le_bytes([raw[cursor + 2], raw[cursor + 3]]) as usize;
                cursor += 4;

                let x0 = tx * ts;
                let y0 = ty * ts;
                let x1 = (x0 + ts).min(w as usize);
                let y1 = (y0 + ts).min(h as usize);
                if x0 >= w as usize || y0 >= h as usize {
                    return Err(RetraceError::CorruptData("tile out of bounds".into()));
                }
                let row_bytes = (x1 - x0) * 3;
                let tile_bytes = (y1 - y0) * row_bytes;
                if cursor + tile_bytes > raw.len() {
                    return Err(RetraceError::CorruptData("truncated tile pixels".into()));
                }

                for y in y0..y1 {
                    let dst_off = (y * (w as usize) + x0) * 3;
                    canvas_rgb[dst_off..dst_off + row_bytes]
                        .copy_from_slice(&raw[cursor..cursor + row_bytes]);
                    cursor += row_bytes;
                }

                min_x = min_x.min(x0 as u32);
                min_y = min_y.min(y0 as u32);
                max_x = max_x.max(x1 as u32);
                max_y = max_y.max(y1 as u32);
            }

            if max_x > min_x && max_y > min_y {
                Ok(Some(DirtyRect {
                    x0: min_x,
                    y0: min_y,
                    x1: max_x,
                    y1: max_y,
                }))
            } else {
                Ok(None)
            }
        }
        _ => Ok(None),
    }
}
