package com.skyphone.overlay.service

import android.media.AudioManager
import com.skyphone.overlay.ui.SessionStatus
import kotlinx.coroutines.flow.MutableStateFlow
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

    @Test fun focusChangesAreObservableWithoutAConnectionChange() {
        for (status in listOf(SessionStatus.CONNECTED, SessionStatus.EXECUTING)) {
            val state = MutableStateFlow(SessionState(status))
            state.value = SessionState(status, muted = true)
            assertTrue(state.value.muted)
            lateinit var audio: VoiceAudioSession
            audio = VoiceAudioSession(FakeOps()) {
                state.value = SessionState(status, state.value.muted, audio.paused)
            }
            audio.start()
            audio.onFocusChange(AudioManager.AUDIOFOCUS_LOSS)
            assertTrue(state.value.voicePaused)
            assertTrue(audio.resume())
            assertFalse(state.value.voicePaused)
            assertTrue(state.value.muted)
            audio.close()
        }
    }

    @Test fun transientLossAndDuckingPauseOnlyVoiceUntilGain() {
        for (loss in listOf(AudioManager.AUDIOFOCUS_LOSS_TRANSIENT, AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK)) {
            val ops = FakeOps()
            var changes = 0
            val session = VoiceAudioSession(ops) { changes++ }
            session.start()
            ops.calls.clear()

            session.onFocusChange(loss)
            session.onFocusChange(loss)
            assertTrue(session.active)
            assertTrue(session.paused)
            assertEquals(1, changes)
            session.onFocusChange(AudioManager.AUDIOFOCUS_GAIN)
            assertFalse(session.paused)
            assertEquals(2, changes)
            assertTrue(ops.calls.isEmpty())
        }
    }

    @Test fun permanentLossRequiresSuccessfulManualResumeEvenAfterTransientLoss() {
        val ops = FakeOps()
        var changes = 0
        val session = VoiceAudioSession(ops) { changes++ }
        session.start()
        session.onFocusChange(AudioManager.AUDIOFOCUS_LOSS_TRANSIENT)
        session.onFocusChange(AudioManager.AUDIOFOCUS_LOSS)
        session.onFocusChange(AudioManager.AUDIOFOCUS_GAIN)
        assertTrue(session.active)
        assertTrue(session.paused)
        ops.focusGranted = false
        assertFalse(session.resume())
        ops.focusGranted = true
        ops.muted = true
        assertFalse(session.resume())
        assertTrue(session.paused)
        assertEquals(1, changes)

        ops.muted = false
        assertTrue(session.resume())
        assertFalse(session.paused)
        assertEquals(2, changes)
        session.close()
        assertEquals(1, ops.calls.count { it == "abandonFocus" })
    }

    @Test fun closingWhilePausedIgnoresLateGainAndResume() {
        val ops = FakeOps()
        var changes = 0
        val session = VoiceAudioSession(ops) { changes++ }
        session.start()
        session.onFocusChange(AudioManager.AUDIOFOCUS_LOSS_TRANSIENT)
        session.close()
        ops.calls.clear()
        session.onFocusChange(AudioManager.AUDIOFOCUS_GAIN)
        assertFalse(session.resume())
        assertFalse(session.active)
        assertEquals(1, changes)
        assertTrue(ops.calls.isEmpty())
    }

    @Test fun ordinaryPlaybackAndOurOwnCommunicationRouteAreNotPhoneCalls() {
        assertFalse(isCallMode(AudioManager.MODE_NORMAL))
        assertFalse(isCallMode(AudioManager.MODE_IN_COMMUNICATION))
        assertTrue(isCallMode(AudioManager.MODE_RINGTONE))
        assertTrue(isCallMode(AudioManager.MODE_IN_CALL))
        assertTrue(isCallMode(AudioManager.MODE_CALL_SCREENING))
        assertTrue(isCallMode(AudioManager.MODE_CALL_REDIRECT))
        assertTrue(isCallMode(AudioManager.MODE_COMMUNICATION_REDIRECT))
    }

    @Test fun mixedModeIgnoresFocusCallbacksAndNeverPausesOrResumes() {
        val ops = FakeOps()
        var changes = 0
        val session = VoiceAudioSession(ops, coexist = true) { changes++ }
        session.start()
        for (change in listOf(AudioManager.AUDIOFOCUS_LOSS, AudioManager.AUDIOFOCUS_LOSS_TRANSIENT,
                AudioManager.AUDIOFOCUS_LOSS_TRANSIENT_CAN_DUCK, AudioManager.AUDIOFOCUS_GAIN)) {
            session.onFocusChange(change)
            assertFalse(session.paused)
        }
        assertFalse(session.resume())
        assertTrue(session.active)
        assertEquals(0, changes)
        session.close()
        assertEquals(listOf("isMuted"), ops.calls)
    }

    @Test fun closingAfterResumedPermanentLossStillReleasesEverythingInOrder() {
        val ops = FakeOps()
        val session = VoiceAudioSession(ops)
        session.start()
        session.onFocusChange(AudioManager.AUDIOFOCUS_LOSS)
        assertTrue(session.resume())
        assertTrue(session.ownsFocus)
        ops.calls.clear()

        session.close()
        assertFalse(session.active)
        assertEquals(listOf("unregister", "clearDevice", "modeNormal", "abandonFocus"), ops.calls)
    }

    @Test fun onlyMixedModeTreatsCommunicationModeAsAnExternalCall() {
        val calls = listOf(AudioManager.MODE_RINGTONE, AudioManager.MODE_IN_CALL,
            AudioManager.MODE_CALL_SCREENING, AudioManager.MODE_CALL_REDIRECT,
            AudioManager.MODE_COMMUNICATION_REDIRECT)
        for (coexist in listOf(false, true)) {
            assertFalse(VoiceAudio.isExternalCall(coexist, AudioManager.MODE_NORMAL))
            assertEquals(coexist, VoiceAudio.isExternalCall(coexist, AudioManager.MODE_IN_COMMUNICATION))
            for (mode in calls) assertTrue(VoiceAudio.isExternalCall(coexist, mode))
        }
    }
}
