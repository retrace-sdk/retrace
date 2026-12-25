use std::path::PathBuf;

/// How PII regions should be redacted inside native memory before storage.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MaskStyle {
    /// Solid dark slate block with subtle diagonal stripes.
    Solid,
    /// 8x8 pixelation mosaic over the masked region.
    Pixelate,
}

/// Configuration for [`crate::RetraceRecorder`].
#[derive(Debug, Clone)]
pub struct RecorderConfig {
    /// Directory where the rotating mmap segment files (`seg_0.rtr`, `seg_1.rtr`) are stored.
    pub storage_dir: PathBuf,
    /// Maximum width of recorded frames (aspect ratio preserved; rounded to even).
    pub max_width: u32,
    /// Maximum height of recorded frames (aspect ratio preserved; rounded to even).
    pub max_height: u32,
    /// Size in bytes of each of the 2 rotating mmap segments (total disk budget = 2x).
    pub segment_size_bytes: usize,
    /// Minimum interval between periodic keyframes in milliseconds.
    pub keyframe_interval_ms: u64,
    /// Tile edge length in pixels for dirty-tile diffing (default: 16).
    pub tile_size: u32,
    /// Visual style for redacting PII mask rectangles.
    pub mask_style: MaskStyle,
}

impl RecorderConfig {
    pub fn new(storage_dir: impl Into<PathBuf>) -> Self {
        Self {
            storage_dir: storage_dir.into(),
            max_width: 360,
            max_height: 800,
            segment_size_bytes: 2 * 1024 * 1024, // 2 MiB x 2 = 4 MiB max on disk
            keyframe_interval_ms: 5_000,
            tile_size: 16,
            mask_style: MaskStyle::Solid,
        }
    }
}

/// Normalized `[0.0, 1.0]` rectangle specifying a PII region to redact.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MaskRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl MaskRect {
    pub fn from_pixels(x: f32, y: f32, width: f32, height: f32, src_w: u32, src_h: u32) -> Self {
        let sw = (src_w.max(1)) as f32;
        let sh = (src_h.max(1)) as f32;
        Self {
            x: (x / sw).clamp(0.0, 1.0),
            y: (y / sh).clamp(0.0, 1.0),
            width: (width / sw).clamp(0.0, 1.0),
            height: (height / sh).clamp(0.0, 1.0),
        }
    }
}

/// Type of user touch interaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TouchKind {
    Down = 1,
    Move = 2,
    Up = 3,
}

impl TouchKind {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::Down),
            2 => Some(Self::Move),
            3 => Some(Self::Up),
            _ => None,
        }
    }
}

/// A single touch point in normalized `[0.0, 1.0]` screen coordinates.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TouchPoint {
    pub x: f32,
    pub y: f32,
    pub timestamp_ms: u64,
    pub kind: TouchKind,
}

/// Kind of record stored inside the mmap ring buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum RecordKind {
    Keyframe = 1,
    Delta = 2,
    Touch = 3,
    HeartbeatSkip = 4,
}

impl RecordKind {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            1 => Some(Self::Keyframe),
            2 => Some(Self::Delta),
            3 => Some(Self::Touch),
            4 => Some(Self::HeartbeatSkip),
            _ => None,
        }
    }
}

/// Telemetry returned for each ingested frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IngestResult {
    pub seq: u64,
    pub kind: RecordKind,
    pub dirty_tiles: u32,
    pub total_tiles: u32,
    pub compressed_bytes: usize,
    pub elapsed_us: u64,
}

/// Options controlling how a replay is exported from the mmap ring buffer.
#[derive(Debug, Clone)]
pub struct ExportOptions {
    /// Only export the last `max_duration_ms` milliseconds of the recorded timeline (`None` = all).
    pub max_duration_ms: Option<u64>,
    /// Render recorded touch ripples onto exported frames.
    pub render_touches: bool,
    /// Fallback duration (ms) for the final frame of the animation.
    pub tail_frame_duration_ms: u32,
    /// Minimum frame duration clamp (ms).
    pub min_frame_duration_ms: u32,
    /// Maximum frame duration clamp (ms).
    pub max_frame_duration_ms: u32,
}

impl Default for ExportOptions {
    fn default() -> Self {
        Self {
            max_duration_ms: Some(30_000),
            render_touches: true,
            tail_frame_duration_ms: 500,
            min_frame_duration_ms: 40,
            max_frame_duration_ms: 3_000,
        }
    }
}

/// Output container format when exporting a replay from the mmap ring buffer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ExportFormat {
    /// Lossless dirty-subrect Animated WebP (`VP8X` + `ANIM` + `ANMF` + `VP8L`).
    Webp = 0,
    /// Standard faststart H.264/AVC1 MP4 (`ftyp` + `moov` + `mdat`, VFR).
    Mp4 = 1,
}

impl ExportFormat {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Webp),
            1 => Some(Self::Mp4),
            _ => None,
        }
    }
}

/// Statistics returned after exporting a replay (Animated WebP or MP4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExportStats {
    pub frame_count: usize,
    pub touch_count: usize,
    pub duration_ms: u64,
    pub width: u32,
    pub height: u32,
    pub output_bytes: usize,
    pub recovered_segments: usize,
    pub skipped_corrupt_tail: bool,
    pub encode_elapsed_ms: u64,
}

/// Summary metadata obtained by inspecting a storage directory without encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StorageInspection {
    pub segment_count: usize,
    pub total_records: usize,
    pub keyframe_count: usize,
    pub delta_count: usize,
    pub skip_count: usize,
    pub touch_count: usize,
    pub duration_ms: u64,
    pub skipped_corrupt_tail: bool,
}
