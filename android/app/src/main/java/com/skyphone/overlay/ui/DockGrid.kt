package com.skyphone.overlay.ui

import android.content.Context
import android.view.View
import android.view.ViewGroup

/** Measure before publishing the touch region. No scroll or hidden overflow actions. */
internal class DockGrid(context: Context) : ViewGroup(context) {
    private val target = context.dp(48)
    private val edge = context.dp(4)
    private var rowHeight = target
    private var cells = emptyList<DockBox>()

    fun submit(views: List<View>, labels: Boolean) {
        removeAllViews()
        rowHeight = if (labels) context.dp(54) else target
        for (view in views) addView(view)
    }

    fun plan(width: Int) = DockGridPlan(childCount, width, target, edge)

    override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
        val plan = plan(MeasureSpec.getSize(widthMeasureSpec))
        val h = resolveSize(rowHeight * plan.rows, heightMeasureSpec)
        setMeasuredDimension(resolveSize(plan.width, widthMeasureSpec), h)
        val inset = (measuredWidth - plan.width) / 2
        cells = List(childCount) { i -> plan.cell(i, h).let { it.copy(x = it.x + inset) } }
        for ((i, b) in cells.withIndex()) {
            getChildAt(i).measure(MeasureSpec.makeMeasureSpec(b.w, MeasureSpec.EXACTLY),
                MeasureSpec.makeMeasureSpec(b.h, MeasureSpec.EXACTLY))
        }
    }

    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        for ((i, cell) in cells.withIndex()) {
            getChildAt(i).layout(cell.x, cell.y, cell.right, cell.bottom)
        }
    }
}
