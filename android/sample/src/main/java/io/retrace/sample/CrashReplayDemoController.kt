package io.retrace.sample

import io.retrace.android.ExportResult
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.io.File
import java.io.IOException
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

enum class CrashReplayStatus {
    IDLE,
    PENDING_RETRY,
    DELIVERED,
}

data class CrashReplayRecord(
    val receivedAtEpochMs: Long,
    val format: String,
    val preservedFilePath: String,
    val fileSizeBytes: Long,
    val frameCount: Int,
    val touchCount: Int,
    val durationMs: Long,
    val width: Int,
    val height: Int,
    val encodeElapsedMs: Long,
    val attemptCount: Int,
    val lastErrorMessage: String? = null,
) {
    fun toExportResultOrNull(): ExportResult? {
        if (preservedFilePath.isBlank()) return null
        val file = File(preservedFilePath)
        if (!file.isFile || file.length() == 0L) return null
        return ExportResult(
            file = file,
            frameCount = frameCount,
            touchCount = touchCount,
            durationMs = durationMs,
            width = width,
            height = height,
            outputBytes = file.length(),
            encodeElapsedMs = encodeElapsedMs,
        )
    }
}

data class CrashReplayDemoSnapshot(
    val simulateUploadFailure: Boolean = false,
    val status: CrashReplayStatus = CrashReplayStatus.IDLE,
    val lastRecord: CrashReplayRecord? = null,
    val eventLog: List<String> = emptyList(),
)

data class CrashReplayDemoState(
    val simulateUploadFailure: Boolean = false,
    val status: CrashReplayStatus = CrashReplayStatus.IDLE,
    val isProcessingStartupCrash: Boolean = false,
    val lastRecord: CrashReplayRecord? = null,
    val eventLog: List<String> = emptyList(),
)

interface CrashReplayDemoStore {
    fun load(): CrashReplayDemoSnapshot
    fun save(snapshot: CrashReplayDemoSnapshot)
}

/**
 * Thrown inside `Retrace.install(..., onCrashReplay = ...)` when the developer enables
 * "Simulate Upload Failure" so Retrace keeps the staged pre-crash replay pending for retry.
 */
class SimulatedUploadFailureException(message: String) : IOException(message)

/**
 * Coordinates the sample app's `onCrashReplay` demo lifecycle with zero network calls.
 *
 * When Retrace delivers a staged pre-crash [ExportResult]:
 * 1. Copies the staged file into [preservedReplaysDir] BEFORE returning, because Retrace
 *    auto-deletes `pending_crash_replay.*` immediately after `onCrashReplay` returns normally.
 * 2. If `simulateUploadFailure` is enabled, persists [CrashReplayStatus.PENDING_RETRY] and throws
 *    [SimulatedUploadFailureException] so Retrace keeps the staged replay on disk for next launch.
 * 3. If `simulateUploadFailure` is disabled, persists [CrashReplayStatus.DELIVERED] and returns
 *    normally so Retrace auto-cleans the crash marker and staged file.
 */
