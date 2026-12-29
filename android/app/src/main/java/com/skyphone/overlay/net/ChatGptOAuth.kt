package com.skyphone.overlay.net

import com.skyphone.overlay.LocalizedText
import com.skyphone.overlay.R
import okhttp3.FormBody
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.OkHttpClient
import okhttp3.Request
import org.json.JSONObject
import java.io.IOException
import java.nio.charset.StandardCharsets
import java.security.MessageDigest
import java.security.SecureRandom
import java.util.Base64

object ChatGptOAuth {
    const val CLIENT_ID = "app_EMoamEEZ73f0CkXaXp7hrann"
    const val AUTHORIZE_URL = "https://auth.openai.com/oauth/authorize"
    const val TOKEN_URL = "https://auth.openai.com/oauth/token"
    const val ISSUER = "https://auth.openai.com"
    const val DEFAULT_PORT = 1455
    const val CALLBACK_PATH = "/auth/callback"
    const val DEFAULT_REDIRECT_URI = "http://localhost:$DEFAULT_PORT$CALLBACK_PATH"
    const val SCOPE = "openid profile email offline_access"
    const val ORIGINATOR = "codex_cli_rs"
    const val ATTEMPT_TTL_MS = 300_000L
    private const val MAX_BODY_BYTES = 524_288L

    private val random = SecureRandom()

    internal fun randomToken(bytes: Int = 32): String =
        Base64.getUrlEncoder().withoutPadding().encodeToString(ByteArray(bytes).also(random::nextBytes))

    fun pkceChallenge(verifier: String): String {
        val digest = MessageDigest.getInstance("SHA-256").digest(verifier.toByteArray(StandardCharsets.US_ASCII))
        return Base64.getUrlEncoder().withoutPadding().encodeToString(digest)
    }

    fun newAttempt(
        nowMs: Long = System.currentTimeMillis(),
        redirectUri: String = DEFAULT_REDIRECT_URI,
        selectAccount: Boolean = false,
    ): OAuthAttempt = OAuthAttempt(
        startedAtMs = nowMs,
        state = randomToken(),
        verifier = randomToken(),
        redirectUri = redirectUri,
        selectAccount = selectAccount,
    )

    fun buildAuthorizeUrl(
        attempt: OAuthAttempt,
        authorizeEndpoint: String = AUTHORIZE_URL,
        clientId: String = CLIENT_ID,
    ): String = authorizeEndpoint.toHttpUrl().newBuilder()
        .addQueryParameter("response_type", "code")
        .addQueryParameter("client_id", clientId)
        .addQueryParameter("redirect_uri", attempt.redirectUri)
        .addQueryParameter("scope", SCOPE)
        .addQueryParameter("code_challenge", pkceChallenge(attempt.verifier))
        .addQueryParameter("code_challenge_method", "S256")
        .addQueryParameter("id_token_add_issuer", "true")
        .addQueryParameter("id_token_add_organizations", "true")
        .addQueryParameter("codex_cli_simplified_flow", "true")
        .addQueryParameter("originator", ORIGINATOR)
        .addQueryParameter("state", attempt.state)
        .apply { if (attempt.selectAccount) addQueryParameter("prompt", "select_account") }
        .build()
        .toString()

    fun parseCallbackQuery(query: String, expectedState: String): CallbackResult {
        if (query.length > 8192) return CallbackResult.Invalid(LocalizedText(R.string.callback_error_query_too_long))
        val values = mutableMapOf<String, MutableList<String>>()
        for (pair in query.split('&').filter { it.isNotEmpty() }) {
            val idx = pair.indexOf('=')
            val rawKey = if (idx >= 0) pair.substring(0, idx) else pair
            val rawValue = if (idx >= 0) pair.substring(idx + 1) else ""
            val key = formDecode(rawKey) ?: return CallbackResult.Invalid(LocalizedText(R.string.callback_error_bad_encoding))
            val value = formDecode(rawValue) ?: return CallbackResult.Invalid(LocalizedText(R.string.callback_error_bad_encoding))
            values.getOrPut(key) { mutableListOf() }.add(value)
        }
        for (name in listOf("code", "state", "error", "error_description", "iss")) {
            if ((values[name]?.size ?: 0) > 1) return CallbackResult.Invalid(LocalizedText(R.string.callback_error_duplicate_param))
        }
        fun single(name: String) = values[name]?.firstOrNull()
        val iss = single("iss")
        if (iss != null && iss.removeSuffix("/") != ISSUER) return CallbackResult.Invalid(LocalizedText(R.string.callback_error_issuer))
        val error = single("error")?.takeIf { it.isNotEmpty() }
        val code = single("code")
        if (error != null) {
            if (code != null) return CallbackResult.Invalid(LocalizedText(R.string.callback_error_code_and_error))
            val state = single("state")
            if (state.isNullOrEmpty()) return CallbackResult.Invalid(LocalizedText(R.string.callback_error_missing_state))
            if (state != expectedState) {
                return CallbackResult.StateMismatch(LocalizedText(R.string.callback_error_state_not_ours))
            }
            return CallbackResult.Error(error, single("error_description")?.takeIf { it.isNotBlank() })
        }
        if (code.isNullOrEmpty()) return CallbackResult.Invalid(LocalizedText(R.string.callback_error_missing_code))
        if (code.any { it.code !in 33..126 }) return CallbackResult.Invalid(LocalizedText(R.string.callback_error_bad_code))
        val state = single("state")
        if (state.isNullOrEmpty()) return CallbackResult.Invalid(LocalizedText(R.string.callback_error_missing_state))
        if (state != expectedState) return CallbackResult.StateMismatch(LocalizedText(R.string.callback_error_state_mismatch))
        return CallbackResult.Code(code)
    }

