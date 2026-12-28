package com.skyphone.overlay.service

import com.skyphone.overlay.service.ReconnectPolicy.Action.*
import com.skyphone.overlay.net.SkydiveHttpException
import org.junit.Assert.*
import org.junit.Test

class ReconnectPolicyTest {
    private val p = ReconnectPolicy()

    @Test fun timerStartsOnFirstReadyAndSurvivesReconnect() {
        p.connecting(100)
        assertNull(p.firstReadyAt)
        assertEquals(REPLACE, p.failed(1_000))
        assertEquals(CONNECT, p.tick(2_000, true))
        assertNull(p.firstReadyAt)

        assertEquals(3_500L, p.ready(3_500))
        assertEquals(REPLACE, p.failed(5_000))
        assertEquals(3_500L, p.firstReadyAt)
        assertEquals(CONNECT, p.tick(7_000, true))
        assertEquals(3_500L, p.ready(8_000))
        p.stop()
        assertNull(p.firstReadyAt)
    }

    @Test fun shortLossKeepsPeer() {
        p.network(false, 0)
        assertEquals(WAIT, p.tick(4999, true))
        p.network(true, 4999)
        assertEquals(WAIT, p.tick(6000, true))
    }

    @Test fun duplicateFailuresDoNotSpawnExtraPeers() {
        p.network(false, 0)
        assertEquals(REPLACE, p.tick(5000, false))
        assertEquals(WAIT, p.failed(5100))
        assertEquals(WAIT, p.tick(6000, false))
        assertEquals(CONNECT, p.tick(7000, true))
        assertEquals(WAIT, p.tick(7100, true))
        assertEquals(REPLACE, p.tick(37000, true))
        assertEquals(WAIT, p.tick(38999, true))
        assertEquals(CONNECT, p.tick(39000, true))
    }

    @Test fun stopIsFinal() {
        p.failed(0)
        p.stop()
        assertEquals(WAIT, p.tick(5000, true))
        assertEquals(WAIT, p.failed(5200))
    }

    @Test fun offlineTimeout() {
        p.failed(0)
        assertEquals(GIVE_UP, p.tick(180000, false))
    }

    @Test fun retryLimitAndReset() {
        var now = 0L
        repeat(6) {
            assertEquals(REPLACE, p.failed(now))
            now += 1000L shl it
            assertEquals(CONNECT, p.tick(now, true))
        }
        assertEquals(GIVE_UP, p.failed(now))
        p.ready(now)
        p.tick(now+15000, true)
        assertEquals(REPLACE, p.failed(now+16000))
        assertEquals(CONNECT, p.tick(now+17000, true))
    }

    @Test fun midSessionRenegotiationReconnectsImmediatelyWithoutBackoffOrTimerReset() {
        p.connecting(100)
        assertEquals(3_500L, p.ready(3_500))

        assertEquals(REPLACE, p.reconnectNow(10_000, online = true))
        assertEquals(WAIT, p.reconnectNow(10_050, online = true))
        assertEquals(CONNECT, p.tick(10_100, online = true))
        assertEquals(3_500L, p.ready(11_000))
        assertEquals(3_500L, p.firstReadyAt)

        assertEquals(REPLACE, p.failed(12_000))
        assertEquals(WAIT, p.tick(12_999, online = true))
        assertEquals(CONNECT, p.tick(13_000, online = true))
    }

    @Test fun reconnectNowWaitsForNetworkWhenOfflineAndRespectsStop() {
        p.connecting(0)
        assertEquals(1_000L, p.ready(1_000))
        assertEquals(REPLACE, p.reconnectNow(2_000, online = false))
        assertEquals(WAIT, p.tick(2_500, online = false))
        assertEquals(CONNECT, p.tick(3_000, online = true))

        p.stop()
        assertEquals(WAIT, p.reconnectNow(4_000, online = true))
    }

    @Test fun needsAnnotationRenegotiationOnAnyReadyCapabilityChange() {
        assertTrue(ReconnectPolicy.needsAnnotationRenegotiation(
            sessionReady = true,
            handshakeInFlight = false,
            negotiatedMarks = false,
            windowAttached = true,
            annotationsEnabled = true,
        ))
        // Mid-session disable: all overlay options off (window dismissed), annotations off with the
        // dock still attached, or overlay permission revoked while preferences stay on.
        assertTrue(ReconnectPolicy.needsAnnotationRenegotiation(true, false, true, false, false))
        assertTrue(ReconnectPolicy.needsAnnotationRenegotiation(true, false, true, true, false))
        assertTrue(ReconnectPolicy.needsAnnotationRenegotiation(true, false, true, false, true))

        assertFalse(ReconnectPolicy.needsAnnotationRenegotiation(true, false, true, true, true))
        assertFalse(ReconnectPolicy.needsAnnotationRenegotiation(true, false, false, false, false))
        assertFalse(ReconnectPolicy.needsAnnotationRenegotiation(true, false, false, true, false))
        assertFalse(ReconnectPolicy.needsAnnotationRenegotiation(true, false, false, false, true))
        assertFalse(ReconnectPolicy.needsAnnotationRenegotiation(false, false, false, true, true))
        assertFalse(ReconnectPolicy.needsAnnotationRenegotiation(false, false, true, false, false))
        assertFalse(ReconnectPolicy.needsAnnotationRenegotiation(true, true, false, true, true))
        assertFalse(ReconnectPolicy.needsAnnotationRenegotiation(true, true, true, false, false))
    }

    @Test fun disableThenReenableMidSessionReplacesPeerEachTimeWithoutBackoff() {
        p.connecting(100)
        assertEquals(1_000L, p.ready(1_000))

        assertEquals(REPLACE, p.reconnectNow(5_000, online = true))
        assertEquals(WAIT, p.reconnectNow(5_050, online = true))
        assertEquals(CONNECT, p.tick(5_200, online = true))
        assertEquals(1_000L, p.ready(6_000))

        assertEquals(REPLACE, p.reconnectNow(9_000, online = true))
        assertEquals(CONNECT, p.tick(9_200, online = true))
        assertEquals(1_000L, p.ready(10_000))
        assertEquals(1_000L, p.firstReadyAt)

        assertEquals(REPLACE, p.failed(11_000))
        assertEquals(WAIT, p.tick(11_999, online = true))
        assertEquals(CONNECT, p.tick(12_000, online = true))
    }

    @Test fun noAuthQuotaOrCertificateRetries() {
        for (code in listOf(400,401,403,429)) assertFalse(ReconnectPolicy.transient(SkydiveHttpException(code,"")))
        assertFalse(ReconnectPolicy.transient(javax.net.ssl.SSLHandshakeException("certificate")
            .apply { initCause(java.security.cert.CertificateException()) }))
        assertFalse(ReconnectPolicy.transient(javax.net.ssl.SSLPeerUnverifiedException("")))
        assertTrue(ReconnectPolicy.transient(javax.net.ssl.SSLHandshakeException("socket closed")))
        assertTrue(ReconnectPolicy.transient(java.net.SocketTimeoutException()))
        assertTrue(ReconnectPolicy.transient(SkydiveHttpException(503,"")))
    }
}
