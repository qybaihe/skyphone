package com.skyphone.overlay.ui

import com.skyphone.overlay.R
import org.junit.Assert.*
import org.junit.Test

class DockMenuTest {
    @Test fun textCommandIsAnOptInActionThatKeepsTheDefaultBarCompact() {
        val menu = DockMenu.decode(null)
        assertEquals(listOf(DockAction.MIC, DockAction.SPEAKER, DockAction.MOVE, DockAction.LOCK), menu.visible)
        assertFalse(DockAction.TEXT in menu.enabled)
        assertTrue(DockAction.TEXT in menu.order)
        assertTrue(menu.timer && menu.labels)
        assertEquals(4, menu.visible.size)
        assertEquals(2, DockMenu.MINIMAL.visible.size)
        assertEquals(DockAction.entries, DockMenu.ALL.visible)
        assertTrue(DockAction.TEXT in DockMenu.ALL.enabled)

        // A menu saved before the text action existed keeps its own items and order.
        val legacy = "mic,speaker,move,lock,-captions,-clear"
        val upgraded = DockMenu.decode(legacy)
        assertEquals(listOf(DockAction.MIC, DockAction.SPEAKER, DockAction.MOVE, DockAction.LOCK), upgraded.visible)
        assertEquals(DockAction.TEXT, upgraded.order.last())
        val enabled = upgraded.select(DockAction.TEXT, true).move(DockAction.TEXT, -1)
        assertEquals(
            listOf(DockAction.MIC, DockAction.SPEAKER, DockAction.MOVE, DockAction.TEXT, DockAction.LOCK),
            enabled.visible,
        )
        assertEquals(enabled, DockMenu.decode(enabled.encode()))
        assertEquals("mic,speaker,move,text,-captions,-clear,lock", enabled.encode())
        val hiddenAgain = enabled.select(DockAction.TEXT, false)
        assertEquals(upgraded.visible, hiddenAgain.visible)
        assertEquals(hiddenAgain, DockMenu.decode(hiddenAgain.encode()))
        assertTrue(hiddenAgain.encode().contains("-text"))
    }

    @Test fun orderedVisibilityAndStyleRoundTripEvenIfAllActionsAreHidden() {
        for (mask in 0 until (1 shl DockAction.entries.size)) {
            var menu = DockMenu.ALL.move(DockAction.SPEAKER, -1)
            for (item in DockAction.entries) menu = menu.select(item, mask and (1 shl item.ordinal) != 0)
            for (timer in listOf(true, false)) for (labels in listOf(true, false)) {
                assertEquals(menu.copy(timer = timer, labels = labels), DockMenu.decode(menu.encode(), timer, labels))
            }
            assertEquals(Integer.bitCount(mask), menu.visible.size)
        }
    }

    @Test fun ignoredSlotsCannotDuplicateOrUnexpectedlyEnableActions() {
        assertEquals(DockMenu.DEFAULT, DockMenu.decode(" ,legacy,??"))
        val restored = DockMenu.decode("-speaker,mic,mic,other,speaker,clear")
        assertEquals(listOf(DockAction.MIC, DockAction.CLEAR), restored.visible)
        assertEquals(DockAction.entries.toSet(), restored.order.toSet())
        assertEquals(DockAction.entries.size, restored.order.size)
        assertEquals(restored, DockMenu.decode(restored.encode()))
    }

    @Test fun movesSkipHiddenRowsAndLeaveTheSavedMenuUntouchedUntilApply() {
        val stored = DockMenu.DEFAULT.select(DockAction.SPEAKER, false)
        val draft = stored.move(DockAction.MOVE, -1)
        assertEquals(listOf(DockAction.MOVE, DockAction.MIC, DockAction.LOCK), draft.visible)
        assertSame(draft, draft.move(DockAction.MOVE, -1))
        assertSame(draft, draft.move(DockAction.LOCK, 1))
        assertSame(draft, draft.move(DockAction.SPEAKER, 1))
        assertSame(draft, draft.move(DockAction.MIC, 10))
        assertEquals(stored, draft.move(DockAction.MOVE, 1))
        assertEquals(DockAction.MIC, stored.visible.first())
    }

    @Test fun aReconnectCannotUnmuteTheMic() {
        assertEquals(true, DockMic(muted = false).request)
        assertEquals(false, DockMic(muted = true).request)
        assertEquals(true, DockMic(muted = false, connecting = true).request)
        assertNull(DockMic(muted = true, connecting = true).request)
        val muted = DockMic(muted = true)
        assertTrue(muted.copy(connecting = true).copy(connecting = false).muted)
    }

    @Test fun focusPauseOffersResumeVoiceAndKeepsManualMute() {
        for (muted in listOf(false, true)) for (connecting in listOf(false, true)) {
            val paused = DockMic(muted = muted, connecting = connecting, voicePaused = true)
            assertNull(paused.request)
            assertEquals(R.string.action_resume_voice, paused.labelRes)
            assertEquals(muted, paused.copy(voicePaused = false).muted)
        }
    }

    @Test fun menuWrapsAndNeverOverlapsEvenAtFractionalDensities() {
        for (items in 2..(2 + DockAction.entries.size)) {
            for (width in listOf(0, 70, 104, 160, 224, 282, 296, 308, 348, 700, 1100)) {
                for (target in listOf(48, 63, 96, 126, 168)) {
                    val edge = target / 12
                    val plan = DockGridPlan(items, width, target, edge)
                    val h = plan.rows * target
                    val cells = List(items) { plan.cell(it, h) }
                    assertTrue(plan.width in 0..width)
                    assertEquals(plan.width, DockGridPlan(items, plan.width, target, edge).width)
                    assertEquals(plan.rows, DockGridPlan(items, plan.width, target, edge).rows)
                    for ((i, cell) in cells.withIndex()) {
                        assertTrue(cell.x >= 0 && cell.y >= 0 && cell.right <= plan.width && cell.bottom <= h)
                        assertEquals(target, cell.h)
                        if (width >= target + 2 * edge) assertTrue(cell.w >= target)
                        assertFalse(cells.take(i).any(cell::intersects))
                    }
                    assertEquals(h, cells.last().bottom)
                }
            }
        }
    }

    @Test fun compactBarAndFullGridFitASmallPhone() {
        val compact = DockGridPlan(2 + DockMenu.DEFAULT.visible.size, 308, 48, 4)
        val all = DockGridPlan(2 + DockMenu.ALL.visible.size, 308, 48, 4)
        assertEquals(1, compact.rows)
        assertEquals(296, compact.width)
        assertEquals(2, all.rows)
        assertEquals(248, all.width)
        assertEquals(104, DockGridPlan(2, 308, 48, 4).width)
    }
}
