package com.skyphone.overlay

import com.skyphone.overlay.webrtc.VideoSenderPolicy
import org.junit.Assert.assertEquals
import org.junit.Test
import org.webrtc.RtpParameters

class VideoSenderPolicyTest {
    @Test
    fun congestionKeepsResolutionAndOverridesAnyDownscaleFactor() {
        assertEquals(
            RtpParameters.DegradationPreference.MAINTAIN_RESOLUTION,
            VideoSenderPolicy.DEGRADATION_PREFERENCE,
        )
        val encoding = RtpParameters.Encoding("v0", true, 2.0)
        VideoSenderPolicy.configureEncoding(encoding)
        assertEquals(1.0, encoding.scaleResolutionDownBy!!, 0.0)
        assertEquals(VideoSenderPolicy.MIN_BITRATE_BPS, encoding.minBitrateBps)
        assertEquals(VideoSenderPolicy.MAX_BITRATE_BPS, encoding.maxBitrateBps)
        assertEquals(VideoSenderPolicy.MAX_FRAMERATE, encoding.maxFramerate)
    }
}
