package com.skyphone.overlay.marks

import android.view.WindowManager.LayoutParams
import org.junit.Assert.*
import org.junit.Test
import java.lang.Float.float16ToFloat
import java.lang.Float.floatToFloat16

class OverlayWindowPolicyTest {
    private fun rounded(alpha: Float) = float16ToFloat(floatToFloat16(alpha))

    private fun touchable(hasControls: Boolean, regionSupported: Boolean, regionReady: Boolean, limit: Float): Boolean {
        val alpha = OverlayWindowPolicy.windowAlpha(hasControls, regionReady, true, limit)
        return OverlayWindowPolicy.canActivateControls(hasControls, regionSupported, regionReady, alpha)
    }

    @Test fun windowAlwaysStaysNonFocusableAndNonModalInEverySwitchCombination() {
        for (touchable in listOf(false, true)) {
            val flags = OverlayWindowPolicy.windowFlags(touchable)
            assertTrue(flags and LayoutParams.FLAG_NOT_FOCUSABLE != 0)
            assertTrue(flags and LayoutParams.FLAG_NOT_TOUCH_MODAL != 0)
            assertEquals(touchable, flags and LayoutParams.FLAG_NOT_TOUCHABLE == 0)
        }
    }

    @Test fun onlyTheTemporaryComposerWindowDropsNotFocusableAndStaysNonModal() {
        val composer = OverlayWindowPolicy.composerFlags()
        assertEquals(0, composer and LayoutParams.FLAG_NOT_FOCUSABLE)
        assertEquals(0, composer and LayoutParams.FLAG_NOT_TOUCHABLE)
        assertTrue(composer and LayoutParams.FLAG_NOT_TOUCH_MODAL != 0)
        // Persistent windows never share the composer flag set, so removing it restores focus behavior.
        assertNotEquals(composer, OverlayWindowPolicy.windowFlags(true))
        assertTrue(OverlayWindowPolicy.windowFlags(true) and LayoutParams.FLAG_NOT_FOCUSABLE != 0)
    }

    @Test fun onlyInteractiveWindowsWithBoundedRegionAndVisibleAlphaBecomeTouchable() {
        for (hasControls in listOf(false, true)) {
            for (regionSupported in listOf(false, true)) {
                for (regionReady in listOf(false, true)) {
                    for (limit in floatArrayOf(0f, .0005f, .5f, .8f, 1f, Float.NaN)) {
                        val interactive = touchable(hasControls, regionSupported, regionReady, limit)
                        val expected = hasControls && regionSupported && regionReady && limit >= .5f
                        assertEquals(
                            "controls=$hasControls supported=$regionSupported ready=$regionReady limit=$limit",
                            expected, interactive,
                        )
                    }
                }
            }
        }
    }

    @Test fun lockedAndUnlockedControlsShareTheBoardOpacityBudgetWhileOnlyUnlockedIsTouchable() {
        val budget = OverlayWindowPolicy.windowAlpha(false, true, true, .8f)
        assertEquals(.79f, budget, 0f)
        assertTrue(OverlayWindowPolicy.windowFlags(false) and LayoutParams.FLAG_NOT_TOUCHABLE != 0)
        assertEquals(0, OverlayWindowPolicy.windowFlags(true) and LayoutParams.FLAG_NOT_TOUCHABLE)
        assertTrue(OverlayWindowPolicy.canActivateControls(true, true, true, budget))
        assertFalse(OverlayWindowPolicy.canActivateControls(true, false, true, budget))
        assertFalse(OverlayWindowPolicy.canActivateControls(true, true, true, 0f))
        assertTrue(OverlayWindowPolicy.combinedOpacity(rounded(budget)) <= .8f)
    }

    @Test fun controlsStayTransparentUntilReadyThenRespectTheWindowOpacityLimit() {
        assertEquals(0f, OverlayWindowPolicy.windowAlpha(true, false, true, .8f), 0f)
        assertEquals(.79f, OverlayWindowPolicy.windowAlpha(true, true, true, .8f), 0f)
        assertEquals(0f, OverlayWindowPolicy.windowAlpha(true, true, true, 0f), 0f)
        assertEquals(0f, OverlayWindowPolicy.windowAlpha(true, true, true, Float.NaN), 0f)
    }

