package com.skyphone.overlay.ui

import android.annotation.SuppressLint
import android.graphics.Rect
import android.view.MotionEvent
import android.widget.EditText
import com.skyphone.overlay.MainActivity
import com.skyphone.overlay.OverlayLog
import com.skyphone.overlay.R
import com.skyphone.overlay.input.InputStatus
import com.skyphone.overlay.input.RootInputBackend
import com.skyphone.overlay.input.RootInputConnection
import com.skyphone.overlay.input.RootInputException
import com.skyphone.overlay.input.SkyAccessibilityService
import kotlinx.coroutines.delay
import kotlin.math.abs

internal suspend fun MainActivity.checkInput(input: EditText, gestures: Boolean) {
    val text = getString(R.string.diagnostic_sample_text)
    if (!rootMode) {
        input.requestFocus()
        delay(250)
        if (!input.hasFocus() || !input.hasWindowFocus()) return
        val service = SkyAccessibilityService.instance ?: return toast(getString(R.string.toast_enable_accessibility_first))
        service.typeText(text)
        return
    }
    try {
        RootInputConnection.open(packageCodePath).use { connection ->
            val visible = Rect()
            if (!input.hasWindowFocus() || !input.getLocalVisibleRect(visible)) return
            val location = IntArray(2)
            input.getLocationOnScreen(location)
            visible.offset(location[0], location[1])
            val backend = RootInputBackend(this, connection)
            if (gestures) {
                val result = checkGestures(input, visible, backend)
                OverlayLog.i(result)
                toast(result)
                return
            }
            val tapped = backend.tap(visible.exactCenterX(), visible.exactCenterY())
            delay(250)
            if (!input.hasWindowFocus()) return
            if (!tapped || !input.hasFocus()) return toast(getString(R.string.diag_root_tap_failed))
            if (backend.typeText(text) == InputStatus.UNHANDLED) toast(getString(R.string.diag_root_type_failed))
        }
    } catch (e: RootInputException) {
        toast(getString(e.messageRes))
    }
}

// Consume only the test gestures so a long press doesn't open the editor's selection menu.
@SuppressLint("ClickableViewAccessibility")
private suspend fun MainActivity.checkGestures(input: EditText, area: Rect, root: RootInputBackend): String {
    val x = area.exactCenterX()
    val y = area.exactCenterY()
    val radius = area.width() / 4f
    var held = false
    var moved = false
    var zoomed = false
    input.setOnTouchListener { _, event ->
        when (event.actionMasked) {
            MotionEvent.ACTION_UP -> if (event.eventTime - event.downTime >= 500) held = true
            MotionEvent.ACTION_MOVE -> if (event.pointerCount == 2) {
                if (abs(event.getX(1) - event.getX(0)) > radius * 1.5f) zoomed = true
            } else if (event.rawX > x + radius / 2) moved = true
        }
        true
    }
    try {
        if (!root.tap(x, y, 600)) return getString(R.string.diag_root_long_press_failed)
        delay(80)
        if (!held || !input.hasWindowFocus()) return getString(R.string.diag_root_long_press_missed)
        if (!root.swipe(listOf(x - radius to y, x + radius to y), 220)) return getString(R.string.diag_root_swipe_failed)
        delay(80)
        if (!moved || !input.hasWindowFocus()) return getString(R.string.diag_root_swipe_missed)
        if (!root.pinch(x, y, radius / 2, radius)) return getString(R.string.diag_root_pinch_failed)
        delay(80)
        return getString(if (zoomed) R.string.diag_root_gestures_passed else R.string.diag_root_pinch_missed)
    } finally {
        input.setOnTouchListener(null)
    }
}
