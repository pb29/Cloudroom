package com.cloudroom.android

import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import okhttp3.HttpUrl.Companion.toHttpUrl
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Request
import okhttp3.RequestBody.Companion.toRequestBody
import org.json.JSONObject
import java.util.concurrent.TimeUnit

data class Account(val username: String, val nickname: String?, val handle: String?, val token: String)
class ApiFailure(val code: String, val status: Int, val retryAfter: Long = 0) : Exception(when (code) {
    "invalid_credentials" -> "ID 또는 비밀번호가 일치하지 않습니다."
    "username_taken" -> "이미 사용 중인 ID입니다."
    "invalid_username" -> "ID는 3~32자 영문 소문자, 숫자, 밑줄, 마침표로 입력해주세요."
    "invalid_password", "weak_password" -> "비밀번호는 영문과 숫자를 포함한 8~32자여야 합니다."
    "handle_taken" -> "이미 사용 중인 사용자명입니다."
    "invalid_handle" -> "사용자명은 3~16자 영문 소문자, 숫자, 밑줄, 마침표로 입력해주세요."
    "invalid_nickname" -> "별명을 확인해주세요."
    "locked" -> "로그인 시도가 잠겼습니다. 잠시 후 다시 시도해주세요."
    "rate_limited" -> "요청이 너무 많습니다. 잠시 후 다시 시도해주세요."
    "unauthorized" -> "로그인이 만료되었습니다. 다시 로그인해주세요."
    else -> "서버 요청에 실패했습니다. 잠시 후 다시 시도해주세요."
})

object AccountRules {
    fun username(value: String) = value.matches(Regex("[a-z0-9_.]{3,32}"))
    fun handle(value: String) = value.matches(Regex("[a-z0-9_.]{3,16}"))
    fun password(value: String) = value.length in 8..32 && value.all { it.code in 33..126 } &&
        value.any { it in 'a'..'z' || it in 'A'..'Z' } && value.any { it in '0'..'9' }
    fun nickname(value: String) = value.isNotBlank() && value.codePointCount(0, value.length) <= 128 &&
        value.none { it.isISOControl() || it in '\u202a'..'\u202e' || it in '\u2066'..'\u2069' }
}

class AccountApi(private val base: String, private val client: OkHttpClient = sharedClient, private val allowHttp: Boolean = BuildConfig.DEBUG) {
    suspend fun request(path: String, method: String = "GET", body: JSONObject? = null, token: String? = null, name: String? = null): JSONObject = withContext(Dispatchers.IO) {
        val url = base.trimEnd('/').toHttpUrl()
        require(url.isHttps || allowHttp) { "보안 연결이 필요합니다." }
        val target = url.newBuilder().encodedPath(url.encodedPath.trimEnd('/') + "/api/$path").query(null).fragment(null)
        if (name != null) target.addQueryParameter("name", name)
        val builder = Request.Builder().url(target.build())
        if (!token.isNullOrBlank()) builder.header("Authorization", "Bearer $token")
        val payload = body?.toString()?.toRequestBody("application/json; charset=utf-8".toMediaType())
        builder.method(method, if (method in listOf("POST", "PUT")) payload ?: "{}".toRequestBody("application/json".toMediaType()) else null)
        client.newCall(builder.build()).execute().use { response ->
            val source = response.body?.source()
            source?.request(65537)
            val raw = source?.buffer?.readUtf8(minOf(65537L, source.buffer.size)).orEmpty()
            if (raw.toByteArray().size > 65536) throw ApiFailure("invalid_response", response.code)
            val result = if (raw.isBlank()) JSONObject() else runCatching { JSONObject(raw) }.getOrElse { throw ApiFailure("invalid_response", response.code) }
            if (!response.isSuccessful) throw ApiFailure(result.optString("error", "server_error"), response.code, result.optLong("retryAfter"))
            result
        }
    }
    suspend fun authenticate(register: Boolean, username: String, password: String): Account {
        val result = request(if (register) "register" else "login", "POST", JSONObject().put("username", username).put("password", password))
        return result.account(result.getString("token"))
    }
    suspend fun me(token: String) = request("me", token = token).account(token)
    suspend fun nickname(value: String, token: String) = request("nickname", "PUT", JSONObject().put("nickname", value), token).account(token)
    suspend fun handle(value: String, token: String) = request("handle", "PUT", JSONObject().put("handle", value), token).account(token)
    private fun JSONObject.account(token: String) = Account(getString("username"), nullable("nickname"), nullable("handle"), token)
    private fun JSONObject.nullable(key: String) = if (isNull(key)) null else optString(key).ifBlank { null }
    companion object {
        private val sharedClient = OkHttpClient.Builder().connectTimeout(15, TimeUnit.SECONDS).readTimeout(15, TimeUnit.SECONDS)
            .callTimeout(25, TimeUnit.SECONDS).retryOnConnectionFailure(false).build()
    }
}
