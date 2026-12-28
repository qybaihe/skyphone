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
import com.skyphone.overlay.R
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
    val title = getString(when (page) {
        Page.MARKS -> R.string.settings_title_marks
        Page.ACCOUNT -> R.string.settings_title_account
        Page.NETWORK -> R.string.settings_title_network
        Page.TOOLS -> R.string.settings_title_tools
        Page.LOG -> R.string.settings_title_log
        else -> R.string.settings_title
    })
    put(stack(false).apply {
        put(icon(Glyph.BACK, getString(R.string.action_back)) { back() }, w = dp(48), h = dp(48))
        put(label(title, 20, bold = true).apply { isAccessibilityHeading = true }, w = 0, weight = 1f)
        put(View(context), w = dp(48), h = dp(48))
    })
    val accountLabel = getString(when (account) {
        Account.MISSING -> R.string.account_state_missing
        Account.EXPIRED -> R.string.account_state_expired
        Account.READY -> R.string.account_state_ready
    })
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
            section(getString(R.string.settings_section_preferences))
            row(getString(R.string.settings_title_account), accountLabel) { show(Page.ACCOUNT) }
            val readout = prefs.getBoolean(ReplyReader.ENABLED, false)
            row(getString(R.string.settings_read_replies),
                getString(if (readout) R.string.state_on else R.string.state_off)) {
                AlertDialog.Builder(this@settingsPage).setTitle(R.string.settings_read_replies)
                    .setMessage(R.string.settings_read_replies_message)
                    .setNegativeButton(R.string.action_cancel, null)
                    .setPositiveButton(if (readout) R.string.settings_read_replies_disable
                        else R.string.settings_read_replies_enable) { _, _ ->
                        prefs.edit { putBoolean(ReplyReader.ENABLED, !readout) }
                        show(page)
                    }.show()
            }
            row(getString(R.string.settings_voice_control),
                getString(if (OverlayService.status.active) R.string.settings_return_to_session
                    else R.string.settings_start)) {
                show(Page.HOME)
                if (!OverlayService.status.active) beginVoice()
            }
            put(android.widget.Switch(context).apply {
                text = getString(R.string.settings_media_coexist)
                textSize = 17f
                setTextColor(ink)
                minimumHeight = dp(60)
                isChecked = prefs.getBoolean(VoiceAudio.MEDIA_COEXIST, false)
                setOnCheckedChangeListener { _, enabled ->
                    prefs.edit { putBoolean(VoiceAudio.MEDIA_COEXIST, enabled) }
                }
            })
            put(label(getString(R.string.settings_media_coexist_hint), 14, muted)
                .apply { gravity = Gravity.START; setPadding(0, 0, 0, dp(12)) })
            put(View(context).apply { setBackgroundColor(edge) }, h = 1)
            row(getString(R.string.settings_root_mode), getString(when {
                checkingRoot -> R.string.settings_root_checking
                rootMode -> R.string.state_on
                else -> R.string.state_off
            })) { toggleRootMode() }
            if (rootMode) {
                row(getString(R.string.settings_lsposed),
                    getString(if (LsposedIntegration.service.value != null) R.string.state_connected
                        else R.string.settings_lsposed_optional)) {
                    showLsposedOptions()
                }
            }
            if (Build.VERSION.SDK_INT >= 34) {
                val single = prefs.getBoolean("single_app", false)
                row(getString(R.string.settings_share_scope),
                    getString(if (single) R.string.settings_share_scope_ask else R.string.settings_share_scope_full)) {
                    prefs.edit().putBoolean("single_app", !single).apply()
                    show(page)
                }
            }
            toggle(getString(R.string.settings_assistant_silent), DockStyle.SILENT,
                getString(R.string.settings_assistant_silent_hint), default = false) {
                OverlayService.instance?.setSpeakerSilent(prefs.getBoolean(DockStyle.SILENT, false))
            }
            row(getString(R.string.settings_title_marks), getString(when {
                !Settings.canDrawOverlays(context) -> R.string.settings_marks_pending
                prefs.getBoolean(SessionOverlay.ENABLED, true) || prefs.getBoolean("marks_text", true) ||
                    prefs.getBoolean("marks_shapes", true) -> R.string.state_on
                else -> R.string.state_off
            })) {
                show(Page.MARKS)
            }
            row(getString(R.string.settings_replay_guide)) { startGuide() }
            section(getString(R.string.settings_section_permissions))
            row(getString(R.string.settings_mic),
                getString(if (hasMic()) R.string.state_allowed else R.string.state_not_allowed)) {
                open(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$packageName")))
            }
            row(getString(R.string.settings_accessibility), getString(when {
                SkyAccessibilityService.instance != null -> R.string.state_connected
                rootMode -> R.string.settings_accessibility_not_needed
                else -> R.string.state_disconnected
            })) {
                open(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS))
            }
            row(getString(R.string.settings_notifications),
                getString(if (OverlayService.notificationsVisible(context)) R.string.state_on else R.string.state_off)) {
                open(Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, packageName))
            }
            section(getString(R.string.settings_section_advanced))
            row(getString(R.string.settings_title_network)) { show(Page.NETWORK) }
            row(getString(R.string.settings_title_tools)) { show(Page.TOOLS) }
        }
        Page.ACCOUNT -> {
            gravity = Gravity.TOP or Gravity.CENTER_HORIZONTAL
            put(Brand(context), 44, dp(72), dp(72))
            val inProgress = signIn.waiting || signIn.exchanging
            val creds = AuthManager.load(this@settingsPage)
            val title = getString(when {
                inProgress -> R.string.action_sign_in_chatgpt
                account == Account.READY -> R.string.account_signed_in_title
                account == Account.EXPIRED -> R.string.step_expired_title
                else -> R.string.action_sign_in_chatgpt
            })
            put(label(title, 25, bold = true), 22)
            if (account == Account.READY && creds != null) {
                val email = creds.email?.takeIf { it.isNotBlank() } ?: getString(R.string.account_email_hidden)
                val summary = listOf(
                    getString(R.string.account_email, email),
                    getString(R.string.account_plan, displayPlan(this@settingsPage, creds.planType)),
                    getString(R.string.account_expiry, formatAccountExpiry(this@settingsPage, creds)),
                ).joinToString("\n")
                put(label(summary, 16), 18)
            }
            val description = when {
                signIn.exchanging -> getString(R.string.account_exchanging)
                signIn.message.isNotEmpty() -> signIn.message
                signIn.refreshing -> getString(R.string.home_refreshing_signin)
                signIn.waiting && signIn.loopbackActive -> getString(R.string.account_waiting_loopback)
                signIn.waiting -> getString(R.string.account_waiting_manual)
                account == Account.READY -> getString(R.string.account_ready_description)
                account == Account.EXPIRED -> getString(R.string.account_expired_description)
                else -> getString(R.string.account_signin_description)
            }
            put(label(description, 16, muted), 18)
            if (inProgress) {
                if (signIn.waiting && !signIn.exchanging) {
                    put(button(getString(R.string.account_reopen_auth), true) {
                        signIn.start(this@settingsPage, selectAccount = account == Account.READY)
                        show(Page.ACCOUNT)
                    }, 24)
                    val callbackInput = field(
                        getString(R.string.account_manual_field),
                        "http://localhost:1455/auth/callback?code=...&state=...",
                    )
                    put(button(getString(R.string.account_submit_callback)) {
                        val pasted = callbackInput.text.toString()
                        callbackInput.text.clear()
                        signIn.submitManual(pasted)
                    }, 12)
                }
                put(button(getString(R.string.account_cancel_signin)) {
                    signIn.cancel()
                    show(Page.ACCOUNT)
                }, 12)
            } else if (account == Account.READY) {
                put(button(getString(if (OverlayService.status.active) R.string.settings_return_to_session
                    else R.string.account_start_voice), true) {
                    show(Page.HOME)
                    if (!OverlayService.status.active) beginVoice()
                }, 24)
                put(button(getString(R.string.account_switch)) {
                    signIn.start(this@settingsPage, selectAccount = true)
                    show(Page.ACCOUNT)
                }, 12)
                put(button(getString(R.string.account_sign_out)) { confirmLogout() }, 12)
            } else {
                put(button(getString(R.string.action_sign_in_chatgpt), true) {
                    signIn.start(this@settingsPage)
                    show(Page.ACCOUNT)
                }, 24)
                put(button(getString(R.string.account_switch)) {
                    signIn.start(this@settingsPage, selectAccount = true)
                    show(Page.ACCOUNT)
                }, 12)
                if (account == Account.EXPIRED) {
                    put(button(getString(R.string.account_sign_out)) { confirmLogout() }, 12)
                }
            }
        }
        Page.NETWORK -> {
            val proxy = field(getString(R.string.network_proxy_field), getString(R.string.network_proxy_hint),
                prefs.getString("http_proxy", "").orEmpty())
            put(label(getString(R.string.network_proxy_description), 16, muted), 18)
            fun save(value: String) {
                prefs.edit().putString("http_proxy", value).apply()
                toast(getString(if (value.isEmpty()) R.string.toast_network_restored else R.string.toast_network_saved))
                back()
            }
            put(button(getString(R.string.action_save), true) {
                val value = proxy.text.toString().trim()
                if (SkydiveApi.validProxy(value)) save(value)
                else {
                    proxy.error = getString(R.string.network_proxy_invalid)
                    proxy.requestFocus()
                }
            }, 30)
            put(button(getString(R.string.network_proxy_clear)) { save("") }, 12)
        }
        Page.MARKS -> {
            val service = OverlayService.instance
            if (service?.overlayVisible == true) {
                row(getString(if (service.overlayLocked) R.string.action_unlock_dock else R.string.action_lock_dock)) {
                    service.setOverlayLocked(!service.overlayLocked)
                    show(Page.MARKS)
                }
            } else if (!OverlayService.status.active && Settings.canDrawOverlays(context)) {
                row(getString(R.string.marks_preview), getString(R.string.marks_preview_badge)) { previewDock() }
            }
            row(getString(R.string.marks_overlay_permission),
                getString(if (Settings.canDrawOverlays(context)) R.string.state_allowed
                    else R.string.marks_overlay_enable)) {
                openOverlaySettings()
            }
            section(getString(R.string.marks_section_content))
            fun markToggle(title: String, key: String) = toggle(title, key) {
                if (key != SessionOverlay.ENABLED) MarkWindow.current?.clear()
                OverlayService.instance?.refreshOverlay()
                if (key == SessionOverlay.ENABLED) show(Page.MARKS)
            }
            markToggle(getString(R.string.marks_toggle_dock), SessionOverlay.ENABLED)
            markToggle(getString(R.string.marks_toggle_text), "marks_text")
            markToggle(getString(R.string.marks_toggle_shapes), "marks_shapes")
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
            fun seconds(values: IntArray) = values.map {
                resources.getQuantityString(R.plurals.duration_seconds, it, it)
            }.toTypedArray()
            row(getString(R.string.marks_customize_menu),
                getString(R.string.dock_menu_count, DockStyle.menu(prefs).count)) { editDockMenu() }
            if (prefs.getBoolean(SessionOverlay.ENABLED, true)) {
                section(getString(R.string.marks_section_dock))
                val ids = DockStyle.themeNameRes.indices.toList().toIntArray()
                val themeNames = DockStyle.names(this@settingsPage)
                choice(getString(R.string.marks_color), DockStyle.THEME, ids, themeNames, 0)
                choice(getString(R.string.marks_shape), DockStyle.SHAPE, intArrayOf(0, 1),
                    arrayOf(getString(R.string.marks_shape_circle), getString(R.string.marks_shape_square)), 0)
                choice(getString(R.string.marks_size), DockStyle.DIAMETER, intArrayOf(30, 36, 42),
                    arrayOf(getString(R.string.marks_size_mini), getString(R.string.marks_size_small),
                        getString(R.string.marks_size_large)), 36)
                put(alphaSlider(getString(R.string.marks_alpha), DockStyle.ALPHA, 15))
                choice(getString(R.string.marks_idle_collapse), DockStyle.TIMEOUT, intArrayOf(3, 5, 10),
                    seconds(intArrayOf(3, 5, 10)), 5)
                row(getString(R.string.marks_reset_positions)) {
                    DockStyle.reset(prefs)
                    MarkWindow.current?.redraw()
                    show(Page.MARKS)
                }
                put(label(getString(R.string.marks_dock_hint), 14, muted).apply { gravity = Gravity.START }, 8)
                section(getString(R.string.marks_section_captions))
                choice(getString(R.string.marks_caption_position), SessionOverlay.CAPTION_MODE,
                    intArrayOf(SessionOverlay.BOTTOM, SessionOverlay.TOP, SessionOverlay.FULL, SessionOverlay.CUSTOM),
                    arrayOf(getString(R.string.marks_caption_bottom), getString(R.string.marks_caption_top),
                        getString(R.string.marks_caption_full), getString(R.string.marks_caption_custom)),
                    SessionOverlay.BOTTOM)
                choice(getString(R.string.marks_caption_color), DockStyle.CAPTION_THEME, intArrayOf(-1) + ids,
                    arrayOf(getString(R.string.marks_caption_follow_dock)) + themeNames, -1)
                put(label(getString(R.string.marks_caption_hint), 14, muted).apply { gravity = Gravity.START }, 8)
            }
            choice(getString(R.string.marks_text_size), "marks_size", intArrayOf(14, 16, 19),
                arrayOf(getString(R.string.marks_text_small), getString(R.string.marks_text_standard),
                    getString(R.string.marks_text_large)), 16)
            put(alphaSlider(getString(R.string.marks_caption_alpha), MarkWindow.REPLY_TRANSPARENCY, 0))
            choice(getString(R.string.marks_dwell_time), "marks_seconds", intArrayOf(0, 5, 15, 30),
                arrayOf(getString(R.string.marks_dwell_auto)) + seconds(intArrayOf(5, 15, 30)), 0)
        }
        Page.TOOLS -> {
            section(getString(R.string.tools_section_capture))
            row(getString(R.string.tools_save_frame)) { confirmSnapshot() }
            row(getString(R.string.tools_secure_test)) { open(Intent(context, SecureTestActivity::class.java)) }
            section(getString(if (rootMode) R.string.tools_section_root else R.string.tools_section_accessibility))
            val sample = getString(R.string.diagnostic_sample_text)
            val input = field(getString(R.string.tools_text_test_field), getString(R.string.tools_text_test_hint))
            input.inputType = InputType.TYPE_CLASS_TEXT
            if (rootMode) row(getString(R.string.tools_test_gestures)) { testInput(input, gestures = true) }
            row(getString(if (rootMode) R.string.tools_test_tap_type else R.string.tools_test_type, sample)) {
                testInput(input)
            }
            row(getString(R.string.settings_title_log)) { show(Page.LOG) }
        }
        Page.LOG -> put(label(OverlayLog.snapshot().takeLast(40).reversed().joinToString("\n\n")
            .ifBlank { getString(R.string.log_empty) }, 15, muted).apply { gravity = Gravity.START }, 22)
        else -> error("Unexpected settings page")
    }
}

private fun MainActivity.confirmLogout() {
    AlertDialog.Builder(this).setTitle(R.string.account_sign_out_title)
        .setMessage(R.string.account_sign_out_message)
        .setNegativeButton(R.string.action_cancel, null)
        .setPositiveButton(R.string.account_sign_out) { _, _ ->
            OverlayService.instance?.stopSession("logout")
            val cleared = signIn.logout()
            OverlayService.accountReplaced()
            refreshAccount()
            show(Page.ACCOUNT)
            toast(getString(if (cleared) R.string.toast_signed_out else R.string.toast_sign_out_failed))
        }.show()
}

fun android.app.Activity.confirmSnapshot() {
    if (!OverlayService.status.active) {
        android.widget.Toast.makeText(this, R.string.toast_start_sharing_first, android.widget.Toast.LENGTH_SHORT).show()
        return
    }
    AlertDialog.Builder(this).setTitle(R.string.snapshot_title)
        .setMessage(R.string.snapshot_message)
        .setPositiveButton(R.string.action_save) { _, _ -> OverlayService.instance?.saveCaptureSnapshot("manual") }
        .setNegativeButton(R.string.action_cancel, null).show()
}
