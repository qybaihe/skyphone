package com.skyphone.overlay.webrtc

import org.junit.Assert.*
import org.junit.Test

class SpeakerGateTest {
    @Test fun speakingAndPeerReplacementCannotUndoManualSilence() {
        val gate = SpeakerGate()
        assertFalse(gate.blocked)
        gate.silent = true
        for (duck in listOf(true, false, true, false)) {
            gate.ducked = duck
            assertTrue(gate.blocked)
        }
        gate.silent = false
        assertFalse(gate.blocked)
    }

    @Test fun unmutingDoesNotOverrideAnActiveDuck() {
        val gate = SpeakerGate()
        gate.ducked = true
        gate.silent = true
        gate.silent = false
        assertTrue(gate.blocked)
        gate.ducked = false
        assertFalse(gate.blocked)
    }

    @Test fun silenceDuckAndFocusPauseEachBlockIndependently() {
        for (silent in listOf(false, true)) for (ducked in listOf(false, true))
            for (paused in listOf(false, true)) {
                val gate = SpeakerGate()
                gate.silent = silent
                gate.ducked = ducked
                gate.playbackPaused = paused
                assertEquals(silent || ducked || paused, gate.blocked)
            }
    }

    @Test fun focusRecoveryCannotUndoManualSilenceAndSpeechEndCannotUndoFocusPause() {
        val gate = SpeakerGate()
        gate.silent = true
        gate.playbackPaused = true
        gate.playbackPaused = false
        assertTrue(gate.blocked)
        gate.silent = false
        assertFalse(gate.blocked)

        gate.playbackPaused = true
        gate.ducked = true
        gate.ducked = false
        assertTrue(gate.blocked)
        gate.silent = true
        gate.playbackPaused = false
        assertTrue(gate.blocked)
        gate.silent = false
        assertFalse(gate.blocked)
    }
}
