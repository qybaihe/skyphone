package com.skyphone.overlay.service

import android.content.Context
import android.media.*
import android.os.Build
import android.os.Handler
import android.os.Looper

/** The legacy speaker switch overrides system routing, including plugged-in headsets. */
internal fun useLegacySpeaker(outputs: Iterable<Int>): Boolean =
    AudioDeviceInfo.TYPE_BUILTIN_SPEAKER in outputs && outputs.none {
        when (it) {
            AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_WIRED_HEADPHONES,
            AudioDeviceInfo.TYPE_USB_HEADSET, AudioDeviceInfo.TYPE_USB_DEVICE,
            AudioDeviceInfo.TYPE_BLUETOOTH_SCO, AudioDeviceInfo.TYPE_BLUETOOTH_A2DP,
            AudioDeviceInfo.TYPE_HEARING_AID -> true
            else -> false
        }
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
internal class VoiceAudioSession(private val ops: VoiceAudioOps) {
    var active = false
        private set
    private var focusHeld = false
    private var callbackRegistered = false

    fun start() {
        if (active) return
        check(!ops.isMicrophoneMuted()) { "microphone is muted by the system" }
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
        if (active) runCatching { ops.route() }
    }

    fun close() {
        if (!active && !focusHeld && !callbackRegistered) return
        active = false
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

/** Own the communication route only for the lifetime of this foreground session. */
class VoiceAudio(context: Context, private val interrupted: () -> Unit) : AudioDeviceCallback() {
    private val manager = context.getSystemService(AudioManager::class.java)
    private val handler = Handler(Looper.getMainLooper())
    private val focus: AudioFocusRequest = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN_TRANSIENT)
        .setAudioAttributes(AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_VOICE_COMMUNICATION)
            .setContentType(AudioAttributes.CONTENT_TYPE_SPEECH).build())
        .setOnAudioFocusChangeListener({ if (session.active && it < 0) interrupted() }, handler)
        .build()
    private val session: VoiceAudioSession = VoiceAudioSession(object : VoiceAudioOps {
        private var previousSpeaker: Boolean? = null
        override fun isMicrophoneMuted(): Boolean = manager.isMicrophoneMute
        override fun requestFocus(): Boolean =
            manager.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
        override fun abandonFocus() {
            manager.abandonAudioFocusRequest(focus)
        }
        override fun setModeInCommunication() {
            if (Build.VERSION.SDK_INT < 31) previousSpeaker = manager.isSpeakerphoneOn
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
            if (Build.VERSION.SDK_INT >= 31) {
                manager.clearCommunicationDevice()
            } else {
                previousSpeaker?.let { manager.isSpeakerphoneOn = it }
                previousSpeaker = null
            }
        }
    })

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
        if (Build.VERSION.SDK_INT < 31) {
            // On Android 11 leave headset routing to the OS. Don't force speaker over a headset.
            val outputs = manager.getDevices(AudioManager.GET_DEVICES_OUTPUTS).map { it.type }
            val speaker = useLegacySpeaker(outputs)
            if (manager.isSpeakerphoneOn != speaker) manager.isSpeakerphoneOn = speaker
            return
        }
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
