#![allow(clippy::missing_safety_doc, clippy::too_many_arguments, clippy::large_enum_variant)]

use std::cell::RefCell;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;
use std::path::PathBuf;
use std::slice;
use std::sync::Mutex;

use retrace_core::{
    export_directory, inspect_directory, ExportFormat, ExportOptions, IngestResult, MaskRect,
    MaskStyle, RecorderConfig, RetraceError, RetraceRecorder, TouchKind, TouchPoint,
};

pub const RETRACE_OK: i32 = 0;
pub const RETRACE_ERR_NULL_PTR: i32 = -1;
pub const RETRACE_ERR_INVALID_ARG: i32 = -2;
pub const RETRACE_ERR_RUNTIME: i32 = -3;
pub const RETRACE_ERR_EMPTY: i32 = -4;

pub const RETRACE_PIXEL_RGBA8888: u8 = 0;
pub const RETRACE_PIXEL_BGRA8888: u8 = 1;

pub struct RetraceHandle(Mutex<RetraceRecorder>);

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct RetraceMaskRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct RetraceIngestStats {
    pub seq: u64,
    pub kind: u8,
    pub dirty_tiles: u32,
    pub total_tiles: u32,
    pub compressed_bytes: u64,
    pub elapsed_us: u64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct RetraceExportStats {
    pub frame_count: u64,
    pub touch_count: u64,
    pub duration_ms: u64,
    pub width: u32,
    pub height: u32,
    pub output_bytes: u64,
    pub recovered_segments: u64,
    pub skipped_corrupt_tail: u8,
    pub encode_elapsed_ms: u64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct RetraceInspection {
    pub segment_count: u64,
    pub total_records: u64,
    pub keyframe_count: u64,
    pub delta_count: u64,
    pub skip_count: u64,
    pub touch_count: u64,
    pub duration_ms: u64,
    pub skipped_corrupt_tail: u8,
}

thread_local! {
    static LAST_ERROR: RefCell<CString> = RefCell::new(CString::new("").unwrap());
}

fn set_last_error(msg: impl AsRef<str>) {
    let clean = msg.as_ref().replace('\0', " ");
    LAST_ERROR.with(|slot| {
        *slot.borrow_mut() = CString::new(clean).unwrap_or_else(|_| CString::new("error").unwrap());
    });
}

fn clear_last_error() {
    LAST_ERROR.with(|slot| {
        if !slot.borrow().as_bytes().is_empty() {
            *slot.borrow_mut() = CString::new("").unwrap();
        }
    });
}

fn map_error(err: RetraceError) -> i32 {
    let code = match err {
        RetraceError::EmptyReplay => RETRACE_ERR_EMPTY,
        RetraceError::InvalidFrame(_) => RETRACE_ERR_INVALID_ARG,
        _ => RETRACE_ERR_RUNTIME,
    };
    set_last_error(err.to_string());
    code
}

unsafe fn read_c_str(ptr: *const c_char, name: &str) -> Result<String, i32> {
    if ptr.is_null() {
        set_last_error(format!("{name} is null"));
        return Err(RETRACE_ERR_NULL_PTR);
    }
    match CStr::from_ptr(ptr).to_str() {
        Ok(s) if !s.is_empty() => Ok(s.to_owned()),
        Ok(_) => {
            set_last_error(format!("{name} is empty"));
            Err(RETRACE_ERR_INVALID_ARG)
        }
        Err(e) => {
            set_last_error(format!("{name} is not valid UTF-8: {e}"));
            Err(RETRACE_ERR_INVALID_ARG)
        }
    }
}

fn write_ingest(out_stats: *mut RetraceIngestStats, res: IngestResult) {
    if !out_stats.is_null() {
        unsafe {
            *out_stats = RetraceIngestStats {
                seq: res.seq,
                kind: res.kind as u8,
                dirty_tiles: res.dirty_tiles,
                total_tiles: res.total_tiles,
                compressed_bytes: res.compressed_bytes as u64,
                elapsed_us: res.elapsed_us,
            };
        }
    }
}

/// Zero-heap-allocation mask buffer for up to 16 PII mask rects.
enum MaskBuf {
    Stack { len: usize, buf: [MaskRect; 16] },
    Heap(Vec<MaskRect>),
}

impl MaskBuf {
    fn as_slice(&self) -> &[MaskRect] {
        match self {
            MaskBuf::Stack { len, buf } => &buf[..*len],
            MaskBuf::Heap(v) => v.as_slice(),
        }
    }
}

unsafe fn parse_masks(ptr: *const RetraceMaskRect, count: usize) -> MaskBuf {
    if ptr.is_null() || count == 0 {
        return MaskBuf::Stack {
            len: 0,
            buf: [MaskRect {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            }; 16],
        };
    }
    let raw = slice::from_raw_parts(ptr, count);
    if count <= 16 {
        let mut buf = [MaskRect {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        }; 16];
        for (i, m) in raw.iter().enumerate() {
            buf[i] = MaskRect {
                x: m.x,
                y: m.y,
                width: m.width,
                height: m.height,
            };
        }
        MaskBuf::Stack { len: count, buf }
    } else {
        let mut out = Vec::with_capacity(count);
        for m in raw {
            out.push(MaskRect {
                x: m.x,
                y: m.y,
                width: m.width,
                height: m.height,
            });
        }
        MaskBuf::Heap(out)
    }
}

#[no_mangle]
pub unsafe extern "C" fn retrace_open(
    storage_dir: *const c_char,
    max_width: u32,
    max_height: u32,
    segment_size_bytes: u64,
    keyframe_interval_ms: u64,
    mask_style: u8,
) -> *mut RetraceHandle {
    clear_last_error();
    let dir = match read_c_str(storage_dir, "storage_dir") {
        Ok(d) => d,
        Err(_) => return std::ptr::null_mut(),
    };

    let mut cfg = RecorderConfig::new(PathBuf::from(dir));
    if max_width > 0 {
        cfg.max_width = max_width;
    }
    if max_height > 0 {
        cfg.max_height = max_height;
    }
    if segment_size_bytes > 0 {
        cfg.segment_size_bytes = segment_size_bytes as usize;
    }
    if keyframe_interval_ms > 0 {
        cfg.keyframe_interval_ms = keyframe_interval_ms;
    }
    cfg.mask_style = if mask_style == 1 {
        MaskStyle::Pixelate
    } else {
        MaskStyle::Solid
    };

    match RetraceRecorder::open(cfg) {
        Ok(rec) => Box::into_raw(Box::new(RetraceHandle(Mutex::new(rec)))),
        Err(e) => {
            set_last_error(format!("retrace_open failed: {e}"));
            std::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub unsafe extern "C" fn retrace_close(handle: *mut RetraceHandle) {
    if !handle.is_null() {
        let _ = Box::from_raw(handle);
    }
}

#[no_mangle]
pub unsafe extern "C" fn retrace_push_frame(
    handle: *mut RetraceHandle,
    pixels: *const u8,
    pixels_len: usize,
    width: u32,
    height: u32,
    stride: u32,
    pixel_format: u8,
    timestamp_ms: u64,
    masks: *const RetraceMaskRect,
    mask_count: usize,
    out_stats: *mut RetraceIngestStats,
) -> i32 {
    clear_last_error();
    if handle.is_null() || pixels.is_null() {
        set_last_error("handle or pixels is null");
        return RETRACE_ERR_NULL_PTR;
    }
    if masks.is_null() && mask_count > 0 {
        set_last_error("masks pointer is null while mask_count > 0");
        return RETRACE_ERR_NULL_PTR;
    }
    if pixels_len > isize::MAX as usize
        || mask_count > (isize::MAX as usize) / std::mem::size_of::<RetraceMaskRect>()
    {
        set_last_error("buffer or mask length exceeds isize::MAX");
        return RETRACE_ERR_INVALID_ARG;
    }
    if pixel_format != RETRACE_PIXEL_RGBA8888 && pixel_format != RETRACE_PIXEL_BGRA8888 {
        set_last_error(format!("unsupported pixel_format: {pixel_format}"));
        return RETRACE_ERR_INVALID_ARG;
    }

    let pixel_slice = slice::from_raw_parts(pixels, pixels_len);
    let mask_buf = parse_masks(masks, mask_count);

    let h = &*handle;
    let mut guard = match h.0.lock() {
        Ok(g) => g,
        Err(_) => {
            set_last_error("recorder mutex poisoned");
            return RETRACE_ERR_RUNTIME;
        }
    };

    let result = if pixel_format == RETRACE_PIXEL_BGRA8888 {
        guard.push_frame_bgra(
            pixel_slice,
            width,
            height,
            stride,
            timestamp_ms,
            mask_buf.as_slice(),
        )
    } else {
        guard.push_frame_rgba(
            pixel_slice,
            width,
            height,
            stride,
            timestamp_ms,
            mask_buf.as_slice(),
        )
    };

    match result {
        Ok(res) => {
            write_ingest(out_stats, res);
            RETRACE_OK
        }
        Err(e) => map_error(e),
    }
}

#[no_mangle]
pub unsafe extern "C" fn retrace_push_heartbeat(
    handle: *mut RetraceHandle,
    timestamp_ms: u64,
    out_stats: *mut RetraceIngestStats,
) -> i32 {
    clear_last_error();
    if handle.is_null() {
        set_last_error("handle is null");
        return RETRACE_ERR_NULL_PTR;
    }
    let h = &*handle;
    let mut guard = match h.0.lock() {
        Ok(g) => g,
        Err(_) => {
            set_last_error("recorder mutex poisoned");
            return RETRACE_ERR_RUNTIME;
        }
    };
    match guard.push_heartbeat(timestamp_ms) {
        Ok(res) => {
            write_ingest(out_stats, res);
            RETRACE_OK
        }
        Err(e) => map_error(e),
    }
}

#[no_mangle]
pub unsafe extern "C" fn retrace_push_touch(
    handle: *mut RetraceHandle,
    x: f32,
    y: f32,
    timestamp_ms: u64,
    kind: u8,
    out_seq: *mut u64,
) -> i32 {
    clear_last_error();
    if handle.is_null() {
        set_last_error("handle is null");
        return RETRACE_ERR_NULL_PTR;
    }
    let Some(tk) = TouchKind::from_u8(kind) else {
        set_last_error(format!("invalid touch kind: {kind}"));
        return RETRACE_ERR_INVALID_ARG;
    };
    let h = &*handle;
    let mut guard = match h.0.lock() {
        Ok(g) => g,
        Err(_) => {
            set_last_error("recorder mutex poisoned");
            return RETRACE_ERR_RUNTIME;
        }
    };
    match guard.push_touch(TouchPoint {
        x,
        y,
        timestamp_ms,
        kind: tk,
    }) {
        Ok(seq) => {
            if !out_seq.is_null() {
                *out_seq = seq;
            }
            RETRACE_OK
        }
        Err(e) => map_error(e),
    }
}

#[no_mangle]
pub unsafe extern "C" fn retrace_flush_async(handle: *mut RetraceHandle) -> i32 {
    if handle.is_null() {
        return RETRACE_ERR_NULL_PTR;
    }
    let h = &*handle;
    if let Ok(guard) = h.0.lock() {
        guard.flush_async();
        RETRACE_OK
    } else {
        RETRACE_ERR_RUNTIME
    }
}

#[no_mangle]
pub unsafe extern "C" fn retrace_clear(handle: *mut RetraceHandle) -> i32 {
    clear_last_error();
    if handle.is_null() {
        set_last_error("handle is null");
        return RETRACE_ERR_NULL_PTR;
    }
    let h = &*handle;
    let mut guard = match h.0.lock() {
        Ok(g) => g,
        Err(_) => {
            set_last_error("recorder mutex poisoned");
            return RETRACE_ERR_RUNTIME;
        }
    };
    match guard.clear() {
        Ok(()) => RETRACE_OK,
        Err(e) => map_error(e),
    }
}

#[no_mangle]
pub unsafe extern "C" fn retrace_export(
    storage_dir: *const c_char,
    output_path: *const c_char,
    format: u8,
    max_duration_ms: u64,
    render_touches: u8,
    out_stats: *mut RetraceExportStats,
) -> i32 {
    clear_last_error();
    let dir = match read_c_str(storage_dir, "storage_dir") {
        Ok(s) => s,
        Err(code) => return code,
    };
    let out = match read_c_str(output_path, "output_path") {
        Ok(s) => s,
        Err(code) => return code,
    };
    let Some(fmt) = ExportFormat::from_u8(format) else {
        set_last_error(format!("invalid export format: {format}"));
        return RETRACE_ERR_INVALID_ARG;
    };

    let opts = ExportOptions {
        max_duration_ms: if max_duration_ms > 0 {
            Some(max_duration_ms)
        } else {
            None
        },
        render_touches: render_touches != 0,
        ..ExportOptions::default()
    };

    match export_directory(&dir, &out, fmt, &opts) {
        Ok(stats) => {
            if !out_stats.is_null() {
                *out_stats = RetraceExportStats {
                    frame_count: stats.frame_count as u64,
                    touch_count: stats.touch_count as u64,
                    duration_ms: stats.duration_ms,
                    width: stats.width,
                    height: stats.height,
                    output_bytes: stats.output_bytes as u64,
                    recovered_segments: stats.recovered_segments as u64,
                    skipped_corrupt_tail: if stats.skipped_corrupt_tail { 1 } else { 0 },
                    encode_elapsed_ms: stats.encode_elapsed_ms,
                };
            }
            RETRACE_OK
        }
        Err(e) => map_error(e),
    }
}

#[no_mangle]
pub unsafe extern "C" fn retrace_inspect(
    storage_dir: *const c_char,
    out_inspection: *mut RetraceInspection,
) -> i32 {
    clear_last_error();
    if out_inspection.is_null() {
        set_last_error("out_inspection is null");
        return RETRACE_ERR_NULL_PTR;
    }
    let dir = match read_c_str(storage_dir, "storage_dir") {
        Ok(s) => s,
        Err(code) => return code,
    };
    match inspect_directory(&dir) {
        Ok(insp) => {
            *out_inspection = RetraceInspection {
                segment_count: insp.segment_count as u64,
                total_records: insp.total_records as u64,
                keyframe_count: insp.keyframe_count as u64,
                delta_count: insp.delta_count as u64,
                skip_count: insp.skip_count as u64,
                touch_count: insp.touch_count as u64,
                duration_ms: insp.duration_ms,
                skipped_corrupt_tail: if insp.skipped_corrupt_tail { 1 } else { 0 },
            };
            RETRACE_OK
        }
        Err(e) => map_error(e),
    }
}

#[no_mangle]
pub extern "C" fn retrace_last_error() -> *const c_char {
    LAST_ERROR.with(|slot| slot.borrow().as_ptr())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CString;

    #[test]
    fn ffi_roundtrip_webp_and_mp4() {
        let dir = std::env::temp_dir().join("retrace-ffi-test");
        let _ = std::fs::remove_dir_all(&dir);
        let dir_c = CString::new(dir.to_str().unwrap()).unwrap();
        let webp_path = dir.join("out.webp");
        let mp4_path = dir.join("out.mp4");
        let webp_c = CString::new(webp_path.to_str().unwrap()).unwrap();
        let mp4_c = CString::new(mp4_path.to_str().unwrap()).unwrap();

        unsafe {
            let handle = retrace_open(dir_c.as_ptr(), 360, 640, 2 * 1024 * 1024, 5_000, 0);
            assert!(!handle.is_null());

            let w = 360u32;
            let h = 640u32;
            let mut bgra = vec![240u8; (w * h * 4) as usize];
            let mask = RetraceMaskRect {
                x: 0.1,
                y: 0.2,
                width: 0.8,
                height: 0.1,
            };
            let mut ingest = RetraceIngestStats::default();
            for i in 0..4u64 {
                for y in (100 + i as usize * 30)..(160 + i as usize * 30) {
                    for x in 40..320 {
                        let p = (y * w as usize + x) * 4;
                        bgra[p] = 235;
                        bgra[p + 1] = 99;
                        bgra[p + 2] = 37;
                        bgra[p + 3] = 255;
                    }
                }
                let rc = retrace_push_frame(
                    handle,
                    bgra.as_ptr(),
                    bgra.len(),
                    w,
                    h,
                    w * 4,
                    RETRACE_PIXEL_BGRA8888,
                    1_000 + i * 400,
                    &mask,
                    1,
                    &mut ingest,
                );
                assert_eq!(rc, RETRACE_OK);
            }

            let mut seq = 0u64;
            assert_eq!(retrace_push_touch(handle, 0.5, 0.5, 1_400, 1, &mut seq), RETRACE_OK);
            assert_eq!(retrace_push_heartbeat(handle, 3_000, &mut ingest), RETRACE_OK);

            let mut insp = RetraceInspection::default();
            assert_eq!(retrace_inspect(dir_c.as_ptr(), &mut insp), RETRACE_OK);
            assert_eq!(insp.touch_count, 1);

            let mut webp_stats = RetraceExportStats::default();
            assert_eq!(
                retrace_export(dir_c.as_ptr(), webp_c.as_ptr(), 0, 30_000, 1, &mut webp_stats),
                RETRACE_OK
            );
            assert!(webp_stats.output_bytes > 100);

            let mut mp4_stats = RetraceExportStats::default();
            assert_eq!(
                retrace_export(dir_c.as_ptr(), mp4_c.as_ptr(), 1, 30_000, 1, &mut mp4_stats),
                RETRACE_OK
            );
            assert!(mp4_stats.output_bytes > 200);

            // Null mask pointer with non-zero mask_count must fail instead of silently recording unmasked PII.
            let bad_rc = retrace_push_frame(
                handle,
                bgra.as_ptr(),
                bgra.len(),
                w,
                h,
                w * 4,
                RETRACE_PIXEL_BGRA8888,
                3_500,
                std::ptr::null(),
                1,
                &mut ingest,
            );
            assert_eq!(bad_rc, RETRACE_ERR_NULL_PTR);

            retrace_close(handle);
        }

        let _ = std::fs::remove_dir_all(&dir);
    }
}
