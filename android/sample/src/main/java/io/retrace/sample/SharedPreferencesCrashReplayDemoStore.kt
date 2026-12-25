package io.retrace.sample

import android.annotation.SuppressLint
import android.content.Context
import android.content.SharedPreferences

/**
 * SharedPreferences-backed persistence for the `:sample` app's `onCrashReplay` demo state.
 * Uses synchronous [SharedPreferences.Editor.commit] so toggles and delivery state survive
 * an immediate simulated crash without being lost in an async write buffer.
 */
class SharedPreferencesCrashReplayDemoStore(
    context: Context,
) : CrashReplayDemoStore {
    private val prefs: SharedPreferences =
        context.applicationContext.getSharedPreferences(PREFS_NAME, Context.MODE_PRIVATE)

    override fun load(): CrashReplayDemoSnapshot {
        val simulateFailure = prefs.getBoolean(KEY_SIMULATE_FAILURE, false)
        val statusName = prefs.getString(KEY_STATUS, CrashReplayStatus.IDLE.name)
        val status = runCatching { CrashReplayStatus.valueOf(statusName ?: "") }
            .getOrDefault(CrashReplayStatus.IDLE)

        val hasRecord = prefs.getBoolean(KEY_HAS_RECORD, false)
        val record = if (hasRecord) {
            CrashReplayRecord(
                receivedAtEpochMs = prefs.getLong(KEY_RECEIVED_AT, 0L),
                format = prefs.getString(KEY_FORMAT, "MP4") ?: "MP4",
                preservedFilePath = prefs.getString(KEY_PRESERVED_PATH, "") ?: "",
                fileSizeBytes = prefs.getLong(KEY_FILE_SIZE_BYTES, 0L),
                frameCount = prefs.getInt(KEY_FRAME_COUNT, 0),
                touchCount = prefs.getInt(KEY_TOUCH_COUNT, 0),
                durationMs = prefs.getLong(KEY_DURATION_MS, 0L),
                width = prefs.getInt(KEY_WIDTH, 0),
                height = prefs.getInt(KEY_HEIGHT, 0),
                encodeElapsedMs = prefs.getLong(KEY_ENCODE_ELAPSED_MS, 0L),
                attemptCount = prefs.getInt(KEY_ATTEMPT_COUNT, 1),
                lastErrorMessage = prefs.getString(KEY_LAST_ERROR, null),
            )
        } else {
            null
        }

        val rawLog = prefs.getString(KEY_EVENT_LOG, "").orEmpty()
        val log = if (rawLog.isBlank()) {
            emptyList()
        } else {
            rawLog.split(LOG_SEPARATOR).filter { it.isNotBlank() }
        }

        return CrashReplayDemoSnapshot(
            simulateUploadFailure = simulateFailure,
            status = status,
            lastRecord = record,
            eventLog = log,
        )
    }

    @SuppressLint("ApplySharedPref")
    override fun save(snapshot: CrashReplayDemoSnapshot) {
        val editor = prefs.edit()
            .putBoolean(KEY_SIMULATE_FAILURE, snapshot.simulateUploadFailure)
            .putString(KEY_STATUS, snapshot.status.name)
            .putString(KEY_EVENT_LOG, snapshot.eventLog.joinToString(LOG_SEPARATOR))

        val record = snapshot.lastRecord
        if (record == null) {
            editor.putBoolean(KEY_HAS_RECORD, false)
        } else {
            editor
                .putBoolean(KEY_HAS_RECORD, true)
                .putLong(KEY_RECEIVED_AT, record.receivedAtEpochMs)
                .putString(KEY_FORMAT, record.format)
                .putString(KEY_PRESERVED_PATH, record.preservedFilePath)
                .putLong(KEY_FILE_SIZE_BYTES, record.fileSizeBytes)
                .putInt(KEY_FRAME_COUNT, record.frameCount)
                .putInt(KEY_TOUCH_COUNT, record.touchCount)
                .putLong(KEY_DURATION_MS, record.durationMs)
                .putInt(KEY_WIDTH, record.width)
                .putInt(KEY_HEIGHT, record.height)
                .putLong(KEY_ENCODE_ELAPSED_MS, record.encodeElapsedMs)
                .putInt(KEY_ATTEMPT_COUNT, record.attemptCount)
                .putString(KEY_LAST_ERROR, record.lastErrorMessage)
        }

        editor.commit()
    }

    companion object {
        private const val PREFS_NAME = "retrace_sample_crash_replay_demo"
        private const val KEY_SIMULATE_FAILURE = "simulate_upload_failure"
        private const val KEY_STATUS = "status"
        private const val KEY_HAS_RECORD = "has_record"
        private const val KEY_RECEIVED_AT = "received_at_epoch_ms"
        private const val KEY_FORMAT = "format"
        private const val KEY_PRESERVED_PATH = "preserved_file_path"
        private const val KEY_FILE_SIZE_BYTES = "file_size_bytes"
        private const val KEY_FRAME_COUNT = "frame_count"
        private const val KEY_TOUCH_COUNT = "touch_count"
        private const val KEY_DURATION_MS = "duration_ms"
        private const val KEY_WIDTH = "width"
        private const val KEY_HEIGHT = "height"
        private const val KEY_ENCODE_ELAPSED_MS = "encode_elapsed_ms"
        private const val KEY_ATTEMPT_COUNT = "attempt_count"
        private const val KEY_LAST_ERROR = "last_error_message"
        private const val KEY_EVENT_LOG = "event_log"
        private const val LOG_SEPARATOR = "\u001F"
    }
}
