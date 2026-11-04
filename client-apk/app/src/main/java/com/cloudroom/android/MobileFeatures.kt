package com.cloudroom.android

import android.content.*
import android.media.*
import androidx.core.content.FileProvider
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.text.SimpleDateFormat
import java.util.*

data class AudioPlacement(val gain: Float, val pan: Float)
object AudioMix {
    fun placement(slot: Int, settings: ClientPreferences): AudioPlacement {
        val x = (slot % 4) / 1.5f - 1f
        val depth = (slot / 4 % 4) / 3f
        val strength = if (settings.channelBalanceEnabled) (1f - (100f - settings.channelBalance) / settings.channelBalance) else 0f
        return AudioPlacement(if (settings.spatialAudio) 1f - depth * .22f else 1f, (if (x < 0) -1f else 1f) * strength * (if (kotlin.math.abs(x) > .5f) 1f else .5f))
    }
}

/** Preview only runs while the user is interacting with the foreground UI. */
object AudioPreview {
    private var player: MediaPlayer? = null
    fun play(context: Context, path: String) {
        stop()
        runCatching {
            val current = MediaPlayer()
            player = current
            current.setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build())
            context.assets.openFd(path).use { current.setDataSource(it.fileDescriptor, it.startOffset, it.length) }
            val state = RoomStore.state.value
            val device = when { path.contains("Device_Keyboard") -> state.preferences.keyboardVolume; path.contains("Device_Mouse") -> state.preferences.mouseVolume; path.contains("Device_Pen") -> state.preferences.penVolume; else -> 1f }
            val volume = state.volume * device
            current.setVolume(volume, volume)
            current.setOnPreparedListener { if (player === it) it.start() }
            current.setOnCompletionListener { if (player === it) stop() }
            current.setOnErrorListener { mp, _, _ -> if (player === mp) stop(); true }
            current.prepareAsync()
        }.onFailure { stop(); RoomStore.update { it.copy(error = "미리 듣기를 재생하지 못했습니다.") } }
    }
    fun stop() { player?.release(); player = null }
}

object DiagnosticLog {
    private val lines = ArrayDeque<String>()
    @Synchronized fun record(event: String) {
        if (!RoomStore.state.value.preferences.logEnabled) return
        // Only fixed event labels, never account IDs, tokens, passwords or message/input text.
        if (!event.matches(Regex("[a-z_0-9 :.-]{1,80}"))) return
        lines.addLast("${SimpleDateFormat("yyyy-MM-dd HH:mm:ss", Locale.ROOT).format(Date())} $event")
        while (lines.size > 400) lines.removeFirst()
    }
    @Synchronized fun clear() { lines.clear() }
    @Synchronized fun export(context: Context) {
        val directory = File(context.cacheDir, "diagnostics").apply { mkdirs() }
        val file = File(directory, "cloudroom-android.log")
        file.writeText("Cloudroom Android ${BuildConfig.VERSION_NAME}\n" + lines.joinToString("\n"), Charsets.UTF_8)
        val uri = FileProvider.getUriForFile(context, "${context.packageName}.files", file)
        context.startActivity(Intent.createChooser(Intent(Intent.ACTION_SEND).setType("text/plain")
            .putExtra(Intent.EXTRA_STREAM, uri).addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION), "로그 내보내기"))
    }
}

/** Private encrypted history; missing messages are never fabricated after a reconnect. */
object ChatHistory {
    private fun key(state: RoomState): String = java.security.MessageDigest.getInstance("SHA-256")
        .digest("${state.server}:${state.username.ifBlank { "guest" }}:${state.code}".toByteArray(Charsets.UTF_8)).joinToString("") { "%02x".format(it) }
    fun load(context: Context, state: RoomState): List<ChatLine> {
        if (!state.preferences.rememberChat || state.code.isBlank()) return emptyList()
        return runCatching {
            val json = JSONObject(SecureVault(context, "chat_history").read(key(state)) ?: return emptyList())
            if (System.currentTimeMillis() - json.getLong("saved") > 18 * 60 * 60 * 1000) return emptyList()
            val array = json.getJSONArray("lines")
            (0 until array.length()).toList().takeLast(1000).map { index -> array.getJSONObject(index).let { item ->
                ChatLine(-(index + 1L), item.optString("nick"), item.optString("text"), item.optBoolean("mine"), item.optLong("time"), item.optString("emoji"))
            } }
        }.getOrDefault(emptyList())
    }
    fun save(context: Context, state: RoomState) {
        if (!state.preferences.rememberChat || state.code.isBlank()) return
        runCatching {
            val items = JSONArray()
            state.chats.takeLast(1000).forEach { items.put(JSONObject().put("nick", it.nick).put("text", it.text).put("mine", it.mine).put("time", it.time).put("emoji", it.emoji)) }
            val vault = SecureVault(context, "chat_history")
            vault.write(key(state), JSONObject().put("saved", System.currentTimeMillis()).put("lines", items).toString())
            // Bound the on-device cache to 30 rooms, including entries from older identities.
            if (vault.names().size > 30) {
                val saved = vault.names().map { name -> name to runCatching { JSONObject(vault.read(name) ?: "{}").optLong("saved") }.getOrDefault(0) }
                saved.sortedByDescending { it.second }.drop(30).forEach { vault.remove(it.first) }
            }
        }
    }
    fun clear(context: Context) { SecureVault(context, "chat_history").clear(); RoomStore.update { it.copy(chats = emptyList(), unread = 0) } }
}
