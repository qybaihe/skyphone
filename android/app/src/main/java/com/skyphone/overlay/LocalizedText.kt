package com.skyphone.overlay

import android.content.Context
import androidx.annotation.StringRes

/** A string resource plus format arguments, safe to carry through pure-JVM code until a Context is available. */
data class LocalizedText(@get:StringRes val resId: Int, val args: List<Any> = emptyList()) {
    constructor(@StringRes resId: Int, vararg args: Any) : this(resId, args.toList())

    fun resolve(context: Context): String =
        if (args.isEmpty()) context.getString(resId) else context.getString(resId, *args.toTypedArray())
}
