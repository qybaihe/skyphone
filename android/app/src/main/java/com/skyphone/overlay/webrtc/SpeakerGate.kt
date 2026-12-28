package com.skyphone.overlay.webrtc

/** A short-lived local duck must never undo an explicit output preference. */
internal class SpeakerGate {
    var silent = false
    var ducked = false
    val blocked get() = silent || ducked
}
