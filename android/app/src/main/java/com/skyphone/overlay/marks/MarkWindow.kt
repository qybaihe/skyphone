package com.skyphone.overlay.marks

import android.content.Context
import android.graphics.PixelFormat
import android.hardware.display.DisplayManager
import android.hardware.input.InputManager
import android.os.Build
import android.provider.Settings
import android.view.Display
import android.view.Gravity
import android.view.WindowManager
import android.view.WindowManager.LayoutParams
import com.skyphone.overlay.capture.Geometry
import com.skyphone.overlay.ui.SessionOverlay
import org.json.JSONObject
import java.lang.ref.WeakReference
import java.util.function.Consumer

/** Annotations and optional phone session controls. Main thread only. */
internal class MarkWindow private constructor(private val app: Context, stop: (() -> Unit)?) : AutoCloseable {
    companion object {
        const val REPLY_TRANSPARENCY = BoardMetrics.REPLY_TRANSPARENCY
        const val MAX_TRANSPARENCY = BoardMetrics.MAX_TRANSPARENCY
        private var active: WeakReference<MarkWindow>? = null
        val current: MarkWindow? get() = active?.get()
        fun open(context: Context, stop: (() -> Unit)? = null): MarkWindow? {
            if (current != null || !Settings.canDrawOverlays(context)) return null
            return runCatching { MarkWindow(context.applicationContext, stop) }.getOrNull()?.also { active = WeakReference(it) }
        }
    }
    private val prefs = app.getSharedPreferences("skyphone_prefs", Context.MODE_PRIVATE)
    private val display = app.getSystemService(DisplayManager::class.java).getDisplay(Display.DEFAULT_DISPLAY)
    private val ctx = app.createDisplayContext(display).createWindowContext(LayoutParams.TYPE_APPLICATION_OVERLAY, null)
    private val wm = ctx.getSystemService(WindowManager::class.java)
    val controls = stop?.let { SessionOverlay(ctx, it, ::activateControls) }
    val annotationsEnabled get() = prefs.getBoolean("marks_text", true) || prefs.getBoolean("marks_shapes", true)
    private val board = Board(ctx)
    // Before Android 13 we cannot restrict the touch region of a full-screen window.
    // Keep annotations non-touchable and give just the controls a snug, separate window.
    private val combined = controls != null && Build.VERSION.SDK_INT >= 33
    private val root = if (combined) requireNotNull(controls) else board
    private val stream = MarkStream()
    private lateinit var params: LayoutParams
    private var controlsActivated = false

    init {
        if (controls != null) {
            if (combined) controls.addView(board, 0)
            board.captions = Consumer(controls::setCaption)
            redraw()
        }
        params = LayoutParams(-1, -1, LayoutParams.TYPE_APPLICATION_OVERLAY,
            LayoutParams.FLAG_NOT_FOCUSABLE or LayoutParams.FLAG_NOT_TOUCHABLE or
            LayoutParams.FLAG_LAYOUT_IN_SCREEN or LayoutParams.FLAG_HARDWARE_ACCELERATED,
            PixelFormat.TRANSLUCENT).apply {
            setFitInsetsTypes(0)
            layoutInDisplayCutoutMode = LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
            gravity = Gravity.TOP or Gravity.START
            // Android 12+ blocks touches passing through FLAG_NOT_TOUCHABLE overlays whose window
            // alpha exceeds maximumObscuringOpacityForTouch. Pure annotation windows stay pass-through
            // and keep that cap; the session window starts transparent + NOT_TOUCHABLE, then becomes
            // fully opaque once its touchable region is restricted to the control panel.
            val maxOpacity = if (Build.VERSION.SDK_INT >= 31) {
                ctx.getSystemService(InputManager::class.java).maximumObscuringOpacityForTouch
            } else 1f
            alpha = BoardMetrics.windowAlpha(combined, false, maxOpacity)
            title = if (combined) "Skyphone" else "Skyphone Marks"
        }
        wm.addView(root, params)
        if (controls != null && !combined) {
            val panel = LayoutParams(LayoutParams.WRAP_CONTENT, LayoutParams.WRAP_CONTENT,
                LayoutParams.TYPE_APPLICATION_OVERLAY, params.flags and LayoutParams.FLAG_NOT_TOUCHABLE.inv(),
                PixelFormat.TRANSLUCENT).apply {
                // OverlayGeometry already resolves RTL and returns physical screen coordinates.
                gravity = Gravity.TOP or Gravity.LEFT
                setFitInsetsTypes(0)
                layoutInDisplayCutoutMode = LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
                title = "Skyphone"
            }
            try {
                wm.addView(controls, panel)
            } catch (e: RuntimeException) {
                wm.removeViewImmediate(root)
                throw e
            }
        }
    }

    private fun activateControls() {
        if (!combined || controlsActivated || !root.isAttachedToWindow) return
        params.flags = params.flags and LayoutParams.FLAG_NOT_TOUCHABLE.inv()
        params.alpha = BoardMetrics.windowAlpha(true, true, 1f)
        runCatching { wm.updateViewLayout(root, params) }.onSuccess { controlsActivated = true }
    }
    val attached get() = root.isAttachedToWindow
    fun redraw() {
        val alpha = BoardMetrics.labelAlpha(1f, prefs.getInt(REPLY_TRANSPARENCY, 0))
        controls?.setCaptionStyle(prefs.getInt("marks_size", 16), alpha)
        board.invalidate()
    }
    fun size() = "${board.width} ${board.height}"
    fun accept(msg: JSONObject): Boolean {
        if (current !== this || !attached) return false
        val kind = msg.optJSONObject("cmd")?.optString("type").orEmpty()
        if (kind.isNotBlank() && !MarkProtocol.supports(kind)) return false
        if (kind.isNotBlank() && !kind.endsWith(".clear")) {
            val setting = if (kind == "computer.label") "marks_text" else "marks_shapes"
            if (!prefs.getBoolean(setting, true)) return true
        }
        return runCatching { board.accept(msg); true }.getOrDefault(false)
    }
    private fun local(packet: JSONObject): Boolean {
        val geo = Geometry.current(app)
        return accept(packet.put("w", geo.videoW).put("h", geo.videoH))
    }
    fun preview(item: JSONObject) { stream.preview(item)?.let { local(it) } }
    fun ready(id: String, command: JSONObject) = stream.ready(id, command)?.let(::local) == true
    fun clear() {
        stream.reset()
        board.clearMarks()
    }
    override fun close() {
        if (current !== this) return
        active = null
        clear()
        if (!combined && controls != null && controls.parent != null) {
            runCatching { wm.removeViewImmediate(controls) }
        }
        if (root.parent != null) runCatching { wm.removeViewImmediate(root) }
    }
}
