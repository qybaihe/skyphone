package com.skyphone.overlay.service

import android.app.Activity
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.SharedPreferences
import android.content.pm.ServiceInfo
import android.graphics.Color
import android.hardware.display.DisplayManager
import android.media.projection.MediaProjection
import android.media.projection.MediaProjectionManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.provider.Settings
import android.view.Display
import android.widget.Toast
import androidx.core.content.edit
import com.skyphone.overlay.marks.MarkWindow
import com.skyphone.overlay.MainActivity
import com.skyphone.overlay.OverlayLog
import com.skyphone.overlay.capture.Geometry
import com.skyphone.overlay.capture.ProjectionCapturer
import com.skyphone.overlay.input.CommandExecutor
import com.skyphone.overlay.input.ROOT_MODE
import com.skyphone.overlay.input.RootInputBackend
import com.skyphone.overlay.input.RootInputConnection
import com.skyphone.overlay.input.RootInputException
import com.skyphone.overlay.input.SkyAccessibilityService
import com.skyphone.overlay.net.AuthManager
import com.skyphone.overlay.net.Credentials
import com.skyphone.overlay.net.FastestAccess
import com.skyphone.overlay.net.RefreshOutcome
import com.skyphone.overlay.net.SignIn
import com.skyphone.overlay.net.SkydiveApi
import com.skyphone.overlay.net.SkydiveHttpException
import com.skyphone.overlay.ui.DockCommands
import com.skyphone.overlay.ui.DockMic
import com.skyphone.overlay.ui.DockStyle
import com.skyphone.overlay.ui.SessionOverlay
import com.skyphone.overlay.ui.SessionStatus
import com.skyphone.overlay.ui.active
import com.skyphone.overlay.R
import com.skyphone.overlay.webrtc.RemoteCommandUpdate
import com.skyphone.overlay.webrtc.RtcEvent
import com.skyphone.overlay.webrtc.SkydiveRtcClient
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import java.io.File

internal data class SessionState(
    val status: SessionStatus,
    val muted: Boolean = false,
    val voicePaused: Boolean = false,
)

class OverlayService : Service() {

    companion object {
        const val ACTION_START_SESSION = "com.skyphone.overlay.START_SESSION"
        private const val STOP = "voice.stop"
        private const val MUTE = "voice.mute"
        private const val RESUME_VOICE = "voice.resume"
        private const val UNMUTE = "voice.unmute"
        private const val UNLOCK = "controls.unlock"
        private const val SILENCE = "assistant.silent"
        private const val SOUND = "assistant.sound"

        const val EXTRA_RESULT_CODE = "result_code"
        const val EXTRA_RESULT_DATA = "result_data"
        private const val CHANNEL_ID = "skyphone_voice"

        fun notificationsVisible(context: Context): Boolean {
            val nm = context.getSystemService(NotificationManager::class.java)
            return nm.areNotificationsEnabled() &&
                nm.getNotificationChannel(CHANNEL_ID)?.importance != NotificationManager.IMPORTANCE_NONE
        }

        var failure = ""
            private set

        var lastStopReason = ""
            private set

        private const val NOTIF_ID = 1001

        @Volatile
        var instance: OverlayService? = null
            private set

        private val session = MutableStateFlow(SessionState(SessionStatus.DISCONNECTED))
        internal val changes = session.asStateFlow()
        val status get() = session.value.status

        /** Shared between the floating composer and Home so switching surfaces keeps the draft. */
        internal val textDraft = MutableStateFlow("")

        fun accountReplaced() {
            accountRejected = false
        }

        fun markAccountRejected() {
            accountRejected = true
        }

        var accountRejected = false
            private set
    }

    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private val handler = Handler(Looper.getMainLooper())
    private var audio: VoiceAudio? = null
    private var reader: ReplyReader? = null
    private val replyPrefs by lazy { getSharedPreferences("skyphone_prefs", MODE_PRIVATE) }
    private val readoutChanges = SharedPreferences.OnSharedPreferenceChangeListener { _, key ->
        if (key == null || key == ReplyReader.ENABLED || key == ReplyReader.OUTPUT_SILENT || key == "marks_text") {
            refreshReadout()
        }
    }
    private var sampled = false
    private var created = false
    private var opened = 0L
    private val overlay get() = marks?.controls
    val overlayVisible get() = overlay?.isAttachedToWindow == true
    val overlayLocked get() = overlay?.locked == true
    var speakerSilent = false
        private set
    private var permissions = 0L
    private var recovery = ReconnectPolicy()
    private var watchdog: Job? = null
    private var muted = false
    private val voicePaused get() = audio?.paused == true
    private var mediaProjection: MediaProjection? = null
    private var capturer: ProjectionCapturer? = null
    private var rtcClient: SkydiveRtcClient? = null
    private var marks: MarkWindow? = null
    private var negotiatedMarks = false
    private var executor: CommandExecutor? = null
    private var rootInput: RootInputConnection? = null
    private var startupJob: Job? = null
    private var sessionJob: Job? = null
    private var wakeLock: PowerManager.WakeLock? = null
    private var displayListener: DisplayManager.DisplayListener? = null
    private var currentRotation: Int = -1

