package com.cloudroom.android

import okhttp3.HttpUrl
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import org.json.JSONObject

data class Member(
    val slot: Int, val nick: String, val cid: String, val offline: Boolean,
    val key: String = "plastic", val mouse: String = "plastic", val pen: String = "paper",
    val emoji: String = "", val order: Long = 0, val uid: String = "",
)
data class ChatLine(val id: Long, val nick: String, val text: String, val mine: Boolean, val time: Long, val emoji: String = "")
data class SoundEvent(val slot: Int, val kind: Int, val velocity: Int)

object Protocol {
    private const val alphabet = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789"
    val kinds = setOf(0,1,2,3,4,5,8,9,10,11,12,13,16,17,18,19,20,21,22,23,24,25,26,32,33,40,41,42,43,44,45,46,47,48,49)
    fun validCode(code: String) = code.length == 6 && code.all { it in alphabet }
    fun socketUrl(address: String, nick: String, allowHttp: Boolean): HttpUrl {
        val normalized = address.trim().let { if ("://" in it) it else "https://$it" }
        val url = requireNotNull(normalized.toHttpUrlOrNull()) { "서버 연결 정보를 확인하지 못했습니다." }
        require(url.username.isEmpty() && url.password.isEmpty()) { "서버 연결 정보가 올바르지 않습니다." }
        require(url.isHttps || allowHttp) { "배포 버전은 HTTPS 서버만 지원합니다." }
        return url.newBuilder().query(null).fragment(null)
            .encodedPath(url.encodedPath.trimEnd('/') + "/ws")
            .addQueryParameter("nick", nick).build()
    }
    fun expandCompact(bytes: ByteArray): ByteArray {
        if (bytes.isEmpty() || bytes.size % 2 != 0 || bytes.size > 2048) return byteArrayOf()
        return ByteArray(bytes.size / 2 * 3).also { expanded ->
            for (i in bytes.indices.step(2)) {
                val target = i / 2 * 3
                expanded[target] = bytes[i]; expanded[target + 1] = bytes[i + 1]; expanded[target + 2] = 255.toByte()
            }
        }
    }
    fun compactInput(bytes: ByteArray): ByteArray {
        require(bytes.size % 2 == 0) { "Incomplete input frame" }
        return ByteArray(bytes.size / 2) { bytes[it * 2] }
    }
    fun events(bytes: ByteArray): List<SoundEvent> {
        if (bytes.isEmpty() || bytes.size % 3 != 0 || bytes.size > 3072) return emptyList()
        return bytes.indices.step(3).mapNotNull { i ->
            val kind = bytes[i + 1].toInt() and 255
            if (kind !in kinds) null else SoundEvent(bytes[i].toInt() and 255, kind, bytes[i + 2].toInt() and 255)
        }
    }
    fun members(message: JSONObject): List<Member> {
        val list = message.optJSONArray("members") ?: return emptyList()
        return (0 until list.length()).mapNotNull { i ->
            val m = list.optJSONObject(i) ?: return@mapNotNull null
            val slot = m.optInt("slot", -1)
            if (slot !in 0..255) return@mapNotNull null
            Member(slot, m.optString("nick"), m.optString("cid"), m.optBoolean("offline"),
                m.stringOr("key", "plastic"), m.stringOr("mouse", "plastic"), m.stringOr("pen", "paper"),
                m.stringOr("emoji", ""), m.optLong("order"), m.stringOr("uid", ""))
        }.sortedWith(compareBy<Member> { it.offline }.thenBy { it.order })
    }
    fun chatFrame(text: String): String {
        val clean = text.trim()
        require(clean.isNotEmpty()) { "메시지를 입력해 주세요." }
        require(clean.none { it.isISOControl() && it != '\n' }) { "메시지에 보낼 수 없는 제어 문자가 있습니다." }
        require(clean.codePointCount(0, clean.length) <= 200) { "채팅은 200자까지 보낼 수 있습니다." }
        // Match the server's normalization so its echo can acknowledge the pending draft.
        val frame = JSONObject().put("t", "chat").put("text", clean.replace(Regex("\n{3,}"), "\n\n")).toString()
        require(frame.toByteArray(Charsets.UTF_8).size <= 1024) { "메시지가 너무 큽니다." }
        return frame
    }
    fun error(code: String): String = when (code) {
        "not_found" -> "방을 찾을 수 없습니다. 코드를 확인하거나 다시 참가해 주세요."
        "room_full", "full" -> "방이 가득 찼습니다."
        "no_public_rooms" -> "지금 참가할 수 있는 공개 방이 없습니다."
        "too_many_rooms" -> "현재 새 방을 만들 수 없습니다. 잠시 후 다시 시도해 주세요."
        "already_in_room" -> "이미 방에 참가 중입니다."
        "invalid_code" -> "방 코드를 확인해 주세요."
        else -> "요청을 처리하지 못했습니다 ($code)."
    }
    private fun JSONObject.stringOr(key: String, fallback: String): String =
        if (isNull(key)) fallback else optString(key).ifBlank { fallback }
}
