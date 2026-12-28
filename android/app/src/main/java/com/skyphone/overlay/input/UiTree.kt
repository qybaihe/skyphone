package com.skyphone.overlay.input

internal data class UiCandidate(
    val text: String,
    val contentDesc: String,
    val viewId: String,
    val clickable: Boolean,
    val enabled: Boolean,
    val bounds: ScreenBounds,
)

internal fun scoreCandidate(candidate: UiCandidate, query: String): Int? {
    val q = query.trim().lowercase()
    if (q.isEmpty() || !candidate.enabled) return null
    val text = candidate.text.trim().lowercase()
    val desc = candidate.contentDesc.trim().lowercase()
    val rank = when {
        (text.isNotEmpty() && text == q) || (desc.isNotEmpty() && desc == q) -> 0
        (desc.isNotEmpty() && desc.trim('"', '“', '”').startsWith(q)) ||
            (text.isNotEmpty() && text.startsWith(q)) -> 1
        (text.isNotEmpty() && text.contains(q)) || (desc.isNotEmpty() && desc.contains(q)) -> 2
        candidate.viewId.isNotEmpty() && candidate.viewId.lowercase().contains(q) -> 3
        else -> return null
    }
    return rank + if (candidate.clickable) 0 else 100
}

internal fun selectCandidate(candidates: List<UiCandidate>, query: String): UiCandidate? =
    candidates
        .mapNotNull { c -> scoreCandidate(c, query)?.let { it to c } }
        .minByOrNull { it.first }
        ?.second
