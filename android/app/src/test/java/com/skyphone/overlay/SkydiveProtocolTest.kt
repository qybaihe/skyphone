package com.skyphone.overlay

import com.skyphone.overlay.net.SkydiveApi
import com.skyphone.overlay.webrtc.SkydiveRtcClient
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class SkydiveProtocolTest {
    @Test
    fun speedTierResolvesToExpectedModel() {
        assertEquals(SkydiveApi.DEFAULT_MODEL, SkydiveApi.resolveModel(null))
        assertEquals("sd-fast", SkydiveApi.resolveModel("default"))
        assertEquals("sd-ultrafast", SkydiveApi.resolveModel("ultrafast"))
        assertEquals("sd-ultrafast", SkydiveApi.resolveModel("FASTEST"))
        assertEquals("sd-custom", SkydiveApi.resolveModel("ultrafast", " sd-custom "))
    }

    @Test
    fun handshakeBodyMatchesDesktopProtocolForBothTiers() {
        for ((tier, expectedModel) in listOf("default" to "sd-fast", "ultrafast" to "sd-ultrafast")) {
            val body = SkydiveApi.buildHandshakeBody(
                offerSdp = "v=0\r\n",
                model = SkydiveApi.resolveModel(tier),
                reasoningEffort = "low",
            )
            val session = body.getJSONObject("session")
            assertEquals("skydive", session.getString("type"))
            assertEquals(expectedModel, session.getString("model"))
            val context = session.getString("context")
            for (needle in listOf(
                "Android phone screen",
                "Left click = tap",
                "right click = long-press",
                "Esc = Android Back",
                "Home = Android Home",
                "no macOS menu bar",
                "symbolic hotkeys",
                "wait for the screen to change",
                "status bar, navigation bar",
                "floating overlay bubble",
                "video-frame pixels",
            )) {
                assertTrue("context missing $needle", context.contains(needle))
            }
            val computer = session.getJSONObject("computer")
            assertEquals("macos", computer.getString("platform"))
            assertEquals("low", computer.getString("reasoning_effort"))
            val extensions = computer.getJSONArray("command_extensions")
            assertEquals(1, extensions.length())
            assertEquals("hangup", extensions.getString(0))
            val timing = computer.getJSONObject("timing")
            assertEquals("relative", timing.getString("sleep_mode"))
            assertTrue(timing.getBoolean("client_monotonic"))
            assertEquals(true, timing.get("client_action_freshness"))
            assertEquals(0, computer.getJSONObject("drawing").getJSONArray("supported").length())
            val keyboard = computer.getJSONObject("keyboard")
            assertEquals(0, keyboard.getJSONArray("keys").length())
            assertEquals(0, keyboard.getJSONArray("symbolic_hotkeys").length())
            assertEquals("webrtc", body.getJSONObject("transport").getString("type"))
            assertEquals("v=0\r\n", body.getJSONObject("transport").getString("sdp"))
            assertFalse(body.getJSONObject("transport").has("timestamp_ms"))
        }
    }

    @Test
    fun sessionCloseAndCommandResultsMatchWireSchema() {
        val close = SkydiveRtcClient.buildSessionClose("evt-close")
        assertEquals("session.close", close.getString("type"))
        assertEquals("evt-close", close.getString("event_id"))
        assertEquals(2, close.length())
        assertFalse(close.has("reason"))

        val item = JSONObject()
            .put("command_id", "cmd_1")
            .put("status", "succeeded")
            .put("timestamp", 1_797_900_000_000.0)
        val payload = SkydiveRtcClient.buildCommandResultsPayload(
            results = listOf(item),
            heldModifiers = listOf("ctrl", "shift"),
            eventId = "evt-ack",
        )
        assertEquals("computer.command.results", payload.getString("type"))
        assertEquals("evt-ack", payload.getString("event_id"))
        assertFalse(payload.has("batch_seq"))
        val held = payload.getJSONArray("held_modifiers")
        assertEquals(2, held.length())
        assertEquals("ctrl", held.getString(0))
        assertEquals("shift", held.getString(1))
        val first = payload.getJSONArray("results").getJSONObject(0)
        assertFalse(first.has("held_modifiers"))
        assertFalse(first.has("timestamp_ms"))

        val emptyHeld = SkydiveRtcClient.buildCommandResultsPayload(listOf(item), emptyList())
        assertEquals(0, emptyHeld.getJSONArray("held_modifiers").length())
    }

    @Test
    fun inputTextAppendMatchesDesktopWireSchema() {
        val msg = SkydiveRtcClient.buildInputTextAppend(
            text = "Open settings\nThen tap About",
            eventId = "event_0123456789abcdef0123456789abcdef",
            submissionId = "3f1c2d4e-5a6b-4c7d-8e9f-0a1b2c3d4e5f",
        )
        assertEquals(5, msg.length())
        assertEquals("input.text.append", msg.getString("type"))
        assertEquals("event_0123456789abcdef0123456789abcdef", msg.getString("event_id"))
        assertEquals("3f1c2d4e-5a6b-4c7d-8e9f-0a1b2c3d4e5f", msg.getString("submission_id"))
        assertEquals("Open settings\nThen tap About", msg.getString("text"))
        assertEquals("typed", msg.get("source"))

        val generated = SkydiveRtcClient.buildInputTextAppend("打开设置")
        assertEquals("打开设置", generated.getString("text"))
        assertEquals("typed", generated.getString("source"))
        val eventId = generated.getString("event_id")
        assertTrue("event_id=$eventId", Regex("^event_[0-9a-f]{32}$").matches(eventId))
        val submissionId = generated.getString("submission_id")
        assertTrue(
            "submission_id=$submissionId",
            Regex("^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$").matches(submissionId),
        )
        val second = SkydiveRtcClient.buildInputTextAppend("打开设置")
        assertFalse(eventId == second.getString("event_id"))
        assertFalse(submissionId == second.getString("submission_id"))
    }

    @Test
    fun modifierNormalizationAndSymbolicHotkeysMatchProtocol() {
        assertEquals("shift", SkydiveRtcClient.normalizeModifier("LEFT_SHIFT"))
        assertEquals("shift", SkydiveRtcClient.normalizeModifier("right-shift"))
        assertEquals("ctrl", SkydiveRtcClient.normalizeModifier("ControlLeft"))
        assertEquals("ctrl", SkydiveRtcClient.normalizeModifier("RIGHT_CONTROL"))
        assertEquals("option", SkydiveRtcClient.normalizeModifier("Alt"))
        assertEquals("cmd", SkydiveRtcClient.normalizeModifier("Command"))
        assertEquals("cmd", SkydiveRtcClient.normalizeModifier("meta"))
        assertNull(SkydiveRtcClient.normalizeModifier("left"))
        assertNull(SkydiveRtcClient.normalizeModifier("a"))

        assertEquals("ctrl+a", SkydiveRtcClient.symbolicHotkeyChord("select_all"))
        assertEquals("ctrl+c", SkydiveRtcClient.symbolicHotkeyChord("copy"))
        assertEquals("ctrl+x", SkydiveRtcClient.symbolicHotkeyChord("cut"))
        assertEquals("ctrl+v", SkydiveRtcClient.symbolicHotkeyChord("paste"))
        assertEquals("ctrl+z", SkydiveRtcClient.symbolicHotkeyChord("undo"))
        assertEquals("ctrl+shift+z", SkydiveRtcClient.symbolicHotkeyChord("redo"))
        assertEquals("ctrl+shift+z", SkydiveRtcClient.symbolicHotkeyChord("undo", listOf("shift")))
        assertNull(SkydiveRtcClient.symbolicHotkeyChord("unknown"))
        assertNull(SkydiveRtcClient.symbolicHotkeyChord("copy", listOf("option")))

        assertEquals("ctrl+a", SkydiveRtcClient.editorChord("a", listOf("ctrl")))
        assertEquals("ctrl+shift+z", SkydiveRtcClient.editorChord("ctrl+y", emptyList()))
        assertEquals("ctrl+shift+z", SkydiveRtcClient.editorChord("cmd+shift+z", emptyList()))
        assertNull(SkydiveRtcClient.editorChord("ctrl+q", emptyList()))
        assertNull(SkydiveRtcClient.editorChord("enter", emptyList()))
    }
}
