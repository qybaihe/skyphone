package com.skyphone.overlay.service

import android.media.AudioDeviceInfo
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class VoiceAudioSessionTest {
    @Test fun legacySpeakerRespectsConnectedAudioOutputs() {
        val builtIn = listOf(AudioDeviceInfo.TYPE_BUILTIN_EARPIECE, AudioDeviceInfo.TYPE_BUILTIN_SPEAKER)
        assertTrue(useLegacySpeaker(builtIn))
        assertFalse(useLegacySpeaker(emptyList()))
        for (external in listOf(AudioDeviceInfo.TYPE_WIRED_HEADSET, AudioDeviceInfo.TYPE_WIRED_HEADPHONES,
            AudioDeviceInfo.TYPE_USB_HEADSET, AudioDeviceInfo.TYPE_USB_DEVICE, AudioDeviceInfo.TYPE_BLUETOOTH_SCO,
            AudioDeviceInfo.TYPE_BLUETOOTH_A2DP, AudioDeviceInfo.TYPE_HEARING_AID)) {
            assertFalse(useLegacySpeaker(builtIn + external))
        }
    }

    private class FakeOps : VoiceAudioOps {
        val calls = mutableListOf<String>()
        var muted = false
        var focusGranted = true
        val failOn = mutableSetOf<String>()

        private fun step(name: String) {
            calls += name
            if (name in failOn) throw IllegalStateException("$name failed")
        }

        override fun isMicrophoneMuted(): Boolean {
            calls += "isMuted"
            return muted
        }
        override fun requestFocus(): Boolean {
            calls += "requestFocus"
            return focusGranted
        }
        override fun abandonFocus() = step("abandonFocus")
        override fun setModeInCommunication() = step("modeInComm")
        override fun setModeNormal() = step("modeNormal")
        override fun registerDeviceCallback() = step("register")
        override fun unregisterDeviceCallback() = step("unregister")
        override fun route() = step("route")
        override fun clearCommunicationDevice() = step("clearDevice")
    }

    @Test fun startAcquiresRouteAndCloseReleasesEverythingInOrder() {
        val ops = FakeOps()
        val session = VoiceAudioSession(ops)

        session.start()
        assertTrue(session.active)
        assertEquals(listOf("isMuted", "requestFocus", "modeInComm", "register", "route"), ops.calls)

        ops.calls.clear()
        session.close()
        assertFalse(session.active)
        assertEquals(listOf("unregister", "clearDevice", "modeNormal", "abandonFocus"), ops.calls)
    }

    @Test fun repeatedStartAndCloseAreIdempotent() {
        val ops = FakeOps()
        val session = VoiceAudioSession(ops)

        session.close()
        assertTrue(ops.calls.isEmpty())

        session.start()
        session.start()
        assertEquals(1, ops.calls.count { it == "requestFocus" })
        assertEquals(1, ops.calls.count { it == "register" })

        ops.calls.clear()
        session.close()
        session.close()
        assertEquals(listOf("unregister", "clearDevice", "modeNormal", "abandonFocus"), ops.calls)
    }

    @Test fun closeRestoresModeAndAbandonsFocusEvenWhenEarlierStepsThrow() {
        val ops = FakeOps()
        val session = VoiceAudioSession(ops)
        session.start()
        ops.calls.clear()
        ops.failOn += setOf("unregister", "clearDevice")

        session.close()

        assertFalse(session.active)
        assertEquals(listOf("unregister", "clearDevice", "modeNormal", "abandonFocus"), ops.calls)
    }

    @Test fun registerFailureDuringStartRollsBackModeAndFocusWithoutUnregistering() {
        val ops = FakeOps()
        ops.failOn += "register"
        val session = VoiceAudioSession(ops)

        assertThrows(IllegalStateException::class.java) { session.start() }

        assertFalse(session.active)
        assertEquals(
            listOf("isMuted", "requestFocus", "modeInComm", "register", "clearDevice", "modeNormal", "abandonFocus"),
            ops.calls,
        )
    }

    @Test fun routeFailureDuringStartUnregistersAndRestoresModeAndFocus() {
        val ops = FakeOps()
        ops.failOn += "route"
        val session = VoiceAudioSession(ops)

        assertThrows(IllegalStateException::class.java) { session.start() }

        assertFalse(session.active)
        assertEquals(
            listOf(
                "isMuted", "requestFocus", "modeInComm", "register", "route",
                "unregister", "clearDevice", "modeNormal", "abandonFocus",
            ),
            ops.calls,
        )
    }

    @Test fun deniedFocusOrMutedMicLeavesNothingHeld() {
        val denied = FakeOps().apply { focusGranted = false }
        val deniedSession = VoiceAudioSession(denied)
        assertThrows(IllegalStateException::class.java) { deniedSession.start() }
        assertFalse(deniedSession.active)
        deniedSession.close()
        assertEquals(listOf("isMuted", "requestFocus"), denied.calls)

        val muted = FakeOps().apply { muted = true }
        val mutedSession = VoiceAudioSession(muted)
        assertThrows(IllegalStateException::class.java) { mutedSession.start() }
        assertFalse(mutedSession.active)
        mutedSession.close()
        assertEquals(listOf("isMuted"), muted.calls)
    }

    @Test fun deviceCallbackAfterCloseDoesNotReRoute() {
        val ops = FakeOps()
        val session = VoiceAudioSession(ops)
        session.start()
        session.close()
        ops.calls.clear()

        session.route()
        assertTrue(ops.calls.isEmpty())

        session.start()
        ops.calls.clear()
        ops.failOn += "route"
        session.route()
        assertEquals(listOf("route"), ops.calls)
    }
}
