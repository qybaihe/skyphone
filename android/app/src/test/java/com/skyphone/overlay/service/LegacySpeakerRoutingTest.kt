package com.skyphone.overlay.service

import android.media.AudioDeviceInfo
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class LegacySpeakerRoutingTest {
    @Test fun legacySpeakerRespectsConnectedAudioOutputs() {
        val builtIn = listOf(AudioDeviceInfo.TYPE_BUILTIN_EARPIECE, AudioDeviceInfo.TYPE_BUILTIN_SPEAKER)
        assertTrue(useLegacySpeaker(builtIn))
        assertFalse(useLegacySpeaker(emptyList()))
        for (external in listOf(AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_WIRED_HEADPHONES,
            AudioDeviceInfo.TYPE_USB_HEADSET, AudioDeviceInfo.TYPE_USB_DEVICE, AudioDeviceInfo.TYPE_BLUETOOTH_SCO,
            AudioDeviceInfo.TYPE_BLUETOOTH_A2DP, AudioDeviceInfo.TYPE_HEARING_AID)) {
            assertFalse("External audio output $external", useLegacySpeaker(builtIn + external))
        }
    }
}
