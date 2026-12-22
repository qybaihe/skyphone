package com.skyphone.overlay.net

import android.os.SystemClock
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.Request
import org.json.JSONArray
import org.json.JSONObject
import java.security.MessageDigest
import java.util.UUID
import java.util.concurrent.TimeUnit

enum class Eligibility { MAX, OTHER, UNKNOWN }

/** Read only server-owned plan fields, scoped to the account selected for the handshake. */
internal object PlanLookup {
    private fun classify(value: Any?): Eligibility = when ((value as? String)?.lowercase()) {
        "promax" -> Eligibility.MAX
        "guest", "free", "go", "plus", "pro", "prolite", "team", "business", "enterprise",
        "education", "edu", "free_workspace", "self_serve_business_prolite",
        "self_serve_business_usage_based", "ent26", "hc_consumption", "law", "finserv",
        "enterprise_cbp_automation", "enterprise_cbp_usage_based", "quorum", "k12",
        "edu_plus", "edu_pro", "sci", "sci_plus" -> Eligibility.OTHER
        else -> Eligibility.UNKNOWN
    }

    fun resolve(id: String, get: (String) -> JSONObject?): Eligibility {
        if (id.isBlank()) return Eligibility.UNKNOWN
        val usage = get("usage")
        if (usage?.opt("account_id") == id) {
            val result = classify(usage.opt("plan_type"))
            if (result != Eligibility.UNKNOWN) return result
        }
        // Usage metadata may omit account_id. Never infer the workspace from order or name.
        val accounts = get("accounts/check")?.opt("accounts")
        val matches = when (accounts) {
            is JSONArray -> (0 until accounts.length()).mapNotNull { index ->
                val row = accounts.optJSONObject(index) ?: return@mapNotNull null
                if (row.opt("id") == id) row to row else null
            }
            is JSONObject -> accounts.keys().asSequence().mapNotNull { key ->
                val row = accounts.optJSONObject(key) ?: return@mapNotNull null
                val account = row.optJSONObject("account") ?: return@mapNotNull null
                if (account.opt("account_id") == id) row to account else null
            }.toList()
            else -> emptyList()
        }
        val (row, account) = matches.singleOrNull() ?: return Eligibility.UNKNOWN
        if (!row.optBoolean("can_access_with_session", true) || account.optBoolean("is_deactivated")) {
            return Eligibility.UNKNOWN
        }
        return classify(account.opt("plan_type"))
    }

    data class Result(val eligibility: Eligibility, val unauthorized: Boolean)

    suspend fun refresh(creds: Credentials, proxy: String?): Result = withContext(Dispatchers.IO) {
        val client = runCatching {
            SkydiveApi.buildClient(proxy).newBuilder()
                .followRedirects(false).followSslRedirects(false)
                .callTimeout(5, TimeUnit.SECONDS).build()
        }.getOrNull() ?: return@withContext Result(Eligibility.UNKNOWN, unauthorized = false)
        var unauthorized = false
        val eligibility = resolve(creds.accountId) { path ->
            runCatching {
                val request = Request.Builder()
                    .url("https://chatgpt.com/backend-api/wham/$path")
                    .header("Authorization", "Bearer ${creds.accessToken}")
                    .header("ChatGPT-Account-ID", creds.accountId)
                    .header("Cache-Control", "no-cache")
                    .header("User-Agent", SkydiveApi.USER_AGENT)
                    .build()
                client.newCall(request).execute().use { response ->
                    if (response.code == 401) unauthorized = true
                    if (response.code == 200) response.body?.string()?.let(::JSONObject) else null
                }
            }.getOrNull()
        }
        Result(eligibility, unauthorized)
    }
}

/** Single-use, process-local handoff across the system capture prompt. No persistent entitlement. */
internal class FastestAccess(private val now: () -> Long = SystemClock::elapsedRealtime) {
    private class Grant(val id: String, val credential: String, val issued: Long)
    private var grant: Grant? = null

    fun issue(creds: Credentials, result: Eligibility, acknowledged: String?): String? {
        grant = null
        if (result != Eligibility.MAX || acknowledged != accountKey(creds) || creds.isExpired()) return null
        val id = UUID.randomUUID().toString()
        grant = Grant(id, credentialKey(creds), now())
        return id
    }

    fun consume(creds: Credentials, receipt: String?, acknowledged: String?): Boolean {
        val current = grant ?: return false
        grant = null
        return current.id == receipt && acknowledged == accountKey(creds) && !creds.isExpired() &&
            now() - current.issued in 0..90_000L && current.credential == credentialKey(creds)
    }

    companion object {
        val handoff = FastestAccess()
        const val NOTICE = "仅支持 ChatGPT Pro Max，可能消耗最高约 10 倍额度"
        const val ACK = "fastest_notice_v1"
        const val RECEIPT = "fastest_receipt"
        const val UNKNOWN = "无法确认 Fastest 资格，请检查网络或重新登录后重试。"
        const val OTHER = "当前账号不是 ChatGPT Pro Max，无法使用 Fastest。升级后可重新检查。"

        private fun digest(value: String) = MessageDigest.getInstance("SHA-256")
            .digest(value.toByteArray()).joinToString("") { "%02x".format(it) }

        fun accountKey(creds: Credentials) = digest(creds.accountId)
        private fun credentialKey(creds: Credentials) = digest(creds.accountId + "\u0000" + creds.accessToken)
    }
}
