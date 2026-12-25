package io.retrace.android

import android.graphics.Bitmap
import java.nio.ByteBuffer

internal object RetraceNative {
    init {
        System.loadLibrary("retrace_jni")
    }

    @JvmStatic
    external fun nativeOpen(
        storageDir: String,
        maxWidth: Int,
        maxHeight: Int,
        segmentSizeBytes: Int,
        keyframeIntervalMs: Long,
        maskStyle: Int,
    ): Long

    @JvmStatic
    external fun nativeClose(handle: Long)

    /**
     * Zero-copy, zero-allocation ingestion via NDK `AndroidBitmap_lockPixels`.
     * Writes `[seq, kind, dirtyTiles, compressedBytes, elapsedUs]` into caller-reused [outStats].
     */
    @JvmStatic
    external fun nativePushBitmap(
        handle: Long,
        bitmap: Bitmap,
        timestampMs: Long,
        masks: FloatArray?,
        maskFloatCount: Int,
        outStats: LongArray,
    ): Boolean

    /**
     * Ultra-fast 0-GPU / 0-CPU heartbeat when `OnDrawListener` indicates no UI redraw occurred.
     * Writes `[seq, kind, 0, 0, elapsedUs]` into caller-reused [outStats].
     */
    @JvmStatic
    external fun nativePushHeartbeat(
        handle: Long,
        timestampMs: Long,
        outStats: LongArray,
    ): Boolean

    /** Fallback zero-copy ingestion via DirectByteBuffer. */
    @JvmStatic
    external fun nativePushByteBuffer(
        handle: Long,
        buffer: ByteBuffer,
        width: Int,
        height: Int,
        stride: Int,
        timestampMs: Long,
        masks: FloatArray?,
        maskFloatCount: Int,
        outStats: LongArray,
    ): Boolean

    @JvmStatic
    external fun nativePushTouch(
        handle: Long,
        x: Float,
        y: Float,
        timestampMs: Long,
        kind: Int,
    ): Long

    @JvmStatic
    external fun nativeFlushAsync(handle: Long)

    @JvmStatic
    external fun nativeClear(handle: Long)

    @JvmStatic
    external fun nativeExportWebp(
        storageDir: String,
        outputPath: String,
        maxDurationMs: Long,
        renderTouches: Boolean,
    ): LongArray

    @JvmStatic
    external fun nativeExportMp4(
        storageDir: String,
        outputPath: String,
        maxDurationMs: Long,
        renderTouches: Boolean,
    ): LongArray

    @JvmStatic
    external fun nativeInspect(storageDir: String): LongArray
}
