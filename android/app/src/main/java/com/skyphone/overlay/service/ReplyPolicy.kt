package com.skyphone.overlay.service

import org.json.JSONObject
import java.util.Locale

/** Latest final label wins. Never feed this the drawing preview stream or app text. */
internal class ReplyPolicy {
    enum class Decision { IGNORE, QUEUE, STOP }
    companion object {
        const val WAIT_MS = 650L
        const val EXPIRY_MS = 6_000L
        const val CLOUD_GUARD_MS = 2_000L
        const val MAX_CHARS = 300
        private val spaces = Regex("""\s+""")
    }

    private data class Label(val key: String, val text: String, val at: Long)
    private val seen = linkedSetOf<String>()
    private var last: Label? = null
    private var pending = false
    private var playing = false
    private var remoteAt: Long? = null

    fun rendered(id: String, command: JSONObject, now: Long): Decision {
        val drawing = command.optString("drawing_id")
        when (command.optString("type")) {
            "computer.clear", "computer.annotations.clear" -> {
                if (drawing.isNotEmpty() && drawing != last?.key) return Decision.IGNORE
                cancel()
                return Decision.STOP
            }
            "computer.label" -> Unit
            else -> return Decision.IGNORE
        }
        if (id.startsWith("draft:") || id in seen) return Decision.IGNORE
        val raw = command.opt("text") as? String ?: return Decision.IGNORE
        val clean = spaces.replace(raw.take(2048), " ").trim()
        if (clean.isEmpty()) return Decision.IGNORE
        val text = if (clean.length > MAX_CHARS) {
            clean.take(MAX_CHARS).dropLastWhile { it.isHighSurrogate() }.trimEnd() + "…"
        } else clean
        if (id.isNotBlank()) seen.add(id)
        if (seen.size > 64) seen.remove(seen.first())
        if (remoteAt?.let { now - it < CLOUD_GUARD_MS } == true) return Decision.IGNORE
        if (last?.let { it.text == text && (pending || playing || now - it.at < 2_500) } == true) {
            return Decision.IGNORE
        }
        last = Label(drawing.ifEmpty { id }, text, now)
        pending = true
        playing = false
        return Decision.QUEUE
    }

    fun remoteSpeech(now: Long) {
        remoteAt = maxOf(now, remoteAt ?: now)
        cancel()
    }

    fun newTurn() {
        remoteAt = null
        cancel()
    }

    fun finished() { playing = false }

    fun cancel() {
        last = null
        pending = false
        playing = false
    }

    /** Only the main thread consumes the label, once, after waiting for a possible cloud reply. */
    fun take(now: Long): String? {
        val label = last ?: return null
        val age = now - label.at
        if (!pending || age < WAIT_MS) return null
        pending = false
        playing = age <= EXPIRY_MS
        return label.text.takeIf { playing }
    }
}

/** Room for different vendor locale tags, but never select network or uninstalled voices. */
internal data class ReplyVoice(
    val name: String, val locale: Locale, val network: Boolean, val missing: Boolean, val quality: Int,
) {
    val eligible get() = !network && !missing && name.isNotBlank() && locale.language in setOf("zh", "cmn")

    companion object {
        fun ranked(voices: List<ReplyVoice>, current: String?): List<ReplyVoice> =
            voices.filter { it.eligible }.sortedWith(
                compareByDescending<ReplyVoice> { it.locale.country == "CN" || it.locale.script == "Hans" }
                    .thenByDescending { it.name == current }
                    .thenByDescending { it.quality }
                    .thenBy { it.name },
            )
    }
}
