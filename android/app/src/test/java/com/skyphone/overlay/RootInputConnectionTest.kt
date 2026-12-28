package com.skyphone.overlay

import android.view.MotionEvent
import com.skyphone.overlay.input.RootEvent
import com.skyphone.overlay.input.RootInputBackend
import com.skyphone.overlay.input.RootInputConnection
import com.skyphone.overlay.input.RootInputException
import com.skyphone.overlay.input.RootInputMain
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.DataInputStream
import java.io.DataOutputStream
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.awaitCancellation
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class RootInputConnectionTest {
    @Test
    fun `events round trip through fixed binary encoding`() {
        val events = listOf(
            RootEvent.Key(66, 0x1000),
            RootEvent.Touch(0, 1.5f, -2.25f),
            RootEvent.Touch(2, 3f, 4f, 5.5f),
        )
        val sizes = listOf(9, 13, 17)
        events.forEachIndexed { index, event ->
            val buffer = ByteArrayOutputStream()
            event.writeTo(DataOutputStream(buffer))
            val bytes = buffer.toByteArray()
            assertEquals(sizes[index], bytes.size)
            assertEquals(event, RootEvent.readFrom(DataInputStream(ByteArrayInputStream(bytes))))
        }
    }

    @Test
    fun `paste events round trip text`() {
        val texts = listOf(
            "中文",
            "第一行\n第二行",
            "emoji 😀🚀",
            "it's a 'quote'",
            "",
            "\u0000",
        )
        texts.forEach { text ->
            val event = RootEvent.Paste(text)
            val buffer = ByteArrayOutputStream()
            event.writeTo(DataOutputStream(buffer))
            assertEquals(
                event,
                RootEvent.readFrom(DataInputStream(ByteArrayInputStream(buffer.toByteArray()))),
            )
        }
    }

    @Test
    fun oversizedTextDoesNotLeaveAPartialCommandOnThePipe() {
        val bytes = ByteArrayOutputStream()
        val event = RootEvent.Paste("中".repeat(RootEvent.MAX_PASTE_BYTES / 3 + 1))
        assertFalse(event.writeTo(DataOutputStream(bytes)))
        assertEquals(0, bytes.size())
    }

    @Test
    fun `truncated paste events throw IOException`() {
        val buffer = ByteArrayOutputStream()
        RootEvent.Paste("中文\nit's 😀\u0000").writeTo(DataOutputStream(buffer))
        val bytes = buffer.toByteArray()
        assertTrue(bytes.size > 1)
        for (length in 1 until bytes.size) {
            assertThrows(IOException::class.java) {
                RootEvent.readFrom(DataInputStream(ByteArrayInputStream(bytes, 0, length)))
            }
        }
    }

    @Test
    fun `idle helper gets EOF and exits without being killed`() = runBlocking {
        val process = FakeProcess(RootEvent.READY, 1, 0)
        val connection = RootInputConnection.open("/apk") { process }
        assertTrue(connection.connected)
        assertTrue(connection.send(RootEvent.Key(3, 1)))
        assertFalse(connection.send(RootEvent.Touch(0, 10f, 20f)))
        connection.closeAfter(null)
        assertNotNull(process.bytesAtEof)
        assertFalse(process.isAlive)
        assertFalse(process.destroyed.isCompleted)
        assertFalse(connection.connected)
    }

    @Test
    fun `session stop sends cancel before EOF during a long press`() = runBlocking {
        val process = FakeProcess(RootEvent.READY, 1, 1)
        val connection = RootInputConnection.open("/apk") { process }
        val holding = CompletableDeferred<Unit>()
        val backend = RootInputBackend(
            send = connection::send,
            screenWidth = { 1080 },
            now = { 0L },
            sleep = { holding.complete(Unit); awaitCancellation() },
        )
        val command = launch { backend.tap(30f, 40f, 10_000) }
        withTimeout(2_000) { holding.await() }
        command.cancel()
        connection.closeAfter(command)
        assertNull(process.bytesAtEof)
        command.join()

        val sent = DataInputStream(ByteArrayInputStream(requireNotNull(process.bytesAtEof)))
        assertEquals(RootEvent.Touch(MotionEvent.ACTION_DOWN, 30f, 40f), RootEvent.readFrom(sent))
        assertEquals(RootEvent.Touch(MotionEvent.ACTION_CANCEL, 30f, 40f), RootEvent.readFrom(sent))
        assertNull(RootEvent.readFrom(sent))
    }

    @Test
    fun `destroy is a fallback when the helper ignores EOF`() = runBlocking {
        val process = FakeProcess(RootEvent.READY, exitOnEof = false)
        val connection = RootInputConnection.open("/apk") { process }
        connection.close()
        withTimeout(2_000) { process.destroyed.await() }
        assertNotNull(process.bytesAtEof)
        assertFalse(process.isAlive)
    }

    @Test
    fun `event timeout keeps the original message and closes the pipe`() = runBlocking {
        val process = FakeProcess(RootEvent.READY)
        val connection = RootInputConnection.open("/apk", eventTimeoutMs = 25) { process }
        val error = failureOf { connection.send(RootEvent.Key(3)) }
        assertEquals(R.string.root_error_timeout, error)
        assertFalse(connection.connected)
        assertNotNull(process.bytesAtEof)
    }

    @Test
    fun `failed injection is acknowledged and later events still run`() {
        val requests = ByteArrayOutputStream()
        DataOutputStream(requests).use { out ->
            RootEvent.Key(3).writeTo(out)
            RootEvent.Key(4).writeTo(out)
        }
        val responses = ByteArrayOutputStream()
        var cleanup = false
        RootInputMain.serve(DataInputStream(ByteArrayInputStream(requests.toByteArray())), responses, {
            cleanup = true
            throw SecurityException("cancel rejected")
        }) { event ->
            if (event == RootEvent.Key(3)) throw SecurityException("injection rejected")
            event == RootEvent.Key(4)
        }
        assertTrue(cleanup)
        assertEquals(listOf(RootEvent.READY, 0, 1), responses.toByteArray().map { it.toInt() })
    }

    @Test
    fun `open rejects unsupported unauthorized and start failure`() = runBlocking {
        assertEquals(
            R.string.root_error_unsupported,
            failureOf { RootInputConnection.open("/apk") { FakeProcess(RootEvent.UNAVAILABLE) } },
        )
        assertEquals(
            R.string.root_error_denied,
            failureOf { RootInputConnection.open("/apk") { FakeProcess(alive = false) } },
        )
        assertEquals(
            R.string.root_error_no_su,
            failureOf { RootInputConnection.open("/apk") { throw IOException("no su") } },
        )
    }

    @Test
    fun `cancelling open releases unresponsive process`() = runBlocking {
        val probed = CompletableDeferred<Unit>()
        val process = FakeProcess(probed = probed)
        val job = launch(Dispatchers.Default) {
            RootInputConnection.open("/apk") { process }
        }
        withTimeout(1_000) { probed.await() }
        withTimeout(1_000) {
            job.cancelAndJoin()
        }
        assertNotNull(process.bytesAtEof)
        assertFalse(process.isAlive)
    }

    private suspend fun failureOf(block: suspend () -> Unit): Int? =
        try {
            block()
            null
        } catch (e: RootInputException) {
            e.messageRes
        }

    private class FakeProcess(
        vararg responses: Int,
        alive: Boolean = true,
        probed: CompletableDeferred<Unit>? = null,
        exitOnEof: Boolean = true,
    ) : Process() {
        var bytesAtEof: ByteArray? = null
            private set
        private val output = object : ByteArrayOutputStream() {
            override fun close() {
                bytesAtEof = toByteArray()
                if (exitOnEof) running = false
            }
        }
        private val input = ResponseStream(responses, probed)
        @Volatile private var running = alive
        val destroyed = CompletableDeferred<Unit>()

        override fun getOutputStream(): OutputStream = output
        override fun getInputStream(): InputStream = input
        override fun getErrorStream(): InputStream = ByteArrayInputStream(ByteArray(0))
        override fun waitFor(): Int = 0
        override fun waitFor(timeout: Long, unit: TimeUnit) = !running
        override fun exitValue(): Int = if (running) throw IllegalThreadStateException() else 0
        override fun isAlive(): Boolean = running
        override fun destroy() {
            running = false
            destroyed.complete(Unit)
        }
    }

    private class ResponseStream(
        responses: IntArray,
        private val probed: CompletableDeferred<Unit>?,
    ) : InputStream() {
        private val pending = ArrayDeque(responses.toList())

        override fun available(): Int {
            probed?.complete(Unit)
            return if (pending.isEmpty()) 0 else 1
        }

        override fun read(): Int = if (pending.isEmpty()) -1 else pending.removeFirst()
    }
}
