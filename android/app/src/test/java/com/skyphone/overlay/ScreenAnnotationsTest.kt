package com.skyphone.overlay

import com.skyphone.overlay.capture.ScreenGeometry
import com.skyphone.overlay.input.CommandExecutor
import com.skyphone.overlay.marks.MarkProtocol
import com.skyphone.overlay.marks.MarkStream
import com.skyphone.overlay.net.SkydiveApi
import com.skyphone.overlay.service.ReconnectPolicy
import com.skyphone.overlay.webrtc.RemoteCommandUpdate
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test

class ScreenAnnotationsTest {
    private fun item(op: String, id: String = "a") = JSONObject().put("op", op).put("command_id", id)

    @Test fun drawingNegotiationRequiresAnAvailableWindow() {
        val off = SkydiveApi.buildHandshakeBody("sdp").getJSONObject("session")
        assertEquals(0, off.getJSONObject("computer").getJSONArray("previews").length())
        assertEquals(SkydiveApi.ANDROID_SESSION_CONTEXT, off.getString("context"))
        val on = SkydiveApi.buildHandshakeBody("sdp", marks = true).getJSONObject("session")
        assertTrue(on.getString("context").startsWith(SkydiveApi.ANDROID_SESSION_CONTEXT + " "))
        assertEquals("relative", on.getJSONObject("computer").getJSONObject("timing").getString("sleep_mode"))
        val computer = on.getJSONObject("computer")
        assertEquals("label_text", computer.getJSONArray("previews").getString(0))
        val advertised = computer.getJSONObject("drawing").getJSONArray("supported")
        for (i in 0 until advertised.length()) {
            assertTrue(MarkProtocol.supports("computer." + advertised.getString(i)))
        }
        assertFalse(MarkProtocol.supports("computer.text"))
        assertFalse(MarkProtocol.supports("computer.click"))
        assertTrue(MarkProtocol.supports("computer.annotations.clear"))
        assertTrue("annotations.clear" in MarkProtocol.types)
        assertTrue("clear" in MarkProtocol.types)
    }

    @Test fun previewIsReplacedByFinalLabelAndClearedById() {
        val stream = MarkStream()
        val preview = JSONObject("""{"at":[10,20]}""")
        assertNull(stream.preview(item("begin").put("command_type", "computer.label").put("preview", preview)))
        val first = stream.preview(item("delta").put("append", "长"))!!
        val last = stream.preview(item("delta").put("field", "text").put("append", "度"))!!
        assertEquals("长", first.getJSONObject("cmd").getString("text"))
        assertEquals("长度", last.getJSONObject("cmd").getString("text"))
        assertEquals(20, last.getJSONObject("cmd").getJSONArray("at").getInt(1))
        val mark = stream.ready("a", JSONObject("""{"type":"computer.label","drawing_id":"d","text":"长度"}"""))!!
        assertEquals("draft:a", mark.getString("remove"))
        assertEquals("d", mark.getString("id"))
        assertNull(stream.preview(item("delta").put("append", "late")))
        val clear = stream.ready("b", JSONObject("""{"type":"computer.annotations.clear","drawing_id":"d"}"""))!!
        assertEquals("d", clear.getJSONObject("cmd").getString("drawing_id"))
    }

    @Test fun typingPreviewsAreNeverDrawnAndCancelDropsDrafts() {
        val stream = MarkStream()
        assertNull(stream.preview(item("begin").put("command_type", "computer.text")))
        assertNull(stream.preview(item("delta").put("append", "private")))
        assertNull(stream.ready("a", JSONObject("""{"type":"computer.text","text":"input"}""")))
        stream.preview(item("begin").put("command_type", "computer.label"))
        assertEquals("draft:a", stream.preview(item("cancelled"))!!.getString("remove"))
        assertNull(stream.preview(item("delta").put("append", "late")))
        stream.preview(item("begin").put("command_type", "computer.label"))
        stream.ready("b", JSONObject("""{"type":"computer.clear"}"""))
        assertNull(stream.preview(item("delta").put("append", "late")))
    }

    @Test fun unsupportedDrawingsFailWithoutInputOrFalseSuccess() = runBlocking {
        val executor = CommandExecutor(
            geometryProvider = { ScreenGeometry(1140, 2616, 460, 1056, 0) },
            overlayBoundsProvider = { null },
            backendProvider = { error("unexpected physical input") },
            elapsedClock = { 1L },
            wallClock = { 1000L },
        )
        val commands = listOf("ink", "drawing.stroke", "annotations.unknown", "label", "clear").map {
            RemoteCommandUpdate(it, "ready", null, JSONObject().put("type", "computer.$it"))
        }
        val batch = executor.executeBatch(commands, 0L)
        assertEquals(0, batch.physicalActions)
        for (result in batch.results) {
            assertEquals("failed", result.getString("status"))
            assertEquals("unsupported_drawing", result.getString("code"))
        }
    }

    @Test fun drawingAcksDoNotInvokeInput() = runBlocking {
        val rendered = mutableListOf<String>()
        val executor = CommandExecutor(
            geometryProvider = { ScreenGeometry(1140, 2616, 460, 1056, 0) },
            overlayBoundsProvider = { null },
            backendProvider = { error("annotation attempted input") },
            elapsedClock = { 1L },
            wallClock = { 1000L },
            renderMark = { id, _ -> rendered.add(id); id != "bad" },
        )
        fun command(id: String, kind: String) =
            RemoteCommandUpdate(id, "ready", null, JSONObject().put("type", "computer.$kind"))
        val result = executor.executeBatch(listOf(command("a","circle"), command("b","label"), command("bad","box"), command("ink","ink"), command("clear","annotations.clear")), 0)
        assertEquals(listOf("a","b","bad","clear"), rendered)
        assertEquals(listOf("succeeded","succeeded","failed","failed","succeeded"), result.results.map { it.getString("status") })
        assertEquals(0, result.physicalActions)
    }

