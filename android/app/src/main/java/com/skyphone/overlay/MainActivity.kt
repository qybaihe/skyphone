package com.skyphone.overlay

import android.Manifest
import android.app.Activity
import android.app.AlertDialog
import android.content.Intent
import android.content.pm.PackageManager
import android.media.projection.MediaProjectionConfig
import android.media.projection.MediaProjectionManager
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.os.SystemClock
import android.provider.Settings
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.view.*
import android.view.ViewGroup.LayoutParams.*
import android.view.inputmethod.EditorInfo
import android.widget.*
import androidx.core.content.edit
import androidx.core.net.toUri
import androidx.core.view.isVisible
import com.skyphone.overlay.input.ROOT_MODE
import com.skyphone.overlay.input.RootInputConnection
import com.skyphone.overlay.input.RootInputException
import com.skyphone.overlay.input.SkyAccessibilityService
import com.skyphone.overlay.lsposed.LsposedIntegration
import com.skyphone.overlay.net.AuthManager
import com.skyphone.overlay.net.FastestAccess
import com.skyphone.overlay.net.RefreshOutcome
import com.skyphone.overlay.net.SignIn
import com.skyphone.overlay.service.OverlayService
import com.skyphone.overlay.service.TextCommand
import com.skyphone.overlay.ui.*
import com.skyphone.overlay.webrtc.SkydiveRtcClient
import kotlinx.coroutines.*

enum class Page { HOME, GUIDE, SETTINGS, ACCOUNT, NETWORK, TOOLS, LOG, MARKS }

class MainActivity : Activity() {
    companion object {
        private const val MIC = 204
        private const val CAPTURE = 201
        private const val NOTIFY = 203
    }

