pub mod config;
pub mod image_ops;
#[cfg(feature = "mp4")]
pub mod mp4_mux;
pub mod storage;
pub mod tile_diff;
pub mod webp_mux;

use std::fs;
use std::path::Path;
use std::time::Instant;

use thiserror::Error;

pub use config::{
    ExportFormat, ExportOptions, ExportStats, IngestResult, MaskRect, MaskStyle, RecordKind,
    RecorderConfig, StorageInspection, TouchKind, TouchPoint,
};

use image_ops::{apply_masks_rgb, draw_touch_indicator_with_backup, ImageProcessor};
#[cfg(feature = "mp4")]
use mp4_mux::Mp4Muxer;
use storage::{recover_directory, RingStorage, StoredRecord};
use tile_diff::{decode_frame_into_canvas, DirtyRect, TileEncoder};
use webp_mux::AnimatedWebpMuxer;

#[derive(Debug, Error)]
pub enum RetraceError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Invalid frame: {0}")]
    InvalidFrame(String),
    #[error("Image processing error: {0}")]
    ImageError(String),
    #[error("Corrupt replay data: {0}")]
    CorruptData(String),
    #[error("Record too large ({needed} bytes exceeds segment capacity {capacity})")]
    RecordTooLarge { needed: usize, capacity: usize },
    #[error("Replay buffer contains no decodable frames")]
    EmptyReplay,
    #[error("Encode error: {0}")]
    EncodeError(String),
}

/// High-performance, crash-resilient flight recorder engine.
/// Once warmed up on frame 1, the hot path performs zero heap allocations per frame.
pub struct RetraceRecorder {
    config: RecorderConfig,
    storage: RingStorage,
    processor: ImageProcessor,
    encoder: TileEncoder,
    curr_rgb: Vec<u8>,
    prev_rgb: Vec<u8>,
    last_dims: (u32, u32),
    last_keyframe_ts: Option<u64>,
    has_written_in_segment: bool,
}

impl RetraceRecorder {
    /// Opens or initializes a Retrace recorder backed by rotating mmap files in `config.storage_dir`.
    pub fn open(config: RecorderConfig) -> Result<Self, RetraceError> {
        let storage = RingStorage::open(&config.storage_dir, config.segment_size_bytes)?;
        Ok(Self {
            config,
            storage,
            processor: ImageProcessor::new(),
            encoder: TileEncoder::new(),
            curr_rgb: Vec::new(),
            prev_rgb: Vec::new(),
            last_dims: (0, 0),
            last_keyframe_ts: None,
            has_written_in_segment: false,
        })
    }

    /// Ingests an RGBA_8888 frame (typically zero-copy via `AndroidBitmap_lockPixels` or iOS `CGContext`).
    ///
    /// Pipeline: (Optional SIMD downscale if not pre-scaled by GPU) →
    /// ARM NEON RGBA→RGB24 → in-place PII redaction → vectorized early-exit + 16x16 dirty-tile diff →
    /// zero-alloc LZ4 → mmap append.
    pub fn push_frame_rgba(
        &mut self,
        rgba: &[u8],
        src_w: u32,
        src_h: u32,
        src_stride: u32,
        timestamp_ms: u64,
        masks: &[MaskRect],
    ) -> Result<IngestResult, RetraceError> {
        self.push_frame_4ch(rgba, src_w, src_h, src_stride, timestamp_ms, masks, false)
    }

    /// Ingests a BGRA_8888 frame (native iOS `CVPixelBuffer` / `CGContext` 32Little layout)
    /// with ARM64 NEON register-swizzled BGRA→RGB24 packing and zero per-frame allocations.
    pub fn push_frame_bgra(
        &mut self,
        bgra: &[u8],
        src_w: u32,
        src_h: u32,
        src_stride: u32,
        timestamp_ms: u64,
        masks: &[MaskRect],
    ) -> Result<IngestResult, RetraceError> {
        self.push_frame_4ch(bgra, src_w, src_h, src_stride, timestamp_ms, masks, true)
    }

