package com.cloudroom.android

import android.content.Intent
import android.graphics.Bitmap
import androidx.compose.ui.test.*
import androidx.compose.ui.test.junit4.createAndroidComposeRule
import androidx.test.platform.app.InstrumentationRegistry
import okhttp3.*
import okio.ByteString.Companion.toByteString
import org.json.JSONObject
import org.junit.*
import org.junit.Assert.*
import java.io.File
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

/** Uses a private local instance of the unchanged Rust server, never the production service. */
class RoomIntegrationTest {
    @get:Rule val compose = createAndroidComposeRule<MainActivity>()
    private val instrumentation get() = InstrumentationRegistry.getInstrumentation()
    private var previousState: RoomState? = null
    private fun waitFor(block: () -> Boolean) = compose.waitUntil(15000, block)
    private fun main(block: () -> Unit) = instrumentation.runOnMainSync(block)
    @Before fun keepTestVisible() {
        instrumentation.uiAutomation.executeShellCommand("input keyevent KEYCODE_WAKEUP").close()
        main { compose.activity.window.addFlags(android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON) }
        waitFor { RoomStore.state.value.accountReady }
        main { previousState = RoomStore.state.value; RoomStore.update { it.copy(theme = "cloudroom", identity = "guest", preferences = ClientPreferences(keepScreenOn = true), username = "", handle = "", accountReady = true) } }
    }
    @After fun restorePreferences() {
        previousState?.let { saved -> main { RoomStore.update { saved }; RoomStore.save(compose.activity) } }
    }
    private fun screenshot(name: String) {
        compose.waitForIdle()
        // Native IME and ripple transitions aren't controlled by Compose's test clock.
        Thread.sleep(350)
        val file = File(compose.activity.getExternalFilesDir(null), "$name.png")
        instrumentation.uiAutomation.takeScreenshot()?.let { bitmap -> file.outputStream().use { bitmap.compress(Bitmap.CompressFormat.PNG, 100, it) } }
    }
    @Test fun lobbyAndSettingsAreUsable() {
        main { RoomStore.update { it.copy(nick = "") } }
        compose.onNodeWithContentDescription("별명 입력").performTextInput("테스트")
        compose.onNodeWithContentDescription("다음").performClick()
        waitFor { compose.activity.window.decorView.rootWindowInsets?.isVisible(android.view.WindowInsets.Type.ime()) == false }
        compose.onNodeWithContentDescription("구름 띄우기").assertExists()
        compose.onNodeWithText("구름 찾기").assertExists()
        compose.onNodeWithText("A LITTLE COMPANY").assertDoesNotExist()
        screenshot("01-lobby")
        compose.onNodeWithContentDescription("설정").performClick()
        compose.onNodeWithText("스피커").assertExists()
        compose.onNodeWithText("서버 주소").assertDoesNotExist()
        assertEquals(CLOUDROOM_SERVER_URL, RoomStore.state.value.server)
        screenshot("02-settings")
        compose.onNodeWithText("디스플레이").performClick()
        compose.onNodeWithText("일반 테마").assertExists()
        compose.onNodeWithText("구름", substring = false).performClick()
        compose.onNodeWithText("먹구름").performClick()
        assertEquals("darkcloud", RoomStore.state.value.theme)
        screenshot("07-dark-settings")
        compose.onNodeWithText("알림", substring = false).performScrollTo().performClick()
        compose.onNodeWithText("알림음", substring = false).assertExists()
        screenshot("11-notifications")
        compose.onNodeWithText("시스템", substring = false).performScrollTo().performClick()
        compose.onNodeWithText("화면 켜짐 유지").assertExists()
        screenshot("12-system")
        compose.onNodeWithText("계정", substring = false).performScrollTo().performClick()
        compose.onNodeWithContentDescription("아이콘 변경").performClick()
        val selected = RoomStore.state.value.emojiChoices.first { it != RoomStore.state.value.emoji }
        compose.onNodeWithContentDescription("프로필 아이콘 $selected").performClick()
        assertEquals(selected, RoomStore.state.value.emoji)
        screenshot("13-guest-account")
    }
    @Test fun roomChatAudioRecreationAndBackground() {
        val address = InstrumentationRegistry.getArguments().getString("testServer")
        Assume.assumeTrue("Pass -Pandroid.testInstrumentationRunnerArguments.testServer=http://127.0.0.1:18080", !address.isNullOrBlank())
        val original = RoomStore.state.value
        val client = OkHttpClient()
        val received = LinkedBlockingQueue<JSONObject>()
        val receivedInput = LinkedBlockingQueue<ByteArray>()
        var peer: WebSocket? = null
        try {
            // Avoid a permission dialog interrupting the test; production requests this in context.
            instrumentation.uiAutomation.executeShellCommand("pm grant com.cloudroom.android android.permission.POST_NOTIFICATIONS").close()
            main {
                RoomStore.update { it.copy(server = address!!, nick = "안드로이드 테스트", error = null) }
                compose.activity.startForegroundService(Intent(compose.activity, RoomService::class.java)
                    .setAction(RoomService.CONNECT).putExtra("mode", "create"))
            }
            waitFor { RoomStore.state.value.connected && RoomStore.state.value.audioReady }
            val code = RoomStore.state.value.code
            assertTrue(Protocol.validCode(code))
            peer = client.newWebSocket(Request.Builder().url(Protocol.socketUrl(address!!, "Desktop test", true))
                .header("Sec-WebSocket-Protocol", "cloudroom-v1").build(), object : WebSocketListener() {
                override fun onOpen(webSocket: WebSocket, response: Response) {
                    webSocket.send(JSONObject().put("t", "join").put("code", code).toString())
                }
                override fun onMessage(webSocket: WebSocket, text: String) { received.offer(JSONObject(text)) }
                override fun onMessage(webSocket: WebSocket, bytes: okio.ByteString) { receivedInput.offer(bytes.toByteArray()) }
            })
            waitFor { RoomStore.state.value.members.size == 2 }
            peer.send("""{"t":"sounds","key":"thocky","mouse":"rubber","pen":"paper","emoji":"1f431"}""")
            waitFor { RoomStore.state.value.members.any { it.key == "thocky" } }
            val before = RoomStore.state.value.playedSounds
            peer.send(byteArrayOf(40, 180.toByte(), 0, 180.toByte()).toByteString())
            waitFor { RoomStore.state.value.playedSounds >= before + 2 }
            screenshot("03-room")

            // Per-person mute must suppress playback without dropping the connection.
            val other = RoomStore.state.value.members.first { it.slot != RoomStore.state.value.me }
            main { RoomStore.muteMember(other.cid) }
            val mutedCount = RoomStore.state.value.playedSounds
            peer.send(byteArrayOf(41, 180.toByte()).toByteString())
            Thread.sleep(400)
            assertEquals(mutedCount, RoomStore.state.value.playedSounds)
            main { RoomStore.muteMember(other.cid) }

            peer.send("""{"t":"chat","text":"PC에서 보낸 메시지입니다."}""")
            waitFor { RoomStore.state.value.chats.any { it.text == "PC에서 보낸 메시지입니다." } }
            compose.onNodeWithContentDescription("메시지 입력").performTextInput("폰에서 보내는 한글 채팅 ☁️")
            compose.onNodeWithContentDescription("메시지 전송").performClick()
            waitFor { RoomStore.state.value.chats.any { it.mine && it.text == "폰에서 보내는 한글 채팅 ☁️" } && RoomStore.state.value.draft.isEmpty() }
            val deadline = System.nanoTime() + TimeUnit.SECONDS.toNanos(5)
            var echoed = false
            while (!echoed && System.nanoTime() < deadline) {
                val message = received.poll(500, TimeUnit.MILLISECONDS) ?: continue
                echoed = message.optString("text") == "폰에서 보내는 한글 채팅 ☁️"
            }
            assertTrue("Desktop peer received Android chat", echoed)
            screenshot("04-chat")
            main {
                val input = compose.activity.getSystemService(android.content.Context.INPUT_METHOD_SERVICE) as android.view.inputmethod.InputMethodManager
                input.hideSoftInputFromWindow(compose.activity.window.decorView.windowToken, 0)
            }
            waitFor { compose.activity.window.decorView.rootWindowInsets?.isVisible(android.view.WindowInsets.Type.ime()) == false }
            screenshot("05-room-chat")
            compose.onNodeWithContentDescription("더보기").performClick()
            compose.onNodeWithText("터치 소리 공유", substring = false).assertExists()
            compose.onNodeWithText("소리용 키보드 입력").assertDoesNotExist()
            compose.onNodeWithText("구름 코드").assertExists()
            screenshot("06-room-options")
            compose.onNodeWithContentDescription("더보기").performClick()

            val orientation = compose.activity.requestedOrientation
            try {
                main { compose.activity.requestedOrientation = android.content.pm.ActivityInfo.SCREEN_ORIENTATION_LANDSCAPE }
                waitFor { instrumentation.targetContext.resources.configuration.orientation == android.content.res.Configuration.ORIENTATION_LANDSCAPE }
                screenshot("08-landscape")
            } finally {
                main { compose.activity.requestedOrientation = orientation }
                waitFor { instrumentation.targetContext.resources.configuration.orientation == android.content.res.Configuration.ORIENTATION_PORTRAIT }
            }

            compose.activityRule.scenario.recreate()
            waitFor { RoomStore.state.value.connected }
            assertEquals(code, RoomStore.state.value.code)
            assertEquals(2, RoomStore.state.value.members.size)
            main { compose.activity.moveTaskToBack(true) }
            val backgroundCount = RoomStore.state.value.playedSounds
            peer.send(byteArrayOf(42, 180.toByte()).toByteString())
            waitFor { RoomStore.state.value.playedSounds > backgroundCount }
            main {
                compose.activity.startActivity(Intent(compose.activity, MainActivity::class.java)
                    .addFlags(Intent.FLAG_ACTIVITY_REORDER_TO_FRONT))
            }
            waitFor { RoomStore.state.value.connected }
            main { RoomStore.leave() }
            waitFor { RoomStore.service == null }
            assertTrue(RoomStore.state.value.recentSeats.any { it.code == code })
            main {
                compose.activity.startForegroundService(Intent(compose.activity, RoomService::class.java)
                    .setAction(RoomService.CONNECT).putExtra("mode", "resume").putExtra("code", code))
            }
            waitFor { RoomStore.state.value.connected && RoomStore.state.value.code == code && RoomStore.state.value.chats.any { it.text == "폰에서 보내는 한글 채팅 ☁️" } }
        } finally {
            peer?.close(1000, "test complete")
            main { RoomStore.leave() }
            waitFor { RoomStore.service == null }
            main { RoomStore.update { original.copy(audioReady = false) }; RoomStore.save(compose.activity) }
            client.dispatcher.executorService.shutdown()
            client.connectionPool.evictAll()
        }
    }
}
