package com.skyphone.overlay.ui

import android.app.AlertDialog
import android.view.Gravity
import android.view.View
import android.widget.CheckBox
import android.widget.ScrollView
import com.skyphone.overlay.MainActivity
import com.skyphone.overlay.Page
import com.skyphone.overlay.R
import com.skyphone.overlay.marks.MarkWindow

/** Work on a local copy. Back, Cancel or leaving the activity discards all changes. */
internal fun MainActivity.editDockMenu() {
    if (dockDialog != null) return
    var draft = DockStyle.menu(prefs)
    val summary = label("", 14, muted).apply {
        gravity = Gravity.START
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
    }
    val list = stack()
    fun check(title: String, checked: Boolean, onChange: (Boolean) -> Unit) = CheckBox(this).apply {
        text = title
        textSize = 16f
        setTextColor(ink)
        minimumHeight = dp(48)
        isChecked = checked
        setOnCheckedChangeListener { _, selected -> onChange(selected) }
    }
    fun render(next: DockMenu) {
        draft = next
        val order = listOf(getString(R.string.action_collapse)) +
            draft.visible.map { getString(it.titleRes) } + getString(R.string.action_stop)
        summary.text = getString(R.string.dock_selection, draft.count, order.joinToString(" › "))
        list.removeAllViews()
        for (item in draft.order) {
            val selected = item in draft.enabled
            val index = draft.visible.indexOf(item)
            val title = getString(item.titleRes)
            fun arrow(delta: Int, enabled: Boolean) =
                label(if (delta < 0) "↑" else "↓", 21).apply {
                    contentDescription = getString(
                        if (delta < 0) R.string.dock_move_up else R.string.dock_move_down, title,
                    )
                    action(radius = 16) { render(draft.move(item, delta)) }
                    isEnabled = enabled
                    alpha = if (enabled) 1f else .20f
                }
            list.put(stack(false).apply {
                put(check(title, selected) { render(draft.select(item, it)) }, w = 0, weight = 1f)
                put(arrow(-1, index > 0), w = dp(48))
                put(arrow(1, selected && index < draft.visible.lastIndex), w = dp(48))
            })
        }
        list.put(View(this).apply { setBackgroundColor(edge) }, h = 1)
        list.put(check(getString(R.string.dock_editor_show_timer), draft.timer) { draft = draft.copy(timer = it) })
        list.put(check(getString(R.string.dock_editor_show_labels), draft.labels) { draft = draft.copy(labels = it) })
    }
    val body = stack().apply {
        setPadding(dp(20), dp(10), dp(20), dp(4))
        put(summary)
        put(stack(false).apply {
            for ((title, preset) in listOf(
                getString(R.string.dock_preset_minimal) to DockMenu.MINIMAL,
                getString(R.string.dock_preset_default) to DockMenu.DEFAULT,
                getString(R.string.dock_preset_all) to DockMenu.ALL,
            )) {
                put(label(title, 15, bold = true).apply {
                    action(soft, radius = 16) { render(preset) }
                }, w = 0, weight = 1f)
            }
        }, 12)
        put(list, 6)
        put(label(getString(R.string.dock_editor_hint), 14, muted).apply { gravity = Gravity.START }, 6)
    }
    render(draft)
    dockDialog = AlertDialog.Builder(this)
        .setTitle(R.string.marks_customize_menu)
        .setView(ScrollView(this).apply { addView(body) })
        .setNegativeButton(R.string.action_cancel, null)
        .setPositiveButton(R.string.dock_editor_apply) { _, _ ->
            DockStyle.saveMenu(prefs, draft)
            MarkWindow.current?.redraw()
            show(Page.MARKS)
        }.setOnDismissListener { dockDialog = null }
        .show()
}