class CrashReplayDemoController(
    private val store: CrashReplayDemoStore,
    private val preservedReplaysDir: File,
    private val clock: () -> Long = { System.currentTimeMillis() },
) {
    private val lock = Any()
    private val _state: MutableStateFlow<CrashReplayDemoState>
    val state: StateFlow<CrashReplayDemoState>

    init {
        val loaded = store.load()
        _state = MutableStateFlow(
            CrashReplayDemoState(
                simulateUploadFailure = loaded.simulateUploadFailure,
                status = loaded.status,
                isProcessingStartupCrash = false,
                lastRecord = loaded.lastRecord,
                eventLog = loaded.eventLog,
            )
        )
        state = _state.asStateFlow()
    }

    fun setSimulateUploadFailure(enabled: Boolean) {
        synchronized(lock) {
            val current = _state.value
            if (current.simulateUploadFailure == enabled) return
            val modeNote = if (enabled) {
                "Failure simulation ON — next onCrashReplay will throw & keep staged replay"
            } else {
                "Failure simulation OFF — next onCrashReplay will succeed & auto-clean"
            }
            val updatedLog = appendLog(current.eventLog, modeNote)
            val next = current.copy(
                simulateUploadFailure = enabled,
                eventLog = updatedLog,
            )
            persistAndEmit(next)
        }
    }

    fun onStartupPendingCrashDetected() {
        synchronized(lock) {
            val current = _state.value
            _state.value = current.copy(
                isProcessingStartupCrash = true,
                eventLog = appendLog(
                    current.eventLog,
                    "Pending crash detected on launch — waiting for onCrashReplay delivery",
                ),
            )
        }
    }

    fun onStartupCrashClearedWithoutFrames() {
        synchronized(lock) {
            val current = _state.value
            if (!current.isProcessingStartupCrash) return
            val next = current.copy(
                isProcessingStartupCrash = false,
                eventLog = appendLog(
                    current.eventLog,
                    "Crash marker auto-cleared (no keyframes were buffered before crash)",
                ),
            )
            persistAndEmit(next)
        }
    }

    /**
     * Handles the [ExportResult] delivered by `Retrace.install`'s `onCrashReplay` callback.
     * Throws [SimulatedUploadFailureException] when failure simulation is enabled.
     */
    fun handleCrashReplay(crashReplay: ExportResult) {
        val nowMs = clock()
        val format = crashReplay.file.extension.uppercase(Locale.US).ifBlank { "MP4" }
        val preservedFile = preserveReplayCopy(crashReplay.file, nowMs)
        val sizeBytes = if (crashReplay.outputBytes > 0L) crashReplay.outputBytes else preservedFile.length()

        val shouldFail: Boolean
        val attemptNumber: Int

        synchronized(lock) {
            val current = _state.value
            shouldFail = current.simulateUploadFailure
            attemptNumber = if (current.status == CrashReplayStatus.PENDING_RETRY) {
                (current.lastRecord?.attemptCount ?: 0) + 1
            } else {
                1
            }

            if (shouldFail) {
                val errorMessage =
                    "Simulated upload failure on attempt #$attemptNumber — staged replay preserved for next launch"
                val record = CrashReplayRecord(
                    receivedAtEpochMs = nowMs,
                    format = format,
                    preservedFilePath = preservedFile.absolutePath,
                    fileSizeBytes = sizeBytes,
                    frameCount = crashReplay.frameCount,
                    touchCount = crashReplay.touchCount,
                    durationMs = crashReplay.durationMs,
                    width = crashReplay.width,
                    height = crashReplay.height,
                    encodeElapsedMs = crashReplay.encodeElapsedMs,
                    attemptCount = attemptNumber,
                    lastErrorMessage = errorMessage,
                )
                val logEntry =
                    "Attempt #$attemptNumber FAILED (simulated): ${formatSizeKb(sizeBytes)} $format kept staged for retry"
                persistAndEmit(
                    current.copy(
                        status = CrashReplayStatus.PENDING_RETRY,
                        isProcessingStartupCrash = false,
                        lastRecord = record,
                        eventLog = appendLog(current.eventLog, logEntry),
                    )
                )
            } else {
                val record = CrashReplayRecord(
                    receivedAtEpochMs = nowMs,
                    format = format,
                    preservedFilePath = preservedFile.absolutePath,
                    fileSizeBytes = sizeBytes,
                    frameCount = crashReplay.frameCount,
                    touchCount = crashReplay.touchCount,
                    durationMs = crashReplay.durationMs,
                    width = crashReplay.width,
                    height = crashReplay.height,
                    encodeElapsedMs = crashReplay.encodeElapsedMs,
                    attemptCount = attemptNumber,
                    lastErrorMessage = null,
                )
                val logEntry =
                    "Attempt #$attemptNumber DELIVERED: ${formatSizeKb(sizeBytes)} $format (${crashReplay.frameCount} frames) — SDK auto-cleans staged file"
                persistAndEmit(
                    current.copy(
                        status = CrashReplayStatus.DELIVERED,
                        isProcessingStartupCrash = false,
                        lastRecord = record,
                        eventLog = appendLog(current.eventLog, logEntry),
                    )
                )
            }
        }

        if (shouldFail) {
            throw SimulatedUploadFailureException(
                "Simulated crash replay upload failure (attempt #$attemptNumber)"
            )
        }
    }

    fun resolvePreservedReplay(): ExportResult? {
        return synchronized(lock) {
            _state.value.lastRecord?.toExportResultOrNull()
        }
    }

    fun clearHistory() {
        synchronized(lock) {
            val current = _state.value
            val next = current.copy(
                status = if (current.status == CrashReplayStatus.PENDING_RETRY) {
                    CrashReplayStatus.PENDING_RETRY
                } else {
                    CrashReplayStatus.IDLE
                },
                lastRecord = if (current.status == CrashReplayStatus.PENDING_RETRY) {
                    current.lastRecord
                } else {
                    null
                },
                eventLog = emptyList(),
            )
            persistAndEmit(next)
        }
    }

    private fun preserveReplayCopy(sourceFile: File, timestampMs: Long): File {
        preservedReplaysDir.mkdirs()
        val ext = sourceFile.extension.lowercase(Locale.US).ifBlank { "mp4" }
        val destination = File(preservedReplaysDir, "crash_replay_$timestampMs.$ext")
        if (sourceFile.isFile) {
            sourceFile.copyTo(destination, overwrite = true)
            pruneOldCopies(keep = destination)
        }
        return destination
    }

    private fun pruneOldCopies(keep: File) {
        val canonicalKeep = runCatching { keep.canonicalFile }.getOrDefault(keep)
        preservedReplaysDir.listFiles()
            ?.filter { file ->
                file.isFile && runCatching { file.canonicalFile }.getOrDefault(file) != canonicalKeep
            }
            ?.forEach { it.delete() }
    }

    private fun persistAndEmit(next: CrashReplayDemoState) {
        store.save(
            CrashReplayDemoSnapshot(
                simulateUploadFailure = next.simulateUploadFailure,
                status = next.status,
                lastRecord = next.lastRecord,
                eventLog = next.eventLog,
            )
        )
        _state.value = next
    }

    private fun appendLog(existing: List<String>, message: String): List<String> {
        val entry = "[${formatTimeOnly(clock())}] $message"
        return (listOf(entry) + existing).take(MAX_LOG_ENTRIES)
    }

    companion object {
        const val MAX_LOG_ENTRIES = 6

        fun formatSizeKb(bytes: Long): String = String.format(Locale.US, "%.1f KB", bytes / 1024.0)

        fun formatDurationSec(durationMs: Long): String =
            String.format(Locale.US, "%.1fs", durationMs / 1000.0)

        fun formatTimestamp(epochMs: Long): String =
            SimpleDateFormat("yyyy-MM-dd HH:mm:ss", Locale.US).format(Date(epochMs))

        fun formatTimeOnly(epochMs: Long): String =
            SimpleDateFormat("HH:mm:ss", Locale.US).format(Date(epochMs))
    }
}
