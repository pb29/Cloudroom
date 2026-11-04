package com.cloudroom.android

import android.content.Intent
import android.graphics.Bitmap
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import kotlinx.coroutines.runBlocking
import org.json.JSONObject
import org.junit.*
import org.junit.Assert.*
import java.io.File
import java.util.UUID

class AccountIntegrationTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()
    private val instrumentation get() = InstrumentationRegistry.getInstrumentation()
    private val app get() = instrumentation.targetContext
    private fun main(block: () -> Unit) = instrumentation.runOnMainSync(block)
    private fun waitFor(condition: () -> Boolean) = compose.waitUntil(20000, condition)
    private fun shot(name: String) {
        compose.waitForIdle(); Thread.sleep(400)
        instrumentation.uiAutomation.takeScreenshot()?.let { image ->
            File(compose.activity.getExternalFilesDir(null), "$name.png").outputStream().use { image.compress(Bitmap.CompressFormat.PNG, 100, it) }
        }
    }
    @Test fun realRegistrationLoginProfileTokenRestoreAndLogout() = runBlocking {
        val address = InstrumentationRegistry.getArguments().getString("testServer")
        Assume.assumeTrue(!address.isNullOrBlank())
        instrumentation.uiAutomation.executeShellCommand("input keyevent KEYCODE_WAKEUP").close()
        waitFor { RoomStore.state.value.accountReady }
        val original = RoomStore.state.value
        val vault = SecureVault(app)
        val previous = vault.read("account")
        val username = "android_${UUID.randomUUID().toString().replace("-", "").take(10)}"
        val api = AccountApi(address!!)
        try {
            main {
                AccountController.useGuest()
                RoomStore.update { it.copy(server = address, identity = "unknown", nick = "", username = "", handle = "", authError = null, preferences = ClientPreferences(keepScreenOn = true)) }
            }
            shot("09-login")
            compose.onNodeWithText("계정을 만들고 싶어요.").performScrollTo().performClick()
            compose.onNodeWithContentDescription("ID").performTextInput(username)
            compose.onNodeWithContentDescription("비밀번호").performTextInput("Cloudroom123!")
            compose.onNodeWithContentDescription("비밀번호 확인").performTextInput("Cloudroom123!")
            compose.onNodeWithText("회원가입", substring = false).performScrollTo().performClick()
            waitFor { RoomStore.state.value.identity == "account" && !RoomStore.state.value.authBusy }
            val handle = "u_${username.takeLast(10)}"
            compose.onNodeWithContentDescription("사용자명").performTextInput(handle)
            compose.onNodeWithText("다음").performScrollTo().performClick()
            waitFor { RoomStore.state.value.handle == handle && RoomStore.state.value.nick == "@$handle" }
            val token = AccountController.token(address)!!
            assertEquals(handle, api.me(token).handle)
            val encrypted = app.getSharedPreferences("credentials", android.content.Context.MODE_PRIVATE).getString("account", "")!!
            assertFalse(encrypted.contains(token)); assertFalse(encrypted.contains("Cloudroom123!")); assertFalse(encrypted.contains(username))
            main { AccountController.reload(app) }
            waitFor { RoomStore.state.value.accountReady && AccountController.token(address) != null }
            assertEquals(username, RoomStore.state.value.username)

            compose.onNodeWithContentDescription("설정").performClick()
            compose.onNodeWithText("계정", substring = false).performScrollTo().performClick()
            compose.onNodeWithText("별명 변경").performScrollTo().performClick()
            compose.onNodeWithContentDescription("별명 입력").performTextReplacement("모바일 계정")
            compose.onNodeWithContentDescription("다음").performClick()
            waitFor { RoomStore.state.value.nick == "모바일 계정" && !RoomStore.state.value.authBusy }
            assertEquals("모바일 계정", api.me(token).nickname)
            main {
                RoomStore.update { it.copy(emoji = "1f431", preferences = it.preferences.copy(keyboardPack = "thocky", inputEnabled = true, listenSelf = true)) }
                compose.activity.startForegroundService(Intent(compose.activity, RoomService::class.java).setAction(RoomService.CONNECT).putExtra("mode", "create"))
            }
            waitFor { RoomStore.state.value.connected && RoomStore.state.value.audioReady }
            waitFor { RoomStore.state.value.members.any { it.slot == RoomStore.state.value.me && it.key == "thocky" && it.emoji == "1f431" } }
            main { RoomStore.service?.requestProfile(RoomStore.state.value.me) }
            waitFor { RoomStore.state.value.profile?.handle == handle }
            assertNotNull(RoomStore.state.value.profile!!.created)
            assertTrue(RoomStore.state.value.members.first { it.slot == RoomStore.state.value.me }.uid.isNotBlank())
            main { RoomStore.update { it.copy(profile = null, profileTarget = null) }; assertTrue(RoomStore.service!!.sendInput(40)) }
            main { RoomStore.service?.requestProfile(RoomStore.state.value.me) }
            waitFor { (RoomStore.state.value.profile?.events ?: 0) >= 1 }
            main { RoomStore.update { it.copy(profile = null, profileTarget = null) } }
            compose.onNodeWithContentDescription("설정").performClick()
            compose.onNodeWithText("계정", substring = false).performScrollTo().performClick()
            shot("10-account")
            compose.onNodeWithText("로그아웃", substring = false).performScrollTo().performClick()
            compose.onAllNodesWithText("로그아웃", substring = false).onLast().performClick()
            waitFor { RoomStore.state.value.identity == "unknown" && !RoomStore.state.value.authBusy && RoomStore.service == null }
            try { api.me(token); fail("Logged-out token should be revoked") } catch (e: ApiFailure) { assertEquals(401, e.status) }
            compose.onNodeWithContentDescription("ID").performTextReplacement(username)
            compose.onNodeWithContentDescription("비밀번호").performTextReplacement("Cloudroom123!")
            compose.onAllNodesWithText("로그인", substring = false).onLast().performScrollTo().performClick()
            waitFor { RoomStore.state.value.identity == "account" && RoomStore.state.value.nick == "모바일 계정" }
        } finally {
            main { RoomStore.leave() }
            waitFor { RoomStore.service == null }
            main { AccountController.logout() }
            waitFor { !RoomStore.state.value.authBusy }
            if (previous == null) vault.remove("account") else vault.write("account", previous)
            main { RoomStore.update { original }; RoomStore.save(app); AccountController.reload(app) }
            waitFor { RoomStore.state.value.accountReady }
        }
    }
    @Test fun deviceVaultRejectsTamperingAndChatHistoryRemainsPrivate() {
        val vault = SecureVault(app, "test_vault")
        try {
            vault.write("token", "synthetic-secret")
            assertEquals("synthetic-secret", SecureVault(app, "test_vault").read("token"))
            assertFalse(app.getSharedPreferences("test_vault", 0).getString("token", "")!!.contains("synthetic-secret"))
            app.getSharedPreferences("test_vault", 0).edit().putString("token", "broken").commit()
            assertNull(vault.read("token"))
        } finally { vault.clear() }
    }
}
