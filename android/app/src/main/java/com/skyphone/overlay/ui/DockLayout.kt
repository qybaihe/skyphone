package com.skyphone.overlay.ui

import kotlin.math.abs
import kotlin.math.roundToInt

/** Coordinates are fractions of travel, not of screen size. Expanding, changing
 * font size, switching orientation and showing the IME must not rewrite them. */
internal data class DockPoint(val x: Float, val y: Float) {
    fun safe(default: DockPoint) = DockPoint(
        if (x.isFinite()) x.coerceIn(0f, 1f) else default.x,
        if (y.isFinite()) y.coerceIn(0f, 1f) else default.y,
    )
    companion object {
        val START = DockPoint(1f, .27f)
        val TOP = DockPoint(.5f, 0f)
        val BOTTOM = DockPoint(.5f, 1f)
    }
}

internal data class DockBox(val x: Int, val y: Int, val w: Int, val h: Int) {
    val right get() = x + w
    val bottom get() = y + h
    fun intersects(other: DockBox, gap: Int = 0) = x < other.right + gap && right + gap > other.x &&
        y < other.bottom + gap && bottom + gap > other.y
}

internal class DockArea(width: Int, height: Int, bars: SafeInsets, ime: Int, gap: Int) {
    private val roomW = OverlayGeometry.safeWidth(width, bars)
    private val roomH = (height - bars.top - maxOf(ime, bars.bottom)).coerceAtLeast(0)
    private val px = gap.coerceIn(0, roomW / 2)
    private val py = gap.coerceIn(0, roomH / 2)
    val x = bars.left + px
    val y = bars.top + py
    val w = roomW - 2 * px
    val h = roomH - 2 * py

    fun place(point: DockPoint, vw: Int, vh: Int): DockBox {
        val bw = vw.coerceIn(0, w)
        val bh = vh.coerceIn(0, h)
        val p = point.safe(DockPoint.START)
        return DockBox(x + ((w - bw) * p.x).roundToInt(), y + ((h - bh) * p.y).roundToInt(), bw, bh)
    }

    fun fromPixel(left: Int, top: Int, vw: Int, vh: Int, fallback: DockPoint): DockPoint =
        DockPoint(if (w > vw) (left - x).toFloat() / (w - vw) else fallback.x,
            if (h > vh) (top - y).toFloat() / (h - vh) else fallback.y).safe(fallback)

    /** Move only the rendered caption when controls would cover it, never its saved position. */
    fun subtitle(point: DockPoint, vw: Int, vh: Int, avoid: DockBox, gap: Int): DockBox? {
        if (vw > w || vh > h || vw <= 0 || vh <= 0) return null
        val base = place(point, vw, vh)
        if (!base.intersects(avoid, gap)) return base
        return listOf(
            base.copy(y = avoid.y - gap - vh), base.copy(y = avoid.bottom + gap),
            base.copy(x = avoid.x - gap - vw), base.copy(x = avoid.right + gap),
        ).filter { it.x >= x && it.y >= y && it.right <= x + w && it.bottom <= y + h }
            .minByOrNull { abs(base.x - it.x) + abs(base.y - it.y) }
    }

    /** Center the composer along the bottom of the IME-free area, stepping above the dock if needed. */
    fun composer(vw: Int, vh: Int, avoid: DockBox?, gap: Int): DockBox? {
        if (vw > w || vh > h || vw <= 0 || vh <= 0) return null
        val base = DockBox(x + (w - vw) / 2, y + h - vh, vw, vh)
        if (avoid == null || !base.intersects(avoid, gap)) return base
        val above = base.copy(y = avoid.y - gap - vh)
        return if (above.y >= y) above else base
    }
}

internal enum class DockMode { BUTTON, MENU, EDIT, TEXT, LOCKED }

/** Preview is transactional. Even process death while previewing must leave
 * the last real session positions and mode untouched. */
internal class DockPositions(
    private val read: (Boolean, Boolean, DockPoint) -> DockPoint,
    private val save: (Boolean, Boolean, DockPoint) -> Unit,
) {
    private var draft: MutableMap<Pair<Boolean,Boolean>, DockPoint>? = null
    val preview get() = draft != null
    fun begin() { draft = mutableMapOf() }
    fun get(sub: Boolean, wide: Boolean, fallback: DockPoint) =
        draft?.get(sub to wide) ?: read(sub, wide, fallback)
    fun put(sub: Boolean, wide: Boolean, point: DockPoint) {
        val edits = draft
        if (edits == null) save(sub, wide, point) else edits[sub to wide] = point
    }
    fun commit() {
        val edits = draft ?: return
        draft = null
        for ((key, point) in edits) save(key.first, key.second, point)
    }
}

internal object DockRules {
    const val EDIT_MS = 12_000L
    const val ECHO_MS = 4_500L
    fun alpha(transparency: Int) = (100 - transparency.coerceIn(0, 70)) / 100f
    fun diameter(dp: Int) = if (dp == 30 || dp == 42) dp else 36
    fun timeout(seconds: Int) = (if (seconds == 3 || seconds == 10) seconds else 5) * 1000L
    /** Typing is mutually exclusive with touch-through lock and caption placement. */
    fun canEnterText(mode: DockMode) = mode == DockMode.MENU || mode == DockMode.BUTTON
    fun touch(mode: DockMode, panel: DockBox, editor: DockBox?): List<DockBox> = when (mode) {
        DockMode.LOCKED -> emptyList()
        DockMode.EDIT -> listOfNotNull(panel, editor)
        DockMode.BUTTON, DockMode.MENU, DockMode.TEXT -> listOf(panel)
    }.filter { it.w > 0 && it.h > 0 }

    fun preference(caption: Boolean, landscape: Boolean) =
        "dock_" + (if (caption) "caption" else "button") + (if (landscape) "_wide" else "_tall")
}
