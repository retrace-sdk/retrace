package io.retrace.sample

import android.app.Application
import io.retrace.android.MaskStyle
import io.retrace.android.Retrace
import io.retrace.android.RetraceConfig

class SampleApp : Application() {
    override fun onCreate() {
        super.onCreate()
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
            ),
        )
    }
}
