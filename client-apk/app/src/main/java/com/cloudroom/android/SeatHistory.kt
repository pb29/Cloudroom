package com.cloudroom.android

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject

data class SavedSeat(val code: String, val key: String, val ticket: String, val server: String, val owner: String, val expiresAt: Long)
object SeatHistory {
    private fun owner(state: RoomState) = if (state.identity == "account") state.username else "guest"
    private fun read(context: Context): List<SavedSeat> = runCatching {
        val array = JSONArray(SecureVault(context, "seats").read("rooms") ?: "[]")
        (0 until array.length()).mapNotNull { index -> array.optJSONObject(index)?.let {
            SavedSeat(it.getString("code"), it.getString("key"), it.optString("ticket"), it.getString("server"), it.getString("owner"), it.getLong("expires"))
        } }.filter { it.expiresAt > System.currentTimeMillis() && Protocol.validCode(it.code) }
    }.getOrDefault(emptyList())
    fun refresh(context: Context) {
        val state = RoomStore.state.value
        RoomStore.update { it.copy(recentSeats = read(context).filter { seat -> seat.server == state.server && seat.owner == owner(state) }.sortedByDescending { seat -> seat.expiresAt }) }
    }
    fun remember(context: Context, state: RoomState, key: String, ticket: String, left: Boolean) {
        if (state.code.isBlank() || key.isBlank()) return
        val seat = SavedSeat(state.code, key, ticket, state.server, owner(state), System.currentTimeMillis() + if (left) 300000 else 900000)
        val seats = read(context).filterNot { it.code == seat.code && it.server == seat.server && it.owner == seat.owner }.takeLast(29) + seat
        val json = JSONArray()
        seats.forEach { json.put(JSONObject().put("code", it.code).put("key", it.key).put("ticket", it.ticket).put("server", it.server).put("owner", it.owner).put("expires", it.expiresAt)) }
        runCatching { SecureVault(context, "seats").write("rooms", json.toString()) }
        refresh(context)
    }
    fun forget(context: Context, code: String) {
        val state = RoomStore.state.value
        val json = JSONArray()
        read(context).filterNot { it.code == code && it.owner == owner(state) && it.server == state.server }.forEach {
            json.put(JSONObject().put("code", it.code).put("key", it.key).put("ticket", it.ticket).put("server", it.server).put("owner", it.owner).put("expires", it.expiresAt))
        }
        runCatching { SecureVault(context, "seats").write("rooms", json.toString()) }; refresh(context)
    }
}
