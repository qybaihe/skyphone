package com.skyphone.overlay.ui

import android.content.Context
import android.content.SharedPreferences
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.drawable.GradientDrawable
import com.skyphone.overlay.R
import android.view.View
import androidx.core.content.edit
import androidx.core.graphics.PathParser
import androidx.core.graphics.withScale
import androidx.core.graphics.withTranslation

internal data class DockInk(val bg: Int, val fg: Int, val accent: Int, val danger: Int) {
    fun plate(context: Context, radius: Int, opacity: Float = 1f) = GradientDrawable().apply {
        setColor((bg and 0xffffff) or ((255 * opacity.coerceIn(0f, 1f)).toInt() shl 24))
        cornerRadius = context.dp(radius).toFloat()
        setStroke(context.dp(1), (fg and 0xffffff) or 0x32000000)
    }
}

internal object DockStyle {
    const val THEME = "dock_theme"
    const val CAPTION_THEME = "dock_caption_theme"
    const val DIAMETER = "dock_diameter"
    const val SHAPE = "dock_shape"
    const val ALPHA = "dock_transparency"
    const val TIMEOUT = "dock_idle_seconds"
    const val SILENT = "assistant_output_silent"
    val themeNameRes = intArrayOf(
        R.string.dock_theme_midnight, R.string.dock_theme_frost, R.string.dock_theme_ocean,
        R.string.dock_theme_teal, R.string.dock_theme_grape,
    )
    fun names(context: Context): Array<String> = Array(themeNameRes.size) { context.getString(themeNameRes[it]) }
    private val colors = listOf(
        DockInk(0xff101826.toInt(), Color.WHITE, 0xff81e4ff.toInt(), 0xffff918d.toInt()),
        DockInk(0xfffafbfe.toInt(), 0xff142033.toInt(), 0xff005ab7.toInt(), 0xffae2e2b.toInt()),
        DockInk(0xff093673.toInt(), Color.WHITE, 0xff9deaff.toInt(), 0xffffaea3.toInt()),
        DockInk(0xff063e39.toInt(), Color.WHITE, 0xff91ffda.toInt(), 0xffffb1a5.toInt()),
        DockInk(0xff392567.toInt(), Color.WHITE, 0xffe9d5ff.toInt(), 0xffffa3aa.toInt()),
    )
    fun ink(id: Int) = colors.getOrNull(id) ?: colors.first()
    fun menu(prefs: SharedPreferences) = DockMenu.decode(prefs.getString(DockMenu.ITEMS, null),
        prefs.getBoolean(DockMenu.TIMER, true), prefs.getBoolean(DockMenu.LABELS, true))
    fun saveMenu(prefs: SharedPreferences, menu: DockMenu) {
        prefs.edit {
            putString(DockMenu.ITEMS, menu.encode())
            putBoolean(DockMenu.TIMER, menu.timer)
            putBoolean(DockMenu.LABELS, menu.labels)
        }
    }
    fun read(prefs: SharedPreferences, sub: Boolean, wide: Boolean, fallback: DockPoint): DockPoint {
        val key = DockRules.preference(sub, wide)
        return DockPoint(prefs.getFloat(key + "_x", fallback.x), prefs.getFloat(key + "_y", fallback.y)).safe(fallback)
    }
    fun save(prefs: SharedPreferences, sub: Boolean, wide: Boolean, value: DockPoint) {
        val key = DockRules.preference(sub, wide)
        prefs.edit {
            putFloat(key + "_x", value.x)
            putFloat(key + "_y", value.y)
            if (sub) putInt(SessionOverlay.CAPTION_MODE, SessionOverlay.CUSTOM)
        }
    }
    fun reset(prefs: SharedPreferences) {
        prefs.edit {
            for (sub in listOf(false, true)) for (wide in listOf(false, true)) {
                val key = DockRules.preference(sub, wide)
                remove(key + "_x")
                remove(key + "_y")
            }
            remove(SessionOverlay.CAPTION_MODE)
        }
    }
}