    @Test fun emptyAnnotationWindowIsFullyTransparentAndUsesNoOpacityBudget() {
        assertEquals(0f, OverlayWindowPolicy.windowAlpha(false, false, false, .8f), 0f)
        assertEquals(0f, OverlayWindowPolicy.windowAlpha(false, true, false, 1f), 0f)
        assertEquals(.79f, OverlayWindowPolicy.windowAlpha(false, false, true, .8f), 0f)
        assertEquals(.79f, OverlayWindowPolicy.windowAlpha(false, true, true, 1f), 0f)
        assertEquals(0f, OverlayWindowPolicy.windowAlpha(false, false, true, Float.NaN), 0f)
        // An idle annotation window combined with another overlay leaves that overlay's budget intact.
        val idle = OverlayWindowPolicy.windowAlpha(false, false, false, .8f)
        val other = OverlayWindowPolicy.allocateOpacityBudget(.8f, 1)
        assertTrue(OverlayWindowPolicy.combinedOpacity(rounded(idle), rounded(other)) <= .8f)
    }

    @Test fun windowOpacityStaysWithinCustomLimitsAfterHalfPrecisionRounding() {
        for (limit in floatArrayOf(.001f, .01f, .1f, .6f, .7f, .79f, .795f, .8f, 1f)) {
            val controls = OverlayWindowPolicy.windowAlpha(true, true, true, limit)
            val annotations = OverlayWindowPolicy.windowAlpha(false, false, true, limit)
            assertEquals(controls, annotations, 0f)
            val opacity = OverlayWindowPolicy.combinedOpacity(rounded(controls))
            assertTrue("opacity=$opacity, limit=$limit", opacity > 0f && opacity <= limit)
        }
    }

    @Test fun unusableOrInvalidLimitsKeepTheWindowTransparent() {
        for (limit in floatArrayOf(0f, -1f, .0009f, Float.NaN, Float.POSITIVE_INFINITY, Float.NEGATIVE_INFINITY)) {
            assertEquals(0f, OverlayWindowPolicy.alphaCap(limit), 0f)
            assertEquals(0f, OverlayWindowPolicy.windowAlpha(true, true, true, limit), 0f)
            assertEquals(0f, OverlayWindowPolicy.windowAlpha(false, false, true, limit), 0f)
            assertEquals(0f, OverlayWindowPolicy.allocateOpacityBudget(limit, 2), 0f)
        }
    }

    @Test fun combinedOpacityMatchesInputDispatcherStackingRule() {
        assertEquals(0f, OverlayWindowPolicy.combinedOpacity(), 0f)
        assertEquals(.79f, OverlayWindowPolicy.combinedOpacity(.79f), 1e-6f)
        assertEquals(1f - (1f - .79f) * (1f - .79f), OverlayWindowPolicy.combinedOpacity(.79f, .79f), 1e-6f)
        assertEquals(.5f, OverlayWindowPolicy.combinedOpacity(.5f, Float.NaN, -.2f), 1e-6f)
        assertEquals(1f, OverlayWindowPolicy.combinedOpacity(1.5f), 0f)
        // Two full-screen windows each naively capped at 0.79 would block touches under the 0.8 limit.
        assertTrue(OverlayWindowPolicy.combinedOpacity(rounded(.79f), rounded(.79f)) > .8f)
    }

    @Test fun allocatedBudgetKeepsStackedWindowsWithinLimitAfterRounding() {
        for (limit in floatArrayOf(.01f, .1f, .5f, .6f, .79f, .8f, 1f)) {
            for (windows in 1..8) {
                val each = OverlayWindowPolicy.allocateOpacityBudget(limit, windows)
                assertTrue("windows=$windows limit=$limit", each > 0f)
                val stacked = FloatArray(windows) { rounded(each) }
                val combined = OverlayWindowPolicy.combinedOpacity(*stacked)
                assertTrue("windows=$windows combined=$combined limit=$limit", combined <= limit)
            }
            assertEquals(OverlayWindowPolicy.alphaCap(limit), OverlayWindowPolicy.allocateOpacityBudget(limit, 1), 0f)
        }
        assertEquals(0f, OverlayWindowPolicy.allocateOpacityBudget(.8f, 0), 0f)
        assertEquals(0f, OverlayWindowPolicy.allocateOpacityBudget(.8f, -2), 0f)
    }
}
