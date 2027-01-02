package com.skyphone.overlay.service

import com.skyphone.overlay.ui.SessionStatus
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TextCommandTest {
    @Test fun trimsOuterWhitespaceAndKeepsInteriorLines() {
        assertEquals("", TextCommand.normalize(null))
        assertEquals("", TextCommand.normalize(" \t\r\n "))
        assertEquals("Open Settings", TextCommand.normalize("  Open Settings\n"))
        assertEquals("line one\nline two", TextCommand.normalize("\nline one\nline two  "))
        assertEquals("打开 设置", TextCommand.normalize("　打开 设置　"))
    }

    @Test fun rejectsEmptyAndOverlongDraftsAtExactBoundary() {
        assertEquals(TextCommand.Draft.EMPTY, TextCommand.check(null))
        assertEquals(TextCommand.Draft.EMPTY, TextCommand.check(""))
        assertEquals(TextCommand.Draft.EMPTY, TextCommand.check("   \n\t "))
        assertEquals(TextCommand.Draft.OK, TextCommand.check("a"))
        assertEquals(TextCommand.Draft.OK, TextCommand.check("x".repeat(TextCommand.MAX_CHARS)))
        assertEquals(TextCommand.Draft.TOO_LONG, TextCommand.check("x".repeat(TextCommand.MAX_CHARS + 1)))
        // Outer whitespace does not count toward the limit, but interior newlines do.
        assertEquals(TextCommand.Draft.OK, TextCommand.check("  " + "汉".repeat(TextCommand.MAX_CHARS) + "  "))
        assertEquals(TextCommand.Draft.TOO_LONG, TextCommand.check("a\n".repeat(TextCommand.MAX_CHARS / 2) + "b"))
    }

    @Test fun onlyReadySessionWithOpenChannelCanSend() {
        for (status in SessionStatus.entries) {
            for (open in listOf(false, true)) {
                val expected = open && (status == SessionStatus.CONNECTED || status == SessionStatus.EXECUTING)
                assertEquals("status=$status open=$open", expected, TextCommand.canSend(status, open))
            }
        }
        assertFalse(TextCommand.canSend(SessionStatus.CONNECTING, true))
        assertFalse(TextCommand.canSend(SessionStatus.DISCONNECTED, true))
        assertFalse(TextCommand.canSend(SessionStatus.ERROR, true))
        assertFalse(TextCommand.canSend(SessionStatus.CONNECTED, false))
        assertFalse(TextCommand.canSend(SessionStatus.EXECUTING, false))
    }

    @Test fun micMuteAndVoicePauseNeverGateTypedCommands() {
        for (muted in listOf(false, true)) {
            for (paused in listOf(false, true)) {
                val state = SessionState(SessionStatus.CONNECTED, muted = muted, voicePaused = paused)
                assertTrue(TextCommand.canSend(state.status, channelOpen = true))
            }
        }
    }
}
