package com.skyphone.overlay.marks

import android.annotation.SuppressLint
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
import com.skyphone.overlay.OverlayLog
import com.skyphone.overlay.capture.Geometry
import com.skyphone.overlay.ui.DockCommands
import com.skyphone.overlay.ui.SessionOverlay
import org.json.JSONObject
import java.lang.ref.WeakReference
import java.util.function.Consumer

/** One window for annotations and optional phone session controls. Main thread only. */
internal class MarkWindow private constructor(
    private val app: Context, commands: DockCommands?,
) : AutoCloseable {
    companion object {
        const val REPLY_TRANSPARENCY = BoardMetrics.REPLY_TRANSPARENCY
        const val MAX_TRANSPARENCY = BoardMetrics.MAX_TRANSPARENCY
        private var active: WeakReference<MarkWindow>? = null
        val current: MarkWindow? get() = active?.get()
        fun open(context: Context, commands: DockCommands? = null): MarkWindow? {
            if (current != null || !Settings.canDrawOverlays(context)) return null
            return runCatching { MarkWindow(context.applicationContext, commands) }
                .getOrNull()?.also { active = WeakReference(it) }
        }
    }
    private val prefs = app.getSharedPreferences("skyphone_prefs", Context.MODE_PRIVATE)
    private val display = app.getSystemService(DisplayManager::class.java).getDisplay(Display.DEFAULT_DISPLAY)
    private val ctx = app.createDisplayContext(display).createWindowContext(LayoutParams.TYPE_APPLICATION_OVERLAY, null)
    private val wm = ctx.getSystemService(WindowManager::class.java)
    val controls = commands?.let { SessionOverlay(ctx, it, ::activateControls, ::clear) }
    val annotationsEnabled get() = prefs.getBoolean("marks_text", true) || prefs.getBoolean("marks_shapes", true)
    private val board = Board(ctx)
    private val root = controls ?: board
    private val stream = MarkStream()
    private lateinit var params: LayoutParams
    private var controlsActivated: Boolean? = null
    // Guards stay dormant at minSdk 33 but keep the overlay safe if minSdk drops to Android 11/12.
    @SuppressLint("ObsoleteSdkInt")
    private val touchRegionSupported = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
    private val maxObscuringOpacity: Float
        @SuppressLint("ObsoleteSdkInt")
        get() = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            ctx.getSystemService(InputManager::class.java).maximumObscuringOpacityForTouch
        } else {
            // Android 11 has no touch-occlusion opacity rule.
            1f
        }

    init {
        if (controls != null) {
            controls.addView(board, 0)
            board.captions = Consumer(controls::setCaption)
            redraw()
        } else {
            board.contentPresence = Consumer(::onMarksPresenceChanged)
        }
        params = LayoutParams(-1, -1, LayoutParams.TYPE_APPLICATION_OVERLAY,
            OverlayWindowPolicy.windowFlags(false),
            PixelFormat.TRANSLUCENT).apply {
            setFitInsetsTypes(0)
            layoutInDisplayCutoutMode = LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_ALWAYS
            gravity = Gravity.TOP or Gravity.START
            // Controls start hidden and untouchable until SessionOverlay sets the panel region;
            // an empty annotation-only board stays fully transparent so it uses no opacity budget.
            alpha = OverlayWindowPolicy.windowAlpha(controls != null, false, false, maxObscuringOpacity)
            title = if (controls == null) "Skyphone Marks" else "Skyphone"
        }
        wm.addView(root, params)
    }

    private fun activateControls(interactive: Boolean): Boolean {
        if (controls == null || !root.isAttachedToWindow) return false
        if (controlsActivated == interactive) return true
        // The board outside the small movable regions is still a pass-through
        // surface. Use the board's opacity budget in both locked and unlocked mode.
        val alpha = OverlayWindowPolicy.windowAlpha(false, true, true, maxObscuringOpacity)
        val allowed = if (interactive) {
            OverlayWindowPolicy.canActivateControls(true, touchRegionSupported, true, alpha)
        } else {
            alpha > 0f
        }
        if (!allowed) {
            // Never enable an invisible touch target or a full-screen window without a touch region.
            OverlayLog.w("Session controls stay pass-through (interactive=$interactive touchRegion=$touchRegionSupported alpha=$alpha)")
            return false
        }
        // Empty surface region AND a non-touchable window while locked. Alpha remains
        // below Android's limit; style opacity only changes the individual child views.
        return applyLayout(touchable = interactive, alpha = alpha).also { if (it) controlsActivated = interactive }
    }

    private fun onMarksPresenceChanged(present: Boolean) {
        if (controls != null || current !== this || !root.isAttachedToWindow) return
        val alpha = OverlayWindowPolicy.windowAlpha(false, false, present, maxObscuringOpacity)
        if (params.alpha != alpha) applyLayout(touchable = false, alpha = alpha)
    }

    private fun applyLayout(touchable: Boolean, alpha: Float): Boolean {
        val updated = LayoutParams().apply {
            copyFrom(params)
            flags = OverlayWindowPolicy.windowFlags(touchable)
            this.alpha = alpha
        }
        return runCatching { wm.updateViewLayout(root, updated) }
            .onSuccess { params = updated }
            .isSuccess
    }
    val attached get() = root.isAttachedToWindow
    fun redraw() {
        val alpha = BoardMetrics.labelAlpha(1f, prefs.getInt(REPLY_TRANSPARENCY, 0))
        controls?.setCaptionStyle(prefs.getInt("marks_size", 16), alpha,
            prefs.getInt(SessionOverlay.CAPTION_MODE, SessionOverlay.BOTTOM))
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

    /** Only the standalone session subscribes. Drafts and desktop annotations never enter this path. */
    interface FinalMarkObserver {
        fun rendered(id: String, command: JSONObject)
        fun cancel()
    }
    var observer: FinalMarkObserver? = null
        set(value) {
            field = value
            board.onCleared = value?.let { Runnable(it::cancel) }
        }

    fun ready(id: String, command: JSONObject): Boolean {
        if (stream.ready(id, command)?.let(::local) != true) return false
        observer?.rendered(id, command)
        return true
    }

    fun clear() {
        stream.reset()
        board.clearMarks()
    }
    override fun close() {
        if (current !== this) return
        active = null
        clear()
        if (root.parent != null) runCatching { wm.removeViewImmediate(root) }
    }
}
