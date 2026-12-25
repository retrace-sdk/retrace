package io.retrace.sample

import android.app.Application
import io.retrace.android.ExportFormat
import io.retrace.android.MaskStyle
import io.retrace.android.Retrace
import io.retrace.android.RetraceConfig
import java.io.File

class SampleApp : Application() {
    lateinit var crashReplayController: CrashReplayDemoController
        private set

    override fun onCreate() {
        super.onCreate()
        val store = SharedPreferencesCrashReplayDemoStore(this)
        val preservedReplaysDir = File(filesDir, "crash_replay_demo_previews")
        crashReplayController = CrashReplayDemoController(
            store = store,
            preservedReplaysDir = preservedReplaysDir,
        )

        if (Retrace.hasPendingCrashReplay(this)) {
            crashReplayController.onStartupPendingCrashDetected()
        }

        Retrace.install(
            application = this,
            config = RetraceConfig(
                idleFps = 2,
                activeFps = 10,
                boostDurationMs = 1_500L,
                maxWidth = 360,
                maxHeight = 800,
                maskStyle = MaskStyle.SOLID,
                maskPaddingDp = 4f,
                crashReplayFormat = ExportFormat.MP4,
            ),
            onCrashReplay = { crashReplay ->
                // Runs automatically in the background on next launch after a crash.
                // Copies the staged file for local demo preview/sharing before returning,
                // then either throws (when "Simulate Upload Failure" is ON, keeping the staged
                // file pending for retry) or returns normally (triggering SDK auto-cleanup).
                crashReplayController.handleCrashReplay(crashReplay)
            },
        )
    }
}
