package com.skyphone.overlay.service

import android.content.Context
import android.media.*
import android.os.Handler
import android.os.Looper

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
internal class VoiceAudioSession(private val ops: VoiceAudioOps, private val coexist: Boolean = false) {
    var active = false
        private set
    private var focusHeld = false
    private var callbackRegistered = false
    val ownsFocus get() = active && focusHeld

    // The mic may pick up existing media rather than a user interruption.
    fun shouldDuck(muted: Boolean, speaking: Boolean) = ownsFocus && !muted && speaking

    fun start() {
        if (active) return
        check(!ops.isMicrophoneMuted()) { "microphone is muted by the system" }
        // For optional mixed playback, leave media focus and device selection with Android.
        // No call route is acquired, so teardown must not reset one owned by another app.
        if (coexist) {
            active = true
            return
        }
        focusHeld = ops.requestFocus()
        check(focusHeld) { "audio focus request was not granted" }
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
        if (ownsFocus) runCatching { ops.route() }
    }

    fun close() {
        if (!active && !focusHeld && !callbackRegistered) return
        active = false
        if (coexist) return
        if (callbackRegistered) {
            callbackRegistered = false
            runCatching { ops.unregisterDeviceCallback() }
        }
        runCatching { ops.clearCommunicationDevice() }
        runCatching { ops.setModeNormal() }
        if (focusHeld) {
            focusHeld = false
            runCatching { ops.abandonFocus() }
        }
    }
}

/** The audio policy is fixed for the projection, including peer replacements. */
class VoiceAudio(
    context: Context,
    private val coexist: Boolean = false,
    private val interrupted: () -> Unit,
) : AudioDeviceCallback() {
    companion object {
        const val MEDIA_COEXIST = "media_coexist"

        // Only the default path sets MODE_IN_COMMUNICATION itself. In mixed mode,
        // treat communication, telephony and call redirection as external, not media.
        internal fun callInMixedMode(mode: Int) = when (mode) {
            AudioManager.MODE_RINGTONE, AudioManager.MODE_IN_CALL, AudioManager.MODE_IN_COMMUNICATION,
            AudioManager.MODE_CALL_SCREENING, AudioManager.MODE_CALL_REDIRECT,
            AudioManager.MODE_COMMUNICATION_REDIRECT -> true
            else -> false
        }
    }

    private val manager = context.getSystemService(AudioManager::class.java)
    val externalCall get() = coexist && callInMixedMode(manager.mode)

    fun shouldDuck(muted: Boolean, speaking: Boolean) = session.shouldDuck(muted, speaking)
    private val handler = Handler(Looper.getMainLooper())
    private val focus: AudioFocusRequest = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
        .setAudioAttributes(AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
            .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
        .setOnAudioFocusChangeListener({ if (session.ownsFocus && it < 0) interrupted() }, handler)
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
    }, coexist)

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
