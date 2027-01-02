package com.skyphone.overlay.ui

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.PixelFormat
import android.graphics.Rect
import android.graphics.Region
import android.os.Build
import android.os.SystemClock
import android.text.TextUtils
import android.util.TypedValue
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.WindowInsets
import android.view.WindowManager
import android.view.accessibility.AccessibilityManager
import android.widget.Chronometer
import android.widget.FrameLayout
import android.widget.ScrollView
import android.widget.TextView
import android.widget.Toast
import androidx.core.view.isVisible
import com.skyphone.overlay.R
import com.skyphone.overlay.service.TextCommand
import kotlin.math.hypot
import kotlin.math.roundToInt

internal class DockCommands(
    val stop: () -> Unit,
    val microphone: (muted: Boolean) -> Unit,
    val speaker: (silent: Boolean) -> Unit,
    val lock: () -> Unit,
    val resumeVoice: () -> Unit = {},
    val canSendText: () -> Boolean = { false },
    val sendText: (String) -> TextCommand.Outcome = { TextCommand.Outcome.NOT_READY },
    val textDraft: () -> String = { "" },
    val saveTextDraft: (String) -> Unit = {},
)

/**
 * Session controls share the annotation window on Android 13+ and use snug,
 * separate windows for the panel and caption on Android 11–12. No invisible full-screen touch layer.
 */
