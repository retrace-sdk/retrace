package io.retrace.android

import android.app.Application
import android.content.Context
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.File
import java.util.concurrent.atomic.AtomicLong

/**
 * Retrace — Rust-powered, zero-infrastructure Android Flight Recorder.
 *
 * Continuously records the last 30–60s of UI activity into a crash-resilient rotating `mmap`
 * ring buffer with zero MediaCodec conflicts, and exports a standalone Animated WebP replay
 * whenever a crash or user bug report occurs.
 */
object Retrace {
    private const val DIR_NAME = "retrace_ring"
    private const val CRASH_MARKER = ".crash_pending"
    private const val PENDING_CRASH_PREFIX = "pending_crash_replay"
    private const val PENDING_CRASH_META = "pending_crash_replay.meta"

    private val nativeHandle = AtomicLong(0L)
    private var capturer: ScreenCapturer? = null
    private var installedApp: Application? = null
    private var crashReplayJob: Job? = null

    private val _lastMetrics = MutableStateFlow<FrameMetrics?>(null)
    val lastMetrics: StateFlow<FrameMetrics?> = _lastMetrics.asStateFlow()

    @Volatile
    private var detectedCrashOnStartup: Boolean = false

    fun storageDir(context: Context): File = File(context.noBackupFilesDir, DIR_NAME)

    /**
     * Installs Retrace for the Application. Call once from `Application.onCreate()`.
     *
     * Pass an optional [onCrashReplay] suspending callback to enable **zero-user-interaction,
     * automatic crash reporting**: whenever the previous session ended in a crash, Retrace exports
     * the exact pre-crash frames in the background (before new-session frames overwrite the ring)
     * and invokes [onCrashReplay] with the exported MP4/WebP.
     *
     * - Return normally from [onCrashReplay] to automatically acknowledge and clear the crash marker.
     * - Throw from [onCrashReplay] (e.g., network offline / 5xx) to keep the crash marker pending
     *   for retry; exceptions are caught and never crash the host app.
     * - Retrace itself contains zero networking code: use your app's own HTTP client (OkHttp,
     *   Slack/Discord webhook, S3, Sentry, etc.) inside [onCrashReplay].
     */
    @Synchronized
    fun install(
        application: Application,
        config: RetraceConfig = RetraceConfig(),
        onCrashReplay: (suspend (ExportResult) -> Unit)? = null,
    ) {
        if (nativeHandle.get() != 0L) return

        val dir = storageDir(application).apply { mkdirs() }
        val marker = File(dir, CRASH_MARKER)
        detectedCrashOnStartup = marker.exists()

        val handle = RetraceNative.nativeOpen(
            storageDir = dir.absolutePath,
            maxWidth = config.maxWidth,
            maxHeight = config.maxHeight,
            segmentSizeBytes = config.segmentSizeBytes,
            keyframeIntervalMs = config.keyframeIntervalMs,
            maskStyle = config.maskStyle.nativeValue,
        )
        nativeHandle.set(handle)
        installedApp = application

        if (config.installCrashHandler) {
            val prevHandler = Thread.getDefaultUncaughtExceptionHandler()
            Thread.setDefaultUncaughtExceptionHandler { thread, throwable ->
                try {
                    File(dir, CRASH_MARKER).writeText("${System.currentTimeMillis()}\n${throwable.javaClass.name}")
                    val h = nativeHandle.get()
                    if (h != 0L) {
                        RetraceNative.nativeFlushAsync(h)
                    }
                } catch (_: Throwable) {
                }
                prevHandler?.uncaughtException(thread, throwable)
            }
        }

        val cap = ScreenCapturer(
            config = config,
            nativeHandleProvider = { nativeHandle.get() },
            onMetrics = { _lastMetrics.value = it },
        )
        val stagedReplay = if (detectedCrashOnStartup && onCrashReplay != null) {
            loadStagedCrashReplay(dir, config.crashReplayFormat)
        } else {
            null
        }
        val shouldAutoExportCrash = detectedCrashOnStartup && onCrashReplay != null
        if (shouldAutoExportCrash && stagedReplay == null) {
            // Pause frame writes until the pre-crash ring is exported (~140ms) while still
            // registering ActivityLifecycleCallbacks immediately so the launch Activity is tracked.
            cap.pause()
        }
        cap.start(application)
        capturer = cap

        if (detectedCrashOnStartup && onCrashReplay != null) {
            crashReplayJob = CoroutineScope(SupervisorJob() + Dispatchers.IO).launch {
                val exported: ExportResult? = if (stagedReplay != null) {
                    stagedReplay
                } else {
                    try {
                        val insp = inspect(application)
                        if (insp.keyframeCount > 0) {
                            val stagedFile = File(dir, "$PENDING_CRASH_PREFIX.${config.crashReplayFormat.fileExtension}")
                            val result = exportReplay(
                                context = application,
                                outputFile = stagedFile,
                                maxDurationMs = config.crashReplayMaxDurationMs,
                                renderTouches = config.recordTouches,
                                format = config.crashReplayFormat,
                            )
                            saveStagedCrashMeta(dir, result)
                            result
                        } else {
                            acknowledgeCrashReplay(application)
                            null
                        }
                    } catch (_: Throwable) {
                        acknowledgeCrashReplay(application)
                        null
                    } finally {
                        if (nativeHandle.get() == handle) {
                            cap.resume()
                        }
                    }
                }

                if (exported != null && nativeHandle.get() == handle) {
                    try {
                        onCrashReplay(exported)
                        acknowledgeCrashReplay(application)
                    } catch (_: Throwable) {
                        // Host callback failed (e.g., offline / 5xx): keep staged MP4 & marker
                        // intact so the exact original pre-crash video retries on next launch.
                    }
                }
            }
        }
    }

