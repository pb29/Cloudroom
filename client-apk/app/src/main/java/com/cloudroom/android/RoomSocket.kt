package com.cloudroom.android

import okhttp3.*
import okio.ByteString
import okio.ByteString.Companion.toByteString
import java.util.concurrent.TimeUnit

/** Transport only. Callbacks may arrive on an OkHttp thread. */
class RoomSocket(private val client: OkHttpClient = OkHttpClient.Builder()
    .pingInterval(25, TimeUnit.SECONDS).connectTimeout(15, TimeUnit.SECONDS).build()) {
    interface Listener {
        fun opened()
        fun text(value: String)
        fun binary(value: ByteArray)
        fun closed(reason: String)
        fun unauthorized() { closed("로그인이 만료되었습니다. 다시 로그인해주세요.") }
    }
    private var socket: WebSocket? = null
    @Volatile private var compact = false
    fun connect(url: HttpUrl, listener: Listener, token: String? = null) {
        compact = false
        val request = Request.Builder().url(url).header("Sec-WebSocket-Protocol", "cloudroom-v2, cloudroom-v1")
        if (!token.isNullOrBlank()) request.header("Authorization", "Bearer $token")
        socket = client.newWebSocket(request.build(), object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) {
                compact = response.header("Sec-WebSocket-Protocol") == "cloudroom-v2"
                listener.opened()
            }
            override fun onMessage(webSocket: WebSocket, text: String) = listener.text(text)
            override fun onMessage(webSocket: WebSocket, bytes: ByteString) = listener.binary(if (compact) Protocol.expandCompact(bytes.toByteArray()) else bytes.toByteArray())
            override fun onClosing(webSocket: WebSocket, code: Int, reason: String) { webSocket.close(code, reason) }
            override fun onClosed(webSocket: WebSocket, code: Int, reason: String) = listener.closed("연결이 종료되었습니다.")
            override fun onFailure(webSocket: WebSocket, t: Throwable, response: Response?) {
                if (response?.code == 401) { listener.unauthorized(); return }
                listener.closed(if (response != null) "서버 연결 실패 (HTTP ${response.code})" else "서버에 연결할 수 없습니다. 네트워크 연결을 확인해 주세요.")
            }
        })
    }
    fun send(value: String) = socket?.send(value) == true
    fun send(bytes: ByteArray) = socket?.send((if (compact) Protocol.compactInput(bytes) else bytes).toByteString()) == true
    fun disconnect() { socket?.close(1000, "leave"); socket = null }
    fun cancel() { socket?.cancel(); socket = null }
    fun shutdown() { cancel(); client.dispatcher.executorService.shutdown(); client.connectionPool.evictAll() }
}
