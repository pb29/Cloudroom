package com.cloudroom.android

import android.content.Context
import org.json.JSONObject

data class ClientPreferences(
    val keyboardVolume: Float = 1f, val mouseVolume: Float = 1f, val penVolume: Float = 1f,
    val keyboardPack: String = "plastic", val mousePack: String = "plastic", val penPack: String = "paper",
    val listenSelf: Boolean = false, val othersUseMySounds: Boolean = false, val muteOnIdle: Boolean = false,
    val spatialAudio: Boolean = true, val channelBalanceEnabled: Boolean = true, val channelBalance: Int = 60,
    val muteNotificationsOnMute: Boolean = false, val chatScale: Int = 100,
    val systemTheme: Boolean = false, val lightTheme: String = "cloudroom", val darkTheme: String = "darkcloud",
    val chatNotify: Boolean = true, val chatSound: Boolean = true, val enterSound: Boolean = true,
    val keepScreenOn: Boolean = false, val sleepOnBackground: Boolean = false, val idleMinutes: Int = 30,
    val use24h: Boolean = true, val logEnabled: Boolean = false, val inputEnabled: Boolean = false,
    val rememberChat: Boolean = true,
) {
    fun json() = JSONObject().put("keyboardVolume", keyboardVolume).put("mouseVolume", mouseVolume).put("penVolume", penVolume)
        .put("keyboardPack", keyboardPack).put("mousePack", mousePack).put("penPack", penPack)
        .put("listenSelf", listenSelf).put("othersUseMySounds", othersUseMySounds).put("muteOnIdle", muteOnIdle)
        .put("muteNotificationsOnMute", muteNotificationsOnMute).put("chatScale", chatScale)
        .put("spatialAudio", spatialAudio).put("channelBalanceEnabled", channelBalanceEnabled).put("channelBalance", channelBalance)
        .put("systemTheme", systemTheme).put("lightTheme", lightTheme).put("darkTheme", darkTheme)
        .put("chatNotify", chatNotify).put("chatSound", chatSound).put("enterSound", enterSound).put("keepScreenOn", keepScreenOn)
        .put("sleepOnBackground", sleepOnBackground).put("idleMinutes", idleMinutes).put("use24h", use24h)
        .put("logEnabled", logEnabled).put("inputEnabled", inputEnabled).put("rememberChat", rememberChat)
    companion object {
        fun parse(json: JSONObject): ClientPreferences = ClientPreferences(
            keyboardVolume = json.optDouble("keyboardVolume", 1.0).toFloat().coerceIn(0f, 1f),
            mouseVolume = json.optDouble("mouseVolume", 1.0).toFloat().coerceIn(0f, 1f), penVolume = json.optDouble("penVolume", 1.0).toFloat().coerceIn(0f, 1f),
            keyboardPack = json.optString("keyboardPack", "plastic"), mousePack = json.optString("mousePack", "plastic"), penPack = json.optString("penPack", "paper"),
            listenSelf = json.optBoolean("listenSelf"), othersUseMySounds = json.optBoolean("othersUseMySounds"), muteOnIdle = json.optBoolean("muteOnIdle"),
            spatialAudio = json.optBoolean("spatialAudio", true), channelBalanceEnabled = json.optBoolean("channelBalanceEnabled", true), channelBalance = json.optInt("channelBalance", 60).coerceIn(55, 90),
            muteNotificationsOnMute = json.optBoolean("muteNotificationsOnMute"), chatScale = json.optInt("chatScale", 100).coerceIn(80, 150),
            systemTheme = json.optBoolean("systemTheme"), lightTheme = json.optString("lightTheme", "cloudroom").takeIf { it in listOf("cloudroom", "pastel") } ?: "cloudroom",
            darkTheme = "darkcloud", chatNotify = json.optBoolean("chatNotify", true), chatSound = json.optBoolean("chatSound", true), enterSound = json.optBoolean("enterSound", true),
            keepScreenOn = json.optBoolean("keepScreenOn"), sleepOnBackground = json.optBoolean("sleepOnBackground"), idleMinutes = json.optInt("idleMinutes", 30).takeIf { it in listOf(0, 5, 10, 30, 60) } ?: 30,
            use24h = json.optBoolean("use24h", true), logEnabled = json.optBoolean("logEnabled"), inputEnabled = json.optBoolean("inputEnabled"),
            rememberChat = json.optBoolean("rememberChat", true),
        )
    }
}

data class SoundPack(val category: String, val id: String, val name: String, val folder: String)
object SoundCatalog {
    fun discover(context: Context): List<SoundPack> = listOf("Device_Keyboard", "Device_Mouse", "Device_Pen").flatMap { category ->
        context.assets.list("sounds/$category").orEmpty().sorted().mapNotNull { folder -> runCatching {
            val manifest = context.assets.open("sounds/$category/$folder/pack.json").bufferedReader(Charsets.UTF_8).use { JSONObject(it.readText()) }
            val label = manifest.optJSONObject("name")?.optString("ko") ?: manifest.optString("name")
            SoundPack(category, folder.replace(Regex("^\\d+_"), "").lowercase(), label, folder)
        }.getOrNull() }
    }
    fun previewPath(context: Context, pack: SoundPack): String? {
        val path = "sounds/${pack.category}/${pack.folder}"
        return context.assets.list(path).orEmpty().sorted().firstOrNull { it.endsWith(".wav") && (it.contains("alpha_") || it.contains("left.") || it.contains("pen_tap")) }
            ?.let { "$path/$it" }
    }
}

data class MemberProfile(val slot: Int, val nick: String, val handle: String, val emoji: String, val created: Long?, val stayed: Long, val events: Long)
