package com.skyphone.overlay.ui

import android.app.Dialog
import android.os.SystemClock
import android.view.Gravity
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.WindowInsets
import android.widget.FrameLayout
import androidx.core.view.WindowCompat
import com.skyphone.overlay.MainActivity
import com.skyphone.overlay.R
import com.skyphone.overlay.marks.MarkWindow
import com.skyphone.overlay.service.OverlayService

/** The real overlay on a disposable test page. No session, connection, microphone or playback. */
internal fun MainActivity.previewDock() {
    if (dockDialog != null || OverlayService.status.active || MarkWindow.current != null) return
    val dialog = Dialog(this, if (dark) android.R.style.Theme_Material_NoActionBar
        else android.R.style.Theme_Material_Light_NoActionBar)
    dockDialog = dialog
    var quiet = prefs.getBoolean(DockStyle.SILENT, false)
    var micOff = false
    var locked = false
    var window: MarkWindow? = null
    var hits = 0
    val count = label(resources.getQuantityString(R.plurals.dock_preview_taps, 0, 0), 21, bold = true)
    val info = label("", 15, muted)
    fun update() {
        info.text = listOf(
            getString(if (locked) R.string.dock_preview_locked else R.string.dock_preview_unlocked),
            getString(if (micOff) R.string.dock_preview_mic_off else R.string.dock_preview_mic_on),
            getString(if (quiet) R.string.state_assistant_silent else R.string.dock_preview_audible),
        ).joinToString(getString(R.string.status_separator))
    }
    val pad = FrameLayout(this).apply {
        setBackgroundColor(soft)
        isClickable = true
        setOnClickListener {
            hits += 1
            count.text = resources.getQuantityString(R.plurals.dock_preview_taps, hits, hits)
        }
        setOnApplyWindowInsetsListener { v, insets ->
            val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
            v.setPadding(dp(16) + bars.left, bars.top + dp(14), dp(16) + bars.right, bars.bottom + dp(14))
            insets
        }
    }
    pad.addView(stack().apply {
        put(stack(false).apply {
            put(icon(Glyph.BACK, getString(R.string.dock_preview_discard)) { dialog.dismiss() }, w = dp(48), h = dp(48))
            put(label(getString(R.string.dock_preview_title), 19, bold = true).apply { gravity = Gravity.START }, w = 0, weight = 1f)
            put(label(getString(R.string.dock_preview_save), 15, bold = true).apply {
                action(ink) { window?.controls?.savePreview(); dialog.dismiss() }
                setTextColor(paper)
                setPadding(dp(16), 0, dp(16), 0)
            }, w = dp(98))
        })
        put(label(getString(R.string.dock_preview_subtitle), 14, muted), 10)
    }, FrameLayout.LayoutParams(MATCH_PARENT, -2, Gravity.TOP))
    pad.addView(stack().apply {
        put(count)
        put(info, 10)
        put(label(getString(R.string.dock_preview_hint), 14, muted), 12)
        put(button(getString(R.string.action_unlock_dock)) {
            locked = false
            window?.controls?.setLocked(false)
            update()
        }, 22, dp(184))
    }, FrameLayout.LayoutParams(MATCH_PARENT, -2, Gravity.CENTER))
    dialog.setContentView(pad)
    dialog.window?.let { WindowCompat.setDecorFitsSystemWindows(it, false) }
    dialog.window?.setLayout(MATCH_PARENT, MATCH_PARENT)
    dialog.setOnDismissListener {
        window?.close()
        window = null
        dockDialog = null
        if (!isFinishing && !isDestroyed && !isChangingConfigurations) show(com.skyphone.overlay.Page.MARKS)
    }
    dialog.show()
    window = MarkWindow.open(this, DockCommands(
        stop = { dialog.dismiss() },
        microphone = {
            micOff = it
            window?.controls?.setMic(DockMic(it))
            update()
        },
        speaker = {
            quiet = it
            window?.controls?.setSpeakerSilent(it)
            update()
        },
        lock = {
            locked = true
            window?.controls?.setLocked(true, explain = false)
            update()
        },
    ))
    val controls = window?.controls
    if (controls == null) {
        dialog.dismiss()
        toast(getString(R.string.toast_overlay_required_preview))
        return
    }
    controls.beginPreview()
    controls.setCaption(getString(R.string.dock_preview_caption))
    controls.setSpeakerSilent(quiet)
    controls.startTimer(SystemClock.elapsedRealtime())
    update()
}
