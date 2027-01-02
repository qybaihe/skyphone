package com.skyphone.overlay.ui

import androidx.annotation.StringRes
import com.skyphone.overlay.R

/** IDs, not enum ordinals, are persisted. Collapse/drag and Stop are never optional. */
internal enum class DockAction(val id: String, @get:StringRes val titleRes: Int) {
    MIC("mic", R.string.dock_action_mic),
    SPEAKER("speaker", R.string.dock_action_speaker),
    TEXT("text", R.string.dock_action_text),
    MOVE("move", R.string.dock_action_move),
    LOCK("lock", R.string.action_lock_dock),
    CAPTIONS("captions", R.string.dock_action_captions),
    CLEAR("clear", R.string.dock_action_clear),
}

internal data class DockMenu(
    val order: List<DockAction>,
    val enabled: Set<DockAction>,
    val timer: Boolean = true,
    val labels: Boolean = true,
) {
    val visible get() = order.filter { it in enabled }
    val count get() = enabled.size.toString() + " / " + order.size
    fun select(item: DockAction, show: Boolean) =
        copy(enabled = if (show) enabled + item else enabled - item)

    fun move(item: DockAction, delta: Int): DockMenu {
        if (item !in enabled || (delta != -1 && delta != 1)) return this
        val shown = visible
        val neighbor = shown.getOrNull(shown.indexOf(item) + delta) ?: return this
        return copy(order = order.map {
            when (it) {
                neighbor -> item
                item -> neighbor
                else -> it
            }
        })
    }

    fun encode() = order.joinToString(",") { if (it in enabled) it.id else "-" + it.id }

    companion object {
        const val ITEMS = "session_menu_items"
        const val TIMER = "session_menu_timer"
        const val LABELS = "session_menu_labels"
        val DEFAULT = DockMenu(DockAction.entries, setOf(DockAction.MIC, DockAction.SPEAKER, DockAction.MOVE, DockAction.LOCK))
        val MINIMAL = DockMenu(DockAction.entries, setOf(DockAction.MIC, DockAction.SPEAKER), timer = false)
        val ALL = DockMenu(DockAction.entries, DockAction.entries.toSet())

        /** Keep intentional all-hidden menus. Ignore unknown actions and never
         * auto-enable a newly added action in a previously customized menu. */
        fun decode(raw: String?, timer: Boolean = true, labels: Boolean = true): DockMenu {
            val seen = linkedSetOf<DockAction>()
            val enabled = mutableSetOf<DockAction>()
            for (slot in raw.orEmpty().split(',')) {
                val item = DockAction.entries.find { it.id == slot.removePrefix("-") } ?: continue
                if (seen.add(item) && !slot.startsWith("-")) enabled += item
            }
            if (seen.isEmpty()) return DEFAULT.copy(timer = timer, labels = labels)
            return DockMenu(seen.toList() + DockAction.entries.filterNot(seen::contains), enabled, timer, labels)
        }
    }
}

/** It is safe to silence a connecting session; never open its mic until it is ready.
 * While another app holds audio focus, the mic slot resumes voice instead of toggling mute. */
internal data class DockMic(
    val muted: Boolean,
    val connecting: Boolean = false,
    val voicePaused: Boolean = false,
) {
    val request: Boolean? get() = if (voicePaused || (connecting && muted)) null else !muted
    @get:StringRes val labelRes get() = when {
        voicePaused -> R.string.action_resume_voice
        muted && connecting -> R.string.dock_mic_off
        muted -> R.string.dock_mic_unmute
        else -> R.string.dock_mic_mute
    }
    @get:StringRes val descriptionRes get() = when {
        voicePaused -> R.string.dock_mic_desc_paused
        muted && connecting -> R.string.dock_mic_desc_muted_connecting
        muted -> R.string.dock_mic_desc_muted
        else -> R.string.dock_mic_desc_active
    }
}

/** Balance rows instead of leaving the stop action alone on the last row. */
internal class DockGridPlan(
    private val count: Int,
    available: Int,
    target: Int,
    gap: Int,
) {
    private val edge = gap.coerceIn(0, available / 2)
    private val capacity = ((available - edge * 2) / target).coerceIn(1, 6)
    val rows = (count + capacity - 1) / capacity
    private val columns = (count + rows - 1) / rows
    val width = minOf(available, columns * target + 2 * edge)
    fun cell(index: Int, height: Int): DockBox {
        val short = count / rows
        val longer = count % rows
        val cut = longer * columns
        val row = if (index < cut) index / columns else longer + (index - cut) / short
        val n = if (row < longer) columns else short
        val col = index - (short * row + minOf(row, longer))
        fun x(i: Int) = edge + (width - 2 * edge) * i / n
        fun y(i: Int) = height * i / rows
        return DockBox(x(col), y(row), x(col + 1) - x(col), y(row + 1) - y(row))
    }
}