    #[allow(clippy::too_many_arguments)]
    fn push_frame_4ch(
        &mut self,
        pixels: &[u8],
        src_w: u32,
        src_h: u32,
        src_stride: u32,
        timestamp_ms: u64,
        masks: &[MaskRect],
        is_bgra: bool,
    ) -> Result<IngestResult, RetraceError> {
        let t0 = Instant::now();

        // Fail-closed validation: reject malformed/non-finite mask coordinates rather than
        // risking silent unredacted PII storage.
        for m in masks {
            if !m.x.is_finite()
                || !m.y.is_finite()
                || !m.width.is_finite()
                || !m.height.is_finite()
                || m.width < 0.0
                || m.height < 0.0
            {
                return Err(RetraceError::InvalidFrame(
                    "invalid PII mask rectangle (non-finite or negative dimensions)".into(),
                ));
            }
        }

        let (dst_w, dst_h) = ImageProcessor::compute_target_dims(
            src_w,
            src_h,
            self.config.max_width,
            self.config.max_height,
        );

        if is_bgra {
            self.processor.downscale_bgra_to_rgb(
                pixels,
                src_w,
                src_h,
                src_stride,
                dst_w,
                dst_h,
                &mut self.curr_rgb,
            )?;
        } else {
            self.processor.downscale_rgba_to_rgb(
                pixels,
                src_w,
                src_h,
                src_stride,
                dst_w,
                dst_h,
                &mut self.curr_rgb,
            )?;
        }

        apply_masks_rgb(
            &mut self.curr_rgb,
            dst_w,
            dst_h,
            masks,
            self.config.mask_style,
        );

        let dims_changed = self.last_dims != (dst_w, dst_h);
        let keyframe_due = self
            .last_keyframe_ts
            .is_none_or(|ts| timestamp_ms.saturating_sub(ts) >= self.config.keyframe_interval_ms);
        let force_keyframe = dims_changed || keyframe_due || !self.has_written_in_segment;

        let prev_slice = if dims_changed || self.prev_rgb.is_empty() {
            None
        } else {
            Some(self.prev_rgb.as_slice())
        };

        let mut meta = self.encoder.encode(
            &self.curr_rgb,
            prev_slice,
            dst_w,
            dst_h,
            self.config.tile_size,
            force_keyframe,
        );

        // If this record would trigger a segment rotation, promote it to a Keyframe so the new
        // segment is always self-contained if the older segment later gets recycled.
        if meta.kind != RecordKind::Keyframe && self.storage.would_rotate(meta.payload_len) {
            self.storage.rotate()?;
            meta = self.encoder.encode(
                &self.curr_rgb,
                None,
                dst_w,
                dst_h,
                self.config.tile_size,
                true,
            );
        }

        let seq = self
            .storage
            .append(meta.kind, timestamp_ms, self.encoder.payload(meta))?;
        self.has_written_in_segment = true;

        if meta.kind == RecordKind::Keyframe {
            self.last_keyframe_ts = Some(timestamp_ms);
        }

        if meta.kind != RecordKind::HeartbeatSkip {
            std::mem::swap(&mut self.prev_rgb, &mut self.curr_rgb);
            self.last_dims = (dst_w, dst_h);
        }

        Ok(IngestResult {
            seq,
            kind: meta.kind,
            dirty_tiles: meta.dirty_tiles,
            total_tiles: meta.total_tiles,
            compressed_bytes: meta.payload_len,
            elapsed_us: t0.elapsed().as_micros() as u64,
        })
    }

    /// Ultra-fast 0-GPU / 0-CPU heartbeat recorded when `ViewTreeObserver.OnDrawListener` reports
    /// the Android UI has not redrawn since the previous frame.
    pub fn push_heartbeat(&mut self, timestamp_ms: u64) -> Result<IngestResult, RetraceError> {
        let t0 = Instant::now();
        let seq = self
            .storage
            .append(RecordKind::HeartbeatSkip, timestamp_ms, &[])?;
        Ok(IngestResult {
            seq,
            kind: RecordKind::HeartbeatSkip,
            dirty_tiles: 0,
            total_tiles: 0,
            compressed_bytes: 0,
            elapsed_us: t0.elapsed().as_micros() as u64,
        })
    }

    /// Records a touch event in normalized `[0.0, 1.0]` coordinates directly into the mmap ring buffer.
    pub fn push_touch(&mut self, touch: TouchPoint) -> Result<u64, RetraceError> {
        let mut buf = [0u8; 9];
        buf[0..4].copy_from_slice(&touch.x.to_le_bytes());
        buf[4..8].copy_from_slice(&touch.y.to_le_bytes());
        buf[8] = touch.kind as u8;
        self.storage.append(RecordKind::Touch, touch.timestamp_ms, &buf)
    }

    /// Flushes the mmap buffer and exports the recorded timeline as a playable Animated WebP file.
    pub fn export_webp_file(
        &self,
        output_path: impl AsRef<Path>,
        options: &ExportOptions,
    ) -> Result<ExportStats, RetraceError> {
        self.storage.flush_sync()?;
        export_directory_to_webp(&self.config.storage_dir, output_path, options)
    }

    /// Flushes the mmap buffer and exports the recorded timeline as a faststart H.264 MP4 file.
    #[cfg(feature = "mp4")]
    pub fn export_mp4_file(
        &self,
        output_path: impl AsRef<Path>,
        options: &ExportOptions,
    ) -> Result<ExportStats, RetraceError> {
        self.storage.flush_sync()?;
        export_directory_to_mp4(&self.config.storage_dir, output_path, options)
    }

