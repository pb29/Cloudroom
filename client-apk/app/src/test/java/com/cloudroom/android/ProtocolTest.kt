package com.cloudroom.android

import okhttp3.mockwebserver.MockResponse
import okhttp3.mockwebserver.MockWebServer
import okhttp3.Response
import okhttp3.WebSocket
import okhttp3.WebSocketListener
import okio.ByteString.Companion.toByteString
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import java.util.concurrent.LinkedBlockingQueue
import java.util.concurrent.TimeUnit

class ProtocolTest {
    @Test fun binaryFramesUseUnsignedBytesAndRejectPartialEvents() {
        assertEquals(listOf(SoundEvent(200, 40, 255), SoundEvent(1, 0, 128)),
            Protocol.events(byteArrayOf(200.toByte(), 40, 255.toByte(), 1, 0, 128.toByte())))
        assertTrue(Protocol.events(byteArrayOf(1, 40)).isEmpty())
        assertTrue(Protocol.events(byteArrayOf(1, 127, 3)).isEmpty())
    }
    @Test fun compactFramesExpandAndRejectTruncation() {
        assertEquals(listOf(SoundEvent(200, 40, 255), SoundEvent(1, 0, 255)),
            Protocol.events(Protocol.expandCompact(byteArrayOf(200.toByte(), 40, 1, 0))))
        assertTrue(Protocol.expandCompact(byteArrayOf(1)).isEmpty())
        assertTrue(Protocol.expandCompact(ByteArray(2050)).isEmpty())
        assertArrayEquals(byteArrayOf(40, 0), Protocol.compactInput(byteArrayOf(40, 120, 0, 99)))
        assertThrows(IllegalArgumentException::class.java) { Protocol.compactInput(byteArrayOf(40)) }
    }
    @Test fun compactWebsocketConvertsBothDirections() {
        val server = MockWebServer()
        val incoming = LinkedBlockingQueue<ByteArray>()
        val outgoing = LinkedBlockingQueue<ByteArray>()
        server.enqueue(MockResponse().withWebSocketUpgrade(object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) {
                webSocket.send(byteArrayOf(2, 43, 3, 44).toByteString())
            }
            override fun onMessage(webSocket: WebSocket, bytes: okio.ByteString) { outgoing.offer(bytes.toByteArray()) }
        }).setHeader("Sec-WebSocket-Protocol", "cloudroom-v2"))
        server.start()
        val transport = RoomSocket()
        try {
            transport.connect(server.url("/ws"), object : RoomSocket.Listener {
                override fun opened() { transport.send(byteArrayOf(43, 255.toByte(), 44, 255.toByte())) }
                override fun text(value: String) {}
                override fun binary(value: ByteArray) { incoming.offer(value) }
                override fun closed(reason: String) {}
            })
            assertArrayEquals(byteArrayOf(43, 44), outgoing.poll(5, TimeUnit.SECONDS))
            assertEquals(listOf(SoundEvent(2, 43, 255), SoundEvent(3, 44, 255)), Protocol.events(incoming.poll(5, TimeUnit.SECONDS)!!))
        } finally { transport.shutdown(); server.shutdown() }
    }
    @Test fun desktopSettingsMigrateWithinNewBounds() {
        val parsed = ClientPreferences.parse(JSONObject().put("channelBalance", 50).put("chatScale", 999).put("muteNotificationsOnMute", true))
        assertEquals(55, parsed.channelBalance)
        assertEquals(150, parsed.chatScale)
        assertTrue(parsed.muteNotificationsOnMute)
        assertEquals(parsed, ClientPreferences.parse(parsed.json()))
        assertEquals(80, ClientPreferences.parse(JSONObject().put("chatScale", 1)).chatScale)
    }
    @Test fun addressesPreservePrefixAndEncodeNicknameWithoutLeakingQuery() {
        val url = Protocol.socketUrl("https://example.com/cloudroom/?secret=old", "구름 & 친구", false)
        assertEquals("/cloudroom/ws", url.encodedPath)
        assertEquals("구름 & 친구", url.queryParameter("nick"))
        assertNull(url.queryParameter("secret"))
        assertThrows(IllegalArgumentException::class.java) { Protocol.socketUrl("http://localhost:8080", "me", false) }
        assertThrows(IllegalArgumentException::class.java) { Protocol.socketUrl("https://name:password@example.com", "me", false) }
    }
    @Test fun chatValidatesUnicodeCodePointsAndActualWireSize() {
        val text = "안녕하세요 ☁️"
        assertEquals(text, JSONObject(Protocol.chatFrame(text)).getString("text"))
        assertEquals("a\n\nb", JSONObject(Protocol.chatFrame("a\n\n\n\nb")).getString("text"))
        assertEquals("😀".repeat(200), JSONObject(Protocol.chatFrame("😀".repeat(200))).getString("text"))
        assertThrows(IllegalArgumentException::class.java) { Protocol.chatFrame("가".repeat(201)) }
        assertThrows(IllegalArgumentException::class.java) { Protocol.chatFrame("\u0001".repeat(200)) }
        assertThrows(IllegalArgumentException::class.java) { Protocol.chatFrame("  ") }
    }
    @Test fun memberNullPacksFallBackAndOrderIsStable() {
        val members = Protocol.members(JSONObject("""{"members":[{"slot":1,"nick":"B","cid":"b","order":2,"key":null},{"slot":0,"nick":"A","cid":"a","order":1,"offline":true}]}"""))
        assertEquals(listOf("B", "A"), members.map { it.nick })
        assertEquals("plastic", members[0].key)
        assertTrue(members[1].offline)
    }
    @Test fun soundsCoverAllServerKindsAndVariantNaming() {
        Protocol.kinds.forEach { assertNotNull("kind $it", SoundNames.name(it)) }
        assertTrue(SoundNames.matches("plastic_alpha_R1_3.wav", "plastic_alpha_R1"))
        assertFalse(SoundNames.matches("plastic_left_release.wav", "plastic_left"))
        assertFalse(SoundNames.matches("plastic_alpha_R10.wav", "plastic_alpha_R1"))
        assertEquals("Device_Pen", SoundNames.category(33))
        assertEquals("Device_Keyboard", SoundNames.category(49))
    }
    @Test fun websocketNegotiatesProtocolAndCarriesTextAndBinary() {
        val server = MockWebServer()
        val messages = LinkedBlockingQueue<String>()
        val events = LinkedBlockingQueue<ByteArray>()
        server.enqueue(MockResponse().withWebSocketUpgrade(object : WebSocketListener() {
            override fun onOpen(webSocket: WebSocket, response: Response) {
                webSocket.send("""{"t":"joined","code":"ABC234"}""")
                webSocket.send(byteArrayOf(1, 40, 255.toByte()).toByteString())
            }
            override fun onMessage(webSocket: WebSocket, text: String) { messages.offer(text) }
        }))
        server.start()
        val transport = RoomSocket()
        try {
            transport.connect(server.url("/ws?nick=test"), object : RoomSocket.Listener {
                override fun opened() { transport.send(Protocol.chatFrame("hello")) }
                override fun text(value: String) { messages.offer(value) }
                override fun binary(value: ByteArray) { events.offer(value) }
                override fun closed(reason: String) { }
            })
            val received = listOfNotNull(messages.poll(5, TimeUnit.SECONDS), messages.poll(5, TimeUnit.SECONDS))
            assertTrue(received.any { JSONObject(it).optString("t") == "joined" })
            assertTrue(received.any { JSONObject(it).optString("text") == "hello" })
            assertEquals(listOf(SoundEvent(1, 40, 255)), Protocol.events(events.poll(5, TimeUnit.SECONDS)!!))
            assertEquals("cloudroom-v2, cloudroom-v1", server.takeRequest(5, TimeUnit.SECONDS)!!.getHeader("Sec-WebSocket-Protocol"))
        } finally { transport.shutdown(); server.shutdown() }
    }
}
