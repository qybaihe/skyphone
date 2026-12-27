package com.skyphone.overlay.service

import android.content.Context
import android.media.*
import android.os.Handler
import android.os.Looper
import com.skyphone.overlay.OverlayLog

// MODE_IN_COMMUNICATION is also our own WebRTC route, so it cannot identify a call.
internal fun isCallMode(mode: Int) = when (mode) {
    AudioManager.MODE_RINGTONE, AudioManager.MODE_IN_CALL, AudioManager.MODE_CALL_SCREENING,
    AudioManager.MODE_CALL_REDIRECT, AudioManager.MODE_COMMUNICATION_REDIRECT -> true
    else -> false
}

/** Platform audio operations owned by [VoiceAudioSession], abstracted so teardown is unit-testable. */
internal interface VoiceAudioOps {
    fun isMicrophoneMuted(): Boolean
    fun requestFocus(): Boolean
    fun abandonFocus()
    fun setModeInCommunication()
    fun setModeNormal()
    fun registerDeviceCallback()
    fun unregisterDeviceCallback()
    fun route()
    fun clearCommunicationDevice()
}

/**
 * Owns the communication route, audio mode, and audio focus for one foreground session.
 * Every exit path (normal close, partial start failure, repeated close) releases everything
 * that was acquired, and a failing teardown step never skips the remaining ones.
 */
internal class VoiceAudioSession(private val ops: VoiceAudioOps, private val onPauseChanged: () -> Unit = {}) {
    var active = false
        private set
    private var focusRequested = false
    private var focusLoss = AudioManager.AUDIOFOCUS_NONE
    val paused get() = focusLoss != AudioManager.AUDIOFOCUS_NONE
    private var callbackRegistered = false

    fun start() {
        if (active) return
        check(!ops.isMicrophoneMuted()) { "microphone is muted by the system" }
        focusRequested = ops.requestFocus()
        check(focusRequested) { "audio focus request was not granted" }
        active = true
        try {
            ops.setModeInCommunication()
            ops.registerDeviceCallback()
            callbackRegistered = true
            ops.route()
        } catch (t: Throwable) {
            close()
            throw t
        }
    }

    fun route() {
        if (active) runCatching { ops.route() }
    }

    fun onFocusChange(change: Int) {
        // Permanent loss removes us from Android's focus stack. Only a user action can resume.
        if (!active || focusLoss == AudioManager.AUDIOFOCUS_LOSS) return
        val wasPaused = paused
        focusLoss = when (change) {
            AudioManager.AUDIOFOCUS_LOSS, AudioManager.AUDIOFOCUS_LOSS_TRANSIENT,
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK -> change
            AudioManager.AUDIOFOCUS_GAIN -> AudioManager.AUDIOFOCUS_NONE
            else -> return
        }
        if (paused != wasPaused) onPauseChanged()
    }

    fun resume(): Boolean {
        if (!active || !paused || ops.isMicrophoneMuted() || !ops.requestFocus()) return false
        focusLoss = AudioManager.AUDIOFOCUS_NONE
        onPauseChanged()
        return true
    }

    fun close() {
        if (!active && !focusRequested && !callbackRegistered) return
        active = false
        focusLoss = AudioManager.AUDIOFOCUS_NONE
        if (callbackRegistered) {
            callbackRegistered = false
            runCatching { ops.unregisterDeviceCallback() }
        }
        runCatching { ops.clearCommunicationDevice() }
        runCatching { ops.setModeNormal() }
        if (focusRequested) {
            focusRequested = false
            runCatching { ops.abandonFocus() }
        }
    }
}

/** Own the communication route only for the lifetime of this foreground session. */
class VoiceAudio(context: Context, onPauseChanged: () -> Unit) : AudioDeviceCallback() {
    private val manager = context.getSystemService(AudioManager::class.java)
    private val handler = Handler(Looper.getMainLooper())
    private val focus: AudioFocusRequest = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
        .setAudioAttributes(AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
            .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
        .setWillPauseWhenDucked(true)
        .setOnAudioFocusChangeListener({ change ->
            OverlayLog.i("Audio focus change=$change mode=${manager.mode}")
            session.onFocusChange(change)
        }, handler)
        .build()
    private val session: VoiceAudioSession = VoiceAudioSession(object : VoiceAudioOps {
        override fun isMicrophoneMuted(): Boolean = manager.isMicrophoneMute
        override fun requestFocus(): Boolean =
            manager.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
        override fun abandonFocus() {
            manager.abandonAudioFocusRequest(focus)
        }
        override fun setModeInCommunication() {
            manager.mode = AudioManager.MODE_IN_COMMUNICATION
        }
        override fun setModeNormal() {
            manager.mode = AudioManager.MODE_NORMAL
        }
        override fun registerDeviceCallback() {
            manager.registerAudioDeviceCallback(this@VoiceAudio, handler)
        }
        override fun unregisterDeviceCallback() {
            manager.unregisterAudioDeviceCallback(this@VoiceAudio)
        }
        override fun route() {
            selectPreferredDevice()
        }
        override fun clearCommunicationDevice() {
            manager.clearCommunicationDevice()
        }
    }, onPauseChanged)

    val paused get() = session.paused
    val inCall get() = isCallMode(manager.mode)
    fun resume() = session.resume()

    fun start() {
        session.start()
    }

    override fun onAudioDevicesAdded(added: Array<out AudioDeviceInfo>) {
        session.route()
    }

    override fun onAudioDevicesRemoved(removed: Array<out AudioDeviceInfo>) {
        session.route()
    }

    private fun selectPreferredDevice() {
        val devices = manager.availableCommunicationDevices
        val preferred = devices.firstOrNull { it.type in setOf(AudioDeviceInfo.TYPE_BLE_HEADSET,
            AudioDeviceInfo.TYPE_BLUETOOTH_SCO, AudioDeviceInfo.TYPE_WIRED_HEADSET,
            AudioDeviceInfo.TYPE_WIRED_HEADPHONES, AudioDeviceInfo.TYPE_USB_HEADSET,
            AudioDeviceInfo.TYPE_HEARING_AID) }
            ?: devices.firstOrNull { it.type == AudioDeviceInfo.TYPE_BUILTIN_SPEAKER }
        if (preferred != null && manager.communicationDevice?.id != preferred.id) {
            runCatching { manager.setCommunicationDevice(preferred) }
        }
    }

    fun close() {
        session.close()
    }
}
