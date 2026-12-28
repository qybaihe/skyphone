package com.skyphone.overlay

import com.skyphone.overlay.input.SkyAccessibilityService
import com.skyphone.overlay.service.AccessibilityHealth
import com.skyphone.overlay.service.SessionHealthGuard
import com.skyphone.overlay.webrtc.RemoteCommandUpdate
import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SessionHealthGuardTest {

    @Test
    fun transientRebindWithinGracePausesDispatchAndRecovers() {
        val guard = SessionHealthGuard(graceMs = 3_000L)
        assertTrue(guard.canDispatchPhysical)
        assertEquals(AccessibilityHealth.REBINDING, guard.observe(connected = false, enabledInSettings = true, nowMs = 1_000L))
        assertFalse(guard.canDispatchPhysical)
        assertEquals(AccessibilityHealth.REBINDING, guard.observe(connected = false, enabledInSettings = true, nowMs = 2_500L))
        assertFalse(guard.canDispatchPhysical)
        assertEquals(AccessibilityHealth.CONNECTED, guard.observe(connected = true, enabledInSettings = true, nowMs = 2_900L))
        assertTrue(guard.canDispatchPhysical)
    }

    @Test
    fun graceTimeoutIsTerminalAndLateRebindDoesNotResume() {
        val guard = SessionHealthGuard(graceMs = 3_000L)
        assertEquals(AccessibilityHealth.REBINDING, guard.observe(connected = false, enabledInSettings = true, nowMs = 1_000L))
        assertEquals(AccessibilityHealth.TIMED_OUT, guard.observe(connected = false, enabledInSettings = true, nowMs = 4_000L))
        assertFalse(guard.canDispatchPhysical)
        assertEquals(AccessibilityHealth.TIMED_OUT, guard.observe(connected = true, enabledInSettings = true, nowMs = 4_200L))
        assertFalse(guard.canDispatchPhysical)
    }

    @Test
    fun realRevocationFailsImmediatelyWithoutWaitingForGrace() {
        val guard = SessionHealthGuard(graceMs = 3_000L)
        assertEquals(AccessibilityHealth.REVOKED, guard.observe(connected = false, enabledInSettings = false, nowMs = 1_000L))
        assertFalse(guard.canDispatchPhysical)
        assertEquals(AccessibilityHealth.REVOKED, guard.observe(connected = true, enabledInSettings = true, nowMs = 1_100L))
        assertFalse(guard.canDispatchPhysical)
    }

    @Test
    fun userStopDuringGraceIsImmediateAndNeverResumes() {
        val guard = SessionHealthGuard(graceMs = 3_000L)
        assertEquals(AccessibilityHealth.REBINDING, guard.observe(connected = false, enabledInSettings = true, nowMs = 1_000L))
        guard.stop()
        assertEquals(AccessibilityHealth.STOPPED, guard.health)
        assertFalse(guard.canDispatchPhysical)
        assertEquals(AccessibilityHealth.STOPPED, guard.observe(connected = true, enabledInSettings = true, nowMs = 1_200L))
        assertFalse(guard.canDispatchPhysical)
    }

    @Test
    fun rejectedBatchReceiptsCarryFailedStatusAndNonEmptyCode() {
        val updates = listOf(
            RemoteCommandUpdate("c_1", "ready", null, JSONObject("""{"type":"computer.click","x":100,"y":200}""")),
            RemoteCommandUpdate("c_2", "ready", null, JSONObject("""{"type":"computer.press","key":"ENTER"}""")),
        )
        val results = SessionHealthGuard.failedResults(updates, { 1_797_900_000_000L })
        assertEquals(2, results.size)
        for ((i, r) in results.withIndex()) {
            assertEquals(updates[i].commandId, r.getString("command_id"))
            assertEquals("failed", r.getString("status"))
            assertEquals("accessibility_not_connected", r.getString("code"))
            assertTrue(r.getDouble("timestamp") > 0)
        }
    }

    @Test
    fun newSessionResetsGuardAfterPreviousStopOrTerminalFailure() {
        val guard = SessionHealthGuard(graceMs = 3_000L)
        guard.stop()
        assertEquals(AccessibilityHealth.STOPPED, guard.health)
        guard.reset()
        assertEquals(AccessibilityHealth.CONNECTED, guard.health)
        assertTrue(guard.canDispatchPhysical)

        assertEquals(AccessibilityHealth.REVOKED, guard.observe(connected = false, enabledInSettings = false, nowMs = 10L))
        guard.reset()
        assertEquals(AccessibilityHealth.CONNECTED, guard.health)
        assertTrue(guard.canDispatchPhysical)
    }

    @Test
    fun lateCallbacksAfterManualStopDuringRebindCannotRestartSession() {
        val guard = SessionHealthGuard(graceMs = 3_000L)
        assertEquals(AccessibilityHealth.REBINDING, guard.observe(connected = false, enabledInSettings = true, nowMs = 1_000L))
        guard.stop()

        assertEquals(AccessibilityHealth.STOPPED, guard.observe(connected = true, enabledInSettings = true, nowMs = 1_200L))
        assertEquals(AccessibilityHealth.STOPPED, guard.observe(connected = false, enabledInSettings = true, nowMs = 5_000L))
        assertEquals(AccessibilityHealth.STOPPED, guard.observe(connected = false, enabledInSettings = false, nowMs = 5_100L))
        guard.stop()
        assertEquals(AccessibilityHealth.STOPPED, guard.health)
        assertFalse(guard.canDispatchPhysical)
    }

    @Test
    fun lateRebindAfterProjectionStopOrRevocationNeverResumes() {
        val guard = SessionHealthGuard(graceMs = 3_000L)
        guard.observe(connected = false, enabledInSettings = true, nowMs = 1_000L)
        guard.stop()
        assertEquals(AccessibilityHealth.STOPPED, guard.observe(connected = true, enabledInSettings = true, nowMs = 1_500L))
        assertFalse(guard.canDispatchPhysical)

        val revoked = SessionHealthGuard(graceMs = 3_000L)
        assertEquals(AccessibilityHealth.REVOKED, revoked.observe(connected = false, enabledInSettings = false, nowMs = 500L))
        revoked.stop()
        assertEquals(AccessibilityHealth.STOPPED, revoked.observe(connected = true, enabledInSettings = true, nowMs = 900L))
        assertFalse(revoked.canDispatchPhysical)
    }

    @Test
    fun settingsCheckDistinguishesRevocationFromTransientUnbind() {
        val expected = "com.skyphone.overlay.debug/com.skyphone.overlay.input.SkyAccessibilityService"
        val list = "com.example/.OtherService:$expected"
        assertTrue(SkyAccessibilityService.containsComponent(list, expected.uppercase(), masterEnabled = true))
        assertFalse(SkyAccessibilityService.containsComponent("com.example/.OtherService", expected, masterEnabled = true))
        assertFalse(SkyAccessibilityService.containsComponent(list, expected, masterEnabled = false))
        assertFalse(SkyAccessibilityService.containsComponent(null, expected, masterEnabled = true))
    }

    @Test
    fun settingsCheckMatchesReleaseShortFormWrittenBySystemSettings() {
        val full = "com.skyphone.overlay/com.skyphone.overlay.input.SkyAccessibilityService"
        val short = "com.skyphone.overlay/.input.SkyAccessibilityService"
        assertTrue(SkyAccessibilityService.containsComponent("com.example/.OtherService:$short", full, masterEnabled = true))
        assertTrue(SkyAccessibilityService.containsComponent(full, short, masterEnabled = true))
        assertTrue(SkyAccessibilityService.containsComponent(" $short ", full, masterEnabled = true))
    }

    @Test
    fun settingsCheckRejectsMalformedOrDifferentComponents() {
        val expected = "com.skyphone.overlay/com.skyphone.overlay.input.SkyAccessibilityService"
        assertFalse(SkyAccessibilityService.containsComponent("com.skyphone.overlay/.input.OtherService", expected, masterEnabled = true))
        assertFalse(SkyAccessibilityService.containsComponent("com.skyphone.overlay.other/.input.SkyAccessibilityService", expected, masterEnabled = true))
        assertFalse(SkyAccessibilityService.containsComponent("com.skyphone.overlay/:com.skyphone.overlay:/missing", expected, masterEnabled = true))
        assertFalse(SkyAccessibilityService.containsComponent("", expected, masterEnabled = true))
        assertFalse(SkyAccessibilityService.containsComponent(expected, "malformed", masterEnabled = true))
    }

    @Test
    fun releaseShortFormSettingKeepsRebindGraceInsteadOfFalseRevocation() {
        val full = "com.skyphone.overlay/com.skyphone.overlay.input.SkyAccessibilityService"
        val short = "com.skyphone.overlay/.input.SkyAccessibilityService"
        val enabled = SkyAccessibilityService.containsComponent(short, full, masterEnabled = true)
        val guard = SessionHealthGuard(graceMs = 3_000L)
        assertEquals(AccessibilityHealth.REBINDING, guard.observe(connected = false, enabledInSettings = enabled, nowMs = 1_000L))
        assertFalse(guard.canDispatchPhysical)
        assertEquals(AccessibilityHealth.CONNECTED, guard.observe(connected = true, enabledInSettings = enabled, nowMs = 2_000L))
        assertTrue(guard.canDispatchPhysical)
    }
}
