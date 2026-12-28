package com.skyphone.overlay.ui

import android.app.AlertDialog
import android.content.Intent
import android.net.Uri
import androidx.core.content.edit
import android.os.Build
import android.provider.Settings
import android.text.InputType
import android.view.Gravity
import android.view.View
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.inputmethod.EditorInfo
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.SeekBar
import com.skyphone.overlay.MainActivity
import com.skyphone.overlay.OverlayLog
import com.skyphone.overlay.Page
import com.skyphone.overlay.input.SkyAccessibilityService
import com.skyphone.overlay.lsposed.LsposedIntegration
import com.skyphone.overlay.marks.MarkWindow
import com.skyphone.overlay.net.AuthManager
import com.skyphone.overlay.net.SkydiveApi
import com.skyphone.overlay.service.ReplyReader
import com.skyphone.overlay.service.OverlayService
import com.skyphone.overlay.service.VoiceAudio
import java.text.NumberFormat

private fun LinearLayout.section(title: String) {
    put(context.label(title, 15, context.muted).apply { gravity = Gravity.START }, 26)
}

private fun LinearLayout.row(title: String, value: String = "", open: () -> Unit) {
    with(context) {
        put(stack(false).apply {
            action(radius = 12, click = open)
            minimumHeight = dp(60)
            setPadding(0, dp(8), 0, dp(8))
            put(label(title, 17).apply { gravity = Gravity.START }, w = 0, weight = 1f)
            if (value.isNotBlank()) put(label(value, 15, muted).apply {
                maxWidth = dp(resources.configuration.screenWidthDp.coerceAtMost(500) / 3)
            }, w = WRAP_CONTENT)
            put(icon(Glyph.NEXT).apply { alpha = .5f }, w = dp(26), h = dp(24))
        })
        put(View(this).apply { setBackgroundColor(edge) }, h = 1)
    }
}

private fun MainActivity.alphaSlider(title: String, key: String, default: Int) = stack().apply {
    val initial = prefs.getInt(key, default).coerceIn(0, MarkWindow.MAX_TRANSPARENCY)
    val percentFormat = NumberFormat.getPercentInstance()
    val value = label(percentFormat.format(initial / 100.0), 15, muted)
    put(stack(false).apply {
        put(label(title, 17).apply { gravity = Gravity.START }, w = 0, weight = 1f)
        put(value, w = WRAP_CONTENT)
    }, 16)
    put(SeekBar(context).apply {
        contentDescription = title
        stateDescription = value.text
        val step = 5
        max = MarkWindow.MAX_TRANSPARENCY / step
        progress = initial / step
        setOnSeekBarChangeListener(object : SeekBar.OnSeekBarChangeListener {
            override fun onProgressChanged(bar: SeekBar, progress: Int, fromUser: Boolean) {
                if (!fromUser) return
                val percent = progress * step
                value.text = percentFormat.format(percent / 100.0)
                bar.stateDescription = value.text
                prefs.edit { putInt(key, percent) }
                MarkWindow.current?.redraw()
            }
            override fun onStartTrackingTouch(bar: SeekBar) = Unit
            override fun onStopTrackingTouch(bar: SeekBar) = Unit
        })
    }, h = dp(48))
    put(View(context).apply { setBackgroundColor(edge) }, h = 1)
}

private fun LinearLayout.field(title: String, placeholder: String, initial: String = ""): EditText {
    section(title)
    return with(context) {
        EditText(this).apply {
            hint = placeholder
            contentDescription = title
            setText(initial)
            setTextColor(ink)
            setHintTextColor(muted)
            textSize = 16f
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
            imeOptions = EditorInfo.IME_FLAG_NO_PERSONALIZED_LEARNING or EditorInfo.IME_FLAG_NO_EXTRACT_UI
            importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
            isSaveEnabled = false
            setSingleLine()
            minimumHeight = dp(56)
            setPadding(dp(14), dp(12), dp(14), dp(12))
            background = shape(soft, 16)
        }.also { put(it, 10) }
    }
}

