package com.skyphone.overlay.input

import android.view.accessibility.AccessibilityWindowInfo
import com.skyphone.overlay.capture.ScreenGeometry
import kotlin.math.abs
import kotlin.math.max
import kotlin.math.min

/** A sparse luminance grid from the capture stream. Never persisted. */
class ScrollFrame internal constructor(
    val width: Int,
    val height: Int,
    val rotation: Int,
    private val luma: ByteArray,
) {
    fun sameDisplay(other: ScrollFrame) =
        width == other.width && height == other.height && rotation == other.rotation

    fun changed(other: ScrollFrame): Boolean {
        var count = 0
        var cols = 0L
        var rows = 0L
        for (i in luma.indices) {
            if (abs((luma[i].toInt() and 255) - (other.luma[i].toInt() and 255)) > 20) {
                count++
                cols = cols or (1L shl (i % COLS))
                rows = rows or (1L shl (i / COLS))
            }
        }
        return count >= 44 && cols.countOneBits() >= 7 && rows.countOneBits() >= 8
    }

    companion object {
        const val COLS = 40
        const val ROWS = 56
    }
}

// A capture can reuse the same immutable pixel grid. Freshness belongs to the sample.
class ScrollSample internal constructor(val sequence: Long, val frame: ScrollFrame) {
    fun sameDisplay(other: ScrollSample) = frame.sameDisplay(other.frame)
    fun changed(other: ScrollSample) = frame.changed(other.frame)
}

internal data class WindowRect(val type: Int, val top: Int, val bottom: Int)

internal fun inputMethodTop(windows: List<WindowRect>): Float? =
    windows
        .filter { it.type == AccessibilityWindowInfo.TYPE_INPUT_METHOD && it.bottom > it.top }
        .minOfOrNull { it.top }
        ?.toFloat()

internal data class ScrollPlan(
    val start: Pair<Float, Float>,
    val end: Pair<Float, Float>,
    val durationMs: Long,
    val direction: Int,
) {
    companion object {
        // A short scroll with a stationary release can snap back on Xiaomi Home.
        // Cross the middle of the page and lift while the finger is still moving.
        fun xiaomiPage(geo: ScreenGeometry, dx: Float): ScrollPlan {
            val y = geo.physH * 0.53f
            val left = geo.physW * 0.205f to y
            val right = geo.physW * 0.795f to y
            return if (dx > 0) ScrollPlan(right, left, 175L, 1) else ScrollPlan(left, right, 175L, -1)
        }

        fun create(
            geo: ScreenGeometry, x: Float, y: Float, dx: Float, dy: Float,
            retry: Boolean = false,
            avoidBottom: Float? = null,
        ): ScrollPlan? {
            val fraction = max(abs(dx) / geo.physW, abs(dy) / geo.physH)
            if (!fraction.isFinite() || fraction <= 0f) return null
            val scale = if (retry) min(0.22f / fraction, 0.5f) else min(0.55f / fraction, 1f)
            // Stay clear of the system Back/Home regions, including the initial touch.
            val mx = 0.06f * geo.physW
            val top = 0.08f * geo.physH
            val bottom = if (avoidBottom != null && avoidBottom.isFinite()) {
                min(geo.physH - top, avoidBottom - 0.02f * geo.physH)
            } else {
                geo.physH - top
            }
            if (bottom <= top) return null
            val sx = x.coerceIn(mx, geo.physW - mx)
            val sy = y.coerceIn(top, bottom)
            val ex = (sx - dx * scale).coerceIn(mx, geo.physW - mx)
            val ey = (sy - dy * scale).coerceIn(top, bottom)
            if (max(abs(ex - sx), abs(ey - sy)) < min(geo.physW, geo.physH) * 0.015f) return null
            val direction = if (abs(dx) > abs(dy)) {
                if (dx > 0) 1 else -1
            } else {
                if (dy > 0) 2 else -2
            }
            return ScrollPlan(sx to sy, ex to ey, 200L + (fraction * scale * 240).toLong(), direction)
        }
    }
}

internal enum class Progress { MOVED, UNCHANGED, BUSY, STALE, INTERRUPTED, UNAVAILABLE }

internal class ScrollFeedback(
    private val frame: () -> ScrollSample?,
    private val clock: () -> Long,
    private val sleep: suspend (Long) -> Unit,
) {
    private var blocked: ScrollSample? = null
    private var blockedDirection = 0
    private var expires = 0L

    fun block(direction: Int, image: ScrollSample) {
        blocked = image
        blockedDirection = direction
        expires = clock() + 4000
    }

    fun suppress(direction: Int, image: ScrollSample?): Boolean {
        val last = blocked ?: return false
        if (image != null && direction == blockedDirection && clock() < expires &&
            image.sameDisplay(last) && !last.changed(image)) return true
        blocked = null
        return false
    }

    suspend fun settle(before: ScrollSample?, interrupted: () -> Boolean = { false }): Progress {
        if (before == null) return Progress.UNAVAILABLE
        var anchor: ScrollSample = before
        var changedAt = clock()
        var latest = before.sequence
        repeat(20) {
            if (interrupted()) return Progress.INTERRUPTED
            sleep(38)
            if (interrupted()) return Progress.INTERRUPTED
            val current = frame() ?: return Progress.UNAVAILABLE
            if (!before.sameDisplay(current)) return Progress.UNAVAILABLE
            if (current.sequence > latest) {
                latest = current.sequence
                if (anchor.changed(current)) {
                    changedAt = clock()
                    anchor = current
                }
            }
            if (clock() - changedAt >= 155 && before.changed(anchor)) return Progress.MOVED
        }
        if (latest == before.sequence) return Progress.STALE
        if (clock() - changedAt < 155) return Progress.BUSY
        return Progress.UNCHANGED
    }
}
