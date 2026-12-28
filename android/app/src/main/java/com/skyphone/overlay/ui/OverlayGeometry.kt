package com.skyphone.overlay.ui

internal data class SafeInsets(val left: Int = 0, val top: Int = 0, val right: Int = 0, val bottom: Int = 0) {
    companion object {
        val ZERO = SafeInsets()
    }
}

internal data class OverlayPlacement(
    val endOffset: Int,
    val topOffset: Int,
    val left: Int,
    val top: Int,
    val right: Int,
    val bottom: Int,
)

/** Pure panel clamping and touch-region dedup for JVM tests. */
internal object OverlayGeometry {
    fun safeWidth(windowWidth: Int, insets: SafeInsets?): Int {
        val bars = insets ?: SafeInsets.ZERO
        return (windowWidth.coerceAtLeast(0) - bars.left - bars.right).coerceAtLeast(0)
    }

    fun safeHeight(windowHeight: Int, insets: SafeInsets?): Int {
        val bars = insets ?: SafeInsets.ZERO
        return (windowHeight.coerceAtLeast(0) - bars.top - bars.bottom).coerceAtLeast(0)
    }

    fun place(
        windowWidth: Int,
        windowHeight: Int,
        panelWidth: Int,
        panelHeight: Int,
        insets: SafeInsets?,
        requestedEnd: Int,
        requestedTop: Int,
        rtl: Boolean = false,
    ): OverlayPlacement {
        val bars = insets ?: SafeInsets.ZERO
        val availW = safeWidth(windowWidth, bars)
        val availH = safeHeight(windowHeight, bars)
        val boundedW = panelWidth.coerceIn(0, availW)
        val boundedH = panelHeight.coerceIn(0, availH)
        val maxX = (availW - boundedW).coerceAtLeast(0)
        val maxY = (availH - boundedH).coerceAtLeast(0)
        val end = requestedEnd.coerceIn(0, maxX)
        val top = requestedTop.coerceIn(0, maxY)
        val left = bars.left + if (rtl) end else maxX - end
        val panelTop = bars.top + top
        return OverlayPlacement(
            endOffset = end,
            topOffset = top,
            left = left,
            top = panelTop,
            right = left + boundedW,
            bottom = panelTop + boundedH,
        )
    }

    /** A touch region must be non-empty and lie inside the window before a window turns touchable. */
    fun isBoundedRegion(windowWidth: Int, windowHeight: Int, left: Int, top: Int, right: Int, bottom: Int): Boolean {
        if (windowWidth <= 0 || windowHeight <= 0) return false
        if (right <= left || bottom <= top) return false
        return left >= 0 && top >= 0 && right <= windowWidth && bottom <= windowHeight
    }
}

internal class TouchRegionTracker {
    private var left = 0
    private var top = 0
    private var right = 0
    private var bottom = 0
    private var applied = false

    val isApplied get() = applied

    fun shouldApply(left: Int, top: Int, right: Int, bottom: Int): Boolean {
        if (applied && this.left == left && this.top == top && this.right == right && this.bottom == bottom) {
            return false
        }
        applied = true
        this.left = left
        this.top = top
        this.right = right
        this.bottom = bottom
        return true
    }

    fun reset() {
        applied = false
    }
}