fun MainActivity.settingsPage(page: Page) = stack().apply {
    gravity = Gravity.TOP
    val title = when (page) {
        Page.MARKS -> "悬浮钮与字幕"
        Page.ACCOUNT -> "账号"
        Page.NETWORK -> "网络"
        Page.TOOLS -> "诊断与测试"
        Page.LOG -> "最近日志"
        else -> "设置"
    }
    put(stack(false).apply {
        put(icon(Glyph.BACK, "返回") { back() }, w = dp(48), h = dp(48))
        put(label(title, 20, bold = true).apply { isAccessibilityHeading = true }, w = 0, weight = 1f)
        put(View(context), w = dp(48), h = dp(48))
    })
    val accountLabel = when (account) {
        Account.MISSING -> "未登录"
        Account.EXPIRED -> "已过期"
        Account.READY -> "已登录"
    }
    fun toggle(title: String, key: String, hint: String? = null, default: Boolean = true, onChange: () -> Unit = {}) {
        put(android.widget.Switch(context).apply {
            text = title
            textSize = 17f
            setTextColor(ink)
            isChecked = prefs.getBoolean(key, default)
            minimumHeight = dp(60)
            setOnCheckedChangeListener { _, checked ->
                prefs.edit { putBoolean(key, checked) }
                onChange()
            }
        })
        if (hint != null) put(label(hint, 14, muted).apply {
            gravity = Gravity.START
            setPadding(0, 0, 0, dp(12))
        })
        put(View(context).apply { setBackgroundColor(edge) }, h = 1)
    }
    when (page) {
        Page.SETTINGS -> {
            section("使用偏好")
            row("账号", accountLabel) { show(Page.ACCOUNT) }
            val readout = prefs.getBoolean(ReplyReader.ENABLED, false)
            row("朗读回复", if (readout) "已开启" else "已关闭") {
                AlertDialog.Builder(this@settingsPage).setTitle("朗读回复")
                    .setMessage("没有收到云端语音时，使用手机已安装的离线中文音色朗读最终字幕。需要开启文字回复。没有合适音色时只显示字幕，不自动下载。听不清时请检查助手音量。")
                    .setNegativeButton("取消", null)
                    .setPositiveButton(if (readout) "关闭朗读" else "开启朗读") { _, _ ->
                        prefs.edit { putBoolean(ReplyReader.ENABLED, !readout) }
                        show(page)
                    }.show()
            }
            row("语音控制", if (OverlayService.status.active) "返回会话" else "开启") {
                show(Page.HOME)
                if (!OverlayService.status.active) beginVoice()
            }
            put(android.widget.Switch(context).apply {
                text = "媒体共存"
                textSize = 17f
                setTextColor(ink)
                minimumHeight = dp(60)
                isChecked = prefs.getBoolean(VoiceAudio.MEDIA_COEXIST, false)
                setOnCheckedChangeListener { _, enabled ->
                    prefs.edit { putBoolean(VoiceAudio.MEDIA_COEXIST, enabled) }
                }
            })
            put(label("播放视频或音乐时继续听取指令。检测到通话时停止共享。下次会话生效。", 14, muted)
                .apply { gravity = Gravity.START; setPadding(0, 0, 0, dp(12)) })
            put(View(context).apply { setBackgroundColor(edge) }, h = 1)
            row("Root 模式", when {
                checkingRoot -> "验证中…"
                rootMode -> "已开启"
                else -> "已关闭"
            }) { toggleRootMode() }
            if (rootMode) {
                row("LSPosed 增强", if (LsposedIntegration.service.value != null) "已连接" else "可选") {
                    showLsposedOptions()
                }
            }
            if (Build.VERSION.SDK_INT >= 34) {
                val single = prefs.getBoolean("single_app", false)
                row("共享范围", if (single) "每次询问" else "整个屏幕") {
                    prefs.edit().putBoolean("single_app", !single).apply()
                    show(page)
                }
            }
            toggle("助手静音", DockStyle.SILENT,
                "关闭助手声音，保留麦克风、字幕及其他应用声音。", default = false) {
                OverlayService.instance?.setSpeakerSilent(prefs.getBoolean(DockStyle.SILENT, false))
            }
            row("悬浮钮与字幕", if (!Settings.canDrawOverlays(context)) "待授权"
                else if (prefs.getBoolean(SessionOverlay.ENABLED, true) || prefs.getBoolean("marks_text", true) ||
                    prefs.getBoolean("marks_shapes", true)) "已开启" else "已关闭") {
                show(Page.MARKS)
            }
            row("重看新手引导") { startGuide() }
            section("系统权限")
            row("麦克风", if (hasMic()) "已允许" else "未允许") {
                open(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$packageName")))
            }
            row("无障碍服务", when {
                SkyAccessibilityService.instance != null -> "已连接"
                rootMode -> "无需开启"
                else -> "未连接"
            }) {
                open(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS))
            }
            row("通知", if (OverlayService.notificationsVisible(context)) "已开启" else "已关闭") {
                open(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, packageName))
            }
            section("高级")
            row("网络") { show(Page.NETWORK) }
            row("诊断与测试") { show(Page.TOOLS) }
        }
        Page.ACCOUNT -> {
            gravity = Gravity.TOP or Gravity.CENTER_HORIZONTAL
            put(Brand(context), 44, dp(72), dp(72))
            val inProgress = signIn.waiting || signIn.exchanging
            val creds = AuthManager.load(this@settingsPage)
            val title = when {
                inProgress -> "使用 ChatGPT 登录"
                account == Account.READY -> "已登录 ChatGPT"
                account == Account.EXPIRED -> "登录已失效"
                else -> "使用 ChatGPT 登录"
            }
            put(label(title, 25, bold = true), 22)
            if (account == Account.READY && creds != null) {
                val summary = listOf(
                    "邮箱：${creds.email?.takeIf { it.isNotBlank() } ?: "未公开"}",
                    "套餐：${displayPlan(creds.planType)}",
                    "有效期：${formatAccountExpiry(creds)}",
                ).joinToString("\n")
                put(label(summary, 16), 18)
            }
            val description = when {
                signIn.exchanging -> "正在完成登录…"
                signIn.message.isNotEmpty() -> signIn.message
                signIn.refreshing -> "正在刷新登录状态…"
                signIn.waiting && signIn.loopbackActive ->
                    "请在浏览器中完成 ChatGPT 授权，完成后会自动返回。若浏览器未跳回，可复制地址栏完整链接在下方手动粘贴。"
                signIn.waiting ->
                    "请在浏览器中完成授权，然后复制地址栏完整链接（或 code=...&state=... 参数）粘贴到下方。"
                account == Account.READY -> "凭据已使用系统密钥加密保存在本机，可直接用于实时语音会话。"
                account == Account.EXPIRED -> "登录凭据已过期或失效，请重新登录。"
                else -> "直接调用手机浏览器登录 ChatGPT，无需电脑。授权完成后即可开始实时语音会话。"
            }
            put(label(description, 16, muted), 18)
            if (inProgress) {
                if (signIn.waiting && !signIn.exchanging) {
                    put(button("重新打开授权页", true) {
                        signIn.start(this@settingsPage, selectAccount = account == Account.READY)
                        show(Page.ACCOUNT)
                    }, 24)
                    val callbackInput = field(
                        "手动粘贴回调链接（可选）",
                        "http://localhost:1455/auth/callback?code=...&state=...",
                    )
                    put(button("提交回调链接") {
                        val pasted = callbackInput.text.toString()
                        callbackInput.text.clear()
                        signIn.submitManual(pasted)
                    }, 12)
                }
                put(button("取消登录") {
                    signIn.cancel()
                    show(Page.ACCOUNT)
                }, 12)
            } else if (account == Account.READY) {
                put(button(if (OverlayService.status.active) "返回会话" else "开始语音控制", true) {
                    show(Page.HOME)
                    if (!OverlayService.status.active) beginVoice()
                }, 24)
                put(button("切换账号") {
                    signIn.start(this@settingsPage, selectAccount = true)
                    show(Page.ACCOUNT)
                }, 12)
                put(button("退出登录") { confirmLogout() }, 12)
            } else {
                put(button("使用 ChatGPT 登录", true) {
                    signIn.start(this@settingsPage)
                    show(Page.ACCOUNT)
                }, 24)
                put(button("切换账号") {
                    signIn.start(this@settingsPage, selectAccount = true)
                    show(Page.ACCOUNT)
                }, 12)
                if (account == Account.EXPIRED) {
                    put(button("退出登录") { confirmLogout() }, 12)
                }
            }
        }
        Page.NETWORK -> {
            val proxy = field("HTTP 代理（可选）", "留空使用系统网络", prefs.getString("http_proxy", "").orEmpty())
            put(label("仅用于 HTTPS 连接，不代理音视频流量。", 16, muted), 18)
            fun save(value: String) {
                prefs.edit().putString("http_proxy", value).apply()
                toast(if (value.isEmpty()) "已恢复系统网络" else "已保存，下次连接生效")
                back()
            }
            put(button("保存", true) {
                val value = proxy.text.toString().trim()
                if (SkydiveApi.validProxy(value)) save(value)
                else {
                    proxy.error = "请输入有效的 HTTP 代理地址，如 127.0.0.1:7890"
                    proxy.requestFocus()
                }
            }, 30)
            put(button("清除代理") { save("") }, 12)
        }
        Page.MARKS -> {
            val service = OverlayService.instance
            if (service?.overlayVisible == true) {
                row(if (service.overlayLocked) "解锁悬浮钮" else "锁定穿透") {
                    service.setOverlayLocked(!service.overlayLocked)
                    show(Page.MARKS)
                }
            } else if (!OverlayService.status.active && Settings.canDrawOverlays(context)) {
                row("预览悬浮钮与字幕", "无需共享") { previewDock() }
            }
            row("悬浮窗", if (Settings.canDrawOverlays(context)) "已允许" else "去开启") {
                openOverlaySettings()
            }
            section("显示内容")
            fun markToggle(title: String, key: String) = toggle(title, key) {
                if (key != SessionOverlay.ENABLED) MarkWindow.current?.clear()
                OverlayService.instance?.refreshOverlay()
                if (key == SessionOverlay.ENABLED) show(Page.MARKS)
            }
            markToggle("会话悬浮钮", SessionOverlay.ENABLED)
            markToggle("文字回复", "marks_text")
            markToggle("圈选与高亮", "marks_shapes")
            fun choice(title: String, key: String, values: IntArray, labels: Array<String>, default: Int) {
                val index = values.indexOf(prefs.getInt(key, default)).coerceAtLeast(0)
                row(title, labels[index]) {
                    AlertDialog.Builder(this@settingsPage).setTitle(title)
                        .setSingleChoiceItems(labels, index) { dialog, which ->
                            prefs.edit { putInt(key, values[which]) }
                            MarkWindow.current?.redraw()
                            dialog.dismiss()
                            show(Page.MARKS)
                        }.show()
                }
            }
            row("自定义悬浮菜单", DockStyle.menu(prefs).count + " 项") { editDockMenu() }
            if (prefs.getBoolean(SessionOverlay.ENABLED, true)) {
                section("悬浮钮")
                val ids = DockStyle.names.indices.toList().toIntArray()
                choice("颜色", DockStyle.THEME, ids, DockStyle.names, 0)
                choice("外形", DockStyle.SHAPE, intArrayOf(0, 1), arrayOf("圆形", "圆角方形"), 0)
                choice("浮钮大小", DockStyle.DIAMETER, intArrayOf(30, 36, 42),
                    arrayOf("迷你", "小巧", "醒目"), 36)
                put(alphaSlider("浮钮透明度", DockStyle.ALPHA, 15))
                choice("闲置收起", DockStyle.TIMEOUT, intArrayOf(3, 5, 10), arrayOf("3 秒", "5 秒", "10 秒"), 5)
                row("重置浮钮和字幕位置") {
                    DockStyle.reset(prefs)
                    MarkWindow.current?.redraw()
                    show(Page.MARKS)
                }
                put(label("轻点展开，拖动浮钮或收起区移位。关麦只静音本次会话的输入，关声音只静音助手。锁定穿透后，从首页或通知解锁。", 14, muted)
                    .apply { gravity = Gravity.START }, 8)
                section("字幕")
                choice("字幕位置", SessionOverlay.CAPTION_MODE,
                    intArrayOf(SessionOverlay.BOTTOM, SessionOverlay.TOP, SessionOverlay.FULL, SessionOverlay.CUSTOM),
                    arrayOf("底部两行", "顶部两行", "展开时看全文", "自定位置"), SessionOverlay.BOTTOM)
                choice("字幕配色", DockStyle.CAPTION_THEME, intArrayOf(-1) + ids, arrayOf("跟随浮钮") + DockStyle.names, -1)
                put(label("字幕默认穿透。展开后点「移字幕」，把示例拖到想要的位置，松手保存。横竖屏分别记忆。", 14, muted)
                    .apply { gravity = Gravity.START }, 8)
            }
            choice("文字大小", "marks_size", intArrayOf(14, 16, 19), arrayOf("小", "标准", "大"), 16)
            put(alphaSlider("字幕透明度", MarkWindow.REPLY_TRANSPARENCY, 0))
            choice("停留时间", "marks_seconds", intArrayOf(0, 5, 15, 30), arrayOf("自动", "5 秒", "15 秒", "30 秒"), 0)
        }
        Page.TOOLS -> {
            section("屏幕共享")
            row("保存当前画面") { confirmSnapshot() }
            row("防截屏测试") { open(Intent(context, SecureTestActivity::class.java)) }
            section(if (rootMode) "Root 输入" else "无障碍")
            val input = field("中文输入测试", "测试文字会出现在这里")
            input.inputType = InputType.TYPE_CLASS_TEXT
            if (rootMode) row("测试长按、滑动和双指缩放") { testInput(input, gestures = true) }
            row(if (rootMode) "点按并输入「你好，Skyphone」" else "输入「你好，Skyphone」") { testInput(input) }
            row("最近日志") { show(Page.LOG) }
        }
        Page.LOG -> put(label(OverlayLog.snapshot().takeLast(40).reversed().joinToString("\n\n")
            .ifBlank { "暂无记录" }, 15, muted).apply { gravity = Gravity.START }, 22)
        else -> error("Unexpected settings page")
    }
}

private fun MainActivity.confirmLogout() {
    AlertDialog.Builder(this).setTitle("退出登录？")
        .setMessage("将结束当前会话并清除本机保存的登录凭据与加密密钥。再次使用需重新登录。")
        .setNegativeButton("取消", null)
        .setPositiveButton("退出登录") { _, _ ->
            OverlayService.instance?.stopSession("logout")
            val cleared = signIn.logout()
            OverlayService.accountReplaced()
            refreshAccount()
            show(Page.ACCOUNT)
            toast(if (cleared) "已退出登录" else "退出失败，请重试")
        }.show()
}

fun android.app.Activity.confirmSnapshot() {
    if (!OverlayService.status.active) {
        android.widget.Toast.makeText(this, "请先开始共享屏幕", android.widget.Toast.LENGTH_SHORT).show()
        return
    }
    AlertDialog.Builder(this).setTitle("将画面保存到本机？")
        .setMessage("请先确认画面中没有敏感信息。")
        .setPositiveButton("保存") { _, _ -> OverlayService.instance?.saveCaptureSnapshot("manual") }
        .setNegativeButton("取消", null).show()
}