internal enum class DockSymbol(data: String) {
    WAVE("M4 10v4 M8 6v12 M12 3v18 M16 7v10 M20 10v4"),
    MIC(Glyph.MIC.data),
    COLLAPSE("M6 9l6 6 6-6"),
    MOVE("M12 2v20 M2 12h20 M8 6l4-4 4 4 M8 18l4 4 4-4 M6 8l-4 4 4 4 M18 8l4 4-4 4"),
    CLEAR("M6 19l-3-3a2 2 0 0 1 0-3L14 2l8 8L11 21H8Z M8 8l8 8 M9 21h12"),
    HIDDEN("M3 3l18 18 M9 5h9q3 0 3 3v8 M4 6q-2 1-2 3v7q0 3 3 3h10 M6 14h4"),
    SOUND("M3 9h4l5-4v14l-5-4H3Z M16 8q4 4 0 8 M19 5q7 7 0 14"),
    SILENT("M3 9h4l5-4v14l-5-4H3Z M16 9l6 6 M16 15l6-6"),
    CAPTION("M4 4h16q2 0 2 2v12q0 2-2 2H4q-2 0-2-2V6q0-2 2-2Z M6 10h4m4 0h4 M6 14h9"),
    LOCK("M7 10V7a5 5 0 0 1 10 0v3 M6 10h12q2 0 2 2v7q0 2-2 2H6q-2 0-2-2v-7q0-2 2-2Z M12 14v3"),
    STOP("M7 5h10q2 0 2 2v10q0 2 -2 2H7q-2 0-2-2V7q0-2 2-2Z"),
    MIC_OFF("M3 3l18 18 M9 4a3 3 0 0 1 6 2v4 M5 11a7 7 0 0 0 11 6 M12 18v3"),
    TYPE("M4 6h16q2 0 2 2v8q0 2-2 2H4q-2 0-2-2V8q0-2 2-2Z M6.5 10.5h1 M11 10.5h2 M17 10.5h.5 M7 14h10"),
    SEND(Glyph.SEND.data),
    CANCEL("M5 5l14 14M5 19L19 5");
    val path = PathParser.createPathFromPathData(data)
}

/** The disk can be small, but the touch target is 48 dp even at the smallest setting. */
internal class DockIcon @JvmOverloads constructor(
    context: Context, var symbol: DockSymbol = DockSymbol.WAVE,
) : View(context) {
    private val pen = Paint(Paint.ANTI_ALIAS_FLAG).apply {
        strokeCap = Paint.Cap.ROUND
        strokeJoin = Paint.Join.ROUND
    }
    var ink = DockStyle.ink(0)
    var size = 0
    var square = false
    var alert = false

    override fun onDraw(canvas: Canvas) {
        val disk = size > 0
        if (disk) {
            val r = context.dp(size) / 2f
            val curve = if (square) r * .57f else r
            val x = width * .5f
            val y = height * .5f
            pen.style = Paint.Style.FILL
            pen.color = ink.bg
            canvas.drawRoundRect(x-r, y-r, x+r, y+r, curve, curve, pen)
            pen.color = (ink.fg and 0xffffff) or 0x46000000
            pen.style = Paint.Style.STROKE
            pen.strokeWidth = context.dp(1).toFloat()
            canvas.drawRoundRect(x-r, y-r, x+r, y+r, curve, curve, pen)
        }
        val zoom = (if (disk) context.dp(size) * .60f else context.dp(20).toFloat()) / 24f
        pen.color = when {
            alert -> ink.danger
            disk || symbol == DockSymbol.SOUND -> ink.accent
            else -> ink.fg
        }
        pen.style = if (symbol == DockSymbol.STOP) Paint.Style.FILL else Paint.Style.STROKE
        pen.strokeWidth = if (symbol == DockSymbol.WAVE) 2.45f else 1.9f
        canvas.withTranslation(width / 2f, height / 2f) {
            withScale(zoom, zoom, 0f, 0f) {
                translate(-12f, -12f)
                drawPath(symbol.path, pen)
            }
        }
    }
}
