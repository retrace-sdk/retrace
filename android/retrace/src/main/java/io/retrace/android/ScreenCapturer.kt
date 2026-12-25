package io.retrace.android

import android.app.Activity
import android.app.Application
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.PorterDuff
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.HandlerThread
import android.os.Looper
import android.view.PixelCopy
import android.view.View
import android.view.ViewTreeObserver
import android.view.WindowManager
import java.lang.ref.WeakReference
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.math.min
import kotlin.math.roundToInt

/**
 * High-efficiency foreground Activity screen capturer combining:
 * 1. **OnDrawListener 0-GPU Skip**: skips `PixelCopy` and main-thread work completely when the UI
 *    has not redrawn since the previous frame, writing only a 32-byte `HeartbeatSkip` directly from
 *    the worker thread.
 * 2. **Hardware GPU Downscaling**: requests `PixelCopy` directly into a target-sized (`360x800`)
 *    reused [Bitmap] (~1.15 MB instead of ~10.4 MB), offloading downscale to the GPU and avoiding
 *    9x CPU/memory bandwidth overhead.
 * 3. **Adaptive FPS**: idles at [RetraceConfig.idleFps] and boosts to [RetraceConfig.activeFps]
 *    immediately on user touch/scroll.
 * 4. **Zero-Alloc Hot Path**: reuses a single [Bitmap], [MaskBuffer], and `LongArray(5)` stats buffer.
 */