    private sealed interface CommandWork {
        data class Execute(
            val updates: List<RemoteCommandUpdate>,
            val receivedAtMs: Long,
            val generation: Long,
        ) : CommandWork
        data class Reject(val updates: List<RemoteCommandUpdate>, val code: String) : CommandWork
    }

    private val healthGuard = SessionHealthGuard()
    private var commandJob: Job? = null
    private var scrollGeneration = 0L
    private val commandChannel = Channel<CommandWork>(Channel.UNLIMITED)
    private var resetStatus: Runnable? = null

    override fun onCreate() {
        super.onCreate()
        AuthManager.migrateNetwork(this)
        speakerSilent = getSharedPreferences("skyphone_prefs", MODE_PRIVATE).getBoolean(DockStyle.SILENT, false)
        instance = this
        createNotificationChannel()
        replyPrefs.registerOnSharedPreferenceChangeListener(readoutChanges)
        scope.launch {
            for (work in commandChannel) {
                val job = launch {
                    when (work) {
                        is CommandWork.Execute -> {
                            if (work.generation != scrollGeneration &&
                                work.updates.any { it.command.optString("type") == "computer.scroll" }) {
                                rejectBatch(work.updates, "execution_failed")
                            } else {
                                processBatch(work.updates, work.receivedAtMs)
                            }
                        }
                        is CommandWork.Reject -> rejectBatch(work.updates, work.code)
                    }
                }
                commandJob = job
                job.join()
            }
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            STOP -> stopSession("user_stop")
            MUTE, UNMUTE -> if (status.active) setMicrophoneMuted(intent.action == MUTE) else stopSelf()
            RESUME_VOICE -> if (status.active) resumeVoice() else stopSelf()
            UNLOCK -> if (status.active) setOverlayLocked(false) else stopSelf()
            SILENCE, SOUND -> if (status.active) setSpeakerSilent(intent.action == SILENCE) else stopSelf()
            ACTION_START_SESSION -> if (!status.active) {
                opened = intent.getLongExtra("opened", SystemClock.elapsedRealtime())
                permissions = intent.getLongExtra("permissions", 0)
                startupJob = scope.launch {
                    try {
                        val data = requireNotNull(
                            androidx.core.content.IntentCompat.getParcelableExtra(intent, EXTRA_RESULT_DATA, Intent::class.java)
                        )
                        val code = intent.getIntExtra(EXTRA_RESULT_CODE, Activity.RESULT_CANCELED)
                        require(code == Activity.RESULT_OK)
                        startForeground(NOTIF_ID, buildNotification(getString(R.string.status_connecting)),
                            ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PROJECTION or
                                ServiceInfo.FOREGROUND_SERVICE_TYPE_MICROPHONE)
                        muted = false
                        setStatus(SessionStatus.CONNECTING)
                        startSession(code, data, intent.getStringExtra(FastestAccess.RECEIPT))
                    } catch (e: kotlinx.coroutines.CancellationException) {
                        throw e
                    } catch (e: RootInputException) {
                        fail(getString(e.messageRes), "root_unavailable")
                    } catch (e: Exception) {
                        OverlayLog.e("Voice start failed", e)
                        fail(getString(R.string.error_check_permissions))
                    }
                }
            }
            else -> stopSelf()
        }
        return START_NOT_STICKY
    }

    private fun micState() = DockMic(muted, status == SessionStatus.CONNECTING, voicePaused)

    fun setMicrophoneMuted(value: Boolean) {
        if (!status.active || rtcClient == null || micState().request != value) return
        if (!value && getSystemService(android.media.AudioManager::class.java).isMicrophoneMute) return
        muted = value
        rtcClient?.setMuted(muted)
        setStatus(status)
    }

    fun resumeVoice() {
        if (!voicePaused || stopForCall()) return
        if (audio?.resume() != true) {
            Toast.makeText(this, R.string.error_audio_still_busy, Toast.LENGTH_SHORT).show()
        }
    }

    private fun stopForCall(): Boolean {
        if (audio?.externalCall != true) return false
        fail(getString(R.string.error_call_stopped), "phone_call")
        return true
    }

    private fun applyVoiceState() {
        if (stopForCall()) return
        rtcClient?.setMuted(muted || voicePaused, pausePlayback = voicePaused)
        setStatus(status)
    }

