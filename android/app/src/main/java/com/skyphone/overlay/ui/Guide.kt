package com.skyphone.overlay.ui

import android.content.Context
import android.view.Gravity
import android.view.View
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import com.skyphone.overlay.R

fun Context.guide(next: () -> Unit, finish: () -> Unit) = stack().apply {
    put(stack(false).apply {
        put(label(getString(R.string.app_name), 21, bold = true).apply { gravity = Gravity.START }, w = 0, weight = 1f)
        put(label(getString(R.string.action_later), 16, muted).apply { action(click = finish) }, w = WRAP_CONTENT)
    })
    put(View(context), h = dp(20), weight = 1f)
    put(Brand(context, true), h = dp(if (resources.configuration.screenHeightDp < 510) 136 else 218))
    put(label(getString(R.string.guide_title), 30, bold = true), 22)
    put(label(getString(R.string.guide_body), 16, muted), 16)
    put(label(getString(R.string.guide_overlay_hint), 15, muted), 14)
    put(View(context), h = dp(32), weight = 1.6f)
    put(button(getString(R.string.action_start_voice), true, next))
}