    /// Flushes the mmap buffer and exports the recorded timeline in the requested container format.
    pub fn export_file(
        &self,
        output_path: impl AsRef<Path>,
        format: ExportFormat,
        options: &ExportOptions,
    ) -> Result<ExportStats, RetraceError> {
        self.storage.flush_sync()?;
        export_directory(&self.config.storage_dir, output_path, format, options)
    }

    /// Inspects current storage contents without encoding.
    pub fn inspect(&self) -> Result<StorageInspection, RetraceError> {
        inspect_directory(&self.config.storage_dir)
    }

    /// Asynchronously flushes dirty mmap pages.
    pub fn flush_async(&self) {
        self.storage.flush_async();
    }

    /// Clears all stored segments.
    pub fn clear(&mut self) -> Result<(), RetraceError> {
        self.storage.clear()?;
        self.prev_rgb.clear();
        self.last_dims = (0, 0);
        self.last_keyframe_ts = None;
        self.has_written_in_segment = false;
        Ok(())
    }
}

/// Inspects a Retrace mmap storage directory without creating a writer or encoding video.
pub fn inspect_directory(storage_dir: impl AsRef<Path>) -> Result<StorageInspection, RetraceError> {
    let rec = recover_directory(storage_dir.as_ref())?;
    let mut keyframe_count = 0;
    let mut delta_count = 0;
    let mut skip_count = 0;
    let mut touch_count = 0;
    let mut min_ts = u64::MAX;
    let mut max_ts = 0u64;

    for r in &rec.records {
        min_ts = min_ts.min(r.timestamp_ms);
        max_ts = max_ts.max(r.timestamp_ms);
        match r.kind {
            RecordKind::Keyframe => keyframe_count += 1,
            RecordKind::Delta => delta_count += 1,
            RecordKind::HeartbeatSkip => skip_count += 1,
            RecordKind::Touch => touch_count += 1,
        }
    }

    let duration_ms = max_ts.saturating_sub(min_ts);

    Ok(StorageInspection {
        segment_count: rec.recovered_segments,
        total_records: rec.records.len(),
        keyframe_count,
        delta_count,
        skip_count,
        touch_count,
        duration_ms,
        skipped_corrupt_tail: rec.skipped_corrupt_tail,
    })
}

/// Standalone recovery & export in the requested format (`Webp` or `Mp4`).
pub fn export_directory(
    storage_dir: impl AsRef<Path>,
    output_path: impl AsRef<Path>,
    format: ExportFormat,
    options: &ExportOptions,
) -> Result<ExportStats, RetraceError> {
    let (bytes, stats) = export_directory_bytes(storage_dir, format, options)?;
    write_output_file(output_path.as_ref(), &bytes)?;
    Ok(stats)
}

/// Standalone recovery & in-memory export in the requested format (`Webp` or `Mp4`).
pub fn export_directory_bytes(
    storage_dir: impl AsRef<Path>,
    format: ExportFormat,
    options: &ExportOptions,
) -> Result<(Vec<u8>, ExportStats), RetraceError> {
    match format {
        ExportFormat::Webp => export_directory_to_webp_bytes(storage_dir, options),
        ExportFormat::Mp4 => {
            #[cfg(feature = "mp4")]
            {
                export_directory_to_mp4_bytes(storage_dir, options)
            }
            #[cfg(not(feature = "mp4"))]
            {
                let _ = (storage_dir, options);
                Err(RetraceError::EncodeError(
                    "MP4 export requires retrace-core built with the `mp4` feature".into(),
                ))
            }
        }
    }
}

/// Standalone recovery & Animated WebP export from any Retrace storage directory.
pub fn export_directory_to_webp(
    storage_dir: impl AsRef<Path>,
    output_path: impl AsRef<Path>,
    options: &ExportOptions,
) -> Result<ExportStats, RetraceError> {
    let (bytes, stats) = export_directory_to_webp_bytes(storage_dir, options)?;
    write_output_file(output_path.as_ref(), &bytes)?;
    Ok(stats)
}

/// Standalone recovery & faststart H.264 MP4 export from any Retrace storage directory.
#[cfg(feature = "mp4")]
pub fn export_directory_to_mp4(
    storage_dir: impl AsRef<Path>,
    output_path: impl AsRef<Path>,
    options: &ExportOptions,
) -> Result<ExportStats, RetraceError> {
    let (bytes, stats) = export_directory_to_mp4_bytes(storage_dir, options)?;
    write_output_file(output_path.as_ref(), &bytes)?;
    Ok(stats)
}

