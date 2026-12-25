#![allow(clippy::too_many_arguments, clippy::large_enum_variant)]

use std::ffi::c_void;
use std::path::PathBuf;
use std::slice;
use std::sync::Mutex;

use jni::objects::{JByteBuffer, JClass, JFloatArray, JLongArray, JObject, JString};
use jni::sys::{jboolean, jfloat, jint, jlong, jlongArray, JNI_TRUE};
use jni::JNIEnv;

use retrace_core::{
    export_directory, inspect_directory, ExportFormat, ExportOptions, IngestResult, MaskRect,
    MaskStyle, RecorderConfig, RetraceRecorder, TouchKind, TouchPoint,
};

struct Handle(Mutex<RetraceRecorder>);

fn throw_runtime(env: &mut JNIEnv, msg: &str) {
    let _ = env.throw_new("java/lang/RuntimeException", msg);
}

/// Zero-heap-allocation mask reader for up to 16 PII mask rects (64 floats on stack).
enum MaskStorage {
    Stack { len: usize, buf: [MaskRect; 16] },
    Heap(Vec<MaskRect>),
}

impl MaskStorage {
    fn as_slice(&self) -> &[MaskRect] {
        match self {
            MaskStorage::Stack { len, buf } => &buf[..*len],
            MaskStorage::Heap(v) => v.as_slice(),
        }
    }
}

fn parse_masks(env: &JNIEnv, masks_arr: &JFloatArray, count: jint) -> Result<MaskStorage, String> {
    if count <= 0 {
        return Ok(MaskStorage::Stack {
            len: 0,
            buf: [MaskRect {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            }; 16],
        });
    }
    if masks_arr.is_null() {
        return Err("masks array is null while mask_float_count > 0".into());
    }
    let float_len = (count as usize) & !3;
    if float_len == 0 {
        return Ok(MaskStorage::Stack {
            len: 0,
            buf: [MaskRect {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.0,
            }; 16],
        });
    }

    if float_len <= 64 {
        let mut raw = [0.0f32; 64];
        env.get_float_array_region(masks_arr, 0, &mut raw[..float_len])
            .map_err(|e| format!("mask array read: {e}"))?;
        let mut buf = [MaskRect {
            x: 0.0,
            y: 0.0,
            width: 0.0,
            height: 0.0,
        }; 16];
        let rects = float_len / 4;
        for (i, slot) in buf.iter_mut().enumerate().take(rects) {
            let base = i * 4;
            *slot = MaskRect {
                x: raw[base],
                y: raw[base + 1],
                width: raw[base + 2],
                height: raw[base + 3],
            };
        }
        Ok(MaskStorage::Stack { len: rects, buf })
    } else {
        let mut raw = vec![0.0f32; float_len];
        env.get_float_array_region(masks_arr, 0, &mut raw)
            .map_err(|e| format!("mask array read: {e}"))?;
        let mut out = Vec::with_capacity(float_len / 4);
        for chunk in raw.as_chunks::<4>().0 {
            out.push(MaskRect {
                x: chunk[0],
                y: chunk[1],
                width: chunk[2],
                height: chunk[3],
            });
        }
        Ok(MaskStorage::Heap(out))
    }
}

/// Writes ingest telemetry into a caller-reused `LongArray(5)` — zero JVM allocations per frame.
fn write_ingest_stats(env: &JNIEnv, out_stats: &JLongArray, res: IngestResult) {
    if out_stats.is_null() {
        return;
    }
    let vals: [jlong; 5] = [
        res.seq as jlong,
        res.kind as jlong,
        res.dirty_tiles as jlong,
        res.compressed_bytes as jlong,
        res.elapsed_us as jlong,
    ];
    let _ = env.set_long_array_region(out_stats, 0, &vals);
}

fn make_long_array(env: &mut JNIEnv, values: &[jlong]) -> jlongArray {
    match env.new_long_array(values.len() as i32) {
        Ok(arr) => {
            if env.set_long_array_region(&arr, 0, values).is_ok() {
                arr.into_raw()
            } else {
                std::ptr::null_mut()
            }
        }
        Err(_) => std::ptr::null_mut(),
    }
}

#[cfg(target_os = "android")]
mod android_bitmap {
    use jni::sys::{jobject, JNIEnv as RawJNIEnv};
    use std::ffi::c_void;

    pub const ANDROID_BITMAP_RESULT_SUCCESS: i32 = 0;
    pub const ANDROID_BITMAP_FORMAT_RGBA_8888: i32 = 1;

