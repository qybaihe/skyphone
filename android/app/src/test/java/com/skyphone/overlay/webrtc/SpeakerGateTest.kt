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
}
