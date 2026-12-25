package io.retrace.android

import android.graphics.RectF
import android.text.InputType
import android.view.View
import android.view.ViewGroup
import android.widget.EditText
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.remember
import androidx.compose.ui.Modifier
import androidx.compose.ui.composed
import androidx.compose.ui.layout.boundsInWindow
import androidx.compose.ui.layout.onGloballyPositioned
import java.util.concurrent.ConcurrentHashMap

/**
 * Marks a Jetpack Compose element so its screen bounds are redacted inside native Rust memory
 * before frames ever reach the mmap ring buffer.
 */
fun Modifier.retraceMask(): Modifier = composed {
    val token = remember { Any() }
    DisposableEffect(token) {
        onDispose { MaskRegistry.unregister(token) }
    }
    this.onGloballyPositioned { coords ->
        if (coords.isAttached) {
            val b = coords.boundsInWindow()
            if (b.width > 0f && b.height > 0f) {
                MaskRegistry.register(token, RectF(b.left, b.top, b.right, b.bottom))
            } else {
                MaskRegistry.unregister(token)
            }
        } else {
            MaskRegistry.unregister(token)
        }
    }
}

/** Marks an Android View so its screen bounds are redacted inside native Rust memory. */
fun View.setRetraceMasked(masked: Boolean) {
    setTag(R.id.retrace_mask_tag, masked)
}

/** Reusable zero-allocation buffer for collecting normalized PII mask rects across frames. */
internal class MaskBuffer {
    val locScratch = IntArray(2)
    val rectPool = ArrayList<RectF>(8)
    var floats = FloatArray(32)
    var floatCount: Int = 0

    fun ensureFloatCapacity(needed: Int) {
        if (floats.size < needed) {
            floats = FloatArray(needed.coerceAtLeast(floats.size * 2))
        }
    }
}

internal object MaskRegistry {
    private val composeMasks = ConcurrentHashMap<Any, RectF>()

    fun register(token: Any, rect: RectF) {
        composeMasks[token] = rect
    }

    fun unregister(token: Any) {
        composeMasks.remove(token)
    }

    /**
     * Populates [buffer] with normalized `[0.0, 1.0]` PII mask rects (`[x, y, w, h, ...]`)
     * with zero per-frame heap allocations once warmed up.
     */
    fun collectNormalizedMasksInto(
        decorView: View,
        autoMaskPasswords: Boolean,
        paddingDp: Float,
        buffer: MaskBuffer,
    ): Int {
        val w = decorView.width.toFloat()
        val h = decorView.height.toFloat()
        if (w <= 0f || h <= 0f) {
            buffer.floatCount = 0
            return 0
        }

        val padPx = (paddingDp * decorView.resources.displayMetrics.density).coerceAtLeast(0f)
        var rectCount = 0

        for (r in composeMasks.values) {
            writeRect(buffer, rectCount++, r.left, r.top, r.right, r.bottom)
        }
        rectCount = collectViewMasks(decorView, autoMaskPasswords, buffer, rectCount)

        val neededFloats = rectCount * 4
        if (neededFloats == 0) {
            buffer.floatCount = 0
            return 0
        }
        buffer.ensureFloatCapacity(neededFloats)
        val out = buffer.floats
        var idx = 0
        for (i in 0 until rectCount) {
            val r = buffer.rectPool[i]
            val left = (r.left - padPx).coerceIn(0f, w)
            val top = (r.top - padPx).coerceIn(0f, h)
            val right = (r.right + padPx).coerceIn(left, w)
            val bottom = (r.bottom + padPx).coerceIn(top, h)
            val x = (left / w).coerceIn(0f, 1f)
            val y = (top / h).coerceIn(0f, 1f)
            val rw = ((right - left) / w).coerceIn(0f, 1f - x)
            val rh = ((bottom - top) / h).coerceIn(0f, 1f - y)
            out[idx++] = x
            out[idx++] = y
            out[idx++] = rw
            out[idx++] = rh
        }
        buffer.floatCount = neededFloats
        return neededFloats
    }

    private fun writeRect(
        buffer: MaskBuffer,
        index: Int,
        left: Float,
        top: Float,
        right: Float,
        bottom: Float,
    ) {
        if (index < buffer.rectPool.size) {
            buffer.rectPool[index].set(left, top, right, bottom)
        } else {
            buffer.rectPool.add(RectF(left, top, right, bottom))
        }
    }

    private fun collectViewMasks(
        view: View,
        autoMaskPasswords: Boolean,
        buffer: MaskBuffer,
        startCount: Int,
    ): Int {
        if (view.visibility != View.VISIBLE || view.width <= 0 || view.height <= 0) return startCount

        val explicitlyMasked = view.getTag(R.id.retrace_mask_tag) == true
        val autoMasked = autoMaskPasswords && view is EditText && isSensitiveInput(view.inputType)
        if (explicitlyMasked || autoMasked) {
            val loc = buffer.locScratch
            view.getLocationInWindow(loc)
            writeRect(
                buffer,
                startCount,
                loc[0].toFloat(),
                loc[1].toFloat(),
                (loc[0] + view.width).toFloat(),
                (loc[1] + view.height).toFloat(),
            )
            return startCount + 1
        }

        var count = startCount
        if (view is ViewGroup) {
            for (idx in 0 until view.childCount) {
                count = collectViewMasks(view.getChildAt(idx), autoMaskPasswords, buffer, count)
            }
        }
        return count
    }

    private fun isSensitiveInput(inputType: Int): Boolean {
        val cls = inputType and InputType.TYPE_MASK_CLASS
        val variation = inputType and InputType.TYPE_MASK_VARIATION
        return when (cls) {
            InputType.TYPE_CLASS_TEXT -> variation == InputType.TYPE_TEXT_VARIATION_PASSWORD ||
                variation == InputType.TYPE_TEXT_VARIATION_WEB_PASSWORD ||
                variation == InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD ||
                variation == InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS ||
                variation == InputType.TYPE_TEXT_VARIATION_WEB_EMAIL_ADDRESS
            InputType.TYPE_CLASS_NUMBER -> variation == InputType.TYPE_NUMBER_VARIATION_PASSWORD
            else -> false
        }
    }
}