    @Test fun disablingAllAnnotationsMidSessionAcksInFlightDrawingsAndReenablingRestores() = runBlocking {
        var enabled = true
        var windowAttached = true
        val rendered = mutableListOf<String>()
        val executor = CommandExecutor(
            geometryProvider = { ScreenGeometry(1140, 2616, 460, 1056, 0) },
            overlayBoundsProvider = { null },
            backendProvider = { error("annotation attempted input") },
            elapsedClock = { 1L },
            wallClock = { 1000L },
            renderMark = { id, _ -> if (windowAttached) { rendered.add(id); true } else null },
            annotationsEnabled = { enabled },
        )
        fun command(id: String, kind: String) =
            RemoteCommandUpdate(id, "ready", null, JSONObject().put("type", "computer.$kind"))

        val before = executor.executeBatch(listOf(command("a", "label"), command("b", "box")), 0L)
        assertEquals(listOf("succeeded", "succeeded"), before.results.map { it.getString("status") })
        assertEquals(listOf("a", "b"), rendered)

        // Turning every display-content option off dismisses the window (renderMark -> null) and
        // asks for a peer replacement so the renegotiated session stops requesting drawings.
        enabled = false
        windowAttached = false
        assertTrue(ReconnectPolicy.needsAnnotationRenegotiation(
            sessionReady = true,
            handshakeInFlight = false,
            negotiatedMarks = true,
            windowAttached = false,
            annotationsEnabled = false,
        ))
        val during = executor.executeBatch(
            listOf(
                command("c", "label"), command("d", "box"), command("e", "circle"),
                command("f", "clear"), command("g", "annotations.clear"),
            ),
            0L,
        )
        assertTrue(during.results.all { it.getString("status") == "succeeded" && !it.has("code") })
        assertEquals(listOf("a", "b"), rendered)
        assertEquals(0, during.physicalActions)

        val unknown = executor.executeBatch(
            listOf(command("h", "ink"), command("i", "drawing.stroke"), command("j", "annotations.unknown")),
            0L,
        )
        assertTrue(unknown.results.all {
            it.getString("status") == "failed" && it.getString("code") == "unsupported_drawing"
        })

        enabled = true
        windowAttached = true
        assertTrue(ReconnectPolicy.needsAnnotationRenegotiation(
            sessionReady = true,
            handshakeInFlight = false,
            negotiatedMarks = false,
            windowAttached = true,
            annotationsEnabled = true,
        ))
        val after = executor.executeBatch(listOf(command("k", "label"), command("l", "box")), 0L)
        assertEquals(listOf("succeeded", "succeeded"), after.results.map { it.getString("status") })
        assertEquals(listOf("a", "b", "k", "l"), rendered)
    }

    @Test fun enabledAnnotationsWithoutWindowStillFailUnsupportedDrawing() = runBlocking {
        val executor = CommandExecutor(
            geometryProvider = { ScreenGeometry(1140, 2616, 460, 1056, 0) },
            overlayBoundsProvider = { null },
            backendProvider = { error("annotation attempted input") },
            elapsedClock = { 1L },
            wallClock = { 1000L },
            renderMark = { _, _ -> null },
            annotationsEnabled = { true },
        )
        val batch = executor.executeBatch(
            listOf("label", "box", "clear").map {
                RemoteCommandUpdate(it, "ready", null, JSONObject().put("type", "computer.$it"))
            },
            0L,
        )
        for (result in batch.results) {
            assertEquals("failed", result.getString("status"))
            assertEquals("unsupported_drawing", result.getString("code"))
        }
    }

    @Test fun partialDisableKeepsNegotiationAndNoopsOnlyHiddenKind() = runBlocking {
        var text = true
        var shapes = true
        val rendered = mutableListOf<String>()
        // Mirrors MarkWindow.accept(): a hidden kind is dropped with success while the window stays up.
        val executor = CommandExecutor(
            geometryProvider = { ScreenGeometry(1140, 2616, 460, 1056, 0) },
            overlayBoundsProvider = { null },
            backendProvider = { error("annotation attempted input") },
            elapsedClock = { 1L },
            wallClock = { 1000L },
            renderMark = { id, cmd ->
                val kind = cmd.optString("type")
                val visible = if (kind == "computer.label") text else shapes
                if (visible || kind.endsWith(".clear")) rendered.add(id)
                true
            },
            annotationsEnabled = { text || shapes },
        )

        shapes = false
        assertFalse(ReconnectPolicy.needsAnnotationRenegotiation(
            sessionReady = true,
            handshakeInFlight = false,
            negotiatedMarks = true,
            windowAttached = true,
            annotationsEnabled = text || shapes,
        ))
        val shapesOff = executor.executeBatch(
            listOf(
                RemoteCommandUpdate("box", "ready", null, JSONObject("""{"type":"computer.box"}""")),
                RemoteCommandUpdate("label", "ready", null, JSONObject("""{"type":"computer.label","text":"tap here"}""")),
            ),
            0L,
        )
        assertEquals(listOf("succeeded", "succeeded"), shapesOff.results.map { it.getString("status") })
        assertEquals(listOf("label"), rendered)

        // Turning text off as well (dock-only window) now drops annotation capability altogether.
        text = false
        assertTrue(ReconnectPolicy.needsAnnotationRenegotiation(
            sessionReady = true,
            handshakeInFlight = false,
            negotiatedMarks = true,
            windowAttached = true,
            annotationsEnabled = text || shapes,
        ))
    }
}
