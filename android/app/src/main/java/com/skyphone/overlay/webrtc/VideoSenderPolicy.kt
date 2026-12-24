package com.skyphone.overlay.webrtc

import org.webrtc.RtpParameters

internal object VideoSenderPolicy {
    const val MIN_BITRATE_BPS = 1_200_000
    const val MAX_BITRATE_BPS = 2_500_000
    const val MAX_FRAMERATE = 15
    val DEGRADATION_PREFERENCE = RtpParameters.DegradationPreference.MAINTAIN_RESOLUTION

    fun configureEncoding(encoding: RtpParameters.Encoding) {
        encoding.minBitrateBps = MIN_BITRATE_BPS
        encoding.maxBitrateBps = MAX_BITRATE_BPS
        encoding.maxFramerate = MAX_FRAMERATE
        encoding.scaleResolutionDownBy = 1.0
    }

    fun configureParameters(params: RtpParameters): Boolean {
        params.degradationPreference = DEGRADATION_PREFERENCE
        val encoding = params.encodings.firstOrNull() ?: return false
        configureEncoding(encoding)
        return true
    }
}
