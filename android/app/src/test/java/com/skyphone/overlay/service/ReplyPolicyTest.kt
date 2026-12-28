package com.skyphone.overlay.service

import com.skyphone.overlay.service.ReplyPolicy.Decision.*
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.util.Locale

class ReplyPolicyTest {
    private val gate = ReplyPolicy()
    private fun label(text: String = "五") = JSONObject().put("type", "computer.label").put("text", text)
    private fun clear() = JSONObject().put("type", "computer.annotations.clear")

    @Test fun oneFinalCaptionWaitsThenIsConsumedExactlyOnce() {
        assertEquals(QUEUE, gate.rendered("a", label("  答案是\n五  "), 100))
        assertNull(gate.take(100 + ReplyPolicy.WAIT_MS - 1))
        assertEquals("答案是 五", gate.take(100 + ReplyPolicy.WAIT_MS))
        assertNull(gate.take(3_500))
    }

    @Test fun neverReadDraftsOrKeyboardInputOrDrawingCommands() {
        assertEquals(IGNORE, gate.rendered("draft:x", label(), 15))
        for (type in listOf("computer.text", "computer.rect", "computer.move", "computer.drawing", "label")) {
            assertEquals(IGNORE, gate.rendered("k", label().put("type", type), 20))
        }
        assertNull(gate.take(750))
    }

    @Test fun emptyAndMalformedLabelsAreIgnored() {
        assertEquals(IGNORE, gate.rendered("1", label("").put("text", JSONObject.NULL), 0))
        assertEquals(IGNORE, gate.rendered("2", label("").put("text", JSONObject()), 50))
        assertEquals(IGNORE, gate.rendered("3", label("  \n  "), 60))
        assertNull(gate.take(1_000))
    }

    @Test fun speechAlreadyInProgressSuppressesLocalPlayback() {
        gate.remoteSpeech(1_000)
        gate.remoteSpeech(2_000)
        assertEquals(IGNORE, gate.rendered("a", label(), 3_999))
        assertNull(gate.take(4_800))
        assertEquals(QUEUE, gate.rendered("b", label(), 5_000))
    }

    @Test fun cloudAfterCaptionCancelsPendingLocalReadout() {
        gate.rendered("a", label(), 0)
        gate.remoteSpeech(ReplyPolicy.WAIT_MS - 1)
        assertNull(gate.take(ReplyPolicy.WAIT_MS))
        assertNull(gate.take(3_500))
    }

    @Test fun onlyLatestFinalReadWhenRevisedDuringDelay() {
        gate.rendered("a", label(), 100)
        assertEquals(QUEUE, gate.rendered("b", label("更正"), 270))
        assertNull(gate.take(810))
        assertEquals("更正", gate.take(1_000))
    }

    @Test fun duplicateCommandAndShortBurstOfSameCaptionNotReadAgain() {
        gate.rendered("one", label(), 0)
        assertEquals("五", gate.take(700))
        gate.finished()
        assertEquals(IGNORE, gate.rendered("two", label(), 710))
        assertEquals(IGNORE, gate.rendered("one", label(), 4_300))
        assertEquals(QUEUE, gate.rendered("later", label(), 4_400))
        assertEquals("五", gate.take(5_100))
    }

    @Test fun noRestartWhileAlreadyReadingALongReplyEvenWithAnotherId() {
        assertEquals(QUEUE, gate.rendered("one", label(), 0))
        assertEquals("五", gate.take(700))
        assertEquals(IGNORE, gate.rendered("two", label(), 4_300))
        assertNull(gate.take(5_100))
        gate.finished()
        assertEquals(QUEUE, gate.rendered("three", label(), 6_300))
    }

    @Test fun aNewTurnDropsOldPlaybackWithoutBlockingAnIntentionalRepeat() {
        gate.rendered("a", label(), 20)
        gate.remoteSpeech(120)
        gate.newTurn()
        assertNull(gate.take(900))
        assertEquals(IGNORE, gate.rendered("a", label(), 901))
        assertEquals(QUEUE, gate.rendered("b", label(), 903))
        assertEquals("五", gate.take(1_660))
        gate.newTurn()
        assertEquals(QUEUE, gate.rendered("c", label(), 1_680))
    }

    @Test fun malformedPacketDoesNotConsumeAValidId() {
        assertEquals(IGNORE, gate.rendered("a", label(""), 1))
        assertEquals(QUEUE, gate.rendered("a", label("五"), 2))
        assertEquals("五", gate.take(900))
    }

    @Test fun delayedCloudEventsCannotShortenTheGuard() {
        gate.remoteSpeech(2_000)
        gate.remoteSpeech(1_000)
        assertEquals(IGNORE, gate.rendered("a", label(), 3_999))
        assertEquals(QUEUE, gate.rendered("b", label(), 4_000))
    }

    @Test fun clearedDrawingDoesNotSpeakAndUnrelatedClearDoesNotCancel() {
        gate.rendered("one", label().put("drawing_id", "x"), 1)
        assertEquals(IGNORE, gate.rendered("clear", clear().put("drawing_id", "y"), 100))
        assertEquals("五", gate.take(1_001))
        gate.rendered("two", label("六").put("drawing_id", "x"), 1_002)
        assertEquals(STOP, gate.rendered("clear2", clear().put("drawing_id", "x"), 1_005))
        assertNull(gate.take(2_000))
        gate.rendered("three", label("七"), 2_050)
        assertEquals(STOP, gate.rendered("", JSONObject().put("type", "computer.clear"), 2_055))
        assertNull(gate.take(3_000))
    }

    @Test fun cancelOrLateEngineCannotReplayStaleText() {
        gate.rendered("a", label(), 100)
        gate.cancel()
        assertNull(gate.take(1_000))
        gate.rendered("b", label(), 1_100)
        assertNull(gate.take(1_101 + ReplyPolicy.EXPIRY_MS))
    }

    @Test fun readoutHasBoundAndDoesNotSplitSurrogatePairs() {
        val prefix = "字".repeat(ReplyPolicy.MAX_CHARS - 1)
        gate.rendered("a", label(prefix + "🌏结束"), 1)
        assertEquals(prefix + "…", gate.take(800))
    }

    private val local = ReplyVoice("local", Locale.CHINA, network = false, missing = false, quality = 200)

    @Test fun neverUsesNetworkMissingOrWrongLocaleVoiceEvenIfDefault() {
        val excluded = listOf(local.copy(name = "remote", network = true), local.copy(missing = true),
            local.copy(locale = Locale.US), local.copy(name = ""))
        assertTrue(ReplyVoice.ranked(excluded, "remote").isEmpty())
        assertEquals(listOf(local), ReplyVoice.ranked(excluded + local, "remote"))
    }

    @Test fun localMandarinPreferChinaThenConfiguredVoiceThenQuality() {
        val hk = local.copy(name = "hk", locale = Locale.forLanguageTag("zh-HK"), quality = 500)
        val cn = local.copy(name = "cn", locale = Locale.forLanguageTag("cmn-Hans-CN"), quality = 100)
        val all = listOf(hk, cn, local)
        assertEquals(listOf(cn, local, hk), ReplyVoice.ranked(all, "cn"))
        assertEquals(listOf(local, cn, hk), ReplyVoice.ranked(all, null))
    }
}