    fun setSpeakerSilent(value: Boolean) {
        if (!status.active) return
        speakerSilent = value
        getSharedPreferences("skyphone_prefs", MODE_PRIVATE).edit { putBoolean(DockStyle.SILENT, value) }
        rtcClient?.setSpeakerSilent(value)
        overlay?.setSpeakerSilent(value)
        setStatus(status)
    }

    fun setOverlayLocked(value: Boolean) {
        if (!status.active) return
        overlay?.setLocked(value)
        setStatus(status)
    }

    internal fun canSendText(): Boolean = TextCommand.canSend(status, rtcClient?.isChannelOpen == true)

    fun setTextDraft(value: String) {
        if (textDraft.value == value) return
        textDraft.value = value
        overlay?.setTextDraft(value)
    }

    /** Sends over the live DataChannel without touching audio, mute, projection or the peer. */
    internal fun sendTextCommand(raw: String): TextCommand.Outcome {
        when (TextCommand.check(raw)) {
            TextCommand.Draft.EMPTY -> return TextCommand.Outcome.EMPTY
            TextCommand.Draft.TOO_LONG -> return TextCommand.Outcome.TOO_LONG
            TextCommand.Draft.OK -> Unit
        }
        if (!canSendText()) return TextCommand.Outcome.NOT_READY
        val text = TextCommand.normalize(raw)
        if (rtcClient?.sendInputText(text) != true) return TextCommand.Outcome.FAILED
        OverlayLog.i("Sent typed command (chars=${text.length})")
        setTextDraft("")
        if (overlay?.echoTyped(text) != true) {
            Toast.makeText(this, R.string.text_command_sent, Toast.LENGTH_SHORT).show()
        }
        return TextCommand.Outcome.SENT
    }

    fun refreshOverlay() {
        val allowed = status.active && Settings.canDrawOverlays(this)
        val wasLocked = overlayLocked
        val prefs = getSharedPreferences("skyphone_prefs", MODE_PRIVATE)
        val annotate = annotationsPreferred()
        val controls = prefs.getBoolean(SessionOverlay.ENABLED, true)
        if (!allowed || (!annotate && !controls)) {
            dismissOverlay()
            if (wasLocked && status.active) setStatus(status)
            renegotiateAnnotationsIfNeeded()
            return
        }
        if (marks?.attached != true || (overlay != null) != controls) {
            dismissOverlay()
            marks = MarkWindow.open(this, if (!controls) null else DockCommands(
                stop = { stopSession("user_stop") }, microphone = ::setMicrophoneMuted,
                speaker = ::setSpeakerSilent, lock = { setOverlayLocked(true) },
                resumeVoice = ::resumeVoice,
                canSendText = ::canSendText, sendText = ::sendTextCommand,
                textDraft = { textDraft.value }, saveTextDraft = ::setTextDraft,
            ))
            overlay?.setMic(micState())
            overlay?.setSpeakerSilent(speakerSilent)
            overlay?.setTextReady(canSendText())
            recovery.firstReadyAt?.let { overlay?.startTimer(it) }
            if (wasLocked) setStatus(status)
        }
        renegotiateAnnotationsIfNeeded()
        refreshReadout()
    }

    private fun refreshReadout() {
        val window = marks
        if (!created || !sampled || window?.attached != true ||
            !replyPrefs.getBoolean(ReplyReader.ENABLED, false) ||
            !replyPrefs.getBoolean("marks_text", true) || replyPrefs.getBoolean(ReplyReader.OUTPUT_SILENT, false)) {
            closeReadout()
        } else if (reader == null) {
            reader = ReplyReader(this)
            window.observer = reader
        }
    }

    private fun closeReadout() {
        marks?.observer = null
        reader?.close()
        reader = null
    }

    private fun annotationsPreferred() =
        replyPrefs.getBoolean("marks_text", true) || replyPrefs.getBoolean("marks_shapes", true)

    private fun renegotiateAnnotationsIfNeeded() {
        val window = marks
        val ready = status == SessionStatus.CONNECTED || status == SessionStatus.EXECUTING
        val attached = window?.attached == true
        val enabled = attached && window?.annotationsEnabled == true
        if (!ReconnectPolicy.needsAnnotationRenegotiation(
                sessionReady = ready,
                handshakeInFlight = sessionJob?.isActive == true,
                negotiatedMarks = negotiatedMarks,
                windowAttached = attached,
                annotationsEnabled = window?.annotationsEnabled == true,
            )) return
        OverlayLog.i("Annotations ${if (enabled) "enabled" else "disabled"} mid-session; replacing peer to renegotiate drawing")
        val online = getSystemService(android.net.ConnectivityManager::class.java).activeNetwork != null
        if (recovery.reconnectNow(SystemClock.elapsedRealtime(), online) == ReconnectPolicy.Action.REPLACE) {
            detachPeer()
        }
    }

