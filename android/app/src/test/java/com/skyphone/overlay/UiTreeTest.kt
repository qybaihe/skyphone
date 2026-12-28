package com.skyphone.overlay

import android.view.accessibility.AccessibilityWindowInfo
import com.skyphone.overlay.capture.ScreenGeometry
import com.skyphone.overlay.input.ScreenBounds
import com.skyphone.overlay.input.ScrollPlan
import com.skyphone.overlay.input.UiCandidate
import com.skyphone.overlay.input.WindowRect
import com.skyphone.overlay.input.inputMethodTop
import com.skyphone.overlay.input.selectCandidate
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class UiTreeTest {
    private fun node(
        text: String = "",
        desc: String = "",
        id: String = "",
        clickable: Boolean = true,
        enabled: Boolean = true,
        bounds: ScreenBounds = ScreenBounds(100, 2000, 380, 2280),
    ) = UiCandidate(text, desc, id, clickable, enabled, bounds)

    @Test
    fun ranksExactThenPrefixThenSubstringThenViewIdAndPrefersClickable() {
        val candidates = listOf(
            node(text = "Settings Advanced", id = "id/settings_row"),
            node(text = "Settings", desc = "Settings & Preferences"),
            node(desc = "“设置”有 1 条通知"),
            node(text = "设置", clickable = false),
            node(id = "com.app:id/btn_settings"),
        )
        assertEquals("Settings & Preferences", selectCandidate(candidates, "settings")?.contentDesc)
        assertEquals("“设置”有 1 条通知", selectCandidate(candidates, "设置")?.contentDesc)
        assertEquals("Settings Advanced", selectCandidate(candidates, "advanced")?.text)
        assertEquals("com.app:id/btn_settings", selectCandidate(candidates, "btn_settings")?.viewId)
    }

    @Test
    fun clickableBeatsNonClickableAtSameRankAndDisabledOrBlankNeverMatch() {
        val candidates = listOf(
            node(text = "Send", clickable = false),
            node(text = "Send", clickable = true, bounds = ScreenBounds(0, 0, 10, 10)),
        )
        assertEquals(ScreenBounds(0, 0, 10, 10), selectCandidate(candidates, "send")?.bounds)
        assertNull(selectCandidate(listOf(node(text = "Send", enabled = false)), "Send"))
        assertNull(selectCandidate(candidates, "   "))
        assertNull(selectCandidate(candidates, "Delete"))
    }

    @Test
    fun scrollCorridorStaysAboveKeyboardAndDropsWhenKeyboardLeavesNoRoom() {
        val geo = ScreenGeometry(1440, 3168, 480, 1056, 0)
        val keyboardTop = 1900f
        val plan = ScrollPlan.create(geo, 720f, 2800f, 0f, 900f, avoidBottom = keyboardTop)!!
        assertTrue(plan.start.second <= keyboardTop && plan.end.second <= keyboardTop)
        assertTrue(plan.end.second < plan.start.second)
        val retry = ScrollPlan.create(geo, 720f, 2800f, 0f, 900f, retry = true, avoidBottom = keyboardTop)!!
        assertTrue(retry.start.second <= keyboardTop && retry.end.second <= keyboardTop)
        val withoutKeyboard = ScrollPlan.create(geo, 720f, 2800f, 0f, 900f)!!
        assertTrue(withoutKeyboard.end.second > plan.end.second)
        assertNull(ScrollPlan.create(geo, 720f, 2800f, 0f, 900f, avoidBottom = 100f))
    }

    @Test
    fun inputMethodTopPicksHighestVisibleImeWindow() {
        assertNull(inputMethodTop(emptyList()))
        assertNull(inputMethodTop(listOf(WindowRect(AccessibilityWindowInfo.TYPE_APPLICATION, 0, 3168))))
        assertNull(inputMethodTop(listOf(WindowRect(AccessibilityWindowInfo.TYPE_INPUT_METHOD, 1800, 1800))))
        assertEquals(
            1800f,
            inputMethodTop(
                listOf(
                    WindowRect(AccessibilityWindowInfo.TYPE_APPLICATION, 0, 3168),
                    WindowRect(AccessibilityWindowInfo.TYPE_INPUT_METHOD, 1800, 3168),
                    WindowRect(AccessibilityWindowInfo.TYPE_INPUT_METHOD, 2200, 3168),
                ),
            ),
        )
    }
}