internal class ScreenCapturer(
    private val config: RetraceConfig,
    private val nativeHandleProvider: () -> Long,
    private val onMetrics: (FrameMetrics) -> Unit,
) : Application.ActivityLifecycleCallbacks {

    private val mainHandler = Handler(Looper.getMainLooper())
    private val workerThread = HandlerThread("RetraceCapture").apply { start() }
    private val workerHandler = Handler(workerThread.looper)

    @Volatile
    private var currentActivity: WeakReference<Activity>? = null
    private var attachedDecorView: WeakReference<View>? = null

    @Volatile
    private var boostUntilMs: Long = 0L

    private val paused = AtomicBoolean(false)
    private val inFlight = AtomicBoolean(false)
    private val uiDirty = AtomicBoolean(true)
    private val hasCapturedInActivity = AtomicBoolean(false)

    // Reusable hot-path buffers (0 per-frame allocations once warmed up)
    private var reusableBitmap: Bitmap? = null
    private val maskBuffer = MaskBuffer()
    private val statsOut = LongArray(5)

    private val idleFps = config.idleFps.coerceIn(1, 15)
    private val activeFps = config.activeFps.coerceIn(idleFps, 20)
    private val idleIntervalMs = (1000L / idleFps).coerceAtLeast(50L)
    private val activeIntervalMs = (1000L / activeFps).coerceAtLeast(50L)

    private val onDrawListener = ViewTreeObserver.OnDrawListener {
        uiDirty.set(true)
    }

    private val tickRunnable = object : Runnable {
        override fun run() {
            val now = System.currentTimeMillis()
            val boosted = now < boostUntilMs
            val nextDelay = if (boosted) activeIntervalMs else idleIntervalMs
            if (!paused.get()) {
                captureOnce(
                    nowMs = now,
                    boosted = boosted,
                    targetFps = if (boosted) activeFps else idleFps,
                )
            }
            workerHandler.postDelayed(this, nextDelay)
        }
    }

    fun start(application: Application) {
        application.registerActivityLifecycleCallbacks(this)
        workerHandler.postDelayed(tickRunnable, idleIntervalMs)
    }

    fun pause() {
        paused.set(true)
    }

    fun resume() {
        paused.set(false)
        uiDirty.set(true)
    }

    fun stop(application: Application) {
        paused.set(true)
        workerHandler.removeCallbacksAndMessages(null)
        detachOnDrawListener()
        application.unregisterActivityLifecycleCallbacks(this)
        reusableBitmap?.recycle()
        reusableBitmap = null
        workerThread.quitSafely()
    }

    private fun triggerBoost(nowMs: Long) {
        uiDirty.set(true)
        val wasBoosted = nowMs < boostUntilMs
        boostUntilMs = nowMs + config.boostDurationMs
        if (!wasBoosted && !paused.get()) {
            workerHandler.removeCallbacks(tickRunnable)
            workerHandler.post(tickRunnable)
        }
    }

    private fun captureOnce(nowMs: Long, boosted: Boolean, targetFps: Int) {
        val handle = nativeHandleProvider()
        if (handle == 0L || !inFlight.compareAndSet(false, true)) return

        val activity = currentActivity?.get()
        if (activity == null || activity.isFinishing || activity.isDestroyed) {
            inFlight.set(false)
            return
        }

        // Fast 0-GPU / 0-MainThread path: if Android didn't redraw since the previous capture,
        // skip PixelCopy completely and record a 32-byte HeartbeatSkip straight on the worker thread!
        if (hasCapturedInActivity.get() && !uiDirty.getAndSet(false)) {
            try {
                if (RetraceNative.nativePushHeartbeat(handle, nowMs, statsOut)) {
                    onMetrics(
                        FrameMetrics(
                            seq = statsOut[0],
                            kind = FrameKind.SKIPPED,
                            dirtyTiles = 0,
                            compressedBytes = 0,
                            elapsedUs = statsOut[4],
                            currentTargetFps = targetFps,
                            isBoosted = boosted,
                            skippedGpuCopy = true,
                        )
                    )
                }
            } catch (_: Throwable) {
            } finally {
                inFlight.set(false)
            }
            return
        }

        mainHandler.post {
            val window = activity.window
            val decor = window?.decorView
            if (window == null || decor == null || !decor.isAttachedToWindow || decor.width <= 0 || decor.height <= 0) {
                inFlight.set(false)
                return@post
            }

            val isFlagSecure =
                (window.attributes.flags and WindowManager.LayoutParams.FLAG_SECURE) != 0
            if (isFlagSecure && config.respectFlagSecure) {
                inFlight.set(false)
                return@post
            }

            val maskCount = MaskRegistry.collectNormalizedMasksInto(
                decorView = decor,
                autoMaskPasswords = config.maskPasswordsAutomatically,
                maskAllText = config.maskAllText,
                paddingDp = config.maskPaddingDp,
                buffer = maskBuffer,
            )

            // Compute even target dimensions and let PixelCopy hardware-downscale on the GPU (API 26+),
            // falling back to scaled Canvas draw on API 21–25 or on FLAG_SECURE windows when
            // `respectFlagSecure` is disabled (since SurfaceFlinger blocks PixelCopy on FLAG_SECURE).
            val (dstW, dstH) = computeTargetDims(decor.width, decor.height, config.maxWidth, config.maxHeight)
            val bmp = ensureBitmap(dstW, dstH)
            val captureTs = System.currentTimeMillis()

            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O && !isFlagSecure) {
                try {
                    PixelCopy.request(
                        window,
                        bmp,
                        { copyResult ->
                            try {
                                if (copyResult == PixelCopy.SUCCESS) {
                                    pushCapturedBitmap(
                                        bmp = bmp,
                                        captureTs = captureTs,
                                        maskCount = maskCount,
                                        targetFps = targetFps,
                                        boosted = boosted,
                                    )
                                }
                            } catch (_: Throwable) {
                                // Never crash the host app from telemetry capture
                            } finally {
                                inFlight.set(false)
                            }
                        },
                        workerHandler,
                    )
                } catch (_: Throwable) {
                    inFlight.set(false)
                }
            } else {
                try {
                    val canvas = Canvas(bmp)
                    canvas.drawColor(Color.TRANSPARENT, PorterDuff.Mode.CLEAR)
                    canvas.scale(dstW.toFloat() / decor.width, dstH.toFloat() / decor.height)
                    decor.draw(canvas)
                    workerHandler.post {
                        try {
                            pushCapturedBitmap(
                                bmp = bmp,
                                captureTs = captureTs,
                                maskCount = maskCount,
                                targetFps = targetFps,
                                boosted = boosted,
                            )
                        } catch (_: Throwable) {
                        } finally {
                            inFlight.set(false)
                        }
                    }
                } catch (_: Throwable) {
                    inFlight.set(false)
                }
            }
        }
    }

    private fun pushCapturedBitmap(
        bmp: Bitmap,
        captureTs: Long,
        maskCount: Int,
        targetFps: Int,
        boosted: Boolean,
    ) {
        val h = nativeHandleProvider()
        if (h == 0L) return
        val ok = RetraceNative.nativePushBitmap(
            handle = h,
            bitmap = bmp,
            timestampMs = captureTs,
            masks = maskBuffer.floats,
            maskFloatCount = maskCount,
            outStats = statsOut,
        )
        if (ok) {
            hasCapturedInActivity.set(true)
            onMetrics(
                FrameMetrics(
                    seq = statsOut[0],
                    kind = FrameKind.fromCode(statsOut[1].toInt()),
                    dirtyTiles = statsOut[2].toInt(),
                    compressedBytes = statsOut[3].toInt(),
                    elapsedUs = statsOut[4],
                    currentTargetFps = targetFps,
                    isBoosted = boosted,
                    skippedGpuCopy = false,
                )
            )
        }
    }

    private fun computeTargetDims(srcW: Int, srcH: Int, maxW: Int, maxH: Int): Pair<Int, Int> {
        val scale = min(min(maxW.toDouble() / srcW, maxH.toDouble() / srcH), 1.0)
        val w = ((srcW * scale).roundToInt().coerceAtLeast(2) and 1.inv()).coerceAtLeast(2)
        val h = ((srcH * scale).roundToInt().coerceAtLeast(2) and 1.inv()).coerceAtLeast(2)
        return w to h
    }

    private fun ensureBitmap(w: Int, h: Int): Bitmap {
        val existing = reusableBitmap
        if (existing != null && !existing.isRecycled && existing.width == w && existing.height == h) {
            return existing
        }
        existing?.recycle()
        return Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888).also {
            reusableBitmap = it
        }
    }

    private fun attachOnDrawListener(decor: View) {
        detachOnDrawListener()
        val vto = decor.viewTreeObserver
        if (vto.isAlive) {
            vto.addOnDrawListener(onDrawListener)
            attachedDecorView = WeakReference(decor)
        }
    }

    private fun detachOnDrawListener() {
        val prev = attachedDecorView?.get()
        attachedDecorView = null
        if (prev != null) {
            val vto = prev.viewTreeObserver
            if (vto.isAlive) {
                try {
                    vto.removeOnDrawListener(onDrawListener)
                } catch (_: Throwable) {
                }
            }
        }
    }

    override fun onActivityResumed(activity: Activity) {
        currentActivity = WeakReference(activity)
        hasCapturedInActivity.set(false)
        uiDirty.set(true)

        val window = activity.window
        window?.decorView?.let { attachOnDrawListener(it) }

        val cb = window?.callback
        if (window != null && cb != null && cb !is TouchInterceptor) {
            window.callback = TouchInterceptor(window, cb) { x, y, ts, kind ->
                triggerBoost(ts)
                if (config.recordTouches && !paused.get()) {
                    workerHandler.post {
                        val h = nativeHandleProvider()
                        if (h != 0L) {
                            try {
                                RetraceNative.nativePushTouch(h, x, y, ts, kind)
                            } catch (_: Throwable) {
                            }
                        }
                    }
                }
            }
        }
    }

    override fun onActivityPaused(activity: Activity) {
        if (currentActivity?.get() === activity) {
            detachOnDrawListener()
            currentActivity = null
            val h = nativeHandleProvider()
            if (h != 0L) {
                workerHandler.post { RetraceNative.nativeFlushAsync(h) }
            }
        }
    }

    override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) {}
    override fun onActivityStarted(activity: Activity) {}
    override fun onActivityStopped(activity: Activity) {}
    override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) {}
    override fun onActivityDestroyed(activity: Activity) {}
}