/// Same as [`export_directory_to_webp`], returning the encoded Animated WebP bytes in memory.
///
/// Cold-path optimization: encodes each frame immediately in-place on `canvas_rgb` using a tiny
/// ~3.4 KB `SavedPatch` backup for touch overlays — zero 864 KB frame clones per frame!
pub fn export_directory_to_webp_bytes(
    storage_dir: impl AsRef<Path>,
    options: &ExportOptions,
) -> Result<(Vec<u8>, ExportStats), RetraceError> {
    replay_directory_into_muxer(storage_dir.as_ref(), options, |w, h| {
        Ok(WebpSink(AnimatedWebpMuxer::new(w, h)))
    })
}

/// Same as [`export_directory_to_mp4`], returning the encoded faststart H.264 MP4 bytes in memory.
#[cfg(feature = "mp4")]
pub fn export_directory_to_mp4_bytes(
    storage_dir: impl AsRef<Path>,
    options: &ExportOptions,
) -> Result<(Vec<u8>, ExportStats), RetraceError> {
    replay_directory_into_muxer(storage_dir.as_ref(), options, |w, h| {
        Ok(Mp4Sink(Mp4Muxer::new(w, h)?))
    })
}

fn write_output_file(path: &Path, bytes: &[u8]) -> Result<(), RetraceError> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    use std::io::Write;
    let mut f = opts.open(path)?;
    f.write_all(bytes)?;
    Ok(())
}

trait ReplayMuxer {
    fn push_frame(
        &mut self,
        canvas_rgb: &[u8],
        dirty: Option<DirtyRect>,
        duration_ms: u32,
    ) -> Result<(), RetraceError>;
    fn extend_last_duration(&mut self, duration_ms: u32);
    fn finish(self) -> Result<Vec<u8>, RetraceError>;
}

struct WebpSink(AnimatedWebpMuxer);

impl ReplayMuxer for WebpSink {
    fn push_frame(
        &mut self,
        canvas_rgb: &[u8],
        dirty: Option<DirtyRect>,
        duration_ms: u32,
    ) -> Result<(), RetraceError> {
        self.0.push_frame(canvas_rgb, dirty, duration_ms)
    }

    fn extend_last_duration(&mut self, duration_ms: u32) {
        self.0.extend_last_duration(duration_ms);
    }

    fn finish(self) -> Result<Vec<u8>, RetraceError> {
        self.0.finish()
    }
}

#[cfg(feature = "mp4")]
struct Mp4Sink(Mp4Muxer);

#[cfg(feature = "mp4")]
impl ReplayMuxer for Mp4Sink {
    fn push_frame(
        &mut self,
        canvas_rgb: &[u8],
        _dirty: Option<DirtyRect>,
        duration_ms: u32,
    ) -> Result<(), RetraceError> {
        self.0.push_frame(canvas_rgb, duration_ms)
    }

    fn extend_last_duration(&mut self, duration_ms: u32) {
        self.0.extend_last_duration(duration_ms);
    }

    fn finish(self) -> Result<Vec<u8>, RetraceError> {
        self.0.finish()
    }
}