    private fun dismissOverlay() {
        closeReadout()
        marks?.close()
        marks = null
    }

    private fun fail(message: String, reason: String = "interrupted") {
        failure = message
        stopSession(reason)
        session.value = SessionState(SessionStatus.ERROR)
    }

    private fun setStatus(next: SessionStatus) {
        session.value = SessionState(next, muted, voicePaused)
        overlay?.setMic(micState())
        overlay?.setTextReady(canSendText())
        val nm = getSystemService(NotificationManager::class.java)
        val label = when {
            voicePaused -> getString(R.string.step_voice_paused_title)
            muted -> getString(R.string.step_muted_title)
            else -> getString(next.labelRes)
        }
        runCatching { nm.notify(NOTIF_ID, buildNotification(label)) }
    }

    private suspend fun startSession(resultCode: Int, data: Intent, receipt: String?) {
        recovery = ReconnectPolicy()
        accountRejected = false
        failure = ""
        lastStopReason = ""
        created = false
        negotiatedMarks = false
        sampled = false
        if (MarkWindow.current != null) return fail(getString(R.string.error_desktop_marks_active))
        val loaded = AuthManager.load(this)
        if (loaded == null || (loaded.isExpired() && loaded.refreshToken.isNullOrBlank())) {
            return fail(getString(R.string.error_reconnect_account))
        }
        var creds: Credentials = loaded
        val prefs = getSharedPreferences("skyphone_prefs", Context.MODE_PRIVATE)
        val model = SkydiveApi.resolveModel(prefs.getString("speed_tier", "default"))
        if (model == SkydiveApi.ULTRAFAST_MODEL) {
            if (!FastestAccess.handoff.consume(creds, receipt, prefs.getString(FastestAccess.ACK, null))) {
                return fail(getString(R.string.error_fastest_expired))
            }
        } else if (receipt != null) return fail(getString(R.string.error_tier_changed))
        val root = if (prefs.getBoolean(ROOT_MODE, false)) {
            val connection = RootInputConnection.open(packageCodePath)
            rootInput = connection
            RootInputBackend(this, connection)
        } else {
            if (SkyAccessibilityService.instance == null) return fail(getString(R.string.error_enable_accessibility))
            null
        }
        val coexist = prefs.getBoolean(VoiceAudio.MEDIA_COEXIST, false)
        audio = VoiceAudio(this, coexist, ::applyVoiceState)
        if (audio?.externalCall == true) return fail(getString(R.string.error_in_call), "phone_call")
        audio?.start()
        val proxyUrl = prefs.getString("http_proxy", "").orEmpty()

        OverlayLog.i("Starting session model=$model input=${if (root != null) "root" else "accessibility"}")

        val mpm = getSystemService(Context.MEDIA_PROJECTION_SERVICE) as MediaProjectionManager
        val projection = runCatching { mpm.getMediaProjection(resultCode, data) }
            .onFailure { OverlayLog.e("getMediaProjection 失败", it) }
            .getOrNull()
        if (projection == null) {
            fail(getString(R.string.error_projection_failed))
            return
        }
        mediaProjection = projection

        projection.registerCallback(object : MediaProjection.Callback() {
            override fun onStop() {
                OverlayLog.w("MediaProjection.Callback.onStop() triggered by system/user")
                handler.post {
                    if (projection === mediaProjection) fail(getString(R.string.error_projection_stopped), "projection_stopped")
                }
            }
        }, handler)

        val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
        wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "skyphone:overlay").apply {
            acquire(30 * 60 * 1000L)
        }

        lateinit var rtc: SkydiveRtcClient
        rtc = SkydiveRtcClient(this, mediaCoexist = coexist,
            duckOnSpeech = { audio?.shouldDuck(muted, it) == true }) { event ->
            if (Looper.myLooper() == Looper.getMainLooper()) {
                if (rtcClient === rtc) onRtcEvent(event)
            } else handler.post { if (rtcClient === rtc) onRtcEvent(event) }
        }
        rtcClient = rtc
        rtc.setSpeakerSilent(speakerSilent)
        val (helper, observer) = rtc.createCapturerObserver()
        val densityDpi = resources.displayMetrics.densityDpi
        val cap = ProjectionCapturer(projection, densityDpi, rootMode = root != null)
        cap.initialize(helper, applicationContext, observer)
        capturer = cap

