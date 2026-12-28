package com.skyphone.overlay.ui

import android.app.AlertDialog
import android.os.SystemClock
import com.skyphone.overlay.MainActivity
import com.skyphone.overlay.Page
import com.skyphone.overlay.R
import com.skyphone.overlay.net.AuthManager
import com.skyphone.overlay.net.Credentials
import com.skyphone.overlay.net.Eligibility
import com.skyphone.overlay.net.FastestAccess
import com.skyphone.overlay.net.PlanLookup
import com.skyphone.overlay.net.RefreshOutcome
import com.skyphone.overlay.net.SkydiveApi
import com.skyphone.overlay.service.OverlayService
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch

internal class FastestPrompt(
    private val activity: MainActivity,
    private val scope: CoroutineScope,
) {
    private val prefs get() = activity.prefs
    private var job: Job? = null
    private var showUntil = 0L

    fun beforeAutomaticStart() {
        if (selected) showUntil = SystemClock.elapsedRealtime() + 1500
    }

    private var dialog: AlertDialog? = null
    var checking = false
        private set

    val selected get() = SkydiveApi.resolveModel(prefs.getString("speed_tier", null)) == SkydiveApi.ULTRAFAST_MODEL

    fun cancel() {
        job?.cancel()
        checking = false
        dialog?.dismiss()
        dialog = null
    }

    fun select(fast: Boolean) {
        cancel()
        prefs.edit().putString("speed_tier", if (fast) "ultrafast" else "default").apply()
        activity.show(Page.HOME)
        if (fast) request()
    }

    fun request(start: ((String) -> Unit)? = null) {
        cancel()
        val creds = AuthManager.load(activity)
        if (creds == null || (creds.isExpired() && creds.refreshToken.isNullOrBlank())) {
            activity.refreshAccount()
            activity.show(Page.HOME)
            return
        }
        if (creds.isExpired()) {
            checking = true
            activity.show(Page.HOME)
            activity.signIn.ensureFreshSession { outcome ->
                checking = false
                activity.refreshAccount()
                when (outcome) {
                    is RefreshOutcome.Fresh, is RefreshOutcome.Refreshed -> request(start)
                    is RefreshOutcome.ReauthRequired -> {
                        OverlayService.markAccountRejected()
                        activity.refreshAccount()
                        activity.show(Page.ACCOUNT)
                        activity.toast(outcome.text.resolve(activity))
                    }
                    is RefreshOutcome.TransientFailure -> {
                        activity.show(Page.HOME)
                        activity.toast(outcome.text.resolve(activity))
                    }
                }
            }
            return
        }
        val key = FastestAccess.accountKey(creds)
        if (prefs.getString(FastestAccess.ACK, null) == key) {
            verify(creds, start)
            return
        }
        dialog = AlertDialog.Builder(activity)
            .setTitle("Fastest")
            .setMessage(R.string.fastest_notice)
            .setNegativeButton(R.string.fastest_switch_default) { _, _ -> select(false) }
            .setPositiveButton(R.string.fastest_ack_check) { _, _ ->
                if (current(creds)) {
                    prefs.edit().putString(FastestAccess.ACK, key).apply()
                    verify(creds, start)
                } else activity.show(Page.HOME)
            }.show()
    }

    private fun current(creds: Credentials): Boolean {
        val active = AuthManager.load(activity) ?: return false
        return selected && !active.isExpired() && active.accountId == creds.accountId &&
            active.accessToken == creds.accessToken
    }

    private fun verify(creds: Credentials, start: ((String) -> Unit)?) {
        checking = true
        activity.show(Page.HOME)
        val proxy = prefs.getString("http_proxy", "").orEmpty()
        job = scope.launch {
            val result = PlanLookup.refresh(creds, proxy)
            // Leave the persistent warning visible before automatic screen consent covers it.
            if (start != null && result.eligibility == Eligibility.MAX && !result.unauthorized) {
                delay(showUntil - SystemClock.elapsedRealtime())
            }
            checking = false
            if (result.unauthorized) OverlayService.markAccountRejected()
            activity.refreshAccount()
            activity.show(Page.HOME)
            if (result.unauthorized) {
                dialog = AlertDialog.Builder(activity)
                    .setTitle(R.string.step_expired_title)
                    .setMessage(R.string.auth_rejected_message)
                    .setNegativeButton(R.string.action_cancel, null)
                    .setPositiveButton(R.string.action_sign_in_again) { _, _ -> activity.show(Page.ACCOUNT) }
                    .show()
                return@launch
            }
            if (!current(creds)) return@launch
            if (result.eligibility == Eligibility.MAX) {
                if (start == null) activity.toast(activity.getString(R.string.toast_fastest_confirmed))
                else FastestAccess.handoff.issue(creds, result.eligibility, prefs.getString(FastestAccess.ACK, null))
                    ?.let(start)
                return@launch
            }
            val reason = activity.getString(
                if (result.eligibility == Eligibility.OTHER) R.string.fastest_other else R.string.fastest_unknown,
            )
            dialog = AlertDialog.Builder(activity)
                .setTitle(R.string.fastest_unavailable_title)
                .setMessage(activity.getString(R.string.fastest_unavailable_message,
                    activity.getString(R.string.fastest_notice), reason))
                .setNegativeButton(R.string.fastest_switch_default) { _, _ -> select(false) }
                .setPositiveButton(R.string.fastest_recheck) { _, _ -> request(start) }
                .show()
        }
    }
}
