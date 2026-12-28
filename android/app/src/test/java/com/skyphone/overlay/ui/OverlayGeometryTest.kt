package com.skyphone.overlay.ui

import org.junit.Assert.*
import org.junit.Test

class OverlayGeometryTest {
    @Test fun nullInsetsFallsBackToZeroUsingExistingLayoutBounds() {
        val p = OverlayGeometry.place(
            windowWidth = 1080,
            windowHeight = 2400,
            panelWidth = 900,
            panelHeight = 200,
            insets = null,
            requestedEnd = 36,
            requestedTop = 168,
        )
        assertEquals(36, p.endOffset)
        assertEquals(168, p.topOffset)
        assertEquals(144, p.left)
        assertEquals(168, p.top)
        assertEquals(1044, p.right)
        assertEquals(368, p.bottom)
    }

    @Test fun narrowScreenAndLargeFontPanelNeverOverflowsRightSafeEdge() {
        val insets = SafeInsets(left = 40, top = 80, right = 40, bottom = 40)
        assertEquals(640, OverlayGeometry.safeWidth(720, insets))
        val p = OverlayGeometry.place(
            windowWidth = 720,
            windowHeight = 1600,
            panelWidth = 820,
            panelHeight = 180,
            insets = insets,
            requestedEnd = 48,
            requestedTop = 168,
        )
        assertEquals(0, p.endOffset)
        assertEquals(40, p.left)
        assertEquals(680, p.right)
        assertTrue(p.right <= 720 - insets.right)
    }

    @Test fun landscapeAndExtremeInsetsClampOffsetsWithNonNegativeBounds() {
        val landscape = SafeInsets(left = 120, top = 0, right = 0, bottom = 60)
        val p = OverlayGeometry.place(
            windowWidth = 2400,
            windowHeight = 1080,
            panelWidth = 920,
            panelHeight = 500,
            insets = landscape,
            requestedEnd = 36,
            requestedTop = 900,
        )
        assertEquals(520, p.topOffset)
        assertEquals(1020, p.bottom)
        assertEquals(2400 - 36, p.right)

        assertEquals(0, OverlayGeometry.safeWidth(100, SafeInsets(left = 80, right = 80)))
        assertEquals(0, OverlayGeometry.safeHeight(100, SafeInsets(top = 60, bottom = 60)))
        val zero = OverlayGeometry.place(100, 100, 200, 200, SafeInsets(80, 60, 80, 60), 20, 20)
        assertEquals(80, zero.left)
        assertEquals(80, zero.right)
        assertEquals(60, zero.top)
        assertEquals(60, zero.bottom)
    }

    @Test fun rtlPlacementMirrorsEndOffsetWithinSafeArea() {
        val p = OverlayGeometry.place(
            windowWidth = 1080,
            windowHeight = 2400,
            panelWidth = 900,
            panelHeight = 200,
            insets = SafeInsets(left = 24, top = 90, right = 0, bottom = 48),
            requestedEnd = 36,
            requestedTop = 168,
            rtl = true,
        )
        assertEquals(60, p.left)
        assertEquals(960, p.right)
        assertEquals(258, p.top)
    }

    @Test fun touchRegionTrackerDeduplicatesUnchangedLayoutAndClampedDragMoves() {
        val tracker = TouchRegionTracker()
        val initial = OverlayGeometry.place(1080, 2400, 900, 200, SafeInsets(0, 90, 0, 48), 36, 168)
        assertTrue(tracker.shouldApply(initial.left, initial.top, initial.right, initial.bottom))
        assertTrue(tracker.isApplied)

        repeat(5) {
            val relayout = OverlayGeometry.place(1080, 2400, 900, 200, SafeInsets(0, 90, 0, 48), 36, 168)
            assertFalse(tracker.shouldApply(relayout.left, relayout.top, relayout.right, relayout.bottom))
        }

        val draggedToEdge = OverlayGeometry.place(1080, 2400, 900, 200, SafeInsets(0, 90, 0, 48), 0, 400)
        assertTrue(tracker.shouldApply(draggedToEdge.left, draggedToEdge.top, draggedToEdge.right, draggedToEdge.bottom))
        val draggedPastEdge = OverlayGeometry.place(1080, 2400, 900, 200, SafeInsets(0, 90, 0, 48), -250, 400)
        assertFalse(tracker.shouldApply(draggedPastEdge.left, draggedPastEdge.top, draggedPastEdge.right, draggedPastEdge.bottom))

        tracker.reset()
        assertFalse(tracker.isApplied)
        assertTrue(tracker.shouldApply(draggedPastEdge.left, draggedPastEdge.top, draggedPastEdge.right, draggedPastEdge.bottom))
    }

    @Test fun touchRegionMustBeNonEmptyAndInsideTheWindowBeforeActivation() {
        assertTrue(OverlayGeometry.isBoundedRegion(1080, 2400, 144, 168, 1044, 368))
        assertTrue(OverlayGeometry.isBoundedRegion(1080, 2400, 0, 0, 1080, 2400))
        assertFalse(OverlayGeometry.isBoundedRegion(1080, 2400, 144, 168, 144, 368))
        assertFalse(OverlayGeometry.isBoundedRegion(1080, 2400, 144, 368, 1044, 168))
        assertFalse(OverlayGeometry.isBoundedRegion(1080, 2400, -1, 168, 1044, 368))
        assertFalse(OverlayGeometry.isBoundedRegion(1080, 2400, 144, 168, 1081, 368))
        assertFalse(OverlayGeometry.isBoundedRegion(1080, 2400, 144, 168, 1044, 2401))
        assertFalse(OverlayGeometry.isBoundedRegion(0, 2400, 0, 0, 10, 10))
    }

    @Test fun failedActivationIsRetriedOnTheNextLayoutForTheSameBounds() {
        val tracker = TouchRegionTracker()
        var activations = 0
        var allowActivation = false
        fun apply(left: Int, top: Int, right: Int, bottom: Int) {
            if (!tracker.shouldApply(left, top, right, bottom)) return
            if (allowActivation) activations++ else tracker.reset()
        }
        apply(144, 168, 1044, 368)
        assertFalse(tracker.isApplied)
        assertEquals(0, activations)
        allowActivation = true
        apply(144, 168, 1044, 368)
        assertTrue(tracker.isApplied)
        assertEquals(1, activations)
        apply(144, 168, 1044, 368)
        assertEquals(1, activations)
    }
}
