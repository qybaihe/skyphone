package com.skyphone.overlay

import com.skyphone.overlay.capture.ScreenGeometry
import com.skyphone.overlay.input.Progress
import com.skyphone.overlay.input.ScrollFeedback
import com.skyphone.overlay.input.ScrollFrame
import com.skyphone.overlay.input.ScrollSample
import com.skyphone.overlay.input.ScrollPlan
import com.skyphone.overlay.input.completeScrollStroke
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.launch
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Test

class ScrollFeedbackTest {
    private val geo = ScreenGeometry(1000, 2000, 500, 1000, 0)
    private fun frame(value: Int, rotation: Int = 0) =
        ScrollFrame(500, 1000, rotation, ByteArray(40 * 56) { value.toByte() })

    @Test fun gesturesKeepDirectionAndRespectEachAxis() {
        for (sign in listOf(-1f, 1f)) {
            val x = if (sign > 0) 800f else 200f
            val y = if (sign > 0) 1600f else 400f
            val h = ScrollPlan.create(geo, x, y, 3000f * sign, 0f)!!
            val v = ScrollPlan.create(geo, x, y, 0f, 3000f * sign)!!
            assertEquals(x - sign * 550f, h.end.first, 0.1f)
            assertEquals(y - sign * 1100f, v.end.second, 0.1f)
            assertEquals(y, h.end.second)
            assertEquals(x, v.end.first)
            val short = ScrollPlan.create(geo, x, y, 3000f * sign, 0f, true)!!
            assertEquals(x - sign * 220f, short.end.first, 0.1f)
        }
        for (edge in listOf(0f, 1f)) {
            val d = if (edge == 0f) -1000f else 1000f
            val plan = ScrollPlan.create(geo, edge * 1000, edge * 2000, d, d)!!
            val clipped = ScrollPlan.create(geo, 500f, 1000f, -d, -2 * d)!!
            for ((x, y) in listOf(plan.start, plan.end, clipped.start, clipped.end)) {
                assertTrue(x in 59.99f..940f && y in 160f..1840f)
            }
        }
        assertNull(ScrollPlan.create(geo, 500f, 1000f, 0f, 0f))
        assertNull(ScrollPlan.create(geo, 500f, 1000f, Float.NaN, 0f))
        assertNull(ScrollPlan.create(geo, 1f, 1000f, 500f, 0f))
    }

    @Test fun spinnerIsIgnoredAndNewRowsEndTheWait() = runBlocking {
        var time = 0L
        val start = frame(40)
        val spinner = ByteArray(40 * 56) { 44 }
        repeat(6) { spinner.fill(230.toByte(), (20 + it) * 40 + 14, (20 + it) * 40 + 22) }
        var current = ScrollFrame(500, 1000, 0, spinner)
        assertFalse(start.changed(current))
        val monitor = ScrollFeedback({ ScrollSample(time + 1, current) }, { time }) {
            time += it
            if (time >= 500L && current.rotation == 0) current = frame(210)
        }
        assertEquals(Progress.MOVED, monitor.settle(ScrollSample(0, start)))
        assertTrue(time in 655..949)
        current = frame(210, 1)
        assertEquals(Progress.UNAVAILABLE, monitor.settle(ScrollSample(0, start)))
    }

    @Test fun staleCaptureAndIndependentGestures() = runBlocking {
        val reused = frame(40)
        val first = ScrollSample(1, reused)
        var now = 0L
        var current = first
        val monitor = ScrollFeedback({ current }, { now }) { now += it }
        assertEquals(Progress.STALE, monitor.settle(first))
        current = ScrollSample(2, reused)
        assertEquals(Progress.UNCHANGED, monitor.settle(first))
        monitor.block(2, first)
        assertTrue(monitor.suppress(2, current))
        assertFalse(monitor.suppress(-2, current))
        monitor.block(2, first)
        assertFalse(monitor.suppress(2, ScrollSample(3, frame(90))))
        monitor.block(2, first)
        now += 4001
        assertFalse(monitor.suppress(2, current))
    }

    @Test fun continuouslyMovingViewHasAnUpperTimeBound() = runBlocking {
        var now = 0L
        var value = 0
        val monitor = ScrollFeedback({ ScrollSample(now, frame(value)) }, { now }) { now += it; value = 200 - value }
        assertEquals(Progress.BUSY, monitor.settle(ScrollSample(0, frame(0))))
        assertEquals(760L, now)
    }

    @Test fun cancellingAnInFlightStrokeStillLiftsOnce() = runBlocking {
        val down = CompletableDeferred<Unit>()
        val callback = CompletableDeferred<Boolean>()
        var lifts = 0
        val task = launch {
            completeScrollStroke(
                200,
                move = { down.complete(Unit); callback.await() },
                release = { lifts++; true },
            )
        }
        down.await()
        task.cancel()
        callback.complete(true)
        task.join()
        assertEquals(1, lifts)
    }
}
