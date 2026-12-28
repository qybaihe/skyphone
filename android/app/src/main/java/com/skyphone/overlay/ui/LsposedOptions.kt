package com.skyphone.overlay.ui

import android.app.AlertDialog
import com.skyphone.overlay.MainActivity
import com.skyphone.overlay.R

internal fun MainActivity.showLsposedOptions() {
    AlertDialog.Builder(this).setTitle(R.string.settings_lsposed)
        .setMessage(R.string.lsposed_message)
        .setPositiveButton(R.string.lsposed_ok, null)
        .show()
}
