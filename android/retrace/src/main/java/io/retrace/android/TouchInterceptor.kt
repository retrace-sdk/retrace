package io.retrace.android

import android.os.Build
import android.view.ActionMode
import android.view.KeyEvent
import android.view.KeyboardShortcutGroup
import android.view.Menu
import android.view.MenuItem
import android.view.MotionEvent
import android.view.SearchEvent
import android.view.View
import android.view.Window
import android.view.WindowManager
import android.view.accessibility.AccessibilityEvent
import androidx.annotation.RequiresApi

/**
 * Transparent [Window.Callback] wrapper that forwards all events untouched while reporting
 * normalized touch coordinates directly to the Rust mmap ring buffer.
 */
internal class TouchInterceptor(
    private val window: Window,
    private val delegate: Window.Callback,
    private val onTouch: (x: Float, y: Float, timestampMs: Long, kind: Int) -> Unit,
) : Window.Callback {

    private var lastMoveTs = 0L

    override fun dispatchTouchEvent(event: MotionEvent?): Boolean {
        if (event != null) {
            val decor = window.decorView
            val w = decor.width.toFloat()
            val h = decor.height.toFloat()
            if (w > 0f && h > 0f) {
                val now = System.currentTimeMillis()
                val kind = when (event.actionMasked) {
                    MotionEvent.ACTION_DOWN -> 1
                    MotionEvent.ACTION_MOVE -> {
                        if (now - lastMoveTs < 50L) 0 else {
                            lastMoveTs = now
                            2
                        }
                    }
                    MotionEvent.ACTION_UP -> 3
                    else -> 0
                }
                if (kind != 0) {
                    onTouch(
                        (event.rawX / w).coerceIn(0f, 1f),
                        (event.rawY / h).coerceIn(0f, 1f),
                        now,
                        kind,
                    )
                }
            }
        }
        return delegate.dispatchTouchEvent(event)
    }

    override fun dispatchKeyEvent(event: KeyEvent?) = delegate.dispatchKeyEvent(event)
    override fun dispatchKeyShortcutEvent(event: KeyEvent?) = delegate.dispatchKeyShortcutEvent(event)
    override fun dispatchTrackballEvent(event: MotionEvent?) = delegate.dispatchTrackballEvent(event)
    override fun dispatchGenericMotionEvent(event: MotionEvent?) = delegate.dispatchGenericMotionEvent(event)
    override fun dispatchPopulateAccessibilityEvent(event: AccessibilityEvent?) = delegate.dispatchPopulateAccessibilityEvent(event)
    override fun onCreatePanelView(featureId: Int): View? = delegate.onCreatePanelView(featureId)
    override fun onCreatePanelMenu(featureId: Int, menu: Menu) = delegate.onCreatePanelMenu(featureId, menu)
    override fun onPreparePanel(featureId: Int, view: View?, menu: Menu) = delegate.onPreparePanel(featureId, view, menu)
    override fun onMenuOpened(featureId: Int, menu: Menu) = delegate.onMenuOpened(featureId, menu)
    override fun onMenuItemSelected(featureId: Int, item: MenuItem) = delegate.onMenuItemSelected(featureId, item)
    override fun onWindowAttributesChanged(attrs: WindowManager.LayoutParams?) = delegate.onWindowAttributesChanged(attrs)
    override fun onContentChanged() = delegate.onContentChanged()
    override fun onWindowFocusChanged(hasFocus: Boolean) = delegate.onWindowFocusChanged(hasFocus)
    override fun onAttachedToWindow() = delegate.onAttachedToWindow()
    override fun onDetachedFromWindow() = delegate.onDetachedFromWindow()
    override fun onPanelClosed(featureId: Int, menu: Menu) = delegate.onPanelClosed(featureId, menu)
    override fun onSearchRequested() = delegate.onSearchRequested()

    @RequiresApi(Build.VERSION_CODES.M)
    override fun onSearchRequested(searchEvent: SearchEvent?) = delegate.onSearchRequested(searchEvent)

    override fun onWindowStartingActionMode(callback: ActionMode.Callback?) = delegate.onWindowStartingActionMode(callback)

    @RequiresApi(Build.VERSION_CODES.M)
    override fun onWindowStartingActionMode(callback: ActionMode.Callback?, type: Int) = delegate.onWindowStartingActionMode(callback, type)
    override fun onActionModeStarted(mode: ActionMode?) = delegate.onActionModeStarted(mode)
    override fun onActionModeFinished(mode: ActionMode?) = delegate.onActionModeFinished(mode)

    @RequiresApi(Build.VERSION_CODES.N)
    override fun onProvideKeyboardShortcuts(
        data: MutableList<KeyboardShortcutGroup>?,
        menu: Menu?,
        deviceId: Int,
    ) = delegate.onProvideKeyboardShortcuts(data, menu, deviceId)

    @RequiresApi(Build.VERSION_CODES.O)
    override fun onPointerCaptureChanged(hasCapture: Boolean) = delegate.onPointerCaptureChanged(hasCapture)
}