    #[repr(C)]
    #[derive(Default)]
    pub struct AndroidBitmapInfo {
        pub width: u32,
        pub height: u32,
        pub stride: u32,
        pub format: i32,
        pub flags: u32,
    }

    #[link(name = "jnigraphics")]
    extern "C" {
        pub fn AndroidBitmap_getInfo(
            env: *mut RawJNIEnv,
            jbitmap: jobject,
            info: *mut AndroidBitmapInfo,
        ) -> i32;
        pub fn AndroidBitmap_lockPixels(
            env: *mut RawJNIEnv,
            jbitmap: jobject,
            addr_ptr: *mut *mut c_void,
        ) -> i32;
        pub fn AndroidBitmap_unlockPixels(env: *mut RawJNIEnv, jbitmap: jobject) -> i32;
    }

    pub struct BitmapLockGuard {
        env: *mut RawJNIEnv,
        bitmap: jobject,
    }

    impl BitmapLockGuard {
        pub unsafe fn lock(
            env: *mut RawJNIEnv,
            bitmap: jobject,
        ) -> Result<(Self, AndroidBitmapInfo, *const u8), String> {
            let mut info = AndroidBitmapInfo::default();
            let rc = AndroidBitmap_getInfo(env, bitmap, &mut info);
            if rc != ANDROID_BITMAP_RESULT_SUCCESS {
                return Err(format!("AndroidBitmap_getInfo failed with code {rc}"));
            }
            if info.format != ANDROID_BITMAP_FORMAT_RGBA_8888 {
                return Err(format!(
                    "Unsupported bitmap format {}: expected RGBA_8888 (1)",
                    info.format
                ));
            }
            let mut ptr: *mut c_void = std::ptr::null_mut();
            let rc = AndroidBitmap_lockPixels(env, bitmap, &mut ptr);
            if rc != ANDROID_BITMAP_RESULT_SUCCESS || ptr.is_null() {
                return Err(format!("AndroidBitmap_lockPixels failed with code {rc}"));
            }
            Ok((Self { env, bitmap }, info, ptr as *const u8))
        }
    }

