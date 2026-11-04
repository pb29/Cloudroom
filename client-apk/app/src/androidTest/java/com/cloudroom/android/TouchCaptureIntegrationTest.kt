package com.cloudroom.android

import android.accessibilityservice.AccessibilityServiceInfo
import android.app.UiAutomation
import android.content.Intent
import android.os.SystemClock
import android.provider.Settings
import android.view.InputDevice
import android.view.MotionEvent
import androidx.test.platform.app.InstrumentationRegistry
import okhttp3.*
import org.json.JSONObject
import org.junit.Test
import org.junit.Assert.*
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

/** Shell identity only enables the test permission; production uses the phone's Settings consent. */
class TouchCaptureIntegrationTest {
    @Test(timeout = 90000) fun backgroundTouchAndKeyboardAreSeparated() {
        org.junit.Assume.assumeTrue(android.os.Build.VERSION.SDK_INT >= 33)
        val instrument = InstrumentationRegistry.getInstrumentation()
        val automation = instrument.getUiAutomation(UiAutomation.FLAG_DONT_SUPPRESS_ACCESSIBILITY_SERVICES)
        android.os.ParcelFileDescriptor.AutoCloseInputStream(automation.executeShellCommand("input keyevent KEYCODE_WAKEUP")).use { it.readBytes() }
        automation.serviceInfo = automation.serviceInfo.apply { flags = flags or AccessibilityServiceInfo.FLAG_RETRIEVE_INTERACTIVE_WINDOWS }
        val context = instrument.targetContext
        val address = InstrumentationRegistry.getArguments().getString("testServer").orEmpty()
        org.junit.Assume.assumeTrue("testServer required", address.isNotBlank())
        fun main(block: () -> Unit) = instrument.runOnMainSync(block)
        fun until(label: String, condition: () -> Boolean) {
            val end = SystemClock.uptimeMillis() + 15000
            while (!condition() && SystemClock.uptimeMillis() < end) Thread.sleep(50)
            assertTrue(label, condition())
        }
        context.startActivity(Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        Thread.sleep(700)
        main { RoomStore.initialize(context) }
        until("account ready") { RoomStore.state.value.accountReady }
        val saved = RoomStore.state.value
        val resolver = context.contentResolver
        val previousServices = Settings.Secure.getString(resolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES)
        val previousEnabled = Settings.Secure.getString(resolver, Settings.Secure.ACCESSIBILITY_ENABLED)
        val component = "com.cloudroom.android/com.cloudroom.android.TouchSoundService"
        val serviceComponent = android.content.ComponentName(context, TouchSoundService::class.java)
        val componentState = context.packageManager.getComponentEnabledSetting(serviceComponent)
        val client = OkHttpClient()
        val input = LinkedBlockingQueue<ByteArray>()
        var peer: WebSocket? = null
        val probeApk = instrument.context.applicationInfo.sourceDir
        val pipes = automation.executeShellCommandRw("env CLASSPATH=$probeApk app_process /system/bin com.cloudroom.android.HardwareTouchProbe")
        val probeOutput = android.os.ParcelFileDescriptor.AutoCloseInputStream(pipes[0]).bufferedReader()
        val probeInput = android.os.ParcelFileDescriptor.AutoCloseOutputStream(pipes[1]).bufferedWriter()
        assertEquals("READY", probeOutput.readLine())
        fun tap(x: Float, y: Float) {
            probeInput.write("${x.toInt()}:${y.toInt()}\n"); probeInput.flush()
            assertEquals("TAP", probeOutput.readLine())
        }

        try {
            automation.adoptShellPermissionIdentity("android.permission.WRITE_SECURE_SETTINGS")
            val otherServices = previousServices.orEmpty().split(':').filter { it.isNotBlank() && it != component && it != "com.cloudroom.android/.TouchSoundService" }
            // Rebind after an APK update changes the service's static capabilities.
            Settings.Secure.putString(resolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES, otherServices.joinToString(":"))
            context.packageManager.setComponentEnabledSetting(serviceComponent, android.content.pm.PackageManager.COMPONENT_ENABLED_STATE_DISABLED, android.content.pm.PackageManager.DONT_KILL_APP)
            Thread.sleep(500)
            context.packageManager.setComponentEnabledSetting(serviceComponent, componentState, android.content.pm.PackageManager.DONT_KILL_APP)
            Thread.sleep(500)
            val enabled = otherServices + component
            Settings.Secure.putString(resolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES, enabled.joinToString(":"))
            Settings.Secure.putString(resolver, Settings.Secure.ACCESSIBILITY_ENABLED, "1")
            automation.dropShellPermissionIdentity()
            until("accessibility bound") { RoomStore.state.value.touchServiceEnabled }
            main {
                RoomStore.update { it.copy(server = address, identity = "guest", nick = "터치 검증", preferences = ClientPreferences(inputEnabled = true), error = null) }
                context.startForegroundService(Intent(context, RoomService::class.java).setAction(RoomService.CONNECT).putExtra("mode", "create"))
            }
            until("room and capture active") { RoomStore.state.value.connected && RoomStore.state.value.touchCaptureActive }
            val code = RoomStore.state.value.code
            peer = client.newWebSocket(Request.Builder().url(Protocol.socketUrl(address, "Touch peer", true))
                .header("Sec-WebSocket-Protocol", "cloudroom-v1").build(), object : WebSocketListener() {
                override fun onOpen(webSocket: WebSocket, response: Response) { webSocket.send(JSONObject().put("t", "join").put("code", code).toString()) }
                override fun onMessage(webSocket: WebSocket, bytes: okio.ByteString) { input.offer(bytes.toByteArray()) }
            })
            until("peer joined") { RoomStore.state.value.members.size == 2 }
            context.startActivity(Intent().setClassName("com.cloudroom.android.test", "com.cloudroom.android.TouchProbeActivity").addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            until("background") { !RoomStore.state.value.foreground }
            Thread.sleep(2500)
            input.clear()
            val before = RoomStore.state.value.detectedTouches
            // A title/blank area produces no TYPE_VIEW_CLICKED: this must be a real touch callback.
            instrument.sendStatus(0, android.os.Bundle().apply { putString("stream", "Before raw tap: " + RoomStore.state.value.touchCaptureActive + " screen=" + context.getSystemService(android.os.PowerManager::class.java).isInteractive + "\n") })
            tap(540f, 180f)
            val image = automation.takeScreenshot()
            java.io.File(context.getExternalFilesDir(null), "16-background-touch.png").outputStream().use { image?.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it) }
            instrument.sendStatus(0, android.os.Bundle().apply { putString("stream", "After raw tap: count=" + RoomStore.state.value.detectedTouches + " error=" + RoomStore.state.value.error + "\n") })
            until("background raw touch callback") { RoomStore.state.value.detectedTouches > before }
            val packet = input.poll(5, TimeUnit.SECONDS)
            assertNotNull("Other participant receives background mouse click", packet)
            assertEquals(0, Protocol.events(packet!!).single().kind)
            input.clear()
            probeInput.write("DOWN:540:180\n"); probeInput.flush(); assertEquals("DOWN", probeOutput.readLine())
            assertEquals("Holding produces press sound while finger is still down", 11, Protocol.events(input.poll(5, TimeUnit.SECONDS)!!).single().kind)
            probeInput.write("UP:540:180\n"); probeInput.flush(); assertEquals("UP", probeOutput.readLine())
            assertEquals("Releasing long touch produces release sound", 8, Protocol.events(input.poll(5, TimeUnit.SECONDS)!!).single().kind)
            assertNull("No extra click after long press", input.poll(150, TimeUnit.MILLISECONDS))
            // A normal single tap must still activate the other app (no TalkBack double-tap).
            val button = automation.rootInActiveWindow.findAccessibilityNodeInfosByText("Tap count: 0").first()
            val rect = android.graphics.Rect(); button.getBoundsInScreen(rect)
            tap(rect.centerX().toFloat(), rect.centerY().toFloat())
            until("single tap reaches other app") { automation.rootInActiveWindow.findAccessibilityNodeInfosByText("Tap count: 1").isNotEmpty() }
            val editor = automation.rootInActiveWindow.findAccessibilityNodeInfosByText("Touch probe typing").first()
            editor.getBoundsInScreen(rect)
            tap(rect.centerX().toFloat(), rect.centerY().toFloat())
            until("other app keyboard opens") { automation.windows.any { it.type == android.view.accessibility.AccessibilityWindowInfo.TYPE_INPUT_METHOD } }
            Thread.sleep(700)
            input.clear()
            val beforeKeyboard = RoomStore.state.value.detectedTouches
            // Samsung test device's on-screen keyboard letter area.
            tap(250f, 1850f)
            until("keyboard surface touch detected") { RoomStore.state.value.detectedTouches > beforeKeyboard }
            val keyboardPacket = input.poll(5, TimeUnit.SECONDS)
            assertNotNull("Keyboard touch sent as key sound", keyboardPacket)
            assertTrue(Protocol.events(keyboardPacket!!).single().kind in 40..43)
            val keyboardImage = automation.takeScreenshot()
            java.io.File(context.getExternalFilesDir(null), "17-keyboard-touch.png").outputStream().use { keyboardImage?.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it) }
            fun typed(node: android.view.accessibility.AccessibilityNodeInfo?): Boolean {
                if (node == null) return false
                if (node.className == "android.widget.EditText" && !node.text.isNullOrBlank() && node.text.toString() != "Touch probe typing") return true
                return (0 until node.childCount).any { typed(node.getChild(it)) }
            }
            until("original keyboard input reaches other app") { automation.windows.any { typed(it.root) } }
            val ime = automation.windows.first { it.type == android.view.accessibility.AccessibilityWindowInfo.TYPE_INPUT_METHOD }
            val special = mutableMapOf<Int, android.graphics.Rect>()
            val imeArea = android.graphics.Rect(); ime.getBoundsInScreen(imeArea)
            var totalNodes = 0; var entryNodes = 0; var clickableNodes = 0
            val recognizedAnywhere = mutableSetOf<Int>(); val controlHints = mutableSetOf<String>()
            fun controls(node: android.view.accessibility.AccessibilityNodeInfo?) {
                if (node == null) return
                totalNodes++; if (node.isTextEntryKey) entryNodes++; if (node.isClickable) clickableNodes++
                listOfNotNull(KeyboardKeys.kind(node.contentDescription), KeyboardKeys.kind(node.text)).forEach { recognizedAnywhere += it }
                val descriptor = listOf(node.contentDescription, node.text, node.viewIdResourceName).joinToString(" ").lowercase()
                for (hint in listOf("space", "backspace", "delete", "enter", "스페이스", "지우기", "삭제", "엔터", "쌍자음", "시프트", "쉬프트", "shift")) {
                    if (descriptor.contains(hint)) controlHints += hint
                }
                val bounds = android.graphics.Rect(); node.getBoundsInScreen(bounds)
                if (!node.isEditable && node.isVisibleToUser && bounds.centerY() >= imeArea.top + imeArea.height() / 10 && bounds.height() <= imeArea.height() * 0.35f && bounds.width() <= imeArea.width() * 0.95f) {
                    val kind = KeyboardKeys.kind(node.contentDescription) ?: KeyboardKeys.kind(node.text)
                    if (kind != null) special[kind] = bounds
                }
                for (i in 0 until node.childCount) controls(node.getChild(i))
            }
            controls(ime.root)
            instrument.sendStatus(0, android.os.Bundle().apply { putString("stream", "Keyboard control kinds exposed: " + special.keys.sorted() + "; nodes=" + totalNodes + "; entry=" + entryNodes + "; clickable=" + clickableNodes + "; knownAnywhere=" + recognizedAnywhere + "; hints=" + controlHints + "\n") })
            val opaqueIme = InstrumentationRegistry.getArguments().getString("expectOpaqueIme") == "true"
            if (opaqueIme) {
                assertTrue("Opaque keyboard supplies no recognized key nodes", special.isEmpty())
                instrument.sendStatus(0, android.os.Bundle().apply { putString("stream", "Opaque IME: fallback row and original typing passed\n") })
            } else assertTrue("Recognizable test keyboard exposes rows/space/backspace/enter", special.keys.containsAll(listOf(40,41,42,43,44,45,22)))
            for (kind in if (opaqueIme) emptyList() else listOf(40, 41, 42, 43, 44, 45)) {
                val bounds = special.getValue(kind)
                input.clear()
                tap(bounds.centerX().toFloat(), bounds.centerY().toFloat())
                assertEquals("Real soft-keyboard row/control $kind", kind, Protocol.events(input.poll(5, TimeUnit.SECONDS)!!).single().kind)
                Thread.sleep(170)
            }
            special[24]?.let { shift ->
                input.clear(); tap(shift.centerX().toFloat(), shift.centerY().toFloat())
                assertEquals("Soft shift short press", 24, Protocol.events(input.poll(5, TimeUnit.SECONDS)!!).single().kind)
                Thread.sleep(170)
                input.clear()
                probeInput.write("DOWN:${shift.centerX()}:${shift.centerY()}\n"); probeInput.flush(); assertEquals("DOWN", probeOutput.readLine())
                assertEquals("Soft shift held", 19, Protocol.events(input.poll(5, TimeUnit.SECONDS)!!).single().kind)
                probeInput.write("UP:${shift.centerX()}:${shift.centerY()}\n"); probeInput.flush(); assertEquals("UP", probeOutput.readLine())
                assertEquals("Soft shift release", 46, Protocol.events(input.poll(5, TimeUnit.SECONDS)!!).single().kind)
                Thread.sleep(170)
            }
            // Done/Enter can dismiss the IME, so send it after all key-position tests.
            for (kind in listOf(22)) {
                val bounds = special[kind] ?: continue
                input.clear()
                tap(bounds.centerX().toFloat(), bounds.centerY().toFloat())
                assertEquals("Recognized keyboard control $kind", kind, Protocol.events(input.poll(5, TimeUnit.SECONDS)!!).single().kind)
                Thread.sleep(150)
            }
            input.clear()
            tap(540f, 180f)
            assertEquals("Screen above open keyboard remains a mouse click", 0, Protocol.events(input.poll(5, TimeUnit.SECONDS)!!).single().kind)
            val hardwarePipes = automation.executeShellCommandRw("env CLASSPATH=$probeApk app_process /system/bin com.cloudroom.android.HardwareKeyboardProbe")
            val hardwareOutput = android.os.ParcelFileDescriptor.AutoCloseInputStream(hardwarePipes[0]).bufferedReader()
            val hardwareInput = android.os.ParcelFileDescriptor.AutoCloseOutputStream(hardwarePipes[1]).bufferedWriter()
            try {
                assertEquals("READY", hardwareOutput.readLine())
                fun key(command: String) {
                    hardwareInput.write(command + "\n"); hardwareInput.flush()
                    assertEquals(command.substringBefore(':'), hardwareOutput.readLine())
                }
                for ((usage, kind) in listOf(29 to 40, 4 to 41, 20 to 42, 30 to 43, 44 to 44, 42 to 45, 40 to 22, 43 to 17, 57 to 18, 41 to 23)) {
                    input.clear(); key("TAP:$usage")
                    assertEquals("Hardware key $usage", kind, Protocol.events(input.poll(5, TimeUnit.SECONDS)!!).single().kind)
                    Thread.sleep(170)
                }
                for ((usage, kind) in listOf(225 to 24, 224 to 25, 226 to 26)) {
                    input.clear(); key("TAP:$usage")
                    assertEquals("Hardware modifier short $usage", kind, Protocol.events(input.poll(5, TimeUnit.SECONDS)!!).single().kind)
                    Thread.sleep(170)
                    input.clear(); key("DOWN:$usage")
                    val hold = mapOf(24 to 19, 25 to 20, 26 to 21).getValue(kind)
                    val release = mapOf(24 to 46, 25 to 47, 26 to 48).getValue(kind)
                    assertEquals("Hardware modifier hold $usage", hold, Protocol.events(input.poll(5, TimeUnit.SECONDS)!!).single().kind)
                    key("UP:$usage")
                    assertEquals("Hardware modifier release $usage", release, Protocol.events(input.poll(5, TimeUnit.SECONDS)!!).single().kind)
                    Thread.sleep(170)
                }
                input.clear(); key("TAP:57"); input.poll(5, TimeUnit.SECONDS) // Restore Caps Lock.
                instrument.sendStatus(0, android.os.Bundle().apply { putString("stream", "Hardware row/control/modifier down-up checks passed\n") })
            } finally {
                hardwareInput.write("STOP\n"); hardwareInput.flush(); hardwareInput.close(); hardwareOutput.close()
            }
            Thread.sleep(500)
            main { RoomStore.preferences(context) { it.copy(inputEnabled = false) } }
            until("capture disabled") { !RoomStore.state.value.touchCaptureActive }
            val disabledCount = RoomStore.state.value.detectedTouches
            Thread.sleep(500); input.clear()
            tap(540f, 180f)
            assertNull("Sharing off suppresses events", input.poll(750, TimeUnit.MILLISECONDS))
            assertEquals(disabledCount, RoomStore.state.value.detectedTouches)
        } finally {
            probeInput.write("STOP\n"); probeInput.flush(); probeInput.close(); probeOutput.close()
            peer?.close(1000, "test complete")
            main { RoomStore.leave() }
            until("room stopped") { RoomStore.service == null }
            automation.adoptShellPermissionIdentity("android.permission.WRITE_SECURE_SETTINGS")
            context.packageManager.setComponentEnabledSetting(serviceComponent, componentState, android.content.pm.PackageManager.DONT_KILL_APP)
            Settings.Secure.putString(resolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES, previousServices)
            Settings.Secure.putString(resolver, Settings.Secure.ACCESSIBILITY_ENABLED, previousEnabled)
            automation.dropShellPermissionIdentity()
            main { RoomStore.update { saved }; RoomStore.save(context) }
            context.startActivity(Intent(context, MainActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
            client.dispatcher.executorService.shutdown(); client.connectionPool.evictAll()
        }
    }
}
