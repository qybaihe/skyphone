package com.skyphone.overlay.ui

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Color
import android.graphics.Rect
import android.graphics.Region
import android.os.Build
import android.text.TextUtils
import android.text.format.DateUtils
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.WindowInsets
import android.view.WindowManager
import android.widget.Chronometer
import android.widget.FrameLayout
import android.widget.LinearLayout
import android.widget.ScrollView
import androidx.core.view.isVisible
import kotlin.math.abs
import kotlin.math.roundToInt

/** Session controls share the annotation window on Android 13+ and use a separate window on 11–12. */
internal class SessionOverlay(
    context: Context,
    stop: () -> Unit,
    private val onTouchRegionReady: () -> Unit = {},
) : FrameLayout(context) {
    companion object {
        const val ENABLED = "session_controls"
    }

    private val screenBounds = Rect()
    private val screenLocation = IntArray(2)
    private val separateWindow = if (Build.VERSION.SDK_INT < 33) context.getSystemService(WindowManager::class.java) else null
    private val touchRegion = Region()
    private val touchTracker = TouchRegionTracker()
    private var lastSafeInsets: SafeInsets? = null
    private var endOffset = context.dp(12)
    private var topOffset = context.dp(56)
    private var collapsed = false
    private val timer = Chronometer(context).apply {
        text = DateUtils.formatElapsedTime(0L)
        textSize = 16f
        fontFeatureSettings = "tnum"
        includeFontPadding = false
        setTextColor(context.ink)
        setSingleLine()
        ellipsize = TextUtils.TruncateAt.END
        setPadding(context.dp(6), 0, context.dp(6), 0)
    }
    private val muted = context.label("已静音", 13, context.alert).apply {
        visibility = View.GONE
        setSingleLine()
        ellipsize = TextUtils.TruncateAt.END
        setPadding(context.dp(4), 0, context.dp(4), 0)
    }
    private val caption = context.label("", 16, context.paper).apply {
        gravity = Gravity.START
        maxWidth = context.dp(308)
        setPadding(context.dp(16), context.dp(10), context.dp(16), context.dp(14))
        setLineSpacing(context.dp(2).toFloat(), 1f)
        // Not a live region: TalkBack would otherwise re-read the whole transcript on every delta.
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_NONE
    }
    private val body = object : ScrollView(context) {
        override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
            val available = MeasureSpec.getSize(heightMeasureSpec)
            val maxHeight = minOf(context.dp(176), if (available > 0) available / 3 else context.dp(176))
            super.onMeasure(widthMeasureSpec, MeasureSpec.makeMeasureSpec(maxHeight, MeasureSpec.AT_MOST))
        }
    }.apply {
        setBackgroundColor(context.ink)
        addView(caption)
        visibility = View.GONE
    }
    private val arrow = context.icon(Glyph.NEXT).apply { rotation = -90f }
    private val handle = context.stack(false).apply {
        gravity = Gravity.START or Gravity.CENTER_VERTICAL
        setPadding(context.dp(8), 0, context.dp(2), 0)
        put(Brand(context), w = context.dp(24), h = context.dp(24))
        put(timer, w = WRAP_CONTENT)
        put(muted, w = WRAP_CONTENT)
        put(arrow, w = context.dp(18), h = context.dp(18))
        action {
            collapsed = !collapsed
            updatePanel()
        }
    }
    private val panel = object : LinearLayout(context) {
        override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
            val insets = currentInsets()
            val maxW = OverlayGeometry.safeWidth(MeasureSpec.getSize(widthMeasureSpec), insets)
            val maxH = OverlayGeometry.safeHeight(MeasureSpec.getSize(heightMeasureSpec), insets)
            val wSpec = if (MeasureSpec.getMode(widthMeasureSpec) == MeasureSpec.UNSPECIFIED) widthMeasureSpec
                else MeasureSpec.makeMeasureSpec(maxW, MeasureSpec.AT_MOST)
            val hSpec = if (MeasureSpec.getMode(heightMeasureSpec) == MeasureSpec.UNSPECIFIED) heightMeasureSpec
                else MeasureSpec.makeMeasureSpec(maxH, MeasureSpec.AT_MOST)
            super.onMeasure(wSpec, hSpec)
        }
    }.apply {
        orientation = LinearLayout.VERTICAL
        gravity = Gravity.CENTER
        background = context.shape(Color.TRANSPARENT, 24)
        clipToOutline = true
        foreground = context.shape(Color.TRANSPARENT, 24, border = true)
        put(context.stack(false).apply {
            setBackgroundColor(context.paper)
            val padding = context.dp(4)
            setPadding(padding, padding, padding, padding)
            put(handle, w = 0, weight = 1f)
            put(context.label("停止", 15, context.paper, true).apply {
                contentDescription = "停止会话"
                setSingleLine()
                action(context.ink, click = stop)
                setPadding(context.dp(12), 0, context.dp(12), 0)
            }, w = WRAP_CONTENT)
        })
        put(body)
    }

    init {
        addView(panel, LayoutParams(WRAP_CONTENT, WRAP_CONTENT))
        enableDragging()
        updatePanel()
    }

    fun setCaption(text: String) {
        if (caption.text.toString() == text) return
        val first = caption.text.isEmpty()
        val follow = !body.canScrollVertically(1)
        caption.text = text
        if (first && text.isNotEmpty()) collapsed = false
        updatePanel()
        if (body.isVisible && follow) body.post { body.fullScroll(FOCUS_DOWN) }
    }

    fun setCaptionStyle(size: Int, alpha: Float) {
        caption.textSize = size.toFloat()
        body.alpha = alpha
    }

    private fun updatePanel() {
        val hasText = caption.text.isNotEmpty()
        body.isVisible = hasText && !collapsed
        timer.isVisible = hasText || !collapsed
        arrow.isVisible = hasText
        arrow.rotation = if (collapsed) 90f else -90f
        handle.contentDescription = when {
            hasText -> if (collapsed) "展开字幕" else "收起字幕"
            else -> if (collapsed) "展开计时" else "收起计时"
        }
    }

    fun setMuted(value: Boolean) {
        muted.isVisible = value
    }

    fun startTimer(firstReadyAt: Long) {
        timer.base = firstReadyAt
        timer.start()
    }

    @SuppressLint("ClickableViewAccessibility") // Taps use performClick, including accessibility actions.
    private fun enableDragging() {
        val slop = ViewConfiguration.get(handle.context).scaledTouchSlop
        var downX = 0f
        var downY = 0f
        var startX = 0
        var startY = 0
        var dragging = false
        handle.setOnTouchListener { view, event ->
            when (event.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    downX = event.rawX
                    downY = event.rawY
                    startX = endOffset
                    startY = topOffset
                    dragging = false
                }
                MotionEvent.ACTION_MOVE -> {
                    val dx = (event.rawX - downX).roundToInt()
                    val dy = (event.rawY - downY).roundToInt()
                    if (abs(dx) > slop || abs(dy) > slop) dragging = true
                    val offsetX = if (view.layoutDirection == View.LAYOUT_DIRECTION_RTL) dx else -dx
                    if (dragging) position(startX + offsetX, startY + dy)
                }
                MotionEvent.ACTION_UP -> if (!dragging) view.performClick()
            }
            true
        }
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        super.onLayout(changed, left, top, right, bottom)
        position(endOffset, topOffset)
    }

    override fun onApplyWindowInsets(insets: WindowInsets): WindowInsets {
        val applied = super.onApplyWindowInsets(insets)
        val next = currentInsets()
        if (next != lastSafeInsets) {
            lastSafeInsets = next
            requestLayout()
        }
        if (width > 0 && height > 0) position(endOffset, topOffset)
        return applied
    }

    private fun currentInsets(): SafeInsets? {
        val windowInsets = separateWindow?.currentWindowMetrics?.windowInsets ?: rootWindowInsets
        val bars = windowInsets?.getInsetsIgnoringVisibility(
            WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout()) ?: return null
        return SafeInsets(bars.left, bars.top, bars.right, bars.bottom)
    }

    private fun position(x: Int, y: Int) {
        if (width <= 0 || height <= 0 || panel.width <= 0 || panel.height <= 0) return
        val displayBounds = separateWindow?.currentWindowMetrics?.bounds
        val placement = OverlayGeometry.place(
            windowWidth = displayBounds?.width() ?: width,
            windowHeight = displayBounds?.height() ?: height,
            panelWidth = panel.width,
            panelHeight = panel.height,
            insets = currentInsets(),
            requestedEnd = x,
            requestedTop = y,
            rtl = layoutDirection == LAYOUT_DIRECTION_RTL,
        )
        endOffset = placement.endOffset
        topOffset = placement.topOffset
        if (Build.VERSION.SDK_INT < 33) {
            val params = layoutParams as? WindowManager.LayoutParams ?: return
            if (isAttachedToWindow && (params.x != placement.left || params.y != placement.top)) {
                params.x = placement.left
                params.y = placement.top
                separateWindow?.updateViewLayout(this, params)
            }
            return
        }
        panel.x = placement.left.toFloat()
        panel.y = placement.top.toFloat()
        val surface = rootSurfaceControl ?: return
        // Only the panel handles input. The rest of the window is a pass-through drawing surface.
        if (touchTracker.shouldApply(placement.left, placement.top, placement.right, placement.bottom)) {
            touchRegion.set(placement.left, placement.top, placement.right, placement.bottom)
            surface.setTouchableRegion(touchRegion)
            onTouchRegionReady()
        }
    }

    fun bounds(): Rect? {
        if (!panel.isShown || !panel.getGlobalVisibleRect(screenBounds)) return null
        if (separateWindow != null) {
            getLocationOnScreen(screenLocation)
            screenBounds.offset(screenLocation[0], screenLocation[1])
        }
        return screenBounds
    }

    override fun onDetachedFromWindow() {
        timer.stop()
        touchTracker.reset()
        super.onDetachedFromWindow()
    }
}
