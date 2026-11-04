package com.cloudroom.android

import android.content.Context
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import org.json.JSONObject

internal const val CLOUDROOM_SERVER_URL = "https://cr.nanliburusu.com/"

data class RoomState(
    // Production uses one fixed endpoint. Integration tests override this only in memory.
    val server: String = CLOUDROOM_SERVER_URL,
    val nick: String = "", val status: String = "함께할 구름을 찾아보세요",
    val connecting: Boolean = false, val connected: Boolean = false,
    val code: String = "", val me: Int = -1, val host: Int = -1,
    val public: Boolean = false, val chatEnabled: Boolean = false,
    val chatUnlockAt: Long = 0, val members: List<Member> = emptyList(),
    val chats: List<ChatLine> = emptyList(), val draft: String = "", val sending: Boolean = false,
    val error: String? = null, val volume: Float = .7f, val muted: Boolean = false,
    val mutedMembers: Set<String> = emptySet(), val activity: Map<Int, Long> = emptyMap(),
    val audioReady: Boolean = false, val audioNote: String? = null, val playedSounds: Long = 0,
    val theme: String = "cloudroom",
    val preferences: ClientPreferences = ClientPreferences(), val soundPacks: List<SoundPack> = emptyList(),
    val emoji: String = "1f4a7", val emojiChoices: List<String> = emptyList(), val memberVolumes: Map<String, Float> = emptyMap(),
    val identity: String = "guest", val username: String = "", val handle: String = "", val accountReady: Boolean = false,
    val authBusy: Boolean = false, val authError: String? = null, val authRetryAt: Long = 0,
    val profile: MemberProfile? = null, val profileLoading: Boolean = false, val profileTarget: Int? = null,
    val foreground: Boolean = true, val chatVisible: Boolean = false, val unread: Int = 0,
    val lastInteraction: Long = System.currentTimeMillis(), val idle: Boolean = false, val manualAway: Boolean = false,
    val recentSeats: List<SavedSeat> = emptyList(),
    val touchServiceEnabled: Boolean = false, val touchCaptureActive: Boolean = false, val detectedTouches: Long = 0,
) {
    val inRoom get() = code.isNotEmpty()
    val isHost get() = me >= 0 && host == me
}

object RoomStore {
    private val mutable = MutableStateFlow(RoomState())
    val state = mutable.asStateFlow()
    var service: RoomService? = null
        internal set
    private var initialized = false
    fun initialize(context: Context) {
        if (initialized) return
        initialized = true
        val prefs = context.getSharedPreferences("settings", Context.MODE_PRIVATE)
        val clientPrefs = runCatching { ClientPreferences.parse(JSONObject(prefs.getString("preferences", "{}") ?: "{}")) }.getOrDefault(ClientPreferences())
        val volumes = runCatching { JSONObject(prefs.getString("memberVolumes", "{}") ?: "{}").let { json -> json.keys().asSequence().take(500).associateWith { json.optDouble(it, 1.0).toFloat().coerceIn(0f, 1f) } } }.getOrDefault(emptyMap())
        val oldNick = prefs.getString("nick", "").orEmpty()
        update { it.copy(nick = prefs.getString("nick", "") ?: "", volume = prefs.getFloat("volume", .7f),
            theme = prefs.getString("theme", "cloudroom")?.takeIf { value -> value in setOf("cloudroom", "pastel", "darkcloud") } ?: "cloudroom",
            preferences = clientPrefs, soundPacks = SoundCatalog.discover(context), emoji = prefs.getString("emoji", "1f4a7").orEmpty(),
            identity = prefs.getString("identity", if (oldNick.isBlank()) "unknown" else "guest").orEmpty().let { mode -> if (mode == "account") "unknown" else mode },
            memberVolumes = volumes, emojiChoices = (context.assets.list("emoji_profile").orEmpty().toList() + context.assets.list("emoji_profile_custom").orEmpty().toList()).filter { file -> file.endsWith(".svg") }.map { file -> file.removeSuffix(".svg") }) }
        SeatHistory.refresh(context); AccountController.initialize(context)
    }
    fun update(block: (RoomState) -> RoomState) { mutable.update(block) }
    fun save(context: Context) {
        val s = state.value
        context.getSharedPreferences("settings", Context.MODE_PRIVATE).edit()
            .remove("server").putString("nick", s.nick).putFloat("volume", s.volume).putString("theme", s.theme).apply()
        context.getSharedPreferences("settings", Context.MODE_PRIVATE).edit().putString("identity", s.identity)
            .putString("preferences", s.preferences.json().toString()).putString("emoji", s.emoji)
            .putString("memberVolumes", JSONObject(s.memberVolumes.toMap()).toString()).apply()
    }
    fun leave() { service?.leave() }
    fun mute() { service?.setMuted(!state.value.muted) }
    fun volume(context: Context, value: Float) {
        update { it.copy(volume = value.coerceIn(0f, 1f)) }; save(context)
    }
    fun muteMember(cid: String) {
        update { it.copy(mutedMembers = if (cid in it.mutedMembers) it.mutedMembers - cid else it.mutedMembers + cid) }
    }
    fun preferences(context: Context, change: (ClientPreferences) -> ClientPreferences) {
        update { it.copy(preferences = change(it.preferences)) }; save(context); service?.publishIdentity(); service?.refreshIdle()
    }
    fun memberVolume(context: Context, member: Member, volume: Float) {
        update { it.copy(memberVolumes = (it.memberVolumes + (member.uid.ifBlank { member.cid } to volume.coerceIn(0f, 1f))).entries.toList().takeLast(500).associate { entry -> entry.toPair() }) }; save(context)
    }
    fun touch() { update { it.copy(lastInteraction = System.currentTimeMillis()) }; service?.refreshIdle() }
    fun reset(context: Context) {
        update { it.copy(volume = .7f, theme = "cloudroom", preferences = ClientPreferences(), memberVolumes = emptyMap(), mutedMembers = emptySet()) }
        save(context); service?.publishIdentity(); service?.refreshIdle()
    }
}
