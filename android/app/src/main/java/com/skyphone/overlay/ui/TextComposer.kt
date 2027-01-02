package com.skyphone.overlay.ui

import android.content.Context
import android.text.Editable
import android.text.InputType
import android.text.TextWatcher
import android.view.Gravity
import android.view.KeyEvent
import android.view.View
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.view.WindowInsets
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import android.widget.LinearLayout
import androidx.core.view.isVisible
import com.skyphone.overlay.R
import com.skyphone.overlay.service.TextCommand

/**
 * Compact multi-line command box hosted in its own snug, focusable overlay window.
 * The window exists only while editing; removing it returns focus to the app underneath.
 */
internal class TextComposer(
    context: Context,
    private val onSend: (String) -> Unit,
    private val onCancel: () -> Unit,
    private val onDraft: (String) -> Unit,
    private val onInsetsChanged: () -> Unit,
) : LinearLayout(context) {
    private var ink = DockStyle.ink(0)
    private var ready = false
    private var notice: String? = null
    private var keyboardRequested = false
    var imeBottom = 0
        private set

    private val input = EditText(context).apply {
        hint = context.getString(R.string.text_command_hint)
        contentDescription = context.getString(R.string.text_command_field_desc)
        textSize = 16f
        inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE or
            InputType.TYPE_TEXT_FLAG_CAP_SENTENCES
        imeOptions = EditorInfo.IME_ACTION_SEND or EditorInfo.IME_FLAG_NO_EXTRACT_UI
        importantForAutofill = View.IMPORTANT_FOR_AUTOFILL_NO_EXCLUDE_DESCENDANTS
        isSaveEnabled = false
        setSingleLine(false)
        minLines = 1
        maxLines = 4
        setHorizontallyScrolling(false)
        gravity = Gravity.START or Gravity.CENTER_VERTICAL
        minimumHeight = context.dp(44)
        setPadding(context.dp(12), context.dp(8), context.dp(12), context.dp(8))
        background = null
    }
    private val status = context.label("", 12).apply {
        gravity = Gravity.START
        setPadding(context.dp(14), 0, context.dp(14), context.dp(6))
        accessibilityLiveRegion = View.ACCESSIBILITY_LIVE_REGION_POLITE
        isVisible = false
    }
    private val send = tool(DockSymbol.SEND, context.getString(R.string.text_command_send)) { submit() }
    private val cancel = tool(DockSymbol.CANCEL, context.getString(R.string.action_cancel)) { onCancel() }

    init {
        orientation = VERTICAL
        clipToOutline = true
        setPadding(context.dp(4), context.dp(4), context.dp(4), context.dp(4))
        addView(LinearLayout(context).apply {
            orientation = HORIZONTAL
            gravity = Gravity.CENTER_VERTICAL
            addView(input, LayoutParams(0, WRAP_CONTENT, 1f))
            addView(send, LayoutParams(context.dp(48), context.dp(48)))
            addView(cancel, LayoutParams(context.dp(48), context.dp(48)))
        }, LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        addView(status, LayoutParams(MATCH_PARENT, WRAP_CONTENT))
        input.setOnEditorActionListener { _, actionId, _ ->
            if (actionId == EditorInfo.IME_ACTION_SEND) {
                submit()
                true
            } else {
                false
            }
        }
        input.addTextChangedListener(object : TextWatcher {
            override fun beforeTextChanged(s: CharSequence?, start: Int, count: Int, after: Int) = Unit
            override fun onTextChanged(s: CharSequence?, start: Int, before: Int, count: Int) = Unit
            override fun afterTextChanged(s: Editable?) {
                notice = null
                onDraft(s?.toString().orEmpty())
                refresh()
            }
        })
        setOnApplyWindowInsetsListener { _, insets ->
            val bottom = insets.getInsets(WindowInsets.Type.ime()).bottom
            if (bottom != imeBottom) {
                imeBottom = bottom
                onInsetsChanged()
            }
            insets
        }
        setInk(ink)
    }

    private fun tool(symbol: DockSymbol, description: String, click: () -> Unit) =
        DockIcon(context, symbol).apply {
            contentDescription = description
            action(radius = 22, click = click)
        }

    fun setInk(value: DockInk) {
        ink = value
        background = ink.plate(context, 20)
        input.setTextColor(ink.fg)
        input.setHintTextColor((ink.fg and 0xffffff) or 0x8a000000.toInt())
        send.ink = ink
        cancel.ink = ink
        send.invalidate()
        cancel.invalidate()
        refresh()
    }

    fun setReady(value: Boolean) {
        if (ready == value) return
        ready = value
        if (value) notice = null
        refresh()
    }

    fun setNotice(text: String?) {
        notice = text
        refresh()
    }

    fun text(): String = input.text?.toString().orEmpty()

    fun setText(value: String) {
        if (text() == value) return
        input.setText(value)
        input.setSelection(value.length)
    }

    fun clearInput() {
        input.text?.clear()
    }

    fun requestKeyboard() {
        input.requestFocus()
        if (!hasWindowFocus() || keyboardRequested) return
        keyboardRequested = true
        context.getSystemService(InputMethodManager::class.java)
            ?.showSoftInput(input, InputMethodManager.SHOW_IMPLICIT)
    }

    fun hideKeyboard() {
        context.getSystemService(InputMethodManager::class.java)
            ?.hideSoftInputFromWindow(windowToken, 0)
        input.clearFocus()
    }

    override fun onWindowFocusChanged(hasWindowFocus: Boolean) {
        super.onWindowFocusChanged(hasWindowFocus)
        if (hasWindowFocus) requestKeyboard()
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (event.keyCode == KeyEvent.KEYCODE_BACK && event.action == KeyEvent.ACTION_UP) {
            onCancel()
            return true
        }
        return super.dispatchKeyEvent(event)
    }

    private fun submit() = onSend(text())

    private fun refresh() {
        val draft = TextCommand.check(text())
        val canSend = ready && draft == TextCommand.Draft.OK
        send.isEnabled = canSend
        send.alpha = if (canSend) 1f else .4f
        val message = when {
            notice != null -> notice
            !ready -> context.getString(R.string.text_command_not_ready)
            draft == TextCommand.Draft.TOO_LONG ->
                resources.getQuantityString(R.plurals.text_command_too_long, TextCommand.MAX_CHARS, TextCommand.MAX_CHARS)
            else -> null
        }
        status.text = message.orEmpty()
        status.isVisible = message != null
        status.setTextColor(if (notice != null || draft == TextCommand.Draft.TOO_LONG) ink.danger else ink.accent)
    }
}