    impl Drop for BitmapLockGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = AndroidBitmap_unlockPixels(self.env, self.bitmap);
            }
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_io_retrace_android_RetraceNative_nativeOpen(
    mut env: JNIEnv,
    _class: JClass,
    storage_dir: JString,
    max_width: jint,
    max_height: jint,
    segment_size_bytes: jint,
    keyframe_interval_ms: jlong,
    mask_style: jint,
) -> jlong {
    let dir_str: String = match env.get_string(&storage_dir) {
        Ok(s) => s.into(),
        Err(e) => {
            throw_runtime(&mut env, &format!("Invalid storage_dir: {e}"));
            return 0;
        }
    };

    let mut cfg = RecorderConfig::new(PathBuf::from(dir_str));
    if max_width > 0 {
        cfg.max_width = max_width as u32;
    }
    if max_height > 0 {
        cfg.max_height = max_height as u32;
    }
    if segment_size_bytes > 0 {
        cfg.segment_size_bytes = segment_size_bytes as usize;
    }
    if keyframe_interval_ms > 0 {
        cfg.keyframe_interval_ms = keyframe_interval_ms as u64;
    }
    cfg.mask_style = if mask_style == 1 {
        MaskStyle::Pixelate
    } else {
        MaskStyle::Solid
    };

    match RetraceRecorder::open(cfg) {
        Ok(rec) => Box::into_raw(Box::new(Handle(Mutex::new(rec)))) as jlong,
        Err(e) => {
            throw_runtime(&mut env, &format!("RetraceRecorder::open failed: {e}"));
            0
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_io_retrace_android_RetraceNative_nativeClose(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    if handle != 0 {
        unsafe {
            let _ = Box::from_raw(handle as *mut Handle);
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_io_retrace_android_RetraceNative_nativePushBitmap(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    bitmap: JObject,
    timestamp_ms: jlong,
    masks: JFloatArray,
    mask_float_count: jint,
    out_stats: JLongArray,
) -> jboolean {
    if handle == 0 || bitmap.is_null() {
        return 0;
    }

    let mask_storage = match parse_masks(&env, &masks, mask_float_count) {
        Ok(m) => m,
        Err(e) => {
            throw_runtime(&mut env, &e);
            return 0;
        }
    };

    #[cfg(target_os = "android")]
    {
        let raw_env = env.get_native_interface();
        let raw_bitmap = bitmap.as_raw();
        let (_guard, info, ptr) =
            match unsafe { android_bitmap::BitmapLockGuard::lock(raw_env, raw_bitmap) } {
                Ok(v) => v,
                Err(e) => {
                    throw_runtime(&mut env, &e);
                    return 0;
                }
            };

        let total_bytes = (info.stride as usize).saturating_mul(info.height as usize);
        let pixels = unsafe { slice::from_raw_parts(ptr, total_bytes) };
        let h = unsafe { &*(handle as *const Handle) };
        let mut guard = match h.0.lock() {
            Ok(g) => g,
            Err(_) => return 0,
        };

        match guard.push_frame_rgba(
            pixels,
            info.width,
            info.height,
            info.stride,
            timestamp_ms.max(0) as u64,
            mask_storage.as_slice(),
        ) {
            Ok(res) => {
                write_ingest_stats(&env, &out_stats, res);
                JNI_TRUE
            }
            Err(e) => {
                throw_runtime(&mut env, &format!("push_frame_rgba failed: {e}"));
                0
            }
        }
    }

    #[cfg(not(target_os = "android"))]
    {
        let _ = (timestamp_ms, mask_storage, out_stats);
        throw_runtime(
            &mut env,
            "nativePushBitmap requires Android (libjnigraphics); use nativePushByteBuffer on host JVM",
        );
        0
    }
}

#[no_mangle]
pub extern "system" fn Java_io_retrace_android_RetraceNative_nativePushHeartbeat(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    timestamp_ms: jlong,
    out_stats: JLongArray,
) -> jboolean {
    if handle == 0 {
        return 0;
    }
    let h = unsafe { &*(handle as *const Handle) };
    let Ok(mut guard) = h.0.lock() else {
        return 0;
    };
    match guard.push_heartbeat(timestamp_ms.max(0) as u64) {
        Ok(res) => {
            write_ingest_stats(&env, &out_stats, res);
            JNI_TRUE
        }
        Err(e) => {
            throw_runtime(&mut env, &format!("push_heartbeat failed: {e}"));
            0
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_io_retrace_android_RetraceNative_nativePushByteBuffer(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    buffer: JByteBuffer,
    width: jint,
    height: jint,
    stride: jint,
    timestamp_ms: jlong,
    masks: JFloatArray,
    mask_float_count: jint,
    out_stats: JLongArray,
) -> jboolean {
    if handle == 0 || buffer.is_null() {
        return 0;
    }

    let mask_storage = match parse_masks(&env, &masks, mask_float_count) {
        Ok(m) => m,
        Err(e) => {
            throw_runtime(&mut env, &e);
            return 0;
        }
    };

    let ptr = match env.get_direct_buffer_address(&buffer) {
        Ok(p) => p,
        Err(e) => {
            throw_runtime(&mut env, &format!("DirectByteBuffer required: {e}"));
            return 0;
        }
    };
    let cap = match env.get_direct_buffer_capacity(&buffer) {
        Ok(c) => c,
        Err(e) => {
            throw_runtime(&mut env, &format!("DirectByteBuffer capacity error: {e}"));
            return 0;
        }
    };

    if width <= 0 || height <= 0 || stride < 0 {
        throw_runtime(&mut env, "width and height must be positive and stride non-negative");
        return 0;
    }

    let pixels = unsafe { slice::from_raw_parts(ptr as *const c_void as *const u8, cap) };
    let h = unsafe { &*(handle as *const Handle) };
    let mut guard = match h.0.lock() {
        Ok(g) => g,
        Err(_) => return 0,
    };

    match guard.push_frame_rgba(
        pixels,
        width as u32,
        height as u32,
        stride as u32,
        timestamp_ms.max(0) as u64,
        mask_storage.as_slice(),
    ) {
        Ok(res) => {
            write_ingest_stats(&env, &out_stats, res);
            JNI_TRUE
        }
        Err(e) => {
            throw_runtime(&mut env, &format!("push_frame_rgba failed: {e}"));
            0
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_io_retrace_android_RetraceNative_nativePushTouch(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
    x: jfloat,
    y: jfloat,
    timestamp_ms: jlong,
    kind: jint,
) -> jlong {
    if handle == 0 {
        return -1;
    }
    let Some(tk) = TouchKind::from_u8(kind as u8) else {
        return -1;
    };
    let h = unsafe { &*(handle as *const Handle) };
    let Ok(mut guard) = h.0.lock() else {
        return -1;
    };
    match guard.push_touch(TouchPoint {
        x,
        y,
        timestamp_ms: timestamp_ms.max(0) as u64,
        kind: tk,
    }) {
        Ok(seq) => seq as jlong,
        Err(e) => {
            throw_runtime(&mut env, &format!("push_touch failed: {e}"));
            -1
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_io_retrace_android_RetraceNative_nativeFlushAsync(
    _env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    if handle == 0 {
        return;
    }
    let h = unsafe { &*(handle as *const Handle) };
    if let Ok(guard) = h.0.lock() {
        guard.flush_async();
    }
}

#[no_mangle]
pub extern "system" fn Java_io_retrace_android_RetraceNative_nativeClear(
    mut env: JNIEnv,
    _class: JClass,
    handle: jlong,
) {
    if handle == 0 {
        return;
    }
    let h = unsafe { &*(handle as *const Handle) };
    if let Ok(mut guard) = h.0.lock() {
        if let Err(e) = guard.clear() {
            throw_runtime(&mut env, &format!("clear failed: {e}"));
        }
    }
}

fn export_common(
    env: &mut JNIEnv,
    storage_dir: JString,
    output_path: JString,
    max_duration_ms: jlong,
    render_touches: jboolean,
    format: ExportFormat,
) -> jlongArray {
    let dir_str: String = match env.get_string(&storage_dir) {
        Ok(s) => s.into(),
        Err(e) => {
            throw_runtime(env, &format!("Invalid storage_dir: {e}"));
            return std::ptr::null_mut();
        }
    };
    let out_str: String = match env.get_string(&output_path) {
        Ok(s) => s.into(),
        Err(e) => {
            throw_runtime(env, &format!("Invalid output_path: {e}"));
            return std::ptr::null_mut();
        }
    };

    let opts = ExportOptions {
        max_duration_ms: if max_duration_ms > 0 {
            Some(max_duration_ms as u64)
        } else {
            None
        },
        render_touches: render_touches == JNI_TRUE,
        ..ExportOptions::default()
    };

    match export_directory(&dir_str, &out_str, format, &opts) {
        Ok(stats) => make_long_array(
            env,
            &[
                stats.frame_count as jlong,
                stats.touch_count as jlong,
                stats.duration_ms as jlong,
                stats.width as jlong,
                stats.height as jlong,
                stats.output_bytes as jlong,
                stats.encode_elapsed_ms as jlong,
            ],
        ),
        Err(e) => {
            throw_runtime(env, &format!("export failed: {e}"));
            std::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_io_retrace_android_RetraceNative_nativeExportWebp(
    mut env: JNIEnv,
    _class: JClass,
    storage_dir: JString,
    output_path: JString,
    max_duration_ms: jlong,
    render_touches: jboolean,
) -> jlongArray {
    export_common(
        &mut env,
        storage_dir,
        output_path,
        max_duration_ms,
        render_touches,
        ExportFormat::Webp,
    )
}

#[no_mangle]
pub extern "system" fn Java_io_retrace_android_RetraceNative_nativeExportMp4(
    mut env: JNIEnv,
    _class: JClass,
    storage_dir: JString,
    output_path: JString,
    max_duration_ms: jlong,
    render_touches: jboolean,
) -> jlongArray {
    export_common(
        &mut env,
        storage_dir,
        output_path,
        max_duration_ms,
        render_touches,
        ExportFormat::Mp4,
    )
}

#[no_mangle]
pub extern "system" fn Java_io_retrace_android_RetraceNative_nativeInspect(
    mut env: JNIEnv,
    _class: JClass,
    storage_dir: JString,
) -> jlongArray {
    let dir_str: String = match env.get_string(&storage_dir) {
        Ok(s) => s.into(),
        Err(e) => {
            throw_runtime(&mut env, &format!("Invalid storage_dir: {e}"));
            return std::ptr::null_mut();
        }
    };

    match inspect_directory(&dir_str) {
        Ok(insp) => make_long_array(
            &mut env,
            &[
                insp.segment_count as jlong,
                insp.total_records as jlong,
                insp.keyframe_count as jlong,
                insp.delta_count as jlong,
                insp.touch_count as jlong,
                insp.duration_ms as jlong,
                if insp.skipped_corrupt_tail { 1 } else { 0 },
            ],
        ),
        Err(e) => {
            throw_runtime(&mut env, &format!("inspect failed: {e}"));
            std::ptr::null_mut()
        }
    }
}
