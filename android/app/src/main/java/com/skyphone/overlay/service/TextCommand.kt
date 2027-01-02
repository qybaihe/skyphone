package com.skyphone.overlay.service

import com.skyphone.overlay.ui.SessionStatus

/**
 * Typed commands ride the live session's DataChannel next to microphone audio. Microphone mute
 * and audio-focus pause never gate them; only a ready session with an open channel does.
 */
internal object TextCommand {
    const val MAX_CHARS = 2000

    enum class Draft { OK, EMPTY, TOO_LONG }
    enum class Outcome { SENT, EMPTY, TOO_LONG, NOT_READY, FAILED }

    /** Outer whitespace is dropped like the desktop stdin path; interior newlines are preserved. */
    fun normalize(raw: String?): String = raw?.trim().orEmpty()

    fun check(raw: String?): Draft {
        val text = normalize(raw)
        return when {
            text.isEmpty() -> Draft.EMPTY
            text.length > MAX_CHARS -> Draft.TOO_LONG
            else -> Draft.OK
        }
    }

    fun canSend(status: SessionStatus, channelOpen: Boolean): Boolean =
        channelOpen && (status == SessionStatus.CONNECTED || status == SessionStatus.EXECUTING)
}
