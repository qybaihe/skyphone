package com.skyphone.overlay.service

import android.app.KeyguardManager
import android.content.Context
import android.media.AudioAttributes
import android.os.Handler
import android.os.Looper
import android.os.SystemClock
import android.speech.tts.TextToSpeech
import android.speech.tts.UtteranceProgressListener
import android.speech.tts.Voice
import android.widget.Toast
import com.skyphone.overlay.R
import com.skyphone.overlay.marks.MarkWindow
import org.json.JSONObject
import java.util.concurrent.Executors

/** Main-thread, session-scoped fallback. Never change focus, routes, volume or mic state. */
internal class ReplyReader(context: Context) : MarkWindow.FinalMarkObserver, AutoCloseable {
    companion object {
        const val ENABLED = "read_final_replies"
        // Honor an explicit output mute independently of whether the dock is displayed.
        const val OUTPUT_SILENT = "assistant_output_silent"
    }

    private val app = context.applicationContext
    private val guard = app.getSystemService(KeyguardManager::class.java)
    private val main = Handler(Looper.getMainLooper())
    private val worker = Executors.newSingleThreadExecutor()
    private val policy = ReplyPolicy()
    private var closed = false
    private var ready = false
    private var failed = false
    private var requested = false
    private var explained = false
    private var speaking: String? = null
    private var serial = 0
    private val drain = Runnable { speakPending() }
    private val timeout = Runnable { if (!ready) unavailable() }
    private var engine: TextToSpeech? = null

    private val listener = object : UtteranceProgressListener() {
        override fun onStart(id: String) = Unit
        override fun onDone(id: String) = finished(id)
        @Deprecated("Android calls either error overload")
        override fun onError(id: String) = finished(id)
        override fun onError(id: String, code: Int) = finished(id)
        override fun onStop(id: String, interrupted: Boolean) = finished(id)
    }

    init {
        main.postDelayed(timeout, ReplyPolicy.EXPIRY_MS)
        // A missing engine can report failure synchronously during construction.
        engine = runCatching {
            TextToSpeech(app) { status -> main.post { initialized(status) } }
        }.getOrElse { main.post { unavailable() }; null }
    }

    private fun Voice.describe() = ReplyVoice(
        name, locale, isNetworkConnectionRequired,
        features?.contains(TextToSpeech.Engine.KEY_FEATURE_NOT_INSTALLED) == true, quality,
    )

    private fun initialized(status: Int) {
        if (closed || failed || ready) return
        val tts = engine
        if (status != TextToSpeech.SUCCESS || tts == null) return unavailable()
        // Vendor voice enumeration and first load may block. Serialize with shutdown.
        worker.execute {
            val ok = runCatching {
                val voices = tts.voices.orEmpty().associateBy { it.name }
                val choices = ReplyVoice.ranked(voices.values.map { it.describe() }, tts.voice?.name)
                val chosen = choices.firstOrNull { candidate ->
                    val voice = voices.getValue(candidate.name)
                    tts.setVoice(voice) == TextToSpeech.SUCCESS &&
                        tts.voice?.let { it.name == candidate.name && it.describe().eligible } == true
                }
                chosen != null && tts.setAudioAttributes(AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_ASSISTANT)
                    .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build()) == TextToSpeech.SUCCESS &&
                    tts.setOnUtteranceProgressListener(listener) == TextToSpeech.SUCCESS
            }.getOrDefault(false)
            main.post {
                if (closed || failed) return@post
                if (!ok) return@post unavailable()
                main.removeCallbacks(timeout)
                ready = true
                speakPending()
            }
        }
    }

    private fun finished(id: String) {
        main.post {
            if (closed || speaking != id) return@post
            speaking = null
            policy.finished()
        }
    }

    private fun unavailable() {
        if (closed) return
        failed = true
        cancel()
        main.removeCallbacks(timeout)
        if (requested && !explained && !guard.isKeyguardLocked) {
            explained = true
            Toast.makeText(app, R.string.toast_no_offline_voice, Toast.LENGTH_SHORT).show()
        }
    }

    override fun rendered(id: String, command: JSONObject) {
        if (closed) return
        if (guard.isKeyguardLocked) return cancel()
        when (policy.rendered(id, command, SystemClock.elapsedRealtime())) {
            ReplyPolicy.Decision.IGNORE -> Unit
            ReplyPolicy.Decision.STOP -> stopPlayback()
            ReplyPolicy.Decision.QUEUE -> {
                requested = true
                if (failed) return unavailable()
                stopPlayback()
                main.postDelayed(drain, ReplyPolicy.WAIT_MS + 10)
            }
        }
    }

    private fun speakPending() {
        if (!ready || closed || failed) return
        if (guard.isKeyguardLocked) return cancel()
        val text = policy.take(SystemClock.elapsedRealtime()) ?: return
        val id = "reply-" + ++serial
        speaking = id
        if (runCatching { engine?.speak(text, TextToSpeech.QUEUE_FLUSH, null, id) }.getOrNull()
            != TextToSpeech.SUCCESS) finished(id)
    }

    fun remoteSpeech(at: Long) {
        policy.remoteSpeech(at)
        stopPlayback()
    }

    fun newTurn() {
        policy.newTurn()
        stopPlayback()
    }

    private fun stopPlayback() {
        main.removeCallbacks(drain)
        if (speaking != null) {
            speaking = null
            runCatching { engine?.stop() }
        }
    }

    override fun cancel() {
        policy.cancel()
        stopPlayback()
    }

    override fun close() {
        if (closed) return
        closed = true
        cancel()
        main.removeCallbacksAndMessages(null)
        engine?.let { tts -> worker.execute { runCatching { tts.shutdown() } } }
        engine = null
        worker.shutdown()
    }
}
