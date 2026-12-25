package io.retrace.android

/** Visual redaction style applied inside native Rust memory before disk storage. */
enum class MaskStyle(internal val nativeValue: Int) {
    SOLID(0),
    PIXELATE(1),
}

/** Container format produced by [Retrace.exportReplay]. */
enum class ExportFormat(val fileExtension: String) {
    /** Lossless dirty-subrect Animated WebP (smallest for crisp UI, native in Slack/Jira/browsers). */
    WEBP("webp"),
    /** Standard faststart H.264/AVC1 MP4 (universal playback across web, Slack, Jira, QuickTime, video players). */
    MP4("mp4"),
}

/** Configuration for [Retrace.install]. */
data class RetraceConfig(
    /** Baseline capture rate when user is idle (default: 2 FPS = every 500ms). */
    val idleFps: Int = 2,
    /** Boosted capture rate immediately after user touch/scroll (default: 10 FPS = every 100ms). */
    val activeFps: Int = 10,
    /** How long (ms) to stay in [activeFps] after the last touch event. */
    val boostDurationMs: Long = 1_500L,
    /** Max output width in pixels (aspect ratio preserved). */
    val maxWidth: Int = 360,
    /** Max output height in pixels (aspect ratio preserved). */
    val maxHeight: Int = 800,
    /** Size in bytes of each of the 2 rotating mmap segments (total disk budget = 2x). */
    val segmentSizeBytes: Int = 4 * 1024 * 1024,
    /** Minimum interval between periodic keyframes in milliseconds. */
    val keyframeIntervalMs: Long = 5_000L,
    /** How sensitive PII regions are redacted. */
    val maskStyle: MaskStyle = MaskStyle.SOLID,
    /** Extra safety padding (dp) around masked bounds to prevent edge bleed during fast scroll. */
    val maskPaddingDp: Float = 4f,
    /** Automatically redact password/email EditText fields. */
    val maskPasswordsAutomatically: Boolean = true,
    /**
     * Optional Strict Privacy Mode (GDPR / Fintech / Healthcare): when `true`, automatically
     * redacts all Android `TextView`, `EditText`, and `WebView` widgets unless explicitly
     * whitelisted with `View.setRetraceUnmasked(true)` or `Modifier.retraceUnmask()`.
     * Note: Jetpack Compose `Text` nodes are canvas-drawn and should still use `Modifier.retraceMask()`
     * on sensitive screens/containers.
     */
    val maskAllText: Boolean = false,
    /**
     * Optional strict privacy mode: when `true`, skips capture completely on windows flagged with
     * `WindowManager.LayoutParams.FLAG_SECURE` (e.g., PIN keypads, DRM).
     * When `false` (default), Retrace falls back to in-process view rendering on `FLAG_SECURE`
     * windows while still applying in-RAM PII masks (`retraceMask()` / password auto-masking).
     */
    val respectFlagSecure: Boolean = false,
    /** Record touch coordinates so exported replays show user tap ripples. */
    val recordTouches: Boolean = true,
    /** Install an UncaughtExceptionHandler hook that marks pending crash replays and flushes mmap. */
    val installCrashHandler: Boolean = true,
    /** Container format automatically exported for `Retrace.install`'s `onCrashReplay` callback. */
    val crashReplayFormat: ExportFormat = ExportFormat.MP4,
    /** Max duration (ms) automatically exported for `Retrace.install`'s `onCrashReplay` callback. */
    val crashReplayMaxDurationMs: Long = 30_000L,
)

/** Real-time telemetry emitted by Rust after each captured frame. */
data class FrameMetrics(
    val seq: Long,
    val kind: FrameKind,
    val dirtyTiles: Int,
    val compressedBytes: Int,
    val elapsedUs: Long,
    val currentTargetFps: Int,
    val isBoosted: Boolean,
    /** True when `OnDrawListener` skipped `PixelCopy` GPU readback completely. */
    val skippedGpuCopy: Boolean = false,
)

enum class FrameKind(internal val code: Int) {
    KEYFRAME(1),
    DELTA(2),
    SKIPPED(4);

    companion object {
        fun fromCode(code: Int): FrameKind = entries.firstOrNull { it.code == code } ?: SKIPPED
    }
}

/** Statistics returned by [Retrace.exportReplay]. */
data class ExportResult(
    val file: java.io.File,
    val frameCount: Int,
    val touchCount: Int,
    val durationMs: Long,
    val width: Int,
    val height: Int,
    val outputBytes: Long,
    val encodeElapsedMs: Long,
)

/** Summary returned by [Retrace.inspect]. */
data class InspectionResult(
    val segmentCount: Int,
    val totalRecords: Int,
    val keyframeCount: Int,
    val deltaCount: Int,
    val touchCount: Int,
    val durationMs: Long,
    val skippedCorruptTail: Boolean,
)
