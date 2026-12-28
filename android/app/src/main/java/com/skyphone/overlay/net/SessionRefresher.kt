package com.skyphone.overlay.net

import com.skyphone.overlay.LocalizedText
import com.skyphone.overlay.R
import okhttp3.OkHttpClient
import java.util.concurrent.TimeUnit

sealed interface RefreshOutcome {
    data class Fresh(val creds: Credentials) : RefreshOutcome
    data class Refreshed(val creds: Credentials) : RefreshOutcome
    data class ReauthRequired(val text: LocalizedText) : RefreshOutcome
    data class TransientFailure(val text: LocalizedText) : RefreshOutcome
}

class SessionRefresher(
    private val tokenEndpoint: String = ChatGptOAuth.TOKEN_URL,
    private val nowSec: () -> Long = { System.currentTimeMillis() / 1000 },
    private val clientFactory: (String?) -> OkHttpClient = { proxy -> authHttpClient(proxy) },
) {
    fun ensureFresh(load: () -> Credentials?, save: (Credentials) -> Unit, proxy: String?): RefreshOutcome {
        val initial = load() ?: return RefreshOutcome.ReauthRequired(LocalizedText(R.string.auth_error_sign_in))
        if (!initial.isExpired(nowSec())) return RefreshOutcome.Fresh(initial)
        synchronized(REFRESH_LOCK) {
            val creds = load() ?: return RefreshOutcome.ReauthRequired(LocalizedText(R.string.auth_error_sign_in))
            if (!creds.isExpired(nowSec())) return RefreshOutcome.Fresh(creds)
            if (creds.refreshToken.isNullOrBlank()) {
                return RefreshOutcome.ReauthRequired(LocalizedText(R.string.auth_error_expired))
            }
            val client = try {
                clientFactory(proxy)
            } catch (_: IllegalArgumentException) {
                return RefreshOutcome.TransientFailure(LocalizedText(R.string.auth_error_proxy))
            }
            return try {
                val updated = ChatGptOAuth.refresh(client, creds, tokenEndpoint = tokenEndpoint, nowSec = nowSec())
                val current = load()
                if (current != null && current.accountId == creds.accountId) {
                    save(updated)
                }
                RefreshOutcome.Refreshed(updated)
            } catch (e: OAuthException) {
                if (e.failure == OAuthFailure.REAUTH_REQUIRED) {
                    RefreshOutcome.ReauthRequired(LocalizedText(R.string.error_signin_expired))
                } else {
                    RefreshOutcome.TransientFailure(e.text)
                }
            }
        }
    }

    companion object {
        private val REFRESH_LOCK = Any()

        fun authHttpClient(proxy: String?): OkHttpClient = SkydiveApi.buildClient(proxy).newBuilder()
            .retryOnConnectionFailure(false)
            .callTimeout(20, TimeUnit.SECONDS)
            .build()
    }
}
