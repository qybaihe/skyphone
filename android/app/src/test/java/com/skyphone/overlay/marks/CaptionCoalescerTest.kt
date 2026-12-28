package com.skyphone.overlay.marks

import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.util.function.BiConsumer
import java.util.function.Consumer

class CaptionCoalescerTest {
    private data class Pending(val task: Runnable, val dueAt: Long, val delay: Long)

    private var now = 0L
    private val scheduled = mutableListOf<Pending>()
    private val cancelled = mutableListOf<Runnable>()
    private val flushed = mutableListOf<String>()
    private var currentText = ""

    private val schedule = BiConsumer<Runnable, Long> { task, delay ->
        scheduled.add(Pending(task, now + delay, delay))
    }
    private val cancel = Consumer<Runnable> { task ->
        cancelled.add(task)
        scheduled.removeAll { it.task == task }
    }

    private val coalescer = CaptionCoalescer(
        { now },
        schedule,
        cancel,
        Runnable { flushed.add(currentText) },
    )

    private fun advanceTo(at: Long) {
        now = at
        val due = scheduled.filter { it.dueAt <= at }
        scheduled.removeAll(due)
        for (item in due) item.task.run()
    }

    @Test fun streamingDeltasCoalesceIntoFixedWindowsAndKeepTailText() {
        assertTrue(CaptionCoalescer.INTERVAL_MS in 50..100)
        currentText = "你"
        coalescer.submit(false)
        assertEquals(listOf("你"), flushed)
        assertTrue(scheduled.isEmpty())

        now = 8
        currentText = "你好"
        coalescer.submit(false)
        now = 24
        currentText = "你好世"
        coalescer.submit(false)
        now = 40
        currentText = "你好世界"
        coalescer.submit(false)

        assertEquals(1, scheduled.size)
        assertEquals(CaptionCoalescer.INTERVAL_MS - 8, scheduled.single().delay)
        assertEquals(66L, coalescer.scheduledAt())
        assertEquals(listOf("你"), flushed)

        advanceTo(65)
        assertEquals(listOf("你"), flushed)

        advanceTo(66)
        assertEquals(listOf("你", "你好世界"), flushed)
        assertFalse(coalescer.isPending)

        now = 80
        currentText = "你好世界！"
        coalescer.submit(false)
        assertEquals(1, scheduled.size)
        assertEquals(132L, coalescer.scheduledAt())
        advanceTo(132)
        assertEquals(listOf("你", "你好世界", "你好世界！"), flushed)
    }

    @Test fun turnEndAndClearFlushImmediatelyAndNeverLoseTailCharacters() {
        val stream = MarkStream()
        val store = MarkStore()
        val published = mutableListOf<String>()
        val sink = CaptionCoalescer({ now }, schedule, cancel, Runnable { published.add(store.caption()) })

        fun dispatch(msg: JSONObject?) {
            if (msg == null) return
            val streaming = MarkStore.isStreamingDelta(msg)
            store.accept(msg.put("w", 480).put("h", 1056), now, 5)
            sink.submit(!streaming)
        }

        dispatch(stream.preview(JSONObject().put("command_id", "a").put("command_type", "computer.label").put("op", "begin")))
        now = 0
        dispatch(stream.preview(JSONObject().put("command_id", "a").put("op", "delta").put("append", "你")))
        assertEquals(listOf("你"), published)

        now = 20
        dispatch(stream.preview(JSONObject().put("command_id", "a").put("op", "delta").put("append", "好")))
        assertEquals(listOf("你"), published)
        assertTrue(sink.isPending)

        now = 30
        dispatch(stream.ready("a", JSONObject("""{"type":"computer.label","drawing_id":"d","text":"你好！"}""")))
        assertEquals(listOf("你", "你好！"), published)
        assertFalse(sink.isPending)
        assertEquals(1, cancelled.size)

        now = 45
        dispatch(stream.preview(JSONObject().put("command_id", "b").put("command_type", "computer.label").put("op", "begin")))
        dispatch(stream.preview(JSONObject().put("command_id", "b").put("op", "delta").put("append", "尾字")))
        assertTrue(sink.isPending)
        now = 50
        dispatch(stream.preview(JSONObject().put("command_id", "b").put("op", "cancelled")))
        assertEquals(listOf("你", "你好！", "你好！"), published)

        now = 60
        dispatch(stream.ready("c", JSONObject("""{"type":"computer.clear"}""")))
        assertEquals(listOf("你", "你好！", "你好！", ""), published)
    }

    @Test fun cancelPendingDropsScheduledWorkOnDetach() {
        currentText = "你"
        coalescer.submit(false)
        now = 10
        currentText = "你好"
        coalescer.submit(false)
        assertTrue(coalescer.isPending)

        val stale = scheduled.single().task
        coalescer.cancelPending()
        assertFalse(coalescer.isPending)
        assertEquals(1, cancelled.size)

        advanceTo(100)
        stale.run()
        assertEquals(listOf("你"), flushed)
    }
}
