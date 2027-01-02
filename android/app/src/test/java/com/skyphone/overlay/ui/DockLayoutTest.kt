package com.skyphone.overlay.ui

import org.junit.Assert.*
import org.junit.Test
import kotlin.math.abs

class DockLayoutTest {
    private val panel = DockBox(960, 550, 168, 168)
    private val caption = DockBox(112, 1860, 970, 210)
    private val bars = SafeInsets(0, 112, 0, 70)

    @Test fun onlyExplicitPlacementCanInterceptATouchOnTheCaption() {
        for (mode in listOf(DockMode.BUTTON, DockMode.MENU)) {
            assertEquals(listOf(panel), DockRules.touch(mode, panel, caption))
        }
        assertEquals(listOf(panel, caption), DockRules.touch(DockMode.EDIT, panel, caption))
        assertEquals(listOf(panel), DockRules.touch(DockMode.EDIT, panel, null))
        assertEquals(12_000L, DockRules.EDIT_MS)
    }

    @Test fun lockIsAnEmptyRegionNotATransparentRectangle() {
        for (sub in listOf(caption, null)) assertTrue(DockRules.touch(DockMode.LOCKED, panel, sub).isEmpty())
        assertTrue(DockRules.touch(DockMode.BUTTON, panel.copy(w = 0), caption).isEmpty())
    }

    @Test fun typingIsExclusiveWithLockAndCaptionEditingAndOnlyTouchesTheButton() {
        assertTrue(DockRules.canEnterText(DockMode.MENU))
        assertTrue(DockRules.canEnterText(DockMode.BUTTON))
        assertFalse(DockRules.canEnterText(DockMode.LOCKED))
        assertFalse(DockRules.canEnterText(DockMode.EDIT))
        // The composer lives in its own window; the caption stays pass-through while typing.
        assertEquals(listOf(panel), DockRules.touch(DockMode.TEXT, panel, caption))
        assertEquals(4_500L, DockRules.ECHO_MS)
    }

    @Test fun composerSitsCenteredAboveImeAndStepsAboveTheDockOnCollision() {
        val area = DockArea(1260, 2800, bars, 0, 21)
        val base = area.composer(600, 200, panel, 28)!!
        assertEquals(area.x + (area.w - 600) / 2, base.x)
        assertEquals(area.y + area.h, base.bottom)
        assertFalse(base.intersects(panel, 28))

        val lower = area.place(DockPoint.BOTTOM, 168, 168)
        val moved = area.composer(600, 200, lower, 28)!!
        assertFalse(moved.intersects(lower, 28))
        assertEquals(lower.y - 28, moved.bottom)
        assertEquals(base.x, moved.x)

        // Showing the IME lifts the composer above it without rewriting any saved anchor.
        val withIme = DockArea(1260, 2800, bars, 1080, 21).composer(600, 200, null, 28)!!
        assertTrue(withIme.bottom <= 2800 - 1080 - 21)
        assertNull(area.composer(area.w + 1, 100, null, 28))
        assertNull(area.composer(100, area.h + 1, null, 28))
        assertNull(area.composer(0, 100, null, 28))
        assertTrue(OverlayGeometry.isBoundedRegion(1260, 2800, moved.x, moved.y, moved.right, moved.bottom))
    }

    @Test fun captionsAndControlsHaveIndependentOrientationKeys() {
        val keys = listOf(true, false).flatMap { sub -> listOf(true, false).map { DockRules.preference(sub, it) } }
        assertEquals(4, keys.distinct().size)
    }

    @Test fun previewDoesNotMutateRealPositionsUntilExplicitSave() {
        val persisted = mutableMapOf<Pair<Boolean, Boolean>, DockPoint>()
        fun anchors() = DockPositions({ s, w, fallback -> persisted[s to w] ?: fallback },
            { s, w, p -> persisted[s to w] = p })
        val a = anchors()
        a.put(false, false, DockPoint.START)
        a.begin()
        val newPoint = DockPoint(.31f, .42f)
        a.put(false, false, newPoint)
        a.put(true, true, DockPoint.TOP)
        assertEquals(newPoint, a.get(false, false, DockPoint.START))
        assertEquals(DockPoint.START, anchors().get(false,false,DockPoint.BOTTOM))
        assertEquals(DockPoint.BOTTOM, anchors().get(true,true,DockPoint.BOTTOM))
        assertEquals(1, persisted.size)
        a.commit()
        assertFalse(a.preview)
        assertEquals(newPoint, anchors().get(false, false, DockPoint.START))
        assertEquals(DockPoint.TOP, anchors().get(true, true, DockPoint.BOTTOM))
        assertEquals(2, persisted.size)
    }