internal class SessionOverlay(
    context: Context,
    private val commands: DockCommands,
    private val onTouchRegionReady: (Boolean) -> Boolean,
    private val onClear: () -> Unit,
    private val windowFlags: (Boolean) -> Int,
    private val composerFlags: () -> Int,
    private val passThroughAlpha: () -> Float,
    private val onSeparateStateChanged: () -> Unit,
) : FrameLayout(context) {
    companion object {
        const val ENABLED = "session_controls"
        const val CAPTION_MODE = "caption_mode"
        const val BOTTOM = 0
        const val TOP = 1
        const val FULL = 2
        const val CUSTOM = 3
    }

    private val separateWindow = if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
        context.getSystemService(WindowManager::class.java)
    } else null
    private val prefs = context.getSharedPreferences("skyphone_prefs", Context.MODE_PRIVATE)
    private val positions = DockPositions(
        { sub, landscape, fallback -> DockStyle.read(prefs, sub, landscape, fallback) },
        { sub, landscape, p -> DockStyle.save(prefs, sub, landscape, p) },
    )
    fun beginPreview() = positions.begin()
    fun savePreview() = positions.commit()
    private var mode = DockMode.BUTTON
    val locked get() = mode == DockMode.LOCKED
    val editing get() = mode == DockMode.EDIT
    val typing get() = mode == DockMode.TEXT
    private var captionMode = BOTTOM
    private var ink = DockStyle.ink(0)
    private var captionInk = ink
    private var buttonAlpha = .85f
    private var captionAlpha = 1f
    private var textSizeSp = 16
    private var idleMs = 5000L
    private var mic = DockMic(muted = false)
    private var quiet = false
    private var captionsHidden = false
    private var layout: DockMenu? = null
    private var copy = ""
    private var boardCopy = ""
    private var echoing = false
    private var ime = 0
    private var wide: Boolean? = null
    private var anchor = DockPoint.START
    private var captionPoint = DockPoint.BOTTOM
    private var openedAt = 0L
    private var lastRegions: List<DockBox>? = null
    private var lastPanelBox: DockBox? = null
    private var lastSubBox: DockBox? = null
    private var lastComposerBox: DockBox? = null
    private var lastSeparatePassThrough = -1
    private var regionRetries = 0
    private val retryRegion = Runnable { if (isAttachedToWindow) position() }
    private val idle = Runnable { change(DockMode.BUTTON) }
    private val endEcho = Runnable {
        echoing = false
        applyCaption(boardCopy)
    }
    private val composerWindow = context.getSystemService(WindowManager::class.java)
    private var composer: TextComposer? = null
    private val region = Region()
    private val button = DockIcon(context, DockSymbol.WAVE)
    private val timer = Chronometer(context).apply {
        text = "—:—"
        gravity = Gravity.CENTER
        includeFontPadding = false
        fontFeatureSettings = "tnum"
        setSingleLine()
        setAutoSizeTextTypeUniformWithConfiguration(9, 15, 1, TypedValue.COMPLEX_UNIT_SP)
    }
    private val hint = context.label(context.getString(R.string.action_collapse), 10).apply {
        setSingleLine()
        setAutoSizeTextTypeUniformWithConfiguration(8, 10, 1, TypedValue.COMPLEX_UNIT_SP)
    }
    private val chevron = DockIcon(context, DockSymbol.COLLAPSE)
    private val handle = context.stack().apply {
        action(radius = 16) { change(DockMode.BUTTON) }
        contentDescription = context.getString(R.string.dock_collapse_desc)
        put(timer, h = context.dp(22))
        put(chevron, h = context.dp(23))
        put(hint, h = context.dp(16))
    }
    private val word = context.label("", 16).apply {
        setPadding(context.dp(13), context.dp(9), context.dp(13), context.dp(11))
        setLineSpacing(context.dp(2).toFloat(), 1f)
        gravity = Gravity.START
    }
    private val full = ScrollView(context).apply {
        addView(word)
        isVisible = false
    }
    private val subtitle = EdgeCaption(context)
    private inner class Tool(symbol: DockSymbol, text: String, desc: String, click: () -> Unit) {
        val icon = DockIcon(context, symbol).apply { alert = symbol == DockSymbol.STOP }
        val title = context.label(text, 11).apply {
            setSingleLine()
            ellipsize = TextUtils.TruncateAt.END
            setAutoSizeTextTypeUniformWithConfiguration(9, 11, 1, TypedValue.COMPLEX_UNIT_SP)
        }
        val box = context.stack().apply {
            action(radius = 15, click = click)
            contentDescription = desc
            put(icon, h = context.dp(23))
            put(title, h = context.dp(17))
        }
        fun tint() {
            icon.ink = ink
            icon.invalidate()
            title.setTextColor(if (icon.alert) ink.danger else ink.fg)
        }
    }
    private val microphone = Tool(DockSymbol.MIC, context.getString(R.string.dock_mic_mute),
        context.getString(R.string.action_mute_mic)) {
        if (mic.voicePaused) {
            if (safeToActivate()) commands.resumeVoice()
        } else {
            val request = mic.request
            if (request != null && (request || safeToActivate())) commands.microphone(request)
        }
    }
    private val speaker = Tool(DockSymbol.SOUND, context.getString(R.string.dock_sound_off),
        context.getString(R.string.action_sound_off)) {
        if (!quiet || safeToActivate()) commands.speaker(!quiet)
    }
    private fun captionsAllowed(): Boolean {
        if (positions.preview || prefs.getBoolean("marks_text", true)) return true
        message(context.getString(R.string.toast_enable_text_replies))
        return false
    }
    private val mover = Tool(DockSymbol.MOVE, context.getString(R.string.dock_move_short),
        context.getString(R.string.dock_move_desc)) {
        if (captionsAllowed()) {
            captionsHidden = false
            change(DockMode.EDIT)
        }
    }
    private val captions = Tool(DockSymbol.CAPTION, context.getString(R.string.dock_captions_hide),
        context.getString(R.string.dock_captions_hide_desc)) {
        if (captionsAllowed()) {
            captionsHidden = !captionsHidden
            updateText()
            describe()
        }
    }
    private val clear = Tool(DockSymbol.CLEAR, context.getString(R.string.dock_clear_short),
        context.getString(R.string.dock_clear_desc)) {
        if (safeToActivate()) {
            onClear()
            clearCaption()
        }
    }
    private val typer = Tool(DockSymbol.TYPE, context.getString(R.string.dock_type_short),
        context.getString(R.string.dock_type_desc)) {
        change(DockMode.TEXT)
    }
    private val lock = Tool(DockSymbol.LOCK, context.getString(R.string.dock_lock_short),
        context.getString(R.string.dock_lock_desc), commands.lock)
    // A double tap at the old disk position must not stop sharing or open a muted mic.
    private fun safeToActivate() = mode == DockMode.MENU && SystemClock.uptimeMillis() - openedAt >= 420
    private val end = Tool(DockSymbol.STOP, context.getString(R.string.action_stop),
        context.getString(R.string.dock_stop_desc)) {
        if (safeToActivate()) commands.stop()
    }
    private val tools = mapOf(
        DockAction.MIC to microphone, DockAction.SPEAKER to speaker, DockAction.TEXT to typer,
        DockAction.LOCK to lock, DockAction.MOVE to mover, DockAction.CAPTIONS to captions,
        DockAction.CLEAR to clear,
    )
    private val menu = DockGrid(context)
    private fun loadMenu() {
        val next = DockStyle.menu(prefs)
        if (layout == next) return
        layout = next
        if (DockAction.CAPTIONS !in next.enabled) captionsHidden = false
        timer.isVisible = next.timer
        chevron.isVisible = !next.timer
        hint.isVisible = next.labels
        val shown = next.visible.map(tools::getValue) + end
        for (tool in shown) tool.title.isVisible = next.labels
        menu.submit(listOf(handle) + shown.map { it.box }, next.labels)
    }
    private val panel = context.stack().apply {
        clipToOutline = true
        put(button, h = context.dp(48))
        put(menu, h = WRAP_CONTENT)
        put(full, h = WRAP_CONTENT)
    }

    init {
        // On Android 11–12 the caption gets its own snug window so the space between
        // the floating button and the caption never intercepts touches.
        if (separateWindow == null) addView(subtitle, LayoutParams(WRAP_CONTENT, WRAP_CONTENT))
        addView(panel, LayoutParams(WRAP_CONTENT, WRAP_CONTENT))
        button.action { change(if (editing || typing) DockMode.BUTTON else DockMode.MENU) }
        subtitle.setOnClickListener { if (editing) change(DockMode.BUTTON) }
        drag(button, false)
        drag(handle, false)
        drag(subtitle, true)
        loadMenu()
        paintState()
    }

    internal val passThroughWindows: Int
        get() = if (separateWindow == null) 0 else
            (if (locked) 1 else 0) + (if (subtitle.isVisible && !editing) 1 else 0)

    internal fun refreshSeparateLayout() {
        if (separateWindow != null) positionSeparate()
    }

    private fun syncSeparateState() {
        if (separateWindow != null) positionSeparate()
    }

    fun setCaption(text: String) {
        boardCopy = text
        // Keep a just-sent command visible until the model replies or the echo expires.
        if (echoing && text.isEmpty()) return
        if (echoing) {
            echoing = false
            removeCallbacks(endEcho)
        }
        applyCaption(text)
    }

    private fun applyCaption(text: String) {
        if (copy == text) return
        val follow = copy.isEmpty() || !full.canScrollVertically(1)
        copy = text
        updateText()
        if (full.isVisible && follow) full.post { full.fullScroll(FOCUS_DOWN) }
    }

    /** Local-only echo in the caption area. Never enters MarkWindow.ready, so ReplyPolicy never reads it. */
    fun echoTyped(text: String): Boolean {
        if (locked || captionsHidden || !prefs.getBoolean("marks_text", true)) return false
        removeCallbacks(endEcho)
        echoing = true
        applyCaption(context.getString(R.string.text_command_echo, text))
        if (isAttachedToWindow) postDelayed(endEcho, DockRules.ECHO_MS)
        return true
    }

    private fun clearCaption() {
        removeCallbacks(endEcho)
        echoing = false
        boardCopy = ""
        applyCaption("")
    }

    fun setTextReady(value: Boolean) {
        composer?.setReady(value)
    }

    fun setTextDraft(value: String) {
        composer?.setText(value)
    }

    fun setCaptionStyle(size: Int, alpha: Float, position: Int = BOTTOM) {
        captionMode = position.takeIf { it in BOTTOM..CUSTOM } ?: BOTTOM
        captionAlpha = alpha
        textSizeSp = size.coerceIn(12, 24)
        ink = DockStyle.ink(prefs.getInt(DockStyle.THEME, 0))
        val color = prefs.getInt(DockStyle.CAPTION_THEME, -1)
        captionInk = if (color == -1) ink else DockStyle.ink(color)
        button.size = DockRules.diameter(prefs.getInt(DockStyle.DIAMETER, 36))
        button.square = prefs.getInt(DockStyle.SHAPE, 0) == 1
        buttonAlpha = DockRules.alpha(prefs.getInt(DockStyle.ALPHA, 15))
        idleMs = DockRules.timeout(prefs.getInt(DockStyle.TIMEOUT, 5))
        loadMenu()
        wide = null
        if (editing) mode = DockMode.BUTTON
        composer?.setInk(ink)
        paintState()
        scheduleIdle()
    }

    private fun message(s: String) = Toast.makeText(context, s, Toast.LENGTH_SHORT).show()
    private fun change(next: DockMode) {
        if (mode == next) return
        if (next == DockMode.TEXT && !DockRules.canEnterText(mode)) return
        if (typing) closeComposer()
        if (next == DockMode.MENU) openedAt = SystemClock.uptimeMillis()
        if (editing) wide = null // Cancel restores the last committed anchor.
        mode = next
        if (next == DockMode.TEXT && !openComposer()) mode = DockMode.BUTTON
        paintState()
        scheduleIdle()
    }

    fun setLocked(value: Boolean, explain: Boolean = true) {
        if (value == locked) return
        change(if (value) DockMode.LOCKED else DockMode.BUTTON)
        if (value) {
            publish(emptyList())
            if (explain) message(context.getString(R.string.toast_dock_locked))
        }
    }

    fun setMic(value: DockMic) {
        if (mic == value) return
        mic = value
        describe()
    }
    fun setSpeakerSilent(value: Boolean) {
        quiet = value
        describe()
    }

    private fun describe() {
        val voiceOff = mic.muted || mic.voicePaused
        button.symbol = when {
            locked -> DockSymbol.LOCK
            editing || typing -> DockSymbol.CANCEL
            voiceOff -> DockSymbol.MIC_OFF
            quiet -> DockSymbol.SILENT
            else -> DockSymbol.WAVE
        }
        button.alert = voiceOff && !locked && !editing && !typing
        button.contentDescription = when {
            locked -> null
            editing -> context.getString(R.string.dock_cancel_move)
            typing -> context.getString(R.string.dock_cancel_type)
            else -> listOfNotNull(
                context.getString(R.string.dock_button_desc),
                if (quiet) context.getString(R.string.dock_button_desc_silent) else null,
                when {
                    mic.voicePaused -> context.getString(R.string.dock_button_desc_paused)
                    mic.muted -> context.getString(R.string.dock_button_desc_muted)
                    else -> null
                },
            ).joinToString(context.getString(R.string.a11y_list_separator))
        }
        button.invalidate()
        hint.text = context.getString(when {
            mic.voicePaused -> R.string.dock_hint_paused
            mic.muted -> R.string.dock_mic_off
            else -> R.string.action_collapse
        })
        hint.setTextColor(if (voiceOff) ink.danger else ink.accent)
        microphone.icon.symbol = if (voiceOff) DockSymbol.MIC_OFF else DockSymbol.MIC
        microphone.icon.alert = voiceOff
        microphone.title.text = context.getString(mic.labelRes)
        microphone.box.contentDescription = context.getString(mic.descriptionRes)
        microphone.box.isEnabled = mic.voicePaused || mic.request != null
        microphone.box.alpha = if (!mic.voicePaused && mic.request == null) .65f else 1f
        microphone.tint()
        speaker.icon.symbol = if (quiet) DockSymbol.SILENT else DockSymbol.SOUND
        speaker.title.text = context.getString(if (quiet) R.string.dock_sound_on else R.string.dock_sound_off)
        speaker.box.contentDescription = context.getString(
            if (quiet) R.string.action_sound_on else R.string.dock_sound_off_desc_full,
        )
        speaker.icon.invalidate()
        captions.icon.symbol = if (captionsHidden) DockSymbol.HIDDEN else DockSymbol.CAPTION
        captions.title.text = context.getString(
            if (captionsHidden) R.string.dock_captions_show else R.string.dock_captions_hide,
        )
        captions.box.contentDescription = context.getString(
            if (captionsHidden) R.string.dock_captions_show_desc else R.string.dock_captions_hide_desc_full,
        )
        captions.icon.invalidate()
    }

    private fun updateText() {
        val hasText = !captionsHidden && copy.isNotEmpty()
        val showFull = mode == DockMode.MENU && captionMode == FULL && hasText
        full.isVisible = showFull
        word.text = if (showFull) copy else ""
        subtitle.isVisible = editing || (!showFull && hasText)
        subtitle.setCopy(when {
            editing -> context.getString(
                if (positions.preview) R.string.dock_edit_hint_preview else R.string.dock_edit_hint,
            )
            showFull || !hasText -> ""
            else -> copy
        })
        if (separateWindow != null) requestLayout()
    }

    private fun paintState() {
        val open = mode == DockMode.MENU
        menu.isVisible = open
        button.isVisible = !open
        button.ink = ink
        button.alpha = if (locked) minOf(.52f, buttonAlpha) else if (editing || typing) 1f else buttonAlpha
        panel.background = if (open) ink.plate(context, 20, buttonAlpha) else null
        panel.importantForAccessibility = if (locked) IMPORTANT_FOR_ACCESSIBILITY_NO_HIDE_DESCENDANTS else IMPORTANT_FOR_ACCESSIBILITY_AUTO
        timer.setTextColor(ink.fg)
        chevron.ink = ink
        chevron.invalidate()
        for (tool in tools.values) tool.tint()
        end.tint()
        word.setTextColor(captionInk.fg)
        full.setBackgroundColor(captionInk.bg)
        word.textSize = textSizeSp.toFloat()
        full.alpha = captionAlpha
        subtitle.alpha = if (editing) 1f else captionAlpha
        subtitle.isClickable = editing
        subtitle.importantForAccessibility = if (editing) IMPORTANT_FOR_ACCESSIBILITY_YES else IMPORTANT_FOR_ACCESSIBILITY_NO
        subtitle.contentDescription = if (editing) context.getString(R.string.dock_edit_caption_desc) else null
        subtitle.setInk(captionInk, editing)
        subtitle.setSize(if (editing) 15 else textSizeSp)
        updateText()
        describe()
        requestLayout()
        syncSeparateState()
        if (open && full.isVisible) full.post { full.fullScroll(FOCUS_DOWN) }
    }

    fun startTimer(firstReadyAt: Long) {
        timer.base = firstReadyAt
        timer.start()
    }

    private fun scheduleIdle() {
        removeCallbacks(idle)
        if (!isAttachedToWindow || typing) return
        if (editing) postDelayed(idle, DockRules.EDIT_MS)
        else if (mode == DockMode.MENU && !context.getSystemService(AccessibilityManager::class.java).isTouchExplorationEnabled) {
            postDelayed(idle, idleMs)
        }
    }

    override fun dispatchTouchEvent(ev: MotionEvent): Boolean {
        if (locked) return false
        if (ev.actionMasked == MotionEvent.ACTION_DOWN) removeCallbacks(idle)
        val handled = super.dispatchTouchEvent(ev)
        if (ev.actionMasked == MotionEvent.ACTION_UP || ev.actionMasked == MotionEvent.ACTION_CANCEL) scheduleIdle()
        return handled
    }

    @SuppressLint("ClickableViewAccessibility")
    private fun drag(view: View, sub: Boolean) {
        val slop = ViewConfiguration.get(context).scaledTouchSlop
        var x = 0f
        var y = 0f
        var origin = 0 to 0
        var moved = false
        var cancelled = false
        var originalMode = mode
        var landscape = false
        val obj = if (sub) subtitle else panel
        view.setOnTouchListener { v, e ->
            if (locked || sub && !editing) return@setOnTouchListener false
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN -> {
                    x = e.rawX
                    y = e.rawY
                    origin = if (separateWindow != null) {
                        val box = if (sub) lastSubBox else lastPanelBox
                        (box?.x ?: 0) to (box?.y ?: 0)
                    } else {
                        obj.x.roundToInt() to obj.y.roundToInt()
                    }
                    moved = false
                    cancelled = false
                    originalMode = mode
                    landscape = isLandscape()
                    v.isPressed = true
                }
                MotionEvent.ACTION_POINTER_DOWN, MotionEvent.ACTION_CANCEL -> {
                    v.isPressed = false
                    cancelled = true
                    wide = null
                    if (sub) change(DockMode.BUTTON) else requestLayout()
                }
                MotionEvent.ACTION_MOVE, MotionEvent.ACTION_UP -> {
                    if (e.actionMasked == MotionEvent.ACTION_UP) v.isPressed = false
                    if (cancelled || mode != originalMode || landscape != isLandscape()) return@setOnTouchListener true
                    val dx = e.rawX - x
                    val dy = e.rawY - y
                    if (hypot(dx, dy) > slop) moved = true
                    if (moved) {
                        v.isPressed = false
                        val vw = obj.width.takeIf { it > 0 } ?: obj.measuredWidth
                        val vh = obj.height.takeIf { it > 0 } ?: obj.measuredHeight
                        val p = area().fromPixel(origin.first + dx.roundToInt(), origin.second + dy.roundToInt(),
                            vw, vh, if (sub) captionPoint else anchor)
                        if (sub) captionPoint = p else anchor = p
                        position()
                        if (e.actionMasked == MotionEvent.ACTION_UP) {
                            positions.put(sub, landscape, p)
                            if (sub) {
                                captionMode = CUSTOM
                                change(DockMode.BUTTON)
                                if (!positions.preview) message(context.getString(R.string.toast_caption_position_saved))
                            }
                        }
                    } else if (e.actionMasked == MotionEvent.ACTION_UP) v.performClick()
                }
            }
            true
        }
    }

    private fun displayBounds(): Rect? = separateWindow?.currentWindowMetrics?.bounds

    private fun isLandscape(): Boolean {
        val b = displayBounds()
        return if (b != null) b.width() > b.height() else width > height
    }

    private fun area(w: Int = width, h: Int = height): DockArea {
        val bounds = displayBounds()
        val insets = separateWindow?.currentWindowMetrics?.windowInsets ?: rootWindowInsets
        val b = insets?.getInsetsIgnoringVisibility(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
        val safe = if (b == null) SafeInsets.ZERO else SafeInsets(b.left, b.top, b.right, b.bottom)
        val imeBottom = maxOf(ime, composer?.imeBottom ?: 0, insets?.getInsets(WindowInsets.Type.ime())?.bottom ?: 0)
        return DockArea(bounds?.width() ?: w, bounds?.height() ?: h, safe, imeBottom, context.dp(6))
    }

    private fun measureControls(safe: DockArea) {
        fun exact(n: Int) = MeasureSpec.makeMeasureSpec(n, MeasureSpec.EXACTLY)
        fun limit(n: Int) = MeasureSpec.makeMeasureSpec(n, MeasureSpec.AT_MOST)
        val panelW = when {
            mode != DockMode.MENU -> context.dp(48)
            full.isVisible -> maxOf(context.dp(272), menu.plan(safe.w).width)
            else -> menu.plan(safe.w).width
        }
        panel.measure(exact(minOf(safe.w, panelW)), limit(minOf(safe.h, context.dp(222))))
        if (subtitle.isVisible) subtitle.measure(limit((safe.w - context.dp(12)).coerceAtLeast(1)), limit(safe.h))
    }

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        if (separateWindow != null) {
            measureControls(area())
            setMeasuredDimension(panel.measuredWidth, panel.measuredHeight)
            return
        }
        super.onMeasure(widthMeasureSpec, heightMeasureSpec)
        measureControls(area(measuredWidth, measuredHeight))
    }

    override fun onApplyWindowInsets(insets: WindowInsets): WindowInsets {
        val applied = super.onApplyWindowInsets(insets)
        val next = insets.getInsets(WindowInsets.Type.ime()).bottom
        val bars = insets.getInsetsIgnoringVisibility(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
        if (ime != next || lastBars != bars) {
            ime = next
            lastBars = bars
            requestLayout()
        }
        return applied
    }
    private var lastBars: android.graphics.Insets? = null

    @SuppressLint("RtlHardcoded") // DockArea returns physical screen coordinates.
    override fun onAttachedToWindow() {
        super.onAttachedToWindow()
        val wm = separateWindow ?: return
        if (subtitle.parent == null) {
            val lp = WindowManager.LayoutParams(WRAP_CONTENT, WRAP_CONTENT,
                WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY, windowFlags(false),
                PixelFormat.TRANSLUCENT).apply {
                gravity = Gravity.TOP or Gravity.LEFT
                setFitInsetsTypes(0)
                layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
                alpha = passThroughAlpha()
                title = "Skyphone Captions"
            }
            runCatching { wm.addView(subtitle, lp) }
        }
        syncSeparateState()
    }

    override fun onLayout(changed: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
        super.onLayout(changed, left, top, right, bottom)
        position()
    }

    private fun position() {
        if (separateWindow != null) {
            positionSeparate()
            return
        }
        if (width <= 0 || height <= 0) return
        val landscape = width > height
        if (wide != landscape) {
            anchor = positions.get(false, landscape, DockPoint.START)
            captionPoint = when (captionMode) {
                TOP -> DockPoint.TOP
                CUSTOM -> positions.get(true, landscape, DockPoint.BOTTOM)
                else -> DockPoint.BOTTOM
            }
            wide = landscape
        }
        val safe = area()
        val box = safe.place(anchor, panel.width, panel.height)
        panel.x = box.x.toFloat()
        panel.y = box.y.toFloat()
        val sub = if (subtitle.isVisible) safe.subtitle(captionPoint, subtitle.width, subtitle.height,
            box, context.dp(8)) else null
        if (subtitle.isVisible) {
            subtitle.x = (sub?.x ?: 0).toFloat()
            subtitle.y = (sub?.y ?: -subtitle.height).toFloat()
        }
        publish(DockRules.touch(mode, box, sub))
        positionComposer(box)
    }

    private fun positionSeparate() {
        val wm = separateWindow ?: return
        if (!isAttachedToWindow) return
        val bounds = wm.currentWindowMetrics.bounds
        if (bounds.width() <= 0 || bounds.height() <= 0) return
        val landscape = bounds.width() > bounds.height()
        if (wide != landscape) {
            anchor = positions.get(false, landscape, DockPoint.START)
            captionPoint = when (captionMode) {
                TOP -> DockPoint.TOP
                CUSTOM -> positions.get(true, landscape, DockPoint.BOTTOM)
                else -> DockPoint.BOTTOM
            }
            wide = landscape
        }
        val safe = area()
        val pw = panel.width.takeIf { it > 0 } ?: panel.measuredWidth
        val ph = panel.height.takeIf { it > 0 } ?: panel.measuredHeight
        if (pw <= 0 || ph <= 0) return
        val passThrough = passThroughWindows
        if (passThrough != lastSeparatePassThrough) {
            lastSeparatePassThrough = passThrough
            onSeparateStateChanged()
        }
        val box = safe.place(anchor, pw, ph)
        lastPanelBox = box
        val panelOk = updateSeparateWindow(wm, this, box.x, box.y, touchable = !locked)
        val sub = if (subtitle.isVisible && subtitle.measuredWidth > 0 && subtitle.measuredHeight > 0) {
            safe.subtitle(captionPoint, subtitle.measuredWidth, subtitle.measuredHeight, box, context.dp(8))
        } else null
        lastSubBox = sub
        val subOk = sub == null || subtitle.parent == null ||
            updateSeparateWindow(wm, subtitle, sub.x, sub.y, touchable = editing)
        removeCallbacks(retryRegion)
        if (panelOk && subOk) {
            lastRegions = if (locked) emptyList() else listOf(box)
            regionRetries = 0
        } else {
            lastRegions = null
            if (regionRetries++ < 3 && isAttachedToWindow) postOnAnimation(retryRegion)
        }
        positionComposer(box)
    }

    private fun updateSeparateWindow(wm: WindowManager, view: View, x: Int, y: Int, touchable: Boolean): Boolean {
        val lp = view.layoutParams as? WindowManager.LayoutParams ?: return false
        val flags = windowFlags(touchable)
        val alpha = if (touchable) 1f else passThroughAlpha()
        if (lp.x == x && lp.y == y && lp.flags == flags && lp.alpha == alpha) return true
        val updated = WindowManager.LayoutParams().apply {
            copyFrom(lp)
            this.x = x
            this.y = y
            this.flags = flags
            this.alpha = alpha
        }
        return runCatching { wm.updateViewLayout(view, updated) }.isSuccess
    }

    private fun publish(boxes: List<DockBox>) {
        if (separateWindow != null) {
            positionSeparate()
            return
        }
        // AttachedSurfaceControl.setTouchableRegion requires API 33; without it a full-screen
        // window must stay FLAG_NOT_TOUCHABLE so it never swallows touches.
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) return
        if (lastRegions == boxes) return
        region.setEmpty()
        for (b in boxes) region.op(b.x, b.y, b.right, b.bottom, Region.Op.UNION)
        val surface = rootSurfaceControl
        val applied = runCatching {
            // Lock the window even while its surface is being replaced. On unlock,
            // install a bounded region *before* making the window touchable.
            if (boxes.isEmpty()) {
                val disabled = onTouchRegionReady(false)
                surface?.setTouchableRegion(region)
                disabled && surface != null
            } else if (surface != null && boxes.all {
                    OverlayGeometry.isBoundedRegion(width, height, it.x, it.y, it.right, it.bottom)
                }
            ) {
                surface.setTouchableRegion(region)
                onTouchRegionReady(true)
            } else false
        }.getOrDefault(false)
        removeCallbacks(retryRegion)
        if (applied) {
            lastRegions = boxes
            regionRetries = 0
        } else {
            // Never cache a failed unlock. A window surface can be temporarily
            // missing during its first traversal or a display reconfiguration.
            lastRegions = null
            if (regionRetries++ < 3 && isAttachedToWindow) postOnAnimation(retryRegion)
        }
    }

    // Assistant hit-testing and OS touch regions agree. During manual caption editing or typing the
    // command executor suspends physical dispatch, never excludes the rectangle between both.
    fun bounds(): Rect? {
        if (locked || !panel.isShown) return null
        val b = lastRegions?.firstOrNull() ?: return null
        val rect = Rect(b.x, b.y, b.right, b.bottom)
        val typed = lastComposerBox
        if (typing && typed != null) rect.union(typed.x, typed.y, typed.right, typed.bottom)
        return rect
    }

    /** The composer is a temporary snug window. Persistent windows never drop FLAG_NOT_FOCUSABLE. */
    @SuppressLint("RtlHardcoded")
    private fun openComposer(): Boolean {
        if (composer != null) return true
        val wm = composerWindow ?: return false
        val view = TextComposer(
            context,
            onSend = ::sendTyped,
            onCancel = { change(DockMode.BUTTON) },
            onDraft = commands.saveTextDraft,
            onInsetsChanged = { if (isAttachedToWindow) position() },
        ).apply {
            setInk(ink)
            setReady(commands.canSendText())
            setText(commands.textDraft())
            addOnLayoutChangeListener { v, _, _, _, _, _, _, _, _ ->
                if (composer === this && v.height != lastComposerBox?.h && isAttachedToWindow) position()
            }
        }
        val safe = area()
        val width = minOf(safe.w, context.dp(360)).coerceAtLeast(1)
        val lp = WindowManager.LayoutParams(width, WRAP_CONTENT,
            WindowManager.LayoutParams.TYPE_APPLICATION_OVERLAY, composerFlags(),
            PixelFormat.TRANSLUCENT).apply {
            gravity = Gravity.TOP or Gravity.LEFT
            x = safe.x
            y = safe.y + safe.h
            setFitInsetsTypes(0)
            layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
            softInputMode = WindowManager.LayoutParams.SOFT_INPUT_ADJUST_NOTHING or
                WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_VISIBLE
            alpha = 1f
            title = "Skyphone Text Command"
        }
        if (runCatching { wm.addView(view, lp) }.isFailure) {
            message(context.getString(R.string.text_command_failed))
            return false
        }
        composer = view
        view.post { if (composer === view) view.requestKeyboard() }
        return true
    }

    private fun closeComposer() {
        val view = composer ?: return
        composer = null
        lastComposerBox = null
        view.hideKeyboard()
        if (view.parent != null) runCatching { composerWindow?.removeViewImmediate(view) }
    }

    private fun sendTyped(raw: String) {
        when (commands.sendText(raw)) {
            TextCommand.Outcome.SENT -> {
                composer?.clearInput()
                change(DockMode.BUTTON)
            }
            TextCommand.Outcome.EMPTY ->
                composer?.setNotice(context.getString(R.string.text_command_empty))
            TextCommand.Outcome.TOO_LONG -> composer?.setNotice(
                resources.getQuantityString(R.plurals.text_command_too_long, TextCommand.MAX_CHARS, TextCommand.MAX_CHARS),
            )
            TextCommand.Outcome.NOT_READY -> {
                composer?.setReady(false)
                message(context.getString(R.string.text_command_not_ready))
            }
            TextCommand.Outcome.FAILED -> message(context.getString(R.string.text_command_failed))
        }
    }

    private fun positionComposer(avoid: DockBox) {
        val view = composer ?: return
        if (view.parent == null) return
        val safe = area()
        val width = minOf(safe.w, context.dp(360))
        val maxHeight = minOf(safe.h, context.dp(260))
        if (width <= 0 || maxHeight <= 0) return
        if (view.height <= 0 && view.measuredHeight <= 0) {
            view.measure(MeasureSpec.makeMeasureSpec(width, MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(maxHeight, MeasureSpec.AT_MOST))
        }
        val height = view.height.takeIf { it > 0 } ?: view.measuredHeight
        val box = safe.composer(width, height, avoid, context.dp(8)) ?: return
        lastComposerBox = box
        val lp = view.layoutParams as? WindowManager.LayoutParams ?: return
        if (lp.x == box.x && lp.y == box.y && lp.width == width) return
        val updated = WindowManager.LayoutParams().apply {
            copyFrom(lp)
            x = box.x
            y = box.y
            this.width = width
        }
        runCatching { composerWindow?.updateViewLayout(view, updated) }
    }

    override fun onDetachedFromWindow() {
        closeComposer()
        removeCallbacks(idle)
        removeCallbacks(retryRegion)
        removeCallbacks(endEcho)
        echoing = false
        regionRetries = 0
        timer.stop()
        lastRegions = null
        lastPanelBox = null
        lastSubBox = null
        lastSeparatePassThrough = -1
        val wm = separateWindow
        if (wm != null && subtitle.parent != null) {
            runCatching { wm.removeViewImmediate(subtitle) }
        }
        super.onDetachedFromWindow()
    }
}
