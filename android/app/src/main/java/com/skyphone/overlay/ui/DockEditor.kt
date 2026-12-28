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
        val order = listOf("收起") + draft.visible.map { it.title } + "停止"
        summary.text = getString(R.string.dock_selection, draft.count, order.joinToString(" › "))
        list.removeAllViews()
        for (item in draft.order) {
            val selected = item in draft.enabled
            val index = draft.visible.indexOf(item)
            fun arrow(delta: Int, enabled: Boolean) =
                label(if (delta < 0) "↑" else "↓", 21).apply {
                    contentDescription = (if (delta < 0) "上移" else "下移") + item.title
                    action(radius = 16) { render(draft.move(item, delta)) }
                    isEnabled = enabled
                    alpha = if (enabled) 1f else .20f
                }
            list.put(stack(false).apply {
                put(check(item.title, selected) { render(draft.select(item, it)) }, w = 0, weight = 1f)
                put(arrow(-1, index > 0), w = dp(48))
                put(arrow(1, selected && index < draft.visible.lastIndex), w = dp(48))
            })
        }
        list.put(View(this).apply { setBackgroundColor(edge) }, h = 1)
        list.put(check("显示会话时长", draft.timer) { draft = draft.copy(timer = it) })
        list.put(check("图标下显示文字", draft.labels) { draft = draft.copy(labels = it) })
    }
    val body = stack().apply {
        setPadding(dp(20), dp(10), dp(20), dp(4))
        put(summary)
        put(stack(false).apply {
            for ((title, preset) in listOf("精简" to DockMenu.MINIMAL, "默认" to DockMenu.DEFAULT, "全部" to DockMenu.ALL)) {
                put(label(title, 15, bold = true).apply {
                    action(soft, radius = 16) { render(preset) }
                }, w = 0, weight = 1f)
            }
        }, 12)
        put(list, 6)
        put(label("箭头调整顺序。收起和停止始终保留。隐藏按钮不会改变麦克风或助手声音的状态。",
            14, muted).apply { gravity = Gravity.START }, 6)
    }
    render(draft)
    dockDialog = AlertDialog.Builder(this)
        .setTitle("自定义悬浮菜单")
        .setView(ScrollView(this).apply { addView(body) })
        .setNegativeButton("取消", null)
        .setPositiveButton("应用") { _, _ ->
            DockStyle.saveMenu(prefs, draft)
            MarkWindow.current?.redraw()
            show(Page.MARKS)
        }.setOnDismissListener { dockDialog = null }
        .show()
}