        val geo = Geometry.current(this)
        currentRotation = geo.rotation
        OverlayLog.i("Initial geometry: physical=${geo.physW}x${geo.physH} video=${geo.videoW}x${geo.videoH} rotation=${geo.rotation}")
        cap.startCapture(geo.videoW, geo.videoH, 15)
        registerRotationMonitor()

        healthGuard.reset()
        if (root == null) SkyAccessibilityService.onConnectionChanged = {
            handler.post { if (rtcClient === rtc) checkAccessibilityHealth(SystemClock.elapsedRealtime()) }
        }
        executor = CommandExecutor(
            context = this,
            overlayBoundsProvider = { overlay?.bounds() },
            backendProvider = { root ?: SkyAccessibilityService.instance },
            onAfterAction = { cap.nudgeFrame() },
            onStopCommand = {
                OverlayLog.i("Received computer.stop from model")
                resetStatus?.let { handler.removeCallbacks(it) }
                resetStatus = null
                if (rtcClient === rtc && created && sampled) setStatus(SessionStatus.CONNECTED)
            },
            canDispatchPhysical = { healthGuard.canDispatchPhysical && overlay?.editing != true && overlay?.typing != true },
            renderMark = { id, command -> marks?.ready(id, command) },
            frame = { cap.scrollFrame },
            annotationsEnabled = ::annotationsPreferred,
        )

