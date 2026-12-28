package com.skyphone.overlay.webrtc

/** A short-lived local duck or focus pause must never undo an explicit output preference. */
internal class SpeakerGate {
    var silent = false
    var ducked = false
    var playbackPaused = false
    val blocked get() = silent || ducked || playbackPaused
}
