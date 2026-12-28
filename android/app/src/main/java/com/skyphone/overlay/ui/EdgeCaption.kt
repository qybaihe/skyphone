package com.skyphone.overlay.ui

import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Typeface
import android.text.Layout
import android.text.StaticLayout
import android.text.TextPaint
import android.util.TypedValue
import android.view.View
import androidx.core.graphics.withClip
import kotlin.math.ceil

/** Drawing-only except during the explicit, time-limited caption placement mode. */
internal class EdgeCaption(context: Context) : View(context) {
    private val padX = context.dp(15)
    private val padY = context.dp(8)
    private val spacing = context.dp(2).toFloat()
    private val pen = TextPaint(Paint.ANTI_ALIAS_FLAG).apply {
        color = Color.WHITE
        typeface = Typeface.create("sans-serif-medium", Typeface.NORMAL)
        textSize = sp(16)
    }
    private var copy = ""
    private var block: StaticLayout? = null
    private var firstY = 0
    private fun sp(size: Int) = TypedValue.applyDimension(
        TypedValue.COMPLEX_UNIT_SP, size.toFloat(), resources.displayMetrics,
    )

    init {
        visibility = GONE
        importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
        setInk(DockStyle.ink(0))
    }

    fun setInk(ink: DockInk, editing: Boolean = false) {
        pen.color = ink.fg
        background = ink.plate(context, 16).apply {
            if (editing) setStroke(context.dp(2), ink.accent)
        }
        invalidate()
    }

    fun setCopy(text: String) {
        val tail = text.trimEnd().takeLast(384).trimStart { it.isLowSurrogate() }
        if (copy == tail) return
        copy = tail
        requestLayout()
        invalidate()
    }

    fun setSize(size: Int) {
        val next = sp(size)
        if (next == pen.textSize) return
        pen.textSize = next
        requestLayout()
        invalidate()
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val max = (minOf(MeasureSpec.getSize(widthMeasureSpec), context.dp(376)) - padX * 2).coerceAtLeast(1)
        val width = (ceil(Layout.getDesiredWidth(copy, pen)).toInt() + 2).coerceIn(1, max)
        val lines = StaticLayout.Builder.obtain(copy, 0, copy.length, pen, width)
            .setAlignment(Layout.Alignment.ALIGN_CENTER)
            .setIncludePad(false).setLineSpacing(spacing, 1f).build()
        block = lines
        firstY = lines.getLineTop((lines.lineCount - 2).coerceAtLeast(0))
        setMeasuredDimension(resolveSize(width + padX * 2, widthMeasureSpec),
            resolveSize(lines.height - firstY + padY * 2, heightMeasureSpec))
    }

    override fun onDraw(canvas: Canvas) {
        val lines = block ?: return
        canvas.withClip(0, padY, width, height - padY) {
            translate(padX.toFloat(), (padY - firstY).toFloat())
            lines.draw(this)
        }
    }
}
