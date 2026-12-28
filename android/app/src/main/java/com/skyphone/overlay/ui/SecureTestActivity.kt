package com.skyphone.overlay.ui

import android.app.Activity
import android.os.Bundle
import android.view.WindowManager
import com.skyphone.overlay.R

class SecureTestActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        window.addFlags(WindowManager.LayoutParams.FLAG_SECURE)
        setContentView(android.widget.ScrollView(this).apply {
            isFillViewport = true
            addView(stack().apply {
                setPadding(dp(24), dp(48), dp(24), dp(48))
                put(label(getString(R.string.tools_secure_test), 26, bold = true))
                put(label(getString(R.string.secure_test_body), 16, muted), 16)
                put(button(getString(R.string.tools_save_frame), true) { confirmSnapshot() }, 24)
                put(button(getString(R.string.action_back)) { finish() }, 12)
            })
        })
    }
}