    fun parseManualCallback(input: String, expectedState: String): CallbackResult {
        val trimmed = input.trim()
        if (trimmed.isEmpty()) {
            return CallbackResult.Invalid(LocalizedText(R.string.callback_error_paste_empty))
        }
        if (trimmed.length > 8192) return CallbackResult.Invalid(LocalizedText(R.string.callback_error_too_long))
        if (trimmed.any { it.isWhitespace() }) {
            return CallbackResult.Invalid(LocalizedText(R.string.callback_error_has_whitespace))
        }
        val withoutFragment = trimmed.substringBefore('#')
        val question = withoutFragment.indexOf('?')
        val prefix = if (question >= 0) withoutFragment.substring(0, question) else ""
        val query = if (question >= 0) withoutFragment.substring(question + 1) else withoutFragment
        if (prefix.isNotEmpty()) {
            val path = when {
                prefix.startsWith("http://") || prefix.startsWith("https://") -> {
                    val rest = prefix.substringAfter("://")
                    val slash = rest.indexOf('/')
                    if (slash >= 0) rest.substring(slash) else "/"
                }
                prefix.startsWith("/") -> prefix
                prefix.startsWith("localhost:") || prefix.startsWith("127.0.0.1:") || prefix.startsWith("[::1]:") -> {
                    val slash = prefix.indexOf('/')
                    if (slash >= 0) prefix.substring(slash) else "/"
                }
                else -> return CallbackResult.Invalid(
                    LocalizedText(R.string.callback_error_unrecognized_url, DEFAULT_REDIRECT_URI),
                )
            }
            if (path != CALLBACK_PATH) {
                return CallbackResult.Invalid(LocalizedText(R.string.callback_error_wrong_path, CALLBACK_PATH))
            }
        }
        return parseCallbackQuery(query, expectedState)
    }

    fun exchangeCode(
        http: OkHttpClient,
        attempt: OAuthAttempt,
        code: String,
        tokenEndpoint: String = TOKEN_URL,
        clientId: String = CLIENT_ID,
        nowSec: Long = System.currentTimeMillis() / 1000,
    ): Credentials {
        val form = FormBody.Builder()
            .add("grant_type", "authorization_code")
            .add("client_id", clientId)
            .add("code", code)
            .add("redirect_uri", attempt.redirectUri)
            .add("code_verifier", attempt.verifier)
            .build()
        val json = postForm(http, tokenEndpoint, form)
        return credentialsFromResponse(json, previous = null, nowSec = nowSec)
    }

    fun refresh(
        http: OkHttpClient,
        current: Credentials,
        tokenEndpoint: String = TOKEN_URL,
        clientId: String = CLIENT_ID,
        nowSec: Long = System.currentTimeMillis() / 1000,
    ): Credentials {
        val refreshToken = current.refreshToken?.takeIf { it.isNotBlank() }
            ?: throw OAuthException(OAuthFailure.REAUTH_REQUIRED, LocalizedText(R.string.oauth_error_missing_refresh_token))
        val form = FormBody.Builder()
            .add("grant_type", "refresh_token")
            .add("client_id", clientId)
            .add("refresh_token", refreshToken)
            .build()
        val json = postForm(http, tokenEndpoint, form)
        return credentialsFromResponse(json, previous = current, nowSec = nowSec)
    }