        fun connect() {
            refreshOverlay()
            sessionJob = scope.launch {
                try {
                    if (creds.isExpired()) {
                        if (creds.refreshToken.isNullOrBlank()) {
                            accountRejected = true
                            return@launch fail(getString(R.string.error_signin_expired))
                        }
                        val outcome = SignIn.get(this@OverlayService).awaitFreshSession()
                        if (rtcClient !== rtc) return@launch
                        when (outcome) {
                            is RefreshOutcome.Fresh -> creds = outcome.creds
                            is RefreshOutcome.Refreshed -> creds = outcome.creds
                            is RefreshOutcome.ReauthRequired -> {
                                accountRejected = true
                                return@launch fail(getString(R.string.error_signin_expired))
                            }
                            is RefreshOutcome.TransientFailure -> {
                                OverlayLog.w("刷新登录凭据遇到网络问题，进入重连策略")
                                return@launch retry()
                            }
                        }
                    }
                    if (creds.isExpired()) {
                        accountRejected = true
                        return@launch fail(getString(R.string.error_signin_expired))
                    }
                    val wantMarks = marks?.annotationsEnabled == true
                    negotiatedMarks = wantMarks
                    rtc.connect(creds, proxyUrl, model, marks = wantMarks)
                } catch (e: Exception) {
                    if (rtcClient !== rtc || e is kotlinx.coroutines.CancellationException) return@launch
                    OverlayLog.e("Skydive 建联失败", e)
                    val code = (e as? SkydiveHttpException)?.status
                    accountRejected = code == 401
                    when {
                        ReconnectPolicy.transient(e) -> retry()
                        accountRejected -> fail(getString(R.string.error_signin_expired))
                        code == 429 -> fail(getString(R.string.error_rate_limited))
                        else -> fail(getString(R.string.error_connect_failed))
                    }
                }
            }
        }
        recovery.connecting(SystemClock.elapsedRealtime())
        val network = getSystemService(android.net.ConnectivityManager::class.java)
        watchdog = scope.launch {
            while (rtcClient === rtc) {
                delay(200)
                if (rtcClient !== rtc) return@launch
                if (stopForCall()) return@launch
                if (getSystemService(android.media.AudioManager::class.java).isMicrophoneMute) {
                    return@launch fail(getString(R.string.error_mic_system_muted), "mic_muted")
                }
                if (root == null) {
                    checkAccessibilityHealth(SystemClock.elapsedRealtime())
                } else if (rootInput?.connected != true) {
                    return@launch fail(getString(R.string.error_root_disconnected), "root_disconnected")
                }
                if (rtcClient !== rtc) return@launch
                when (recovery.tick(SystemClock.elapsedRealtime(), network.activeNetwork != null)) {
                    ReconnectPolicy.Action.CONNECT -> connect()
                    ReconnectPolicy.Action.REPLACE -> detachPeer()
                    ReconnectPolicy.Action.GIVE_UP -> return@launch fail(getString(R.string.error_reconnect_timeout))
                    ReconnectPolicy.Action.WAIT -> Unit
                }
            }
        }
        connect()
    }

    private fun retry() {
        when (recovery.failed(SystemClock.elapsedRealtime())) {
            ReconnectPolicy.Action.REPLACE -> detachPeer()
            ReconnectPolicy.Action.GIVE_UP -> fail(getString(R.string.error_reconnect_failed))
            else -> Unit
        }
    }

    private fun detachPeer() {
        OverlayLog.i("Network interrupted; retaining projection for reconnect")
        created = false
        negotiatedMarks = false
        sessionJob?.cancel()
        sessionJob = null
        commandJob?.cancel()
        while (commandChannel.tryReceive().isSuccess) { /* Never replay old gestures. */ }
        resetStatus?.let { handler.removeCallbacks(it) }
        resetStatus = null
        closeReadout()
        marks?.clear()
        rtcClient?.disconnectPeerOnly()
        setStatus(SessionStatus.CONNECTING)
        val label = getString(
            if (muted || voicePaused) R.string.notif_reconnecting_muted else R.string.notif_reconnecting,
        )
        runCatching { getSystemService(NotificationManager::class.java).notify(NOTIF_ID, buildNotification(label)) }
    }

    private fun ready() {
        if (!created || !sampled || status != SessionStatus.CONNECTING) return
        val now = SystemClock.elapsedRealtime()
        val firstReadyAt = recovery.ready(now)
        overlay?.startTimer(firstReadyAt)
        val elapsed = now - opened
        OverlayLog.i("voice readyMs=$elapsed permissionsMs=$permissions netStartMs=${elapsed - permissions}")
        setStatus(SessionStatus.CONNECTED)
        renegotiateAnnotationsIfNeeded()
        refreshReadout()
    }

    private fun checkAccessibilityHealth(nowMs: Long) {
        val rtc = rtcClient ?: return
        val connected = SkyAccessibilityService.instance != null
        val enabled = SkyAccessibilityService.isEnabledInSettings(this)
        val previous = healthGuard.health
        when (healthGuard.observe(connected, enabled, nowMs)) {
            AccessibilityHealth.REVOKED -> fail(getString(R.string.error_accessibility_revoked), "accessibility_revoked")
            AccessibilityHealth.TIMED_OUT -> fail(getString(R.string.error_accessibility_timeout), "accessibility_timeout")
            AccessibilityHealth.REBINDING -> if (previous != AccessibilityHealth.REBINDING) {
                var dropped = 0
                while (true) {
                    val pending = commandChannel.tryReceive().getOrNull() ?: break
                    if (pending is CommandWork.Execute) {
                        commandChannel.trySend(
                            CommandWork.Reject(pending.updates, SessionHealthGuard.ACCESSIBILITY_NOT_CONNECTED),
                        )
                        dropped += pending.updates.size
                    }
                }
                OverlayLog.w("AccessibilityService rebinding; pausing physical actions (dropped=$dropped)")
            }
            AccessibilityHealth.CONNECTED -> if (previous == AccessibilityHealth.REBINDING) {
                resumeAfterRebind(rtc)
            }
            AccessibilityHealth.STOPPED -> Unit
        }
    }

    private fun resumeAfterRebind(rtc: SkydiveRtcClient) {
        if (rtcClient !== rtc || !status.active) return
        val cap = capturer
        if (mediaProjection == null || cap == null || !cap.isCapturing) {
            fail(getString(R.string.error_projection_stopped), "projection_stopped")
            return
        }
        val geo = Geometry.current(this)
        if (geo.rotation != currentRotation) {
            currentRotation = geo.rotation
            cap.changeCaptureFormat(geo.videoW, geo.videoH, 15)
        }
        cap.nudgeFrame()
        OverlayLog.i("AccessibilityService reconnected; session and capture verified")
    }

    private fun rejectBatch(updates: List<RemoteCommandUpdate>, code: String) {
        val rtc = rtcClient ?: return
        val results = SessionHealthGuard.failedResults(updates, System::currentTimeMillis, code)
        rtc.sendCommandResults(results)
        OverlayLog.w("Rejected ${results.size} commands without execution (code=$code)")
    }

    private fun onRtcEvent(event: RtcEvent) {
        when (event) {
            RtcEvent.ChannelOpen -> Unit
            is RtcEvent.RemoteSpeech -> reader?.remoteSpeech(event.atMs)
            RtcEvent.AudioFailure -> fail(getString(R.string.error_audio_unavailable))
            RtcEvent.FirstSample -> {
                sampled = true
                ready()
            }
            is RtcEvent.SessionCreated -> {
                created = true
                ready()
                capturer?.nudgeFrame()
            }
            is RtcEvent.MarkPreview -> marks?.preview(event.update)
            is RtcEvent.CommandBatch -> {
                val hasSessionTerminal = event.updates.any {
                    val type = it.command.optString("type")
                    type == "computer.hangup" || type == "computer.stop"
                }
                if (hasSessionTerminal) interruptScroll()
                val work = if (healthGuard.canDispatchPhysical || hasSessionTerminal) {
                    CommandWork.Execute(event.updates, event.receivedAtMs, scrollGeneration)
                } else {
                    CommandWork.Reject(event.updates, SessionHealthGuard.ACCESSIBILITY_NOT_CONNECTED)
                }
                commandChannel.trySend(work)
            }
            is RtcEvent.StateChanged -> when (event.state.substringAfter(": ")) {
                "FAILED" -> retry()
                "DISCONNECTED" -> recovery.network(false, SystemClock.elapsedRealtime())
                "CONNECTED", "COMPLETED" -> recovery.network(true, SystemClock.elapsedRealtime())
            }
            RtcEvent.ChannelLost -> retry()
            is RtcEvent.InputAccepted -> {
                reader?.newTurn()
                interruptScroll()
            }
            is RtcEvent.Info -> Unit
            is RtcEvent.ServerError -> fail(getString(if (event.code == "rate_limit_exceeded")
                R.string.error_quota_exceeded else R.string.error_service_error))
            RtcEvent.ServerClosed -> fail(getString(R.string.error_session_ended))
        }
    }

    private fun interruptScroll() {
        scrollGeneration++
        executor?.interruptScroll()
    }

    private suspend fun processBatch(updates: List<RemoteCommandUpdate>, receivedAtMs: Long) {
        val ex = executor ?: return
        val rtc = rtcClient ?: return
        resetStatus?.let { handler.removeCallbacks(it) }
        resetStatus = null
        rtc.firstAction()
        val needsStatus = updates.any { CommandExecutor.isPhysicalCommand(it.command) }
        if (needsStatus && sampled && created) setStatus(SessionStatus.EXECUTING)
        val batch = try {
            ex.executeBatch(updates, receivedAtMs)
        } catch (e: kotlinx.coroutines.CancellationException) {
            throw e
        } catch (e: RootInputException) {
            if (rtcClient === rtc) fail(getString(e.messageRes), "root_disconnected")
            return
        } catch (e: Exception) {
            if (rtcClient === rtc) fail(getString(R.string.error_action_interrupted))
            return
        }
        if (rtcClient !== rtc) return
        if (rtc.sendCommandResults(batch.results, batch.heldModifiers)) {
            OverlayLog.i(
                "Acked ${batch.results.size} results (batchAge=${SystemClock.elapsedRealtime() - receivedAtMs}ms, " +
                    "physical=${batch.physicalActions} totalActions=${ex.actionsExecuted.get()}, overlayIgnored=${ex.overlayClicksIgnored.get()})",
            )
        } else {
            OverlayLog.w("Failed to send ${batch.results.size} command results on DataChannel")
        }
        if (batch.hangupRequested) {
            OverlayLog.i("Received computer.hangup from model; ending session gracefully")
            stopSession("computer_hangup")
            return
        }
        if (batch.stopRequested) {
            if (created && sampled && status == SessionStatus.EXECUTING) setStatus(SessionStatus.CONNECTED)
            return
        }
        if (status == SessionStatus.EXECUTING) {
            val runnable = Runnable {
                if (status == SessionStatus.EXECUTING) {
                    setStatus(SessionStatus.CONNECTED)
                }
            }
            resetStatus = runnable
            handler.postDelayed(runnable, 1800L)
        }
    }

    fun saveCaptureSnapshot(tag: String) {
        val cap = capturer
        if (cap == null) {
            OverlayLog.w("采屏尚未启动，无法保存画面")
            return
        }
        val dir = File(getExternalFilesDir("captures"), "").apply { mkdirs() }
        val file = File(dir, "android_overlay_${tag}_${System.currentTimeMillis()}.png")
        OverlayLog.i("Requesting capture snapshot")
        cap.requestSnapshot(file)
    }

    private fun registerRotationMonitor() {
        val dm = getSystemService(Context.DISPLAY_SERVICE) as DisplayManager
        val listener = object : DisplayManager.DisplayListener {
            override fun onDisplayAdded(displayId: Int) {}
            override fun onDisplayRemoved(displayId: Int) {}
            override fun onDisplayChanged(displayId: Int) {
                if (displayId != Display.DEFAULT_DISPLAY) return
                val geo = Geometry.current(this@OverlayService)
                if (geo.rotation != currentRotation) {
                    marks?.clear()
                    currentRotation = geo.rotation
                    OverlayLog.i(
                        "Display rotation changed -> ${geo.rotation}; " +
                            "physical=${geo.physW}x${geo.physH} video=${geo.videoW}x${geo.videoH}",
                    )
                    capturer?.changeCaptureFormat(geo.videoW, geo.videoH, 15)
                }
            }
        }
        displayListener = listener
        dm.registerDisplayListener(listener, handler)
    }

    private fun stopCaptureOnly() {
        displayListener?.let {
            val dm = getSystemService(Context.DISPLAY_SERVICE) as DisplayManager
            runCatching { dm.unregisterDisplayListener(it) }
        }
        displayListener = null
        runCatching { capturer?.dispose() }
        capturer = null
        runCatching { rtcClient?.close() }
        rtcClient = null
    }

    fun stopSession(reason: String) {
        OverlayLog.i("Stopping session reason=$reason")
        dismissOverlay()
        negotiatedMarks = false
        recovery.stop()
        lastStopReason = reason
        startupJob?.cancel()
        startupJob = null
        healthGuard.stop()
        if (SkyAccessibilityService.onConnectionChanged != null) {
            SkyAccessibilityService.onConnectionChanged = null
        }
        val command = commandJob
        commandJob = null
        command?.cancel()
        rootInput?.closeAfter(command)
        rootInput = null
        while (commandChannel.tryReceive().isSuccess) { /* Drop commands for the stopped session. */ }
        sessionJob?.cancel()
        sessionJob = null
        resetStatus?.let { handler.removeCallbacks(it) }
        resetStatus = null
        watchdog?.cancel()
        watchdog = null
        runCatching { rtcClient?.setMuted(true, stopping = true) }
        if (reason == "user_stop" || reason == "service_destroyed" || reason == "computer_hangup") {
            runCatching { rtcClient?.sendSessionClose() }
        }
        runCatching { mediaProjection?.stop() }
        mediaProjection = null
        stopCaptureOnly()
        runCatching { audio?.close() }
        audio = null
        executor = null
        runCatching { if (wakeLock?.isHeld == true) wakeLock?.release() }
        wakeLock = null
        textDraft.value = ""
        session.value = SessionState(SessionStatus.DISCONNECTED)
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    override fun onDestroy() {
        replyPrefs.unregisterOnSharedPreferenceChangeListener(readoutChanges)
        if (status.active) stopSession("service_destroyed") else dismissOverlay()
        scope.cancel()
        if (instance === this) {
            instance = null
        }
        super.onDestroy()
    }

    private fun createNotificationChannel() {
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        nm.createNotificationChannel(NotificationChannel(CHANNEL_ID, getString(R.string.notif_channel_voice),
            NotificationManager.IMPORTANCE_LOW))
    }

    private fun buildNotification(text: String): Notification {
        val flags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        val open = PendingIntent.getActivity(this, 0,
            Intent(this, MainActivity::class.java).setAction(Intent.ACTION_VIEW)
                .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP), flags)
        fun control(action: String) = PendingIntent.getService(this, 0,
            Intent(this, OverlayService::class.java).setAction(action), flags)
        val detail = listOfNotNull(
            getString(R.string.notif_sharing_screen),
            if (speakerSilent) getString(R.string.state_assistant_silent) else null,
            if (overlayLocked) getString(R.string.notif_dock_locked) else null,
        ).joinToString(getString(R.string.status_separator))
        return Notification.Builder(this, CHANNEL_ID)
            .setContentTitle(getString(R.string.notif_title, text))
            .setContentText(detail)
            .setSmallIcon(R.drawable.mark)
            .setOngoing(true)
            .setColor(Color.BLACK)
            .setContentIntent(open)
            .setOnlyAlertOnce(true)
            .apply {
                if (Build.VERSION.SDK_INT >= 31) {
                    setForegroundServiceBehavior(Notification.FOREGROUND_SERVICE_IMMEDIATE)
                }
                if (Build.VERSION.SDK_INT >= 36 &&
                    getSystemService(NotificationManager::class.java).canPostPromotedNotifications()) {
                    setShortCriticalText(text)
                    // NotificationCompat.EXTRA_REQUEST_PROMOTED_ONGOING (platform constant hidden in SDK 36).
                    extras.putBoolean("android.requestPromotedOngoing", true)
                }
                if (status != SessionStatus.CONNECTING && text != getString(R.string.status_connecting)) {
                    val action = when {
                        voicePaused -> R.string.action_resume_voice to RESUME_VOICE
                        muted -> R.string.action_unmute_mic to UNMUTE
                        else -> R.string.action_mute_mic to MUTE
                    }
                    addAction(Notification.Action.Builder(null, getString(action.first), control(action.second)).build())
                }
                val extra = when {
                    overlayLocked -> R.string.action_unlock_dock to UNLOCK
                    speakerSilent -> R.string.notif_action_sound_on to SOUND
                    else -> R.string.settings_assistant_silent to SILENCE
                }
                addAction(Notification.Action.Builder(null, getString(extra.first), control(extra.second)).build())
                addAction(Notification.Action.Builder(null, getString(R.string.action_stop), control(STOP)).build())
            }
            .build()
    }
}
