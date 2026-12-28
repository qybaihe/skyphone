package com.skyphone.overlay.service

import android.media.AudioManager
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class VoiceAudioSessionTest {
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

    @Test fun mixedSessionChecksMicButNeverAcquiresOrRestoresAnExternalRoute() {
        val ops = FakeOps().apply { focusGranted = false }
        val session = VoiceAudioSession(ops, coexist = true)
        repeat(2) {
            session.start()
            session.start()
            assertTrue(session.active)
            assertFalse(session.ownsFocus)
            session.route()
            session.close()
            session.close()
            session.route()
            assertFalse(session.active)
            assertFalse(session.ownsFocus)
        }
        assertEquals(listOf("isMuted", "isMuted"), ops.calls)
    }

    @Test fun mixedModeStillRejectsSystemMute() {
        val ops = FakeOps().apply { muted = true }
        val session = VoiceAudioSession(ops, coexist = true)
        assertThrows(IllegalStateException::class.java) { session.start() }
        assertFalse(session.active)
        session.close()
        assertEquals(listOf("isMuted"), ops.calls)
    }

    @Test fun onlyTheDefaultRouteCanDuckDuringLocalSpeech() {
        for (mixed in listOf(false, true)) {
            val session = VoiceAudioSession(FakeOps(), coexist = mixed)
            assertFalse(session.shouldDuck(muted = false, speaking = true))
            session.start()
            assertEquals(!mixed, session.ownsFocus)
            for (muted in listOf(false, true)) for (speaking in listOf(false, true)) {
                assertEquals(!mixed && !muted && speaking, session.shouldDuck(muted, speaking))
            }
            session.close()
            assertFalse(session.shouldDuck(muted = false, speaking = true))
            assertFalse(session.ownsFocus)
        }
    }

    @Test fun normalPlaybackIsNotACallButMixedModeMustYieldToCallRoutes() {
        assertFalse(VoiceAudio.callInMixedMode(AudioManager.MODE_NORMAL))
        for (mode in listOf(AudioManager.MODE_RINGTONE, AudioManager.MODE_IN_CALL,
                AudioManager.MODE_IN_COMMUNICATION, AudioManager.MODE_CALL_SCREENING,
                AudioManager.MODE_CALL_REDIRECT, AudioManager.MODE_COMMUNICATION_REDIRECT)) {
            assertTrue(VoiceAudio.callInMixedMode(mode))
        }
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