    internal fun credentialsFromResponse(json: JSONObject, previous: Credentials?, nowSec: Long): Credentials {
        val accessToken = json.optString("access_token").trim()
        if (accessToken.isEmpty() || json.isNull("access_token")) {
            throw OAuthException(OAuthFailure.TRANSIENT, LocalizedText(R.string.oauth_error_missing_access_token))
        }
        val idToken = json.optString("id_token").trim().takeIf { it.isNotEmpty() && !json.isNull("id_token") }
            ?: previous?.idToken
        val accessProfile = parseJwtProfile(accessToken)
        val idProfile = idToken?.let(::parseJwtProfile)
        val accountId = accessProfile?.accountId
            ?: idProfile?.accountId
            ?: previous?.accountId
            ?: throw OAuthException(OAuthFailure.TRANSIENT, LocalizedText(R.string.oauth_error_missing_account_id))
        val planType = accessProfile?.planType ?: idProfile?.planType ?: previous?.planType
        val expiresIn = if (json.has("expires_in") && !json.isNull("expires_in")) json.optLong("expires_in", 0L) else 0L
        val expiresAt = when {
            expiresIn > 0 -> nowSec + expiresIn
            accessProfile?.exp != null -> accessProfile.exp
            idProfile?.exp != null -> idProfile.exp
            else -> nowSec + 3600
        }
        val email = idProfile?.email ?: accessProfile?.email ?: previous?.email
        val refreshToken = json.optString("refresh_token").trim()
            .takeIf { it.isNotEmpty() && !json.isNull("refresh_token") }
            ?: previous?.refreshToken
        return Credentials(
            accessToken = accessToken,
            refreshToken = refreshToken,
            accountId = accountId,
            expiresAt = expiresAt,
            planType = planType,
            proxy = previous?.proxy,
            idToken = idToken,
            email = email,
        )
    }

    private fun postForm(http: OkHttpClient, url: String, form: FormBody): JSONObject {
        val request = Request.Builder()
            .url(url)
            .header("Accept", "application/json")
            .post(form)
            .build()
        val body = try {
            http.newCall(request).execute().use { response ->
                val source = response.body?.source()
                    ?: throw OAuthException(OAuthFailure.TRANSIENT, LocalizedText(R.string.oauth_error_empty_response, response.code))
                if (source.request(MAX_BODY_BYTES + 1)) {
                    throw OAuthException(OAuthFailure.TRANSIENT, LocalizedText(R.string.oauth_error_response_too_large))
                }
                val text = source.readUtf8()
                if (response.code !in 200..299) {
                    val oauthError = runCatching { JSONObject(text).optString("error") }.getOrNull()
                    val failure = if (response.code == 400 || response.code == 401 ||
                        oauthError == "invalid_grant" || oauthError == "invalid_token"
                    ) OAuthFailure.REAUTH_REQUIRED else OAuthFailure.TRANSIENT
                    throw OAuthException(failure, LocalizedText(R.string.oauth_error_request_rejected, response.code))
                }
                text
            }
        } catch (e: OAuthException) {
            throw e
        } catch (e: IOException) {
            throw OAuthException(OAuthFailure.NETWORK, LocalizedText(R.string.oauth_error_unreachable))
        } catch (e: IllegalArgumentException) {
            throw OAuthException(OAuthFailure.NETWORK, LocalizedText(R.string.oauth_error_bad_proxy))
        }
        return try {
            JSONObject(body)
        } catch (e: Exception) {
            throw OAuthException(OAuthFailure.TRANSIENT, LocalizedText(R.string.oauth_error_bad_format))
        }
    }

    internal fun formDecode(raw: String): String? = runCatching {
        val bytes = ArrayList<Byte>(raw.length)
        var i = 0
        while (i < raw.length) {
            when (val ch = raw[i]) {
                '+' -> {
                    bytes.add(' '.code.toByte())
                    i += 1
                }
                '%' -> {
                    if (i + 2 >= raw.length) return null
                    val hi = Character.digit(raw[i + 1], 16)
                    val lo = Character.digit(raw[i + 2], 16)
                    if (hi < 0 || lo < 0) return null
                    bytes.add(((hi shl 4) or lo).toByte())
                    i += 3
                }
                else -> {
                    val chunk = ch.toString().toByteArray(StandardCharsets.UTF_8)
                    for (b in chunk) bytes.add(b)
                    i += 1
                }
            }
        }
        String(bytes.toByteArray(), StandardCharsets.UTF_8)
    }.getOrNull()
}

data class OAuthAttempt(
    val startedAtMs: Long,
    val state: String,
    val verifier: String,
    val redirectUri: String = ChatGptOAuth.DEFAULT_REDIRECT_URI,
    val selectAccount: Boolean = false,
) {
    fun isValid(nowMs: Long): Boolean = nowMs - startedAtMs in 0L until ChatGptOAuth.ATTEMPT_TTL_MS

    override fun toString(): String =
        "OAuthAttempt(startedAtMs=$startedAtMs, state=[REDACTED], verifier=[REDACTED], redirectUri=$redirectUri, selectAccount=$selectAccount)"
}

sealed interface CallbackResult {
    class Code internal constructor(val value: String) : CallbackResult {
        override fun toString(): String = "Code([REDACTED])"
    }

    data class Error(val error: String, val description: String?) : CallbackResult
    data class StateMismatch(val reason: LocalizedText) : CallbackResult
    data class Invalid(val reason: LocalizedText) : CallbackResult
}

enum class OAuthFailure { REAUTH_REQUIRED, NETWORK, TRANSIENT }

class OAuthException(val failure: OAuthFailure, val text: LocalizedText) : Exception("$failure:${text.resId}")