    val prefs by lazy { getSharedPreferences("skyphone_prefs", MODE_PRIVATE) }
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val fastest = FastestPrompt(this, scope)
    private var receipt: String? = null
    private lateinit var frame: FrameLayout
    private var page = Page.HOME
    internal var dockDialog: android.app.Dialog? = null
    private var textDialog: AlertDialog? = null
    private var refreshTextDialog: (() -> Unit)? = null
    private var replay = false
    private var accountFromHome = false
    val signIn by lazy { SignIn.get(this) }
    var account = Account.MISSING
        private set
    private var cancelled = false
    private var capturing = false
    private var waiting: Step? = null
    private var accessDeadline = 0L
    private var opened = SystemClock.elapsedRealtime()
    private var permissionTime = 0L
    private var promptAt = 0L
    private var launchPending = false
    private var grant: Intent? = null
    private var resumingVoice = false
    private var rendered: Step? = null
    private fun dockState() = OverlayService.instance?.let { Triple(it.overlayVisible, it.overlayLocked, it.speakerSilent) }
    private var renderedDock: Triple<Boolean, Boolean, Boolean>? = null
    private var resumed = false
    private val dockPrefs = android.content.SharedPreferences.OnSharedPreferenceChangeListener { _, key ->
        // The floating controls can change these while Settings is still open.
        if (resumed && (key == DockStyle.SILENT && page == Page.SETTINGS ||
                key == SessionOverlay.CAPTION_MODE && page == Page.MARKS)) {
            val current = page
            frame.post { if (resumed && page == current && dockDialog == null) show(current) }
        }
    }
    private val status get() = OverlayService.status
    val rootMode get() = prefs.getBoolean(ROOT_MODE, false)
    var checkingRoot = false
        private set
    private val inputReady get() = rootMode || SkyAccessibilityService.instance != null
    fun hasMic() = checkSelfPermission(Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
    private fun step() = OverlayService.changes.value.let {
        nextStep(it.status, account, hasMic(), inputReady, it.muted, cancelled, it.voicePaused)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        AuthManager.migrateNetwork(this)
        window.setDecorFitsSystemWindows(false)
        window.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        frame = FrameLayout(this).apply {
            setBackgroundColor(paper)
            setOnApplyWindowInsetsListener { view, insets ->
                val bars = insets.getInsets(WindowInsets.Type.systemBars() or
                    WindowInsets.Type.displayCutout() or WindowInsets.Type.ime())
                view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
                insets
            }
        }
        setContentView(frame)
        page = if (prefs.getBoolean("voice_guided", false)) Page.HOME else Page.GUIDE
        savedInstanceState?.let {
            page = Page.valueOf(it.getString("page")!!)
            cancelled = it.getBoolean("cancelled")
            replay = it.getBoolean("replay")
            accountFromHome = it.getBoolean("accountFromHome")
        }
        if (Build.VERSION.SDK_INT >= 33) {
            onBackInvokedDispatcher.registerOnBackInvokedCallback(0) { back() }
        }
        refreshAccount()
        show(page)
        if (savedInstanceState == null) handle(intent)
        // Let a local mute tap update its labels in place before checking for a redraw.
        scope.launch(Dispatchers.Main) {
            OverlayService.changes.collect {
                if (!it.status.active) textDialog?.dismiss() else refreshTextDialog?.invoke()
                if (resumed && page == Page.HOME && rendered != step()) show(Page.HOME)
                if (resumed && page == Page.SETTINGS && !it.status.active) show(Page.SETTINGS)
            }
        }
        scope.launch {
            LsposedIntegration.service.collect {
                if (resumed && rootMode && page == Page.SETTINGS) show(Page.SETTINGS)
            }
        }
    }

    override fun onSaveInstanceState(out: Bundle) {
        super.onSaveInstanceState(out)
        out.putString("page", page.name)
        out.putBoolean("replay", replay)
        out.putBoolean("accountFromHome", accountFromHome)
        out.putBoolean("cancelled", cancelled)
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        fastest.cancel()
        opened = SystemClock.elapsedRealtime()
        handle(intent)
    }

    private fun handle(intent: Intent) {
        launchPending = false
        if (SignIn.isAuthReturn(intent)) {
            intent.data = null
            resumingVoice = false
            waiting = null
            capturing = false
            grant = null
            signIn.expirePending()
            refreshAccount()
            show(if (!signIn.waiting && !signIn.exchanging && account == Account.READY) Page.HOME else Page.ACCOUNT)
            return
        }
        if (status.active || intent.action == Intent.ACTION_VIEW) {
            resumingVoice = false
            waiting = null
            capturing = false
            grant = null
            show(Page.HOME)
        } else if (intent.action == Intent.ACTION_MAIN && intent.hasCategory(Intent.CATEGORY_LAUNCHER) &&
            intent.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0 &&
            !capturing && waiting == null && prefs.getBoolean("voice_guided", false)) {
            permissionTime = 0
            show(Page.HOME)
            launchPending = step() == Step.READY
        }
    }

    fun refreshAccount() {
        account = resolveAccount(AuthManager.load(this), OverlayService.accountRejected)
    }

    private fun maybeRefreshAccount() {
        val creds = AuthManager.load(this) ?: return
        if (account != Account.READY || !creds.isExpired() || creds.refreshToken.isNullOrBlank() || signIn.refreshing) return
        signIn.ensureFreshSession { outcome ->
            if (outcome is RefreshOutcome.ReauthRequired) {
                OverlayService.markAccountRejected()
                signIn.cancel(outcome.text.resolve(this))
            }
            refreshAccount()
            if (resumed && page in setOf(Page.HOME, Page.ACCOUNT, Page.SETTINGS)) show(page)
        }
    }

    private val refresh = object : Runnable {
        override fun run() {
            if (!resumed) return
            if (page == Page.HOME) {
                if (accessDeadline > 0) {
                    if (SystemClock.elapsedRealtime() >= accessDeadline) accessDeadline = 0
                    else if (inputReady) {
                        accessDeadline = 0
                        proceed(step())
                        return
                    }
                }
                val current = step()
                if (current != rendered || renderedDock != dockState()) show(Page.HOME)
            }
            frame.removeCallbacks(this)
            if (page == Page.HOME) frame.postDelayed(this, 500)
        }
    }

    override fun onResume() {
        super.onResume()
        resumed = true
        prefs.registerOnSharedPreferenceChangeListener(dockPrefs)
        if (status.active) OverlayService.instance?.refreshOverlay()
        signIn.onResult = { success ->
            if (success) {
                if (status.active) OverlayService.instance?.stopSession("account_login")
                OverlayService.accountReplaced()
                refreshAccount()
                toast(getString(R.string.toast_signed_in))
                show(Page.HOME)
            } else {
                refreshAccount()
                show(Page.ACCOUNT)
            }
        }
        signIn.onStateChanged = {
            if (resumed) {
                refreshAccount()
                if (page == Page.ACCOUNT || (page == Page.HOME && !signIn.refreshing)) show(page)
            }
        }
        signIn.expirePending()
        refreshAccount()
        if (page == Page.HOME && (signIn.waiting || signIn.exchanging)) show(Page.ACCOUNT)
        else if (page == Page.SETTINGS || page == Page.MARKS || page == Page.ACCOUNT ||
            (page == Page.HOME && status.active)) show(page)
        maybeRefreshAccount()
        frame.removeCallbacks(refresh)
        refresh.run()
    }

    override fun onPostResume() {
        super.onPostResume()
        if (page != Page.HOME || status.active) {
            launchPending = false
            resumingVoice = false
            grant = null
            return
        }
        // Some overlay settings screens return without delivering an activity result.
        if (waiting == Step.READY && resumingVoice) {
            endPrompt()
            if (!Settings.canDrawOverlays(this)) toast(getString(R.string.toast_overlay_not_enabled))
        }
        if (waiting == Step.ACCESS || waiting == Step.MIC) {
            resumingVoice = if (waiting == Step.MIC) hasMic() else inputReady
            if (waiting == Step.ACCESS && !resumingVoice) accessDeadline = SystemClock.elapsedRealtime() + 2000
            endPrompt()
        }
        grant?.let { data ->
            grant = null
            val handoffReceipt = receipt
            receipt = null
            if (!hasMic() || !inputReady) return
            runCatching {
                startForegroundService(Intent(this, OverlayService::class.java).apply {
                    action = OverlayService.ACTION_START_SESSION
                    putExtra(OverlayService.EXTRA_RESULT_CODE, RESULT_OK)
                    putExtra(OverlayService.EXTRA_RESULT_DATA, data)
                    putExtra("opened", opened)
                    putExtra("permissions", permissionTime)
                    putExtra(FastestAccess.RECEIPT, handoffReceipt)
                })
            }.onFailure { toast(getString(R.string.toast_cannot_start_session)) }
            return
        }
        if (resumingVoice || launchPending) {
            if (launchPending) fastest.beforeAutomaticStart()
            resumingVoice = false
            launchPending = false
            proceed(step())
        }
    }

    override fun onPause() {
        prefs.unregisterOnSharedPreferenceChangeListener(dockPrefs)
        dockDialog?.dismiss()
        textDialog?.dismiss()
        signIn.onResult = null
        signIn.onStateChanged = null
        if (fastest.checking) {
            fastest.cancel()
            if (page == Page.HOME) show(Page.HOME)
        }
        accessDeadline = 0
        resumed = false
        frame.removeCallbacks(refresh)
        super.onPause()
    }

    override fun onDestroy() {
        fastest.cancel()
        scope.cancel()
        super.onDestroy()
    }

    @Deprecated("Used by Android 11 and 12")
    override fun onBackPressed() = back()

    fun back() {
        when (page) {
            Page.GUIDE -> finishGuide()
            Page.HOME -> {
                cancelled = false
                waiting = null
                moveTaskToBack(true)
            }
            Page.SETTINGS -> show(Page.HOME)
            Page.LOG -> show(Page.TOOLS)
            Page.ACCOUNT -> {
                if (signIn.waiting || signIn.exchanging) signIn.cancel()
                show(if (accountFromHome) Page.HOME else Page.SETTINGS)
            }
            else -> show(Page.SETTINGS)
        }
    }

    fun startGuide() {
        replay = true
        show(Page.GUIDE)
    }

    private fun finishGuide() {
        prefs.edit().putBoolean("voice_guided", true).apply()
        show(if (replay) Page.SETTINGS else Page.HOME)
    }

    fun show(target: Page) {
        val keepY = if (target == page && target in setOf(Page.MARKS, Page.SETTINGS, Page.TOOLS)) {
            (frame.getChildAt(0) as? ScrollView)?.scrollY ?: 0
        } else 0
        if (target != Page.HOME) fastest.cancel()
        if (target == Page.ACCOUNT) accountFromHome = page == Page.HOME || page == Page.ACCOUNT && accountFromHome
        if (target != page) window.insetsController?.hide(WindowInsets.Type.ime())
        page = target
        frame.removeCallbacks(refresh)
        if (resumed && page == Page.HOME) frame.postDelayed(refresh, 500)
        if (page in setOf(Page.NETWORK, Page.LOG, Page.ACCOUNT)) {
            window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        } else window.clearFlags(WindowManager.LayoutParams.FLAG_SECURE)
        val content = when (target) {
            Page.HOME -> home()
            Page.GUIDE -> guide({
                replay = false
                finishGuide()
                beginVoice()
            }, ::finishGuide)
            else -> settingsPage(target)
        }
        val margin = if (resources.configuration.screenWidthDp < 360) 16 else 24
        content.setPadding(dp(margin), dp(10), dp(margin), dp(28))
        val scroller = ScrollView(this).apply {
            isFillViewport = true
            isVerticalScrollBarEnabled = false
            addView(content)
        }
        frame.removeAllViews()
        frame.addView(scroller, FrameLayout.LayoutParams(MATCH_PARENT, MATCH_PARENT, Gravity.CENTER).apply {
            val limit = if (wide && page == Page.HOME) 780 else 520
            if (resources.configuration.screenWidthDp > limit) width = dp(limit)
        })
        if (keepY > 0) scroller.post { scroller.scrollTo(0, keepY) }
        else {
            scroller.alpha = .55f
            scroller.animate().alpha(1f).setDuration(160).start()
        }
    }

    private val wide get() = resources.configuration.screenWidthDp >= 560 &&
        resources.configuration.screenHeightDp < 520

    private fun home() = stack().apply {
        val current = step()
        rendered = current
        renderedDock = dockState()
        val fast = fastest.selected
        put(stack(false).apply {
            put(label(getString(R.string.app_name), 22, bold = true).apply { gravity = Gravity.START }, w = 0, weight = 1f)
            put(icon(Glyph.SETTINGS, getString(R.string.settings_title), soft) { show(Page.SETTINGS) }, w = dp(48), h = dp(48))
        })
        val heading = label(getString(current.titleRes), if (wide) 24 else 30, bold = true).apply {
            accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
            isAccessibilityHeading = true
        }
        val sessionControls = status.active
        val identity = stack().apply {
            val size = if (wide) 74 else 112
            put(Brand(context), w = dp(size), h = dp(size))
            put(heading, if (wide) 14 else 28)
            val detail = when {
                current == Step.CONNECTING -> getString(R.string.home_detail_connecting)
                status.active && OverlayService.instance?.overlayLocked == true ->
                    getString(R.string.home_detail_sharing_locked)
                status.active && OverlayService.instance?.overlayVisible == true ->
                    getString(R.string.home_detail_sharing_overlay)
                status.active && !OverlayService.notificationsVisible(context) ->
                    getString(R.string.home_detail_notifications_off)
                status.active -> getString(R.string.home_detail_sharing)
                current == Step.MIC -> getString(R.string.home_detail_mic)
                current == Step.READY -> getString(R.string.home_detail_ready)
                current == Step.RETRY -> OverlayService.failure
                else -> ""
            }
            if (detail.isNotEmpty()) put(label(detail, 16, muted), 12)
        }
        val controls = stack().apply {
            val vertical = !wide && resources.configuration.fontScale > 1.55f
            put(stack(vertical).apply {
                background = shape(soft, 28)
                setPadding(dp(4), dp(4), dp(4), dp(4))
                for (option in listOf("Default", "Fastest")) {
                    val selected = (option == "Fastest") == fast
                    val item = label(option, 16, if (selected) ink else muted, selected).apply {
                        isSelected = selected
                        action(if (selected) paper else android.graphics.Color.TRANSPARENT) {
                            if (!selected) fastest.select(!fast)
                        }
                        if (selected) elevation = dp(1).toFloat()
                    }
                    if (vertical) put(item) else put(item, w = 0, weight = 1f)
                }
            }, w = if (wide) MATCH_PARENT else minOf(dp(260), dp(resources.configuration.screenWidthDp - 48)))
            val hint = listOfNotNull(if (fast) getString(R.string.fastest_notice) else null,
                if (status.active) getString(R.string.home_speed_next_session) else null)
                .joinToString(getString(R.string.status_separator))
            put(label(hint, 15, muted).apply { minimumHeight = dp(28) }, 6)
            if (sessionControls && OverlayService.instance?.overlayLocked == true) {
                put(button(getString(R.string.action_unlock_dock)) { OverlayService.instance?.setOverlayLocked(false) }, 8)
            }
            if (sessionControls && current != Step.CONNECTING) {
                // Keep Stop attached so a tap immediately after Mute cannot be lost during layout.
                fun muteLabel(step: Step) = getString(when (step) {
                    Step.VOICE_PAUSED -> R.string.action_resume_voice
                    Step.MUTED -> R.string.action_unmute_mic
                    else -> R.string.action_mute_mic
                })
                lateinit var muteButton: TextView
                muteButton = button(muteLabel(current)) {
                    if (status.active) {
                        if (rendered == Step.VOICE_PAUSED) OverlayService.instance?.resumeVoice()
                        else OverlayService.instance?.setMicrophoneMuted(rendered != Step.MUTED)
                        val next = step()
                        heading.text = getString(next.titleRes)
                        muteButton.text = muteLabel(next)
                        rendered = next
                    }
                }
                val silent = OverlayService.instance?.speakerSilent == true
                val soundButton = button(getString(
                    if (silent) R.string.action_sound_on else R.string.action_sound_off,
                )) {
                    OverlayService.instance?.setSpeakerSilent(!silent)
                }
                if (vertical) {
                    put(muteButton, 8)
                    put(soundButton, 8)
                } else put(stack(false).apply {
                    put(muteButton, w = 0, weight = 1f)
                    put(View(context), w = dp(8), h = 1)
                    put(soundButton, w = 0, weight = 1f)
                }, 8)
            }
            if (sessionControls) {
                put(button(getString(R.string.text_command_open)) { showTextCommand() }, 8)
            }
            val checking = fastest.checking && !status.active
            val refreshing = signIn.refreshing && !status.active
            val action = when {
                checkingRoot -> getString(R.string.home_checking_root)
                checking -> getString(R.string.home_checking_fastest)
                refreshing -> getString(R.string.home_refreshing_signin)
                capturing -> getString(R.string.home_waiting_consent)
                else -> getString(current.actionRes)
            }
            put(button(action, true) {
                if (sessionControls) {
                    if (status.active) OverlayService.instance?.stopSession("user_stop")
                } else if (current == step() && !capturing) beginVoice()
            }.apply { isEnabled = !capturing && !checking && !refreshing && !checkingRoot }, 16)
        }
        if (wide) {
            put(stack(false).apply {
                put(identity, w = 0, weight = 1f)
                put(View(context), w = dp(20), h = 1)
                put(controls, w = 0, weight = 1f)
            }, 12, weight = 1f)
        } else {
            put(View(context), h = dp(24), weight = 1f)
            put(identity)
            put(View(context), h = dp(36), weight = 1.15f)
            put(controls)
        }
    }

    fun toggleRootMode() {
        if (status.active || capturing) return toast(getString(R.string.toast_stop_before_switch))
        if (checkingRoot) return
        if (rootMode) {
            prefs.edit().putBoolean(ROOT_MODE, false).apply()
            show(page)
            return
        }
        val fromHome = page == Page.HOME
        AlertDialog.Builder(this)
            .setTitle(R.string.root_enable_title)
            .setMessage(R.string.root_enable_message)
            .setNegativeButton(R.string.action_cancel, null)
            .setPositiveButton(R.string.root_enable_confirm) { _, _ ->
                checkingRoot = true
                show(page)
                scope.launch {
                    try {
                        RootInputConnection.open(packageCodePath).close()
                        prefs.edit().putBoolean(ROOT_MODE, true).apply()
                        toast(getString(R.string.toast_root_enabled))
                    } catch (e: RootInputException) {
                        toast(getString(e.messageRes))
                    } finally {
                        checkingRoot = false
                        if (isActive && page in setOf(Page.HOME, Page.SETTINGS)) show(page)
                    }
                    if (rootMode && fromHome && resumed && page == Page.HOME && !status.active) beginVoice()
                }
            }.show()
    }

    private var inputTest: Job? = null

    fun testInput(input: EditText, gestures: Boolean = false) {
        if (inputTest?.isActive == true) return
        inputTest = scope.launch { checkInput(input, gestures) }
    }

    fun beginVoice() {
        if (checkingRoot) return
        accessDeadline = 0
        opened = SystemClock.elapsedRealtime()
        permissionTime = 0
        val creds = AuthManager.load(this)
        if (account == Account.READY && creds != null && creds.isExpired()) {
            if (creds.refreshToken.isNullOrBlank()) {
                OverlayService.markAccountRejected()
                refreshAccount()
            } else if (!signIn.refreshing) {
                show(Page.HOME)
                signIn.ensureFreshSession { outcome ->
                    when (outcome) {
                        is RefreshOutcome.Fresh, is RefreshOutcome.Refreshed -> {
                            refreshAccount()
                            if (resumed && page == Page.HOME) proceed(step())
                        }
                        is RefreshOutcome.ReauthRequired -> {
                            OverlayService.markAccountRejected()
                            signIn.cancel(outcome.text.resolve(this))
                            refreshAccount()
                            if (resumed) show(Page.ACCOUNT)
                        }
                        is RefreshOutcome.TransientFailure -> {
                            if (resumed) {
                                show(Page.HOME)
                                toast(outcome.text.resolve(this))
                            }
                        }
                    }
                }
                return
            } else return
        }
        proceed(step())
    }

    private fun prompt(step: Step) {
        waiting = step
        promptAt = SystemClock.elapsedRealtime()
    }

    private fun endPrompt() {
        permissionTime += SystemClock.elapsedRealtime() - promptAt
        waiting = null
    }

    private fun proceed(current: Step) {
        when (current) {
            Step.ACCOUNT, Step.EXPIRED -> {
                if (!signIn.waiting && !signIn.exchanging) signIn.start(this)
                show(Page.ACCOUNT)
            }
            Step.MIC -> {
                if (prefs.getBoolean("mic_asked", false) &&
                    !shouldShowRequestPermissionRationale(Manifest.permission.RECORD_AUDIO)) {
                    toast(getString(R.string.toast_allow_mic_permission))
                    prompt(Step.MIC)
                    open(Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:$packageName")))
                } else {
                    prefs.edit().putBoolean("mic_asked", true).apply()
                    prompt(current)
                    requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), MIC)
                }
            }
            Step.ACCESS -> AlertDialog.Builder(this)
                .setTitle(current.titleRes)
                .setMessage(R.string.access_dialog_message)
                .setNeutralButton(R.string.access_dialog_root) { _, _ -> toggleRootMode() }
                .setPositiveButton(R.string.access_dialog_open_settings) { _, _ ->
                    prompt(current)
                    open(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS))
                }.setNegativeButton(R.string.action_later, null).show()
            Step.CONNECTING, Step.LIVE, Step.RUNNING, Step.MUTED, Step.VOICE_PAUSED ->
                OverlayService.instance?.stopSession("user_stop")
            Step.READY, Step.CANCELLED, Step.RETRY -> {
                if (Build.VERSION.SDK_INT >= 33 && !prefs.getBoolean("asked_notify", false) &&
                    checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
                    prefs.edit().putBoolean("asked_notify", true).apply()
                    prompt(Step.READY)
                    requestPermissions(arrayOf(Manifest.permission.POST_NOTIFICATIONS), NOTIFY)
                } else if (!prefs.getBoolean("asked_overlay", false) && !Settings.canDrawOverlays(this)) {
                    askOverlayPermission()
                } else capture()
            }
        }
    }

    override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<out String>, grantResults: IntArray) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if ((requestCode != MIC && requestCode != NOTIFY) || waiting == null) return
        endPrompt()
        if (requestCode == MIC && !hasMic()) toast(getString(R.string.toast_mic_not_granted))
        else resumingVoice = true
    }

    fun open(intent: Intent) {
        runCatching { startActivity(intent) }.onFailure { toast(getString(R.string.toast_cannot_open_settings)) }
    }

    fun toast(text: String) = Toast.makeText(this, text, Toast.LENGTH_SHORT).show()

    /** Home entry for the same in-session typed command as the floating dock. */
    private fun showTextCommand() {
        if (textDialog != null) return
        val service = OverlayService.instance?.takeIf { status.active } ?: return
        val input = EditText(this).apply {
            hint = getString(R.string.text_command_hint)
            contentDescription = getString(R.string.text_command_field_desc)
            setTextColor(ink)
            setHintTextColor(muted)
            textSize = 16f
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or
                InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
            imeOptions = EditorInfo.IME_ACTION_SEND or EditorInfo.IME_FLAG_NO_EXTRACT_UI
            importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
            isSaveEnabled = false
            setSingleLine(false)
            minLines = 2
            maxLines = 5
            gravity = Gravity.TOP or Gravity.START
            minimumHeight = dp(56)
            setPadding(dp(14), dp(12), dp(14), dp(12))
            background = shape(soft, 16)
            setText(OverlayService.textDraft.value)
            setSelection(text.length)
        }
        val note = label("", 14, muted).apply {
            gravity = Gravity.START
            accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
        }
        val body = stack().apply {
            setPadding(dp(20), dp(8), dp(20), 0)
            put(input)
            put(note, 8)
        }
        val dialog = AlertDialog.Builder(this)
            .setTitle(R.string.text_command_title)
            .setView(ScrollView(this).apply { addView(body) })
            .setNegativeButton(R.string.action_cancel, null)
            .setPositiveButton(R.string.text_command_send, null)
            .create()
        val watcher = object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) = Unit
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) = Unit
            override fun afterTextChanged(s: Editable?) {
                service.setTextDraft(s?.toString().orEmpty())
                refreshTextDialog?.invoke()
            }
        }
        fun refresh() {
            val ready = service.canSendText()
            val draft = TextCommand.check(input.text?.toString())
            dialog.getButton(AlertDialog.BUTTON_POSITIVE)?.isEnabled = ready && draft == TextCommand.Draft.OK
            val message = when {
                !ready -> getString(R.string.text_command_not_ready)
                draft == TextCommand.Draft.TOO_LONG -> resources.getQuantityString(
                    R.plurals.text_command_too_long, TextCommand.MAX_CHARS, TextCommand.MAX_CHARS,
                )
                else -> ""
            }
            note.text = message
            note.isVisible = message.isNotEmpty()
        }
        fun submit() {
            when (service.sendTextCommand(input.text?.toString().orEmpty())) {
                TextCommand.Outcome.SENT -> dialog.dismiss()
                TextCommand.Outcome.EMPTY -> toast(getString(R.string.text_command_empty))
                TextCommand.Outcome.TOO_LONG -> toast(
                    resources.getQuantityString(R.plurals.text_command_too_long, TextCommand.MAX_CHARS, TextCommand.MAX_CHARS),
                )
                TextCommand.Outcome.NOT_READY -> {
                    refresh()
                    toast(getString(R.string.text_command_not_ready))
                }
                TextCommand.Outcome.FAILED -> toast(getString(R.string.text_command_failed))
            }
        }
        refreshTextDialog = ::refresh
        val sync = scope.launch {
            OverlayService.textDraft.collect { value ->
                if (input.text?.toString() != value) {
                    input.setText(value)
                    input.setSelection(value.length)
                }
            }
        }
        dialog.setOnShowListener {
            dialog.getButton(AlertDialog.BUTTON_POSITIVE).setOnClickListener { submit() }
            input.setOnEditorActionListener { _, actionId, _ ->
                if (actionId == EditorInfo.IME_ACTION_SEND) {
                    if (dialog.getButton(AlertDialog.BUTTON_POSITIVE).isEnabled) submit()
                    true
                } else {
                    false
                }
            }
            input.addTextChangedListener(watcher)
            refresh()
            input.requestFocus()
        }
        dialog.setOnDismissListener {
            sync.cancel()
            input.removeTextChangedListener(watcher)
            refreshTextDialog = null
            textDialog = null
        }
        dialog.window?.setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_VISIBLE or
            WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE)
        textDialog = dialog
        dialog.show()
    }

    private fun askOverlayPermission() {
        prompt(Step.READY)
        AlertDialog.Builder(this)
            .setTitle(R.string.overlay_dialog_title)
            .setMessage(R.string.overlay_dialog_message)
            .setPositiveButton(R.string.action_open_settings) { _, _ ->
                prefs.edit { putBoolean("asked_overlay", true) }
                if (openOverlaySettings()) resumingVoice = true
                else {
                    endPrompt()
                    capture()
                }
            }
            .setNegativeButton(R.string.overlay_dialog_skip) { _, _ ->
                prefs.edit { putBoolean("asked_overlay", true) }
                endPrompt()
                capture()
            }
            .setOnCancelListener { endPrompt() }
            .show()
    }

    fun openOverlaySettings(): Boolean = runCatching {
        startActivity(Intent(Settings.ACTION_MANAGE_OVERLAY_PERMISSION, "package:$packageName".toUri()))
    }.onFailure { toast(getString(R.string.toast_overlay_permission_needed)) }.isSuccess

    private fun capture() {
        if (capturing || status.active) return
        if (fastest.selected) fastest.request { requestProjection(it) } else requestProjection(null)
    }

    @Suppress("DEPRECATION")
    private fun requestProjection(authorization: String?) {
        if (!resumed || page != Page.HOME || capturing || status.active) return
        receipt = authorization
        capturing = true
        scope.launch(Dispatchers.Default) {
            runCatching { SkydiveRtcClient.initialize(applicationContext) }
        }
        prompt(Step.CANCELLED)
        show(Page.HOME)
        val manager = getSystemService(MediaProjectionManager::class.java)
        runCatching {
            val request = if (Build.VERSION.SDK_INT >= 34 && !prefs.getBoolean("single_app", false)) {
                manager.createScreenCaptureIntent(MediaProjectionConfig.createConfigForDefaultDisplay())
            } else manager.createScreenCaptureIntent()
            startActivityForResult(request, CAPTURE)
        }.onFailure {
            capturing = false
            endPrompt()
            cancelled = true
            show(Page.HOME)
        }
    }

    @Deprecated("Activity result API")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == CAPTURE && capturing) {
            endPrompt()
            capturing = false
            cancelled = resultCode != RESULT_OK || data == null
            if (!cancelled) grant = data
            show(Page.HOME)
        }
    }
}
