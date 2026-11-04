package com.cloudroom.android

import android.content.Context
import android.app.Application
import kotlinx.coroutines.*
import org.json.JSONObject

object AccountController {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    private lateinit var app: Application
    private lateinit var vault: SecureVault
    private var current: Account? = null
    private var accountServer = ""
    private var initialized = false
    private var epoch = 0
    fun token(server: String): String? = current?.token?.takeIf { accountServer == server }
    fun initialize(context: Context) {
        if (initialized) return
        initialized = true; app = context.applicationContext as Application; vault = SecureVault(app)
        scope.launch {
            val resumeAllowed = app.getSharedPreferences("settings", Context.MODE_PRIVATE).getString("identity", "") == "account"
            val saved = if (resumeAllowed) withContext(Dispatchers.IO) { vault.read("account") } else null
            val stored = saved?.let { runCatching { JSONObject(it) }.getOrNull() }
            if (stored == null) { RoomStore.update { it.copy(accountReady = true) }; return@launch }
            accountServer = stored.optString("server")
            if (accountServer != RoomStore.state.value.server) { RoomStore.update { it.copy(accountReady = true) }; return@launch }
            val cached = Account(stored.getString("username"), stored.optString("nickname").ifBlank { null }, stored.optString("handle").ifBlank { null }, stored.getString("token"))
            current = cached
            applyAccount(cached)
            val version = epoch
            try {
                val fresh = AccountApi(accountServer).me(cached.token)
                if (version == epoch) { current = fresh; applyAccount(fresh); persist(fresh) }
            } catch (e: Exception) {
                if (version == epoch && e is ApiFailure && e.status == 401) expire()
                else if (version == epoch) RoomStore.update { it.copy(accountReady = true) }
            }
        }
    }
    private fun applyAccount(account: Account) {
        RoomStore.update { it.copy(identity = "account", username = account.username, handle = account.handle.orEmpty(),
            nick = account.nickname ?: account.handle?.let { handle -> "@$handle" }.orEmpty(), accountReady = true, authBusy = false, authError = null, authRetryAt = 0) }
        RoomStore.save(app)
        SeatHistory.refresh(app)
    }
    private suspend fun persist(account: Account) = withContext(Dispatchers.IO) {
        vault.write("account", JSONObject().put("server", accountServer).put("username", account.username)
            .put("nickname", account.nickname.orEmpty()).put("handle", account.handle.orEmpty()).put("token", account.token).toString())
    }
    fun authenticate(register: Boolean, username: String, password: String, done: () -> Unit) {
        if (RoomStore.state.value.authBusy) return
        val server = RoomStore.state.value.server
        val version = ++epoch
        RoomStore.update { it.copy(authBusy = true, authError = null) }
        scope.launch {
            try {
                val account = AccountApi(server).authenticate(register, username, password)
                if (version != epoch) return@launch
                accountServer = server; current = account
                // Persist before declaring successful login, so a storage failure is visible.
                persist(account); applyAccount(account); done()
            } catch (e: Exception) {
                if (version == epoch) {
                    current = null
                    RoomStore.update { it.copy(authBusy = false, authError = message(e),
                        authRetryAt = if (e is ApiFailure && e.retryAfter > 0) System.currentTimeMillis() + e.retryAfter * 1000 else it.authRetryAt) }
                }
            }
        }
    }
    fun checkUsername(username: String, done: (Boolean) -> Unit) {
        runRequest { done(AccountApi(RoomStore.state.value.server).request("username", name = username).optBoolean("available")) }
    }
    fun changeNickname(value: String, done: () -> Unit = {}) = updateProfile({ api, token -> api.nickname(value, token) }, done)
    fun changeHandle(value: String, done: () -> Unit = {}) = updateProfile({ api, token -> api.handle(value, token) }, done)
    private fun updateProfile(operation: suspend (AccountApi, String) -> Account, done: () -> Unit) {
        val version = epoch
        val server = RoomStore.state.value.server
        val token = token(server) ?: return
        runRequest {
            val updated = operation(AccountApi(server), token)
            if (version != epoch) return@runRequest
            persist(updated); current = updated; applyAccount(updated); RoomStore.service?.publishIdentity(); done()
        }
    }
    private fun runRequest(block: suspend () -> Unit) {
        if (RoomStore.state.value.authBusy) return
        val version = epoch
        RoomStore.update { it.copy(authBusy = true, authError = null) }
        scope.launch {
            try { block() }
            catch (e: Exception) {
                if (version == epoch) {
                    if (e is ApiFailure && e.status == 401) expire()
                    else RoomStore.update { it.copy(authError = message(e)) }
                }
            } finally { if (version == epoch) RoomStore.update { it.copy(authBusy = false) } }
        }
    }
    fun useGuest() {
        ++epoch; current = null
        RoomStore.update { it.copy(identity = "guest", username = "", handle = "", authBusy = false, authError = null, accountReady = true) }
        RoomStore.save(app)
        SeatHistory.refresh(app)
    }
    fun logout(done: () -> Unit = {}) {
        if (RoomStore.state.value.authBusy) return
        val server = accountServer
        val token = current?.token
        ++epoch
        RoomStore.leave()
        RoomStore.update { it.copy(authBusy = true, authError = null) }
        scope.launch {
            var failure: String? = null
            try { if (token != null) AccountApi(server).request("logout", "POST", token = token) }
            catch (e: Exception) { if (e !is ApiFailure || e.status != 401) failure = "기기에서 로그아웃했습니다. 서버 연결이 없어 서버의 세션 폐기는 확인하지 못했습니다." }
            try { withContext(Dispatchers.IO) { vault.remove("account") } }
            catch (_: Exception) { failure = "로그아웃했지만 기기의 저장소를 정리하지 못했습니다. 휴대폰 저장 공간을 확인해주세요." }
            current = null
            RoomStore.update { it.copy(identity = "unknown", username = "", handle = "", nick = "", chats = emptyList(), draft = "", authBusy = false,
                profile = null, accountReady = true, error = failure) }
            RoomStore.save(app); done()
            SeatHistory.refresh(app)
        }
    }
    fun expire() {
        ++epoch; current = null
        RoomStore.leave()
        scope.launch(Dispatchers.IO) { runCatching { vault.remove("account") } }
        RoomStore.update { it.copy(identity = "unknown", username = "", handle = "", accountReady = true, authBusy = false,
            authError = "로그인이 만료되었습니다. 다시 로그인해주세요.") }
        RoomStore.save(app)
    }
    private fun message(e: Exception) = if (e is ApiFailure) e.message else "연결을 확인한 뒤 다시 시도해주세요."
    internal fun reload(context: Context) { ++epoch; initialized = false; current = null; RoomStore.update { it.copy(accountReady = false) }; initialize(context) }
}
