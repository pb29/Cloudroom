package com.cloudroom.android

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import android.view.MotionEvent
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.result.contract.ActivityResultContracts

class MainActivity : ComponentActivity() {
    private val notificationPermission = registerForActivityResult(ActivityResultContracts.RequestPermission()) { }
    fun requestNotifications() {
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
    }
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        RoomStore.initialize(this)
        setContent { CloudroomApp(::connect) }
    }
    override fun onStart() { super.onStart(); RoomStore.update { it.copy(foreground = true, touchServiceEnabled = TouchSoundService.enabled(this)) }; RoomStore.touch() }
    override fun onStop() {
        RoomStore.update { it.copy(foreground = false, chatVisible = false) }
        RoomStore.service?.refreshIdle(); AudioPreview.stop(); super.onStop()
    }
    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
        if (event.actionMasked == MotionEvent.ACTION_DOWN) RoomStore.touch()
        return super.dispatchTouchEvent(event)
    }
    private fun connect(mode: String, code: String, public: Boolean) {
        val state = RoomStore.state.value
        if (state.connecting || state.connected || !state.accountReady || state.authBusy) return
        val nick = state.nick.trim()
        if (nick.isEmpty() || nick.codePointCount(0, nick.length) > 128 || nick.any { it.isISOControl() || it in '\u202a'..'\u202e' || it in '\u2066'..'\u2069' }) {
            RoomStore.update { it.copy(error = "닉네임을 1~128자로 입력해 주세요.") }; return
        }
        if (mode == "join" && !Protocol.validCode(code)) {
            RoomStore.update { it.copy(error = "6자리 방 코드를 확인해 주세요.") }; return
        }
        try { Protocol.socketUrl(state.server, nick, BuildConfig.DEBUG) }
        catch (e: IllegalArgumentException) { RoomStore.update { it.copy(error = e.message) }; return }
        RoomStore.update { it.copy(nick = nick, error = null) }
        RoomStore.save(this)
        if (Build.VERSION.SDK_INT >= 33 && checkSelfPermission(Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
            notificationPermission.launch(Manifest.permission.POST_NOTIFICATIONS)
        }
        startForegroundService(Intent(this, RoomService::class.java).setAction(RoomService.CONNECT)
            .putExtra("mode", mode).putExtra("code", code).putExtra("public", public))
    }
}
