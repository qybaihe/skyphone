package com.skyphone.overlay.ui

import android.app.Dialog
import android.os.SystemClock
import android.view.Gravity
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.WindowInsets
import android.widget.FrameLayout
import androidx.core.view.WindowCompat
import com.skyphone.overlay.MainActivity
import com.skyphone.overlay.marks.MarkWindow
import com.skyphone.overlay.service.OverlayService

/** The real overlay on a disposable test page. No session, connection, microphone or playback. */
@android.annotation.SuppressLint("SetTextI18n")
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
    val count = label("下层收到 0 次点击", 21, bold = true)
    val info = label("", 15, muted)
    fun update() {
        info.text = listOf(if (locked) "已穿透" else "悬浮钮可点", if (micOff) "模拟关麦" else "模拟开麦",
            if (quiet) "助手无声" else "助手可出声").joinToString(" · ")
    }
    val pad = FrameLayout(this).apply {
        setBackgroundColor(soft)
        isClickable = true
        setOnClickListener { count.text = "下层收到 " + (++hits) + " 次点击" }
        setOnApplyWindowInsetsListener { v, insets ->
            val bars = insets.getInsets(WindowInsets.Type.systemBars() or WindowInsets.Type.displayCutout())
            v.setPadding(dp(16) + bars.left, bars.top + dp(14), dp(16) + bars.right, bars.bottom + dp(14))
            insets
        }
    }
    pad.addView(stack().apply {
        put(stack(false).apply {
            put(icon(Glyph.BACK, "放弃位置并退出") { dialog.dismiss() }, w = dp(48), h = dp(48))
            put(label("悬浮预览", 19, bold = true).apply { gravity = Gravity.START }, w = 0, weight = 1f)
            put(label("保存位置", 15, bold = true).apply {
                action(ink) { window?.controls?.savePreview(); dialog.dismiss() }
                setTextColor(paper)
                setPadding(dp(16), 0, dp(16), 0)
            }, w = dp(98))
        })
        put(label("仅预览，不共享、不录音、不播放", 14, muted), 10)
    }, FrameLayout.LayoutParams(MATCH_PARENT, -2, Gravity.TOP))
    pad.addView(stack().apply {
        put(count)
        put(info, 10)
        put(label("试着点击字幕后方，或锁定后点浮钮后方。", 14, muted), 12)
        put(button("解锁悬浮钮") {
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
        toast("请允许显示悬浮窗后再试")
        return
    }
    controls.beginPreview()
    controls.setCaption("两行字幕，不挡住下方按钮\n点浮钮可试用自定义菜单")
    controls.setSpeakerSilent(quiet)
    controls.startTimer(SystemClock.elapsedRealtime())
    update()
}
