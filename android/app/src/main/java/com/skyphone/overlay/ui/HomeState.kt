package com.skyphone.overlay.ui

import android.content.Context
import androidx.annotation.StringRes
import com.skyphone.overlay.R
import com.skyphone.overlay.net.Credentials
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

enum class Account { MISSING, EXPIRED, READY }

enum class SessionStatus(@get:StringRes val labelRes: Int) {
    DISCONNECTED(R.string.status_disconnected), CONNECTING(R.string.status_connecting),
    CONNECTED(R.string.status_listening), EXECUTING(R.string.status_executing), ERROR(R.string.status_error),
}

enum class Step(@get:StringRes val titleRes: Int, @get:StringRes val actionRes: Int) {
    ACCOUNT(R.string.step_account_title, R.string.action_sign_in_chatgpt),
    EXPIRED(R.string.step_expired_title, R.string.action_sign_in_chatgpt),
    MIC(R.string.step_mic_title, R.string.step_mic_action),
    ACCESS(R.string.step_access_title, R.string.step_access_action),
    READY(R.string.step_ready_title, R.string.action_start_voice),
    CONNECTING(R.string.step_connecting_title, R.string.step_connecting_action),
    LIVE(R.string.step_live_title, R.string.action_stop_session),
    RUNNING(R.string.step_running_title, R.string.action_stop_session),
    MUTED(R.string.step_muted_title, R.string.action_stop_session),
    VOICE_PAUSED(R.string.step_voice_paused_title, R.string.action_stop_session),
    RETRY(R.string.step_retry_title, R.string.step_retry_action),
    CANCELLED(R.string.step_cancelled_title, R.string.step_cancelled_action),
}

fun resolveAccount(
    creds: Credentials?,
    rejected: Boolean,
    nowSec: Long = System.currentTimeMillis() / 1000,
): Account = when {
    creds == null -> Account.MISSING
    rejected -> Account.EXPIRED
    !creds.isExpired(nowSec) -> Account.READY
    !creds.refreshToken.isNullOrBlank() -> Account.READY
    else -> Account.EXPIRED
}

internal fun planLabel(planType: String?): String? = when (planType?.trim()?.lowercase()) {
    null, "" -> null
    "promax", "pro_max", "pro-max" -> "ChatGPT Pro Max"
    "pro", "prolite" -> "ChatGPT Pro"
    "plus" -> "ChatGPT Plus"
    "free" -> "ChatGPT Free"
    "go" -> "ChatGPT Go"
    "team" -> "ChatGPT Team"
    "business" -> "ChatGPT Business"
    "enterprise" -> "ChatGPT Enterprise"
    "edu", "education" -> "ChatGPT Edu"
    else -> planType.trim()
}

fun displayPlan(context: Context, planType: String?): String =
    planLabel(planType) ?: context.getString(R.string.plan_unknown)

internal enum class ExpiryState { UNKNOWN, VALID, AUTO_RENEW, EXPIRED }

internal fun expiryState(creds: Credentials, nowSec: Long = System.currentTimeMillis() / 1000): ExpiryState = when {
    creds.expiresAt <= 0 -> ExpiryState.UNKNOWN
    !creds.isExpired(nowSec) -> ExpiryState.VALID
    !creds.refreshToken.isNullOrBlank() -> ExpiryState.AUTO_RENEW
    else -> ExpiryState.EXPIRED
}

internal fun formatExpiryDate(creds: Credentials, locale: Locale = Locale.getDefault()): String =
    SimpleDateFormat("yyyy-MM-dd HH:mm", locale).format(Date(creds.expiresAt * 1000))

fun formatAccountExpiry(
    context: Context,
    creds: Credentials,
    nowSec: Long = System.currentTimeMillis() / 1000,
    locale: Locale = Locale.getDefault(),
): String = when (expiryState(creds, nowSec)) {
    ExpiryState.UNKNOWN -> context.getString(R.string.account_expiry_unknown)
    ExpiryState.VALID -> formatExpiryDate(creds, locale)
    ExpiryState.AUTO_RENEW -> context.getString(R.string.account_expiry_auto_renew, formatExpiryDate(creds, locale))
    ExpiryState.EXPIRED -> context.getString(R.string.account_expiry_expired, formatExpiryDate(creds, locale))
}

fun nextStep(status: SessionStatus, account: Account, microphone: Boolean, access: Boolean,
             muted: Boolean, cancelled: Boolean, voicePaused: Boolean = false): Step = when {
    status == SessionStatus.CONNECTING -> Step.CONNECTING
    status.active && voicePaused -> Step.VOICE_PAUSED
    status.active && muted -> Step.MUTED
    status == SessionStatus.EXECUTING -> Step.RUNNING
    status == SessionStatus.CONNECTED -> Step.LIVE
    account == Account.MISSING -> Step.ACCOUNT
    account == Account.EXPIRED -> Step.EXPIRED
    !microphone -> Step.MIC
    !access -> Step.ACCESS
    cancelled -> Step.CANCELLED
    status == SessionStatus.ERROR -> Step.RETRY
    else -> Step.READY
}

val SessionStatus.active get() = this == SessionStatus.CONNECTED ||
    this == SessionStatus.CONNECTING || this == SessionStatus.EXECUTING
