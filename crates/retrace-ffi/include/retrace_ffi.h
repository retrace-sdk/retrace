#ifndef RETRACE_FFI_H
#define RETRACE_FFI_H

#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/** Opaque handle to a thread-safe RetraceRecorder instance. */
typedef struct RetraceHandle RetraceHandle;

/** FFI status codes. */
enum {
    RETRACE_OK = 0,
    RETRACE_ERR_NULL_PTR = -1,
    RETRACE_ERR_INVALID_ARG = -2,
    RETRACE_ERR_RUNTIME = -3,
    RETRACE_ERR_EMPTY = -4,
};

/** Supported 4-channel pixel layouts for retrace_push_frame. */
enum {
    RETRACE_PIXEL_RGBA8888 = 0,
    RETRACE_PIXEL_BGRA8888 = 1,
};

/** Visual PII redaction style. */
enum {
    RETRACE_MASK_SOLID = 0,
    RETRACE_MASK_PIXELATE = 1,
};

/** Export container format. */
enum {
    RETRACE_FORMAT_WEBP = 0,
    RETRACE_FORMAT_MP4 = 1,
};

/** Touch interaction phase. */
enum {
    RETRACE_TOUCH_DOWN = 1,
    RETRACE_TOUCH_MOVE = 2,
    RETRACE_TOUCH_UP = 3,
};

/** Normalized [0.0, 1.0] rectangle specifying a PII region to redact. */
typedef struct RetraceMaskRect {
    float x;
    float y;
    float width;
    float height;
} RetraceMaskRect;

/** Per-frame telemetry returned by retrace_push_frame / retrace_push_heartbeat. */
typedef struct RetraceIngestStats {
    uint64_t seq;
    uint8_t kind;
    uint32_t dirty_tiles;
    uint32_t total_tiles;
    uint64_t compressed_bytes;
    uint64_t elapsed_us;
} RetraceIngestStats;

/** Statistics returned after exporting Animated WebP or H.264 MP4. */
typedef struct RetraceExportStats {
    uint64_t frame_count;
    uint64_t touch_count;
    uint64_t duration_ms;
    uint32_t width;
    uint32_t height;
    uint64_t output_bytes;
    uint64_t recovered_segments;
    uint8_t skipped_corrupt_tail;
    uint64_t encode_elapsed_ms;
} RetraceExportStats;

/** Storage directory summary obtained without encoding video. */
typedef struct RetraceInspection {
    uint64_t segment_count;
    uint64_t total_records;
    uint64_t keyframe_count;
    uint64_t delta_count;
    uint64_t skip_count;
    uint64_t touch_count;
    uint64_t duration_ms;
    uint8_t skipped_corrupt_tail;
} RetraceInspection;

/**
 * Opens or initializes a Retrace mmap flight recorder in `storage_dir`.
 * Returns NULL on failure (call `retrace_last_error()` for details).
 */
RetraceHandle *retrace_open(
    const char *storage_dir,
    uint32_t max_width,
    uint32_t max_height,
    uint64_t segment_size_bytes,
    uint64_t keyframe_interval_ms,
    uint8_t mask_style
);

/** Closes and frees a RetraceHandle opened with `retrace_open`. Safe to pass NULL. */
void retrace_close(RetraceHandle *handle);

/**
 * Ingests an RGBA8888 or BGRA8888 pixel buffer with zero intermediate copies.
 * `masks` may be NULL when `mask_count == 0`. `out_stats` may be NULL.
 */
int32_t retrace_push_frame(
    RetraceHandle *handle,
    const uint8_t *pixels,
    size_t pixels_len,
    uint32_t width,
    uint32_t height,
    uint32_t stride,
    uint8_t pixel_format,
    uint64_t timestamp_ms,
    const RetraceMaskRect *masks,
    size_t mask_count,
    RetraceIngestStats *out_stats
);

/** Records a 0-GPU / 0-CPU heartbeat when the UI has not changed since the last frame. */
int32_t retrace_push_heartbeat(
    RetraceHandle *handle,
    uint64_t timestamp_ms,
    RetraceIngestStats *out_stats
);

/** Records a normalized [0.0, 1.0] touch event into the mmap ring buffer. */
int32_t retrace_push_touch(
    RetraceHandle *handle,
    float x,
    float y,
    uint64_t timestamp_ms,
    uint8_t kind,
    uint64_t *out_seq
);

/** Asynchronously flushes dirty mmap pages to disk. */
int32_t retrace_flush_async(RetraceHandle *handle);

/** Clears all recorded segments. */
int32_t retrace_clear(RetraceHandle *handle);

/**
 * Recovers surviving frames from `storage_dir` and exports Animated WebP (`RETRACE_FORMAT_WEBP`)
 * or faststart H.264 MP4 (`RETRACE_FORMAT_MP4`) to `output_path`.
 * Pass `max_duration_ms == 0` to export the entire retained timeline.
 */
int32_t retrace_export(
    const char *storage_dir,
    const char *output_path,
    uint8_t format,
    uint64_t max_duration_ms,
    uint8_t render_touches,
    RetraceExportStats *out_stats
);

/** Inspects `storage_dir` without running video encoding. */
int32_t retrace_inspect(
    const char *storage_dir,
    RetraceInspection *out_inspection
);

/** Returns the last thread-local error message (NUL-terminated UTF-8, valid until next call). */
const char *retrace_last_error(void);

#ifdef __cplusplus
}
#endif

#endif /* RETRACE_FFI_H */