fn replay_directory_into_muxer<M, F>(
    storage_dir: &Path,
    options: &ExportOptions,
    mut make_muxer: F,
) -> Result<(Vec<u8>, ExportStats), RetraceError>
where
    M: ReplayMuxer,
    F: FnMut(u32, u32) -> Result<M, RetraceError>,
{
    let t0 = Instant::now();
    let recovered = recover_directory(storage_dir)?;
    if recovered.records.is_empty() {
        return Err(RetraceError::EmptyReplay);
    }

    let mut touches: Vec<TouchPoint> = Vec::new();
    let mut visual_indices: Vec<usize> = Vec::new();

    for (idx, r) in recovered.records.iter().enumerate() {
        match r.kind {
            RecordKind::Touch => {
                if r.payload.len() == 9 {
                    let x = f32::from_le_bytes(r.payload[0..4].try_into().unwrap());
                    let y = f32::from_le_bytes(r.payload[4..8].try_into().unwrap());
                    if let Some(kind) = TouchKind::from_u8(r.payload[8]) {
                        touches.push(TouchPoint {
                            x,
                            y,
                            timestamp_ms: r.timestamp_ms,
                            kind,
                        });
                    }
                }
            }
            RecordKind::Keyframe | RecordKind::Delta | RecordKind::HeartbeatSkip => {
                visual_indices.push(idx);
            }
        }
    }

    if visual_indices.is_empty() {
        return Err(RetraceError::EmptyReplay);
    }

    let latest_ts = recovered.records[*visual_indices.last().unwrap()].timestamp_ms;
    let cutoff_ts = options
        .max_duration_ms
        .map(|d| latest_ts.saturating_sub(d))
        .unwrap_or(0);

    let mut start_vis_pos: Option<usize> = None;
    for (pos, &rec_idx) in visual_indices.iter().enumerate() {
        let r = &recovered.records[rec_idx];
        if r.kind == RecordKind::Keyframe {
            if r.timestamp_ms <= cutoff_ts {
                start_vis_pos = Some(pos);
            } else if start_vis_pos.is_none() {
                start_vis_pos = Some(pos);
                break;
            }
        }
    }
    let Some(start_pos) = start_vis_pos else {
        return Err(RetraceError::EmptyReplay);
    };

    let slice = &visual_indices[start_pos..];
    let mut canvas_rgb: Vec<u8> = Vec::new();
    let mut canvas_w = 0u32;
    let mut canvas_h = 0u32;
    let mut muxer: Option<M> = None;

    let mut emitted_frames = 0usize;
    let mut first_emitted_ts = 0u64;
    let mut last_frame_ts: Option<u64> = None;
    let mut last_frame_end_ts: u64 = 0;
    let mut touch_cursor = 0usize;
    let mut prev_touch_rect: Option<DirtyRect> = None;

    for &rec_idx in slice {
        let r: &StoredRecord = &recovered.records[rec_idx];
        match r.kind {
            RecordKind::HeartbeatSkip => {
                if let Some(prev_ts) = last_frame_ts {
                    last_frame_end_ts = r.timestamp_ms;
                    let dur = last_frame_end_ts.saturating_sub(prev_ts).clamp(
                        options.min_frame_duration_ms as u64,
                        options.max_frame_duration_ms as u64,
                    ) as u32;
                    if let Some(ref mut m) = muxer {
                        m.extend_last_duration(dur);
                    }
                }
                continue;
            }
            RecordKind::Keyframe | RecordKind::Delta => {
                let prev_dims = (canvas_w, canvas_h);
                let dirty_opt = decode_frame_into_canvas(
                    r.kind,
                    &r.payload,
                    &mut canvas_rgb,
                    &mut canvas_w,
                    &mut canvas_h,
                )?;
                let Some(mut dirty) = dirty_opt else {
                    continue;
                };

                if prev_dims != (0, 0) && prev_dims != (canvas_w, canvas_h) {
                    muxer = None;
                    emitted_frames = 0;
                    last_frame_ts = None;
                    prev_touch_rect = None;
                }

                if r.timestamp_ms < cutoff_ts
                    && r.timestamp_ms + options.max_frame_duration_ms as u64 <= cutoff_ts
                {
                    continue;
                }

                // Update duration of the previous frame now that we know this frame's exact timestamp
                if let (Some(prev_ts), Some(ref mut m)) = (last_frame_ts, &mut muxer) {
                    let dur = r.timestamp_ms.saturating_sub(prev_ts).clamp(
                        options.min_frame_duration_ms as u64,
                        options.max_frame_duration_ms as u64,
                    ) as u32;
                    m.extend_last_duration(dur);
                }

                if let Some(old_tr) = prev_touch_rect.take() {
                    dirty.union(old_tr);
                }

                // Temporarily paint touch indicator in-place onto `canvas_rgb` with a tiny backup patch
                let mut patch_backup = None;
                if options.render_touches && !touches.is_empty() {
                    while touch_cursor < touches.len()
                        && touches[touch_cursor].timestamp_ms + 250 < r.timestamp_ms
                    {
                        touch_cursor += 1;
                    }
                    let mut active_touch: Option<&TouchPoint> = None;
                    for t in &touches[touch_cursor..] {
                        if t.timestamp_ms > r.timestamp_ms + 120 {
                            break;
                        }
                        active_touch = Some(t);
                    }
                    if let Some(tp) = active_touch {
                        if let Some(patch) =
                            draw_touch_indicator_with_backup(&mut canvas_rgb, canvas_w, canvas_h, tp)
                        {
                            let tr = DirtyRect {
                                x0: patch.x0,
                                y0: patch.y0,
                                x1: patch.x1,
                                y1: patch.y1,
                            };
                            dirty.union(tr);
                            prev_touch_rect = Some(tr);
                            patch_backup = Some(patch);
                        }
                    }
                }

                if muxer.is_none() {
                    muxer = Some(make_muxer(canvas_w, canvas_h)?);
                }
                if let Some(ref mut m) = muxer {
                    m.push_frame(&canvas_rgb, Some(dirty), options.tail_frame_duration_ms)?;
                }

                // Restore clean pixels under the touch indicator so next delta diff stays exact!
                if let Some(patch) = patch_backup {
                    patch.restore_into(&mut canvas_rgb, canvas_w);
                }

                if emitted_frames == 0 {
                    first_emitted_ts = r.timestamp_ms;
                }
                last_frame_ts = Some(r.timestamp_ms);
                last_frame_end_ts = r.timestamp_ms;
                emitted_frames += 1;
            }
            RecordKind::Touch => {}
        }
    }

    let Some(final_muxer) = muxer else {
        return Err(RetraceError::EmptyReplay);
    };
    let out_bytes = final_muxer.finish()?;

    let final_ts = last_frame_ts.unwrap_or(first_emitted_ts);
    let end_ts = last_frame_end_ts.max(final_ts + options.tail_frame_duration_ms as u64);

    let stats = ExportStats {
        frame_count: emitted_frames,
        touch_count: touches.len(),
        duration_ms: end_ts.saturating_sub(first_emitted_ts),
        width: canvas_w,
        height: canvas_h,
        output_bytes: out_bytes.len(),
        recovered_segments: recovered.recovered_segments,
        skipped_corrupt_tail: recovered.skipped_corrupt_tail,
        encode_elapsed_ms: t0.elapsed().as_millis() as u64,
    };

    Ok((out_bytes, stats))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use tempfile::tempdir;

    fn make_synthetic_ui_rgba(w: u32, h: u32, tick: u32) -> Vec<u8> {
        let mut buf = vec![255u8; (w * h * 4) as usize];
        for y in 0..h {
            let (r, g, b) = if y < 180 {
                (30u8, 64u8, 175u8)
            } else {
                (248u8, 250u8, 252u8)
            };
            let row = (y * w * 4) as usize;
            for x in 0..w {
                let p = row + (x * 4) as usize;
                buf[p] = r;
                buf[p + 1] = g;
                buf[p + 2] = b;
                buf[p + 3] = 255;
            }
        }
        let bw = (w / 3).max(24);
        let bh = (h / 12).max(24);
        let bx0 = ((tick * 37) % (w - bw).max(1)).min(w - bw);
        let by0 = ((h / 4) + (tick * 43) % (h / 2).max(1)).min(h - bh);
        for y in by0..(by0 + bh).min(h) {
            for x in bx0..(bx0 + bw).min(w) {
                let p = ((y * w + x) * 4) as usize;
                buf[p] = 16;
                buf[p + 1] = 185;
                buf[p + 2] = 129;
                buf[p + 3] = 255;
            }
        }
        for y in 300..420 {
            for x in 100..900 {
                if y < h && x < w {
                    let p = ((y * w + x) * 4) as usize;
                    buf[p] = 255;
                    buf[p + 1] = 0;
                    buf[p + 2] = 0;
                    buf[p + 3] = 255;
                }
            }
        }
        buf
    }

    #[test]
    fn end_to_end_record_mask_diff_and_decode_animated_webp() {
        let dir = tempdir().unwrap();
        let cfg = RecorderConfig::new(dir.path());
        let mut rec = RetraceRecorder::open(cfg).unwrap();

        let w = 1080u32;
        let h = 2400u32;
        let mask = MaskRect::from_pixels(100.0, 300.0, 800.0, 120.0, w, h);

        let mut prev_frame = Vec::new();
        for i in 0..10u32 {
            let rgba = if i == 4 || i == 5 {
                prev_frame.clone()
            } else {
                let f = make_synthetic_ui_rgba(w, h, i);
                prev_frame = f.clone();
                f
            };
            let res = rec
                .push_frame_rgba(&rgba, w, h, w * 4, 1_000 + (i as u64) * 500, &[mask])
                .unwrap();
            if i == 0 {
                assert_eq!(res.kind, RecordKind::Keyframe);
            } else if i == 4 || i == 5 {
                assert_eq!(res.kind, RecordKind::HeartbeatSkip);
                assert_eq!(res.compressed_bytes, 0);
            }
            if i == 3 {
                rec.push_touch(TouchPoint {
                    x: 0.45,
                    y: 0.35,
                    timestamp_ms: 1_000 + (i as u64) * 500,
                    kind: TouchKind::Down,
                })
                .unwrap();
            }
        }

        // Also test direct 0-GPU heartbeat path
        let hb = rec.push_heartbeat(6_500).unwrap();
        assert_eq!(hb.kind, RecordKind::HeartbeatSkip);
        assert_eq!(hb.compressed_bytes, 0);

        let (webp_bytes, stats) =
            export_directory_to_webp_bytes(dir.path(), &ExportOptions::default()).unwrap();
        assert_eq!(stats.width, 360);
        assert_eq!(stats.height, 800);
        assert!(stats.frame_count >= 7);
        assert!(!stats.skipped_corrupt_tail);

        let mut decoder = image_webp::WebPDecoder::new(Cursor::new(&webp_bytes)).unwrap();
        assert!(decoder.is_animated());
        assert_eq!(decoder.dimensions(), (360, 800));
        assert_eq!(decoder.num_frames() as usize, stats.frame_count);

        let mut first_frame = vec![0u8; decoder.output_buffer_size().unwrap()];
        let _dur = decoder.read_frame(&mut first_frame).unwrap();
        let bpp = if decoder.has_alpha() { 4 } else { 3 };
        let px = ((120 * 360) + 150) * bpp;
        assert_ne!(
            (first_frame[px], first_frame[px + 1], first_frame[px + 2]),
            (255, 0, 0),
            "PII region must be redacted before storage"
        );
    }

    #[test]
    fn crash_mid_write_recovers_all_prior_frames_cleanly() {
        let dir = tempdir().unwrap();
        let cfg = RecorderConfig::new(dir.path());
        let mut rec = RetraceRecorder::open(cfg).unwrap();

        let w = 360u32;
        let h = 640u32;
        for i in 0..5u32 {
            let rgba = make_synthetic_ui_rgba(w, h, i);
            rec.push_frame_rgba(&rgba, w, h, w * 4, 10_000 + (i as u64) * 500, &[])
                .unwrap();
        }
        drop(rec);

        let seg0 = dir.path().join("seg_0.rtr");
        let mut data = fs::read(&seg0).unwrap();
        let mut pos = 64usize;
        while pos + 32 <= data.len() {
            let magic = u32::from_le_bytes(data[pos..pos + 4].try_into().unwrap());
            if magic == 0 {
                data[pos..pos + 4].copy_from_slice(&0x5254_5246u32.to_le_bytes());
                data[pos + 20] = RecordKind::Delta as u8;
                data[pos + 24..pos + 28].copy_from_slice(&128u32.to_le_bytes());
                data[pos + 28..pos + 32].copy_from_slice(&0xDEAD_BEEFu32.to_le_bytes());
                break;
            }
            let plen = u32::from_le_bytes(data[pos + 24..pos + 28].try_into().unwrap()) as usize;
            pos += (32 + plen + 7) & !7;
        }
        fs::write(&seg0, &data).unwrap();

        let (webp_bytes, stats) =
            export_directory_to_webp_bytes(dir.path(), &ExportOptions::default()).unwrap();
        assert!(stats.skipped_corrupt_tail);
        assert_eq!(stats.frame_count, 5);

        let decoder = image_webp::WebPDecoder::new(Cursor::new(&webp_bytes)).unwrap();
        assert_eq!(decoder.num_frames(), 5);
    }

    #[test]
    fn segment_rotation_preserves_self_contained_history() {
        let dir = tempdir().unwrap();
        let mut cfg = RecorderConfig::new(dir.path());
        cfg.segment_size_bytes = 96 * 1024;
        cfg.keyframe_interval_ms = 500;
        let mut rec = RetraceRecorder::open(cfg).unwrap();

        let w = 360u32;
        let h = 640u32;
        for i in 0..25u32 {
            let mut rgba = make_synthetic_ui_rgba(w, h, i);
            for y in 0..16u32 {
                for x in 0..w {
                    let v = ((x.wrapping_mul(73) ^ y.wrapping_mul(137) ^ i.wrapping_mul(251)) & 0xFF) as u8;
                    let p = ((y * w + x) * 4) as usize;
                    rgba[p] = v;
                    rgba[p + 1] = v.wrapping_add(50);
                    rgba[p + 2] = v.wrapping_mul(3);
                }
            }
            rec.push_frame_rgba(&rgba, w, h, w * 4, (i as u64) * 500, &[])
                .unwrap();
        }

        let insp = rec.inspect().unwrap();
        assert_eq!(insp.segment_count, 2);
        let (_bytes, stats) =
            export_directory_to_webp_bytes(dir.path(), &ExportOptions::default()).unwrap();
        assert!(stats.frame_count >= 5);
    }

    #[cfg(feature = "mp4")]
    #[test]
    fn end_to_end_bgra_ingest_and_faststart_mp4_export() {
        let dir = tempdir().unwrap();
        let cfg = RecorderConfig::new(dir.path());
        let mut rec = RetraceRecorder::open(cfg).unwrap();

        let w = 360u32;
        let h = 640u32;
        let mask = MaskRect::from_pixels(40.0, 120.0, 280.0, 60.0, w, h);

        for i in 0..8u32 {
            let rgba = make_synthetic_ui_rgba(w, h, i);
            // Convert synthetic RGBA to BGRA (iOS CVPixelBuffer layout)
            let mut bgra = rgba.clone();
            for px in bgra.as_chunks_mut::<4>().0 {
                px.swap(0, 2);
            }
            rec.push_frame_bgra(&bgra, w, h, w * 4, 2_000 + (i as u64) * 350, &[mask])
                .unwrap();
            if i == 2 {
                rec.push_touch(TouchPoint {
                    x: 0.5,
                    y: 0.5,
                    timestamp_ms: 2_000 + (i as u64) * 350,
                    kind: TouchKind::Down,
                })
                .unwrap();
            }
        }
        rec.push_heartbeat(6_000).unwrap();

        let (mp4_bytes, stats) =
            export_directory_to_mp4_bytes(dir.path(), &ExportOptions::default()).unwrap();
        assert_eq!(stats.width, 360);
        assert_eq!(stats.height, 640);
        assert_eq!(stats.frame_count, 8);
        assert!(mp4_bytes.len() > 200);

        // Verify ISO BMFF faststart box ordering: ftyp -> moov -> mdat
        assert_eq!(&mp4_bytes[4..8], b"ftyp");
        let ftyp_size = u32::from_be_bytes(mp4_bytes[0..4].try_into().unwrap()) as usize;
        assert_eq!(&mp4_bytes[ftyp_size + 4..ftyp_size + 8], b"moov");
        let moov_size =
            u32::from_be_bytes(mp4_bytes[ftyp_size..ftyp_size + 4].try_into().unwrap()) as usize;
        let mdat_off = ftyp_size + moov_size;
        assert_eq!(&mp4_bytes[mdat_off + 4..mdat_off + 8], b"mdat");
        assert!(mp4_bytes.windows(4).any(|w| w == b"avcC"));
        assert!(mp4_bytes.windows(4).any(|w| w == b"stts"));
    }

    #[test]
    fn security_lz4_decompression_bomb_is_rejected() {
        // Craft a 12-byte LZ4 payload claiming 4 GiB uncompressed size
        let mut bomb = Vec::new();
        bomb.extend_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
        bomb.extend_from_slice(&[0u8; 8]);
        let mut canvas = Vec::new();
        let (mut w, mut h) = (0u32, 0u32);
        let err = decode_frame_into_canvas(
            RecordKind::Keyframe,
            &bomb,
            &mut canvas,
            &mut w,
            &mut h,
        )
        .unwrap_err();
        assert!(matches!(err, RetraceError::CorruptData(_)));
    }

    #[test]
    fn security_oversized_keyframe_dimensions_rejected() {
        // Compress a 4-byte keyframe claiming 65535x65535 dimensions
        let header = [0xFFu8, 0xFF, 0xFF, 0xFF];
        let payload = lz4_flex::block::compress_prepend_size(&header);
        let mut canvas = Vec::new();
        let (mut w, mut h) = (0u32, 0u32);
        let err = decode_frame_into_canvas(
            RecordKind::Keyframe,
            &payload,
            &mut canvas,
            &mut w,
            &mut h,
        )
        .unwrap_err();
        assert!(matches!(err, RetraceError::CorruptData(_)));
    }

    #[test]
    fn security_nan_mask_fails_closed() {
        let dir = tempdir().unwrap();
        let mut rec = RetraceRecorder::open(RecorderConfig::new(dir.path())).unwrap();
        let rgba = vec![255u8; 32 * 32 * 4];
        let bad_mask = MaskRect {
            x: f32::NAN,
            y: 0.1,
            width: 0.5,
            height: 0.2,
        };
        let err = rec
            .push_frame_rgba(&rgba, 32, 32, 32 * 4, 1_000, &[bad_mask])
            .unwrap_err();
        assert!(matches!(err, RetraceError::InvalidFrame(_)));
    }

    #[cfg(unix)]
    #[test]
    fn security_symlink_segment_is_rejected() {
        use std::os::unix::fs::symlink;
        let dir = tempdir().unwrap();
        let victim = dir.path().join("victim.txt");
        fs::write(&victim, b"sensitive").unwrap();
        symlink(&victim, dir.path().join("seg_0.rtr")).unwrap();

        let err = RetraceRecorder::open(RecorderConfig::new(dir.path()));
        assert!(err.is_err());
        // Victim file must remain completely untouched
        assert_eq!(fs::read(&victim).unwrap(), b"sensitive");
    }

    #[test]
    fn reopening_empty_segment_preserves_prior_crash_history() {
        let dir = tempdir().unwrap();
        let mut rec = RetraceRecorder::open(RecorderConfig::new(dir.path())).unwrap();
        let w = 360u32;
        let h = 640u32;
        for i in 0..3u32 {
            let rgba = make_synthetic_ui_rgba(w, h, i);
            rec.push_frame_rgba(&rgba, w, h, w * 4, 1_000 + (i as u64) * 300, &[])
                .unwrap();
        }
        drop(rec);

        // Simulate multiple rapid restarts (e.g., crash loop / offline retry) without new frames
        for _ in 0..3 {
            let reopened = RetraceRecorder::open(RecorderConfig::new(dir.path())).unwrap();
            let insp = inspect_directory(dir.path()).unwrap();
            assert_eq!(insp.keyframe_count, 1);
            assert_eq!(insp.total_records, 3);
            drop(reopened);
        }
    }
}