    @Test fun parkedButtonDoesNotJumpAfterChangingMenuOrImeSize() {
        val view = DockArea(1260, 2800, bars, 0, 21)
        val saved = view.fromPixel(837, 2183, 168, 168, DockPoint.START)
        val before = view.place(saved, 168, 168)
        assertEquals(DockBox(837, 2183, 168, 168), before)
        for (ime in listOf(0, 1080, 1220)) {
            val expanded = DockArea(1260, 2800, bars, ime, 21).place(saved, 987, 189)
            assertTrue(expanded.right <= 1260 - 21)
            assertTrue(expanded.bottom <= 2800 - maxOf(ime, bars.bottom) - 21)
        }
        assertEquals(before, view.place(saved, 168, 168))
    }

    @Test fun arbitraryDragPositionsRoundTripOnTheUsefulArea() {
        for ((w,h) in listOf(1260 to 2800, 2800 to 1260, 540 to 960, 196 to 181)) {
            for (ime in listOf(0, h / 3, h)) {
                val a = DockArea(w, h, SafeInsets(19, 53, 17, 30), ime, 14)
                for (x in -1..11) for (y in -1..11) {
                    val p = DockPoint(x / 10f, y / 10f)
                    val b = a.place(p, 168, 168)
                    assertTrue(b.x >= a.x && b.y >= a.y && b.right <= a.x + a.w && b.bottom <= a.y + a.h)
                    assertEquals(b, a.place(a.fromPixel(b.x, b.y, b.w, b.h, DockPoint.START), 168, 168))
                }
            }
        }
    }

    @Test fun collisionsMoveOnlyTheVisibleCaptionNotTheSavedAnchor() {
        val area = DockArea(1260, 2800, bars, 0, 21)
        val lower = area.place(DockPoint.BOTTOM, 987, 189)
        val sub = area.subtitle(DockPoint.BOTTOM, 900, 210, lower, 28)!!
        assertFalse(sub.intersects(lower, 28))
        assertEquals(lower.y - 28, sub.bottom)
        val restored = area.subtitle(DockPoint.BOTTOM, 900, 210, panel, 28)
        assertEquals(area.place(DockPoint.BOTTOM, 900, 210), restored)
        val upper = area.place(DockPoint.TOP, 168, 168)
        assertEquals(upper.bottom + 28, area.subtitle(DockPoint.TOP, 1200, 200, upper, 28)!!.y)
    }

    @Test fun hideWhenNoClearSpaceRatherThanCoverBottomControls() {
        val a = DockArea(400, 300, SafeInsets.ZERO, 0, 8)
        assertNull(a.subtitle(DockPoint.BOTTOM, 380, 159, DockBox(8, 8, 380, 150), 8))
        assertNull(a.subtitle(DockPoint.TOP, 385, 50, panel, 8))
        assertNull(a.subtitle(DockPoint.TOP, 100, 0, panel, 8))
        val side = a.subtitle(DockPoint.BOTTOM, 180, 197, DockBox(32, 8, 162, 228), 8)!!
        assertEquals(202, side.x)
    }

    @Test fun everyDockTouchRegionIsBoundedInsideTheWindowBeforeUnlocking() {
        for ((w, h) in listOf(1260 to 2800, 2800 to 1260, 540 to 960, 360 to 640)) {
            for (ime in listOf(0, h / 3, h)) {
                val a = DockArea(w, h, SafeInsets(19, 53, 17, 30), ime, 14)
                for (p in listOf(DockPoint.START, DockPoint.TOP, DockPoint.BOTTOM, DockPoint(0f, 1f))) {
                    val box = a.place(p, 168, 168)
                    val sub = a.subtitle(DockPoint.BOTTOM, 300, 120, box, 14)
                    assertTrue(DockRules.touch(DockMode.LOCKED, box, sub).isEmpty())
                    for (mode in listOf(DockMode.BUTTON, DockMode.MENU, DockMode.EDIT, DockMode.TEXT)) {
                        for (b in DockRules.touch(mode, box, sub)) {
                            assertTrue(
                                "w=$w h=$h ime=$ime mode=$mode box=$b",
                                OverlayGeometry.isBoundedRegion(w, h, b.x, b.y, b.right, b.bottom),
                            )
                        }
                    }
                }
            }
        }
    }

    @Test fun fallbacksKeepTheUiReachable() {
        assertEquals(DockPoint.START, DockPoint(Float.NaN, Float.NEGATIVE_INFINITY).safe(DockPoint.START))
        assertEquals(DockPoint(0f,1f), DockPoint(-23f, 1.2f).safe(DockPoint.TOP))
        for (size in listOf(30,36,42)) assertEquals(size, DockRules.diameter(size))
        for (size in listOf(-1,0,56,3000)) assertEquals(36, DockRules.diameter(size))
        assertEquals(.85f, DockRules.alpha(15), .001f)
        assertEquals(1f, DockRules.alpha(-1), .001f)
        assertTrue(abs(.30f - DockRules.alpha(100)) < .001f)
        assertEquals(3000L, DockRules.timeout(3))
        assertEquals(5000L, DockRules.timeout(5))
        assertEquals(10_000L, DockRules.timeout(10))
        assertEquals(5000L, DockRules.timeout(Int.MAX_VALUE))
    }
}