    /** Returns `true` if the previous session crashed and left surviving mmap frames on disk. */
    fun hasPendingCrashReplay(context: Context): Boolean {
        if (detectedCrashOnStartup) return true
        return File(storageDir(context), CRASH_MARKER).exists()
    }

    /** Clears the crash marker and any staged crash replay after handling. */
    fun acknowledgeCrashReplay(context: Context) {
        detectedCrashOnStartup = false
        val dir = storageDir(context)
        File(dir, CRASH_MARKER).delete()
        File(dir, PENDING_CRASH_META).delete()
        ExportFormat.entries.forEach { fmt ->
            File(dir, "$PENDING_CRASH_PREFIX.${fmt.fileExtension}").delete()
        }
    }

    private fun saveStagedCrashMeta(dir: File, result: ExportResult) {
        try {
            File(dir, PENDING_CRASH_META).writeText(
                listOf(
                    result.frameCount,
                    result.touchCount,
                    result.durationMs,
                    result.width,
                    result.height,
                    result.outputBytes,
                    result.encodeElapsedMs,
                ).joinToString(",")
            )
        } catch (_: Throwable) {
        }
    }

    private fun loadStagedCrashReplay(dir: File, format: ExportFormat): ExportResult? {
        val videoFile = File(dir, "$PENDING_CRASH_PREFIX.${format.fileExtension}")
        val metaFile = File(dir, PENDING_CRASH_META)
        if (!videoFile.isFile || videoFile.length() == 0L || !metaFile.isFile) return null
        return try {
            val parts = metaFile.readText().trim().split(",")
            if (parts.size < 7) return null
            ExportResult(
                file = videoFile,
                frameCount = parts[0].toInt(),
                touchCount = parts[1].toInt(),
                durationMs = parts[2].toLong(),
                width = parts[3].toInt(),
                height = parts[4].toInt(),
                outputBytes = parts[5].toLong(),
                encodeElapsedMs = parts[6].toLong(),
            )
        } catch (_: Throwable) {
            null
        }
    }

    fun pause() {
        capturer?.pause()
    }

    fun resume() {
        capturer?.resume()
    }

    /**
     * Recovers surviving frames from the rotating mmap ring buffer and encodes them into a
     * standalone, playable Animated WebP or H.264 MP4 file on a background dispatcher.
     */
    suspend fun exportReplay(
        context: Context,
        outputFile: File? = null,
        maxDurationMs: Long = 30_000L,
        renderTouches: Boolean = true,
        format: ExportFormat = ExportFormat.WEBP,
    ): ExportResult = withContext(Dispatchers.IO) {
        val h = nativeHandle.get()
        if (h != 0L) {
            RetraceNative.nativeFlushAsync(h)
        }
        val targetFile = outputFile
            ?: File(
                RetraceShare.exportsDir(context),
                "retrace_${System.currentTimeMillis()}.${format.fileExtension}",
            )
        val dirPath = storageDir(context).absolutePath
        val stats = when (format) {
            ExportFormat.WEBP -> RetraceNative.nativeExportWebp(
                storageDir = dirPath,
                outputPath = targetFile.absolutePath,
                maxDurationMs = maxDurationMs,
                renderTouches = renderTouches,
            )
            ExportFormat.MP4 -> RetraceNative.nativeExportMp4(
                storageDir = dirPath,
                outputPath = targetFile.absolutePath,
                maxDurationMs = maxDurationMs,
                renderTouches = renderTouches,
            )
        }
        ExportResult(
            file = targetFile,
            frameCount = stats[0].toInt(),
            touchCount = stats[1].toInt(),
            durationMs = stats[2],
            width = stats[3].toInt(),
            height = stats[4].toInt(),
            outputBytes = stats[5],
            encodeElapsedMs = stats[6],
        )
    }

    /** Convenience wrapper for exporting a faststart H.264 MP4 replay. */
    suspend fun exportMp4(
        context: Context,
        outputFile: File? = null,
        maxDurationMs: Long = 30_000L,
        renderTouches: Boolean = true,
    ): ExportResult = exportReplay(
        context = context,
        outputFile = outputFile,
        maxDurationMs = maxDurationMs,
        renderTouches = renderTouches,
        format = ExportFormat.MP4,
    )

    /**
     * Opens the user's email client (Gmail, Outlook, etc.) pre-addressed to [recipients] with the
     * exported [replay] (`.mp4` or `.webp`) and non-PII device diagnostics attached.
     *
     * Requires zero backend storage and zero `INTERNET` permission. Falls back to the system Share
     * Sheet if no dedicated email client is installed.
     *
     * @return `true` if a mail or share activity was launched.
     */
    fun shareByEmail(
        context: Context,
        recipients: List<String>,
        replay: ExportResult,
        subject: String = "[Bug Report] ${context.packageName}",
        body: String = RetraceShare.buildDefaultDiagnosticBody(context, replay),
    ): Boolean {
        val mailIntent = RetraceShare.createEmailIntent(
            context = context,
            recipients = recipients,
            replay = replay,
            subject = subject,
            body = body,
        )
        return try {
            context.startActivity(mailIntent)
            true
        } catch (_: android.content.ActivityNotFoundException) {
            share(context = context, replay = replay, subject = subject, body = body)
        }
    }

    /**
     * Opens the system Share Sheet so users or QA can send [replay] directly to Email, Slack,
     * Discord, Teams, KakaoTalk, or any installed app with zero backend infrastructure.
     *
     * @return `true` if the share chooser was launched.
     */
    fun share(
        context: Context,
        replay: ExportResult,
        subject: String = "[Bug Report] ${context.packageName}",
        body: String = RetraceShare.buildDefaultDiagnosticBody(context, replay),
        chooserTitle: String = "Share Retrace Replay",
    ): Boolean {
        val intent = RetraceShare.createShareIntent(
            context = context,
            replay = replay,
            subject = subject,
            body = body,
            chooserTitle = chooserTitle,
        )
        return try {
            context.startActivity(intent)
            true
        } catch (_: android.content.ActivityNotFoundException) {
            false
        }
    }

    /** Inspects the current mmap ring buffer without running WebP encoding. */
    fun inspect(context: Context): InspectionResult {
        val arr = RetraceNative.nativeInspect(storageDir(context).absolutePath)
        return InspectionResult(
            segmentCount = arr[0].toInt(),
            totalRecords = arr[1].toInt(),
            keyframeCount = arr[2].toInt(),
            deltaCount = arr[3].toInt(),
            touchCount = arr[4].toInt(),
            durationMs = arr[5],
            skippedCorruptTail = arr[6] != 0L,
        )
    }

    /** Clears recorded segments. */
    fun clear(context: Context) {
        val h = nativeHandle.get()
        if (h != 0L) {
            RetraceNative.nativeClear(h)
        }
        acknowledgeCrashReplay(context)
    }

    @Synchronized
    fun shutdown() {
        crashReplayJob?.cancel()
        crashReplayJob = null
        installedApp?.let { app -> capturer?.stop(app) }
        capturer = null
        installedApp = null
        val h = nativeHandle.getAndSet(0L)
        if (h != 0L) {
            RetraceNative.nativeClose(h)
        }
    }
}
