package com.cloudroom.android

import android.app.*
import android.content.*
import android.content.pm.ServiceInfo
import android.media.*
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.os.*
import org.json.JSONObject
import kotlin.math.min

class RoomService : Service() {
    private val handler = Handler(Looper.getMainLooper())
    private val transport = RoomSocket()
    private lateinit var sounds: SoundBank
    private lateinit var audio: AudioManager
    private lateinit var focus: AudioFocusRequest
    private lateinit var media: MediaSession
    private var hasFocus = false
    private var stopped = false
    private var generation = 0
    private var attempt = 0
    private var mode = "join"
    private var requestedCode = ""
    private var createPublic = false
    private var resumeKey = ""
    private var ticket = ""
    private var gid = ""
    private var chatSequence = 0L
    private var pendingText = ""
    private var pendingDraft = ""
    private var sendSequence = 0L
    private var identityFrame = ""
    private var publishedNick = ""
    private var inputTokens = 10.0
    private var inputAt = System.nanoTime()
    private val idleTick = object : Runnable {
        override fun run() { if (!stopped) { refreshIdle(); handler.postDelayed(this, 10000) } }
    }
    private val noisy = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) { setMuted(true) }
    }
    override fun onBind(intent: Intent?) = null
    override fun onCreate() {
        super.onCreate()
        RoomStore.initialize(this)
        RoomStore.service = this
        getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel(CHANNEL, "구름에서 듣기", NotificationManager.IMPORTANCE_LOW))
        getSystemService(NotificationManager::class.java).createNotificationChannel(
            NotificationChannel("room_messages", "채팅 메시지", NotificationManager.IMPORTANCE_DEFAULT).apply { setSound(null, null) })
        audio = getSystemService(AudioManager::class.java)
        focus = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA)
                .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC).build())
            .setOnAudioFocusChangeListener({ change ->
                hasFocus = change == AudioManager.AUDIOFOCUS_GAIN
                if (!hasFocus) sounds.silence()
                if (change == AudioManager.AUDIOFOCUS_LOSS) setMuted(true, acquireFocus = false)
                RoomStore.update { it.copy(audioNote = if (hasFocus) null else "다른 앱이 오디오를 사용 중입니다.") }
            }, handler).build()
        media = MediaSession(this, "Cloudroom").apply {
            setCallback(object : MediaSession.Callback() {
                override fun onPlay() { setMuted(false) }
                override fun onPause() { setMuted(true) }
                override fun onStop() { leave() }
            }, handler)
            isActive = true
        }
        sounds = SoundBank(this) { ready ->
            RoomStore.update { it.copy(audioReady = ready, audioNote = if (ready) it.audioNote else "일부 소리 파일을 불러오지 못했습니다.") }
        }
        if (Build.VERSION.SDK_INT >= 33) registerReceiver(noisy, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY), RECEIVER_NOT_EXPORTED)
        else registerReceiver(noisy, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY))
        handler.post(idleTick)
    }
    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            LEAVE -> leave()
            MUTE -> setMuted(!RoomStore.state.value.muted)
            CONNECT -> {
                if (Build.VERSION.SDK_INT >= 29) startForeground(NOTIFICATION, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
                else startForeground(NOTIFICATION, notification())
                if (RoomStore.state.value.connected || RoomStore.state.value.connecting) return START_NOT_STICKY
                mode = intent.getStringExtra("mode") ?: "join"
                requestedCode = intent.getStringExtra("code").orEmpty()
                createPublic = intent.getBooleanExtra("public", false)
                stopped = false
                resumeKey = ""; ticket = ""; attempt = 0
                if (mode == "resume") {
                    SeatHistory.refresh(this)
                    val saved = RoomStore.state.value.recentSeats.find { it.code == requestedCode }
                    if (saved == null) { fail("이전에 참가한 구름의 복귀 시간이 지났습니다."); return START_NOT_STICKY }
                    resumeKey = saved.key; ticket = saved.ticket
                }
                // Guest identity is scoped to this server. No room credentials are written to disk.
                gid = getSharedPreferences("guest", MODE_PRIVATE).getString(RoomStore.state.value.server, "").orEmpty()
                RoomStore.update { it.copy(code = "", members = emptyList(), chats = emptyList(), me = -1, host = -1,
                    mutedMembers = emptySet(), activity = emptyMap(), draft = "", sending = false, error = null, muted = false, profile = null, unread = 0) }
                setMuted(false)
                connect()
            }
            else -> stopSelf()
        }
        return START_NOT_STICKY
    }
    private fun connect() {
        if (stopped) return
        val current = ++generation
        transport.cancel()
        val state = RoomStore.state.value
        val url = try { Protocol.socketUrl(state.server, state.nick, BuildConfig.DEBUG) }
            catch (e: IllegalArgumentException) { fail(e.message ?: "서버에 연결하지 못했습니다."); return }
        RoomStore.update { it.copy(connecting = true, connected = false,
            status = if (attempt == 0) "구름에 연결하는 중…" else "다시 연결하는 중… ($attempt)") }
        notifyState()
        transport.connect(url, object : RoomSocket.Listener {
            fun dispatch(block: () -> Unit) { handler.post { if (!stopped && generation == current) block() } }
            override fun opened() = dispatch {
                identityFrame = ""; publishedNick = ""
                DiagnosticLog.record("ws_opened")
                val s = RoomStore.state.value
                val message = if ((s.inRoom || mode == "resume") && resumeKey.isNotBlank()) {
                    JSONObject().put("t", "resume").put("code", s.code.ifBlank { requestedCode }).put("key", resumeKey).put("ticket", ticket)
                } else JSONObject().put("t", mode).put("code", requestedCode).put("public", createPublic).put("chat", true)
                if (gid.isNotBlank()) message.put("gid", gid)
                transport.send(identityMessage(s))
                transport.send(message.toString())
            }
            override fun text(value: String) = dispatch {
                if (value.toByteArray(Charsets.UTF_8).size <= 65536) {
                    runCatching { receive(JSONObject(value)) }.onFailure { fail("서버 응답을 읽지 못했습니다. 다시 참가해 주세요.") }
                }
            }
            override fun binary(value: ByteArray) = dispatch { play(value) }
            override fun closed(reason: String) = dispatch { reconnect(reason) }
            override fun unauthorized() = dispatch { AccountController.expire(); fail("로그인이 만료되었습니다. 다시 로그인해주세요.") }
        }, AccountController.token(state.server))
        handler.postDelayed({
            if (!stopped && generation == current && !RoomStore.state.value.connected) reconnect("연결 응답이 늦어지고 있습니다.")
        }, 20000)
    }
    private fun reconnect(reason: String) {
        SeatHistory.remember(this, RoomStore.state.value, resumeKey, ticket, false)
        DiagnosticLog.record("ws_reconnect")
        generation++
        transport.cancel()
        attempt++
        if (attempt > 7) { fail("연결을 복구하지 못했습니다. 다시 참가해 주세요."); return }
        RoomStore.update { it.copy(connected = false, connecting = true, sending = false,
            status = "연결이 끊어져 다시 연결합니다", error = reason) }
        notifyState()
        handler.postDelayed({ connect() }, min(30000L, 1000L shl (attempt - 1)) + (0..400).random())
    }
    private fun receive(message: JSONObject) {
        when (message.optString("t")) {
            "joined", "members" -> {
                val joined = message.optString("t") == "joined"
                val oldMembers = RoomStore.state.value.members
                if (joined) attempt = 0
                RoomStore.update { s -> s.copy(
                    code = if (joined) message.optString("code") else s.code,
                    me = if (joined) message.optInt("me", -1) else s.me,
                    members = Protocol.members(message), host = message.optInt("host", -1),
                    public = message.optBoolean("public"), chatEnabled = message.optBoolean("chat"),
                    chatUnlockAt = if (message.has("chat_lock")) System.currentTimeMillis() + message.optLong("chat_lock") else 0,
                    connected = true, connecting = false, status = "같은 구름에서 함께 듣고 있어요", error = null,
                ) }
                if (joined) {
                    DiagnosticLog.record("room_joined")
                    RoomStore.update { it.copy(chats = ChatHistory.load(this, it)) }
                    publishIdentity()
                } else if (RoomStore.state.value.preferences.enterSound && notificationsAudible(RoomStore.state.value) &&
                    RoomStore.state.value.members.any { member -> !member.offline && member.cid !in oldMembers.map { it.cid } }) sounds.notification("cloud_enter", RoomStore.state.value.volume)
                notifyState()
            }
            "gid" -> {
                gid = message.optString("gid")
                getSharedPreferences("guest", MODE_PRIVATE).edit().putString(RoomStore.state.value.server, gid).apply()
            }
            "resume" -> { resumeKey = message.optString("key"); SeatHistory.remember(this, RoomStore.state.value, resumeKey, ticket, false) }
            "ticket" -> { ticket = message.optString("ticket"); SeatHistory.remember(this, RoomStore.state.value, resumeKey, ticket, false) }
            "chat" -> {
                val s = RoomStore.state.value
                val mine = message.optInt("slot", -2) == s.me
                val text = message.optString("text")
                val confirmed = mine && text == pendingText
                RoomStore.update { it.copy(chats = (it.chats + ChatLine(++chatSequence,
                    message.optString("nick"), text, mine, message.optLong("time", System.currentTimeMillis()),
                    if (message.isNull("emoji")) "" else message.optString("emoji"))).takeLast(1000),
                    draft = if (confirmed && it.draft == pendingDraft) "" else it.draft,
                    sending = if (confirmed) false else it.sending,
                    unread = if (!mine && (!it.foreground || !it.chatVisible)) it.unread + 1 else it.unread) }
                if (confirmed) pendingText = ""
                val current = RoomStore.state.value
                ChatHistory.save(this, current)
                if (!mine) {
                    if (current.preferences.chatSound && notificationsAudible(current)) sounds.notification("cloud_chat", current.volume)
                    if (!current.foreground && current.preferences.chatNotify) messageNotification(message.optString("nick"), text)
                }
            }
            "profile" -> if (RoomStore.state.value.profileTarget == message.optInt("slot")) RoomStore.update { it.copy(profileLoading = false, profile = MemberProfile(message.optInt("slot"), message.optString("nick"),
                if (message.isNull("handle")) "" else message.optString("handle"), if (message.isNull("emoji")) "1f4a7" else message.optString("emoji"),
                if (message.isNull("created")) null else message.optLong("created"), message.optLong("stayed"), message.optLong("events"))) }
            "chat_blocked" -> {
                RoomStore.update { it.copy(sending = false, error = "메시지를 너무 빠르게 보냈습니다. ${((message.optLong("ms") + 999) / 1000).coerceAtLeast(1)}초 뒤에 다시 보내 주세요.") }
            }
            "error" -> { if (message.optString("error") == "not_found") SeatHistory.forget(this, RoomStore.state.value.code.ifBlank { requestedCode }); fail(Protocol.error(message.optString("error"))) }
            "left" -> leave()
        }
    }
    private fun play(bytes: ByteArray) {
        val s = RoomStore.state.value
        if (!s.connected) return
        val events = Protocol.events(bytes)
        val flashes = s.activity.toMutableMap()
        for (event in events) {
            val member = s.members.find { it.slot == event.slot && !it.offline } ?: continue
            flashes[event.slot] = System.currentTimeMillis()
            if (event.slot != s.me && !s.muted && member.cid !in s.mutedMembers && hasFocus && !(s.preferences.muteOnIdle && s.idle)) {
                val prefs = s.preferences
                val deviceVolume = when (SoundNames.category(event.kind)) { "Device_Mouse" -> prefs.mouseVolume; "Device_Pen" -> prefs.penVolume; else -> prefs.keyboardVolume }
                val choice = if (prefs.othersUseMySounds) member.copy(key = prefs.keyboardPack, mouse = prefs.mousePack, pen = prefs.penPack) else member
                val placement = AudioMix.placement(event.slot, prefs)
                val personal = s.memberVolumes[member.uid.ifBlank { member.cid }] ?: 1f
                if (sounds.play(event, choice, s.volume * deviceVolume * personal * placement.gain, placement.pan, prefs.spatialAudio, (event.slot / 4 % 4) / 3f)) RoomStore.update { it.copy(playedSounds = it.playedSounds + 1) }
            }
        }
        if (events.isNotEmpty()) RoomStore.update { it.copy(activity = flashes) }
    }
    fun sendChat() {
        val s = RoomStore.state.value
        if (!s.connected || !s.chatEnabled || s.sending) return
        val frame = try { Protocol.chatFrame(s.draft) } catch (e: IllegalArgumentException) {
            RoomStore.update { it.copy(error = e.message) }; return
        }
        if (!transport.send(frame)) { RoomStore.update { it.copy(error = "연결을 확인한 뒤 다시 보내 주세요.") }; return }
        pendingDraft = s.draft
        pendingText = JSONObject(frame).getString("text")
        val pending = ++sendSequence
        RoomStore.update { it.copy(sending = true, error = null) }
        handler.postDelayed({
            if (sendSequence == pending && RoomStore.state.value.sending) {
                RoomStore.update { it.copy(sending = false, error = "전송 확인이 도착하지 않았습니다. 채팅을 확인한 뒤 다시 보내 주세요.") }
            }
        }, 8000)
    }
    fun setChat(enabled: Boolean) {
        val s = RoomStore.state.value
        if (s.connected && s.isHost) transport.send(JSONObject().put("t", if (enabled) "chat_enable" else "chat_disable").toString())
    }
    fun setPublic(enabled: Boolean) {
        val s = RoomStore.state.value
        if (s.connected && s.isHost) transport.send(JSONObject().put("t", "visibility").put("public", enabled).toString())
    }
    private fun identityMessage(s: RoomState) = JSONObject().put("t", "sounds")
        .put("key", s.preferences.keyboardPack).put("mouse", s.preferences.mousePack).put("pen", s.preferences.penPack)
        .put("emoji", if (s.idle) "1f634" else s.emoji).toString()
    fun publishIdentity() {
        val s = RoomStore.state.value
        if (!s.connected) return
        val frame = identityMessage(s)
        if (frame != identityFrame) { transport.send(frame); identityFrame = frame }
        if (s.nick != publishedNick) { transport.send(JSONObject().put("t", "nick").put("nick", s.nick).toString()); publishedNick = s.nick }
    }
    fun refreshIdle() {
        val s = RoomStore.state.value
        val p = s.preferences
        val away = s.manualAway || (!s.foreground && p.sleepOnBackground) || (p.idleMinutes > 0 && System.currentTimeMillis() - s.lastInteraction >= p.idleMinutes * 60000L)
        if (away != s.idle) {
            RoomStore.update { it.copy(idle = away) }
            if (away && p.muteOnIdle) sounds.silence()
            publishIdentity()
        }
    }
    fun requestProfile(slot: Int) {
        if (!RoomStore.state.value.connected) return
        RoomStore.update { it.copy(profileLoading = true, profileTarget = slot) }
        transport.send(JSONObject().put("t", "profile").put("slot", slot).toString())
        handler.postDelayed({
            if (RoomStore.state.value.profileTarget == slot && RoomStore.state.value.profileLoading) {
                RoomStore.update { it.copy(profileLoading = false, error = "프로필 응답이 늦어지고 있습니다.") }
            }
        }, 8000)
    }
    fun sendInput(kind: Int): Boolean {
        val s = RoomStore.state.value
        if (!s.connected || !s.preferences.inputEnabled || kind !in Protocol.kinds) return false
        val now = System.nanoTime()
        inputTokens = minOf(10.0, inputTokens + (now - inputAt) / 1e9 * 10.0); inputAt = now
        if (inputTokens < 1) return false
        inputTokens--
        if (!transport.send(byteArrayOf(kind.toByte(), 255.toByte()))) return false
        RoomStore.touch()
        RoomStore.update { it.copy(activity = it.activity + (it.me to System.currentTimeMillis())) }
        if (s.preferences.listenSelf && hasFocus && !s.muted && !(s.preferences.muteOnIdle && s.idle)) {
            val me = s.members.find { it.slot == s.me }?.copy(key = s.preferences.keyboardPack, mouse = s.preferences.mousePack, pen = s.preferences.penPack) ?: return true
            val volume = when (SoundNames.category(kind)) { "Device_Mouse" -> s.preferences.mouseVolume; "Device_Pen" -> s.preferences.penVolume; else -> s.preferences.keyboardVolume }
            sounds.play(SoundEvent(s.me, kind, 255), me, s.volume * volume)
        }
        return true
    }
    private fun messageNotification(nick: String, text: String) {
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        try {
            getSystemService(NotificationManager::class.java).notify(11, Notification.Builder(this, "room_messages").setSmallIcon(R.drawable.ic_cloud)
                .setContentTitle(nick).setContentText(text).setContentIntent(open).setAutoCancel(true).setNumber(RoomStore.state.value.unread)
                .setVisibility(Notification.VISIBILITY_PRIVATE).build())
        } catch (_: SecurityException) { /* Notification permission is optional. */ }
    }
    fun markChatRead() { getSystemService(NotificationManager::class.java).cancel(11) }
    private fun notificationsAudible(s: RoomState) = hasFocus &&
        !(s.preferences.muteOnIdle && s.idle) && !(s.muted && s.preferences.muteNotificationsOnMute)
    fun setMuted(muted: Boolean, acquireFocus: Boolean = true) {
        if (muted) sounds.silence()
        if (!hasFocus && acquireFocus) hasFocus = audio.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
        RoomStore.update { it.copy(muted = muted, audioNote = if (!muted && !hasFocus) "오디오를 사용할 수 없습니다. 다시 듣기를 눌러 주세요." else null) }
        media.setPlaybackState(PlaybackState.Builder().setActions(PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_STOP)
            .setState(if (muted) PlaybackState.STATE_PAUSED else PlaybackState.STATE_PLAYING, PlaybackState.PLAYBACK_POSITION_UNKNOWN, 1f).build())
        notifyState()
    }
    private fun notifyState() {
        if (!stopped) getSystemService(NotificationManager::class.java).notify(NOTIFICATION, notification())
    }
    private fun notification(): Notification {
        val s = RoomStore.state.value
        val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        fun action(name: String, id: Int) = PendingIntent.getService(this, id, Intent(this, RoomService::class.java).setAction(name), PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE)
        return Notification.Builder(this, CHANNEL).setSmallIcon(R.drawable.ic_cloud)
            .setContentTitle(if (s.inRoom) "Cloudroom · ${s.code}" else "Cloudroom")
            .setContentText(if (s.muted) "소리 듣기 일시정지" else s.status).setContentIntent(open)
            .setOngoing(true).setOnlyAlertOnce(true).setShowWhen(false)
            .addAction(Notification.Action.Builder(null, if (s.muted) "다시 듣기" else "일시정지", action(MUTE, 1)).build())
            .addAction(Notification.Action.Builder(null, "나가기", action(LEAVE, 2)).build())
            .setStyle(Notification.MediaStyle().setMediaSession(media.sessionToken).setShowActionsInCompactView(0, 1)).build()
    }
    private fun fail(message: String) { leave(message) }
    fun leave(error: String? = null) {
        if (stopped) return
        stopped = true; generation++
        if (error == null) SeatHistory.remember(this, RoomStore.state.value, resumeKey, ticket, true)
        ChatHistory.save(this, RoomStore.state.value)
        DiagnosticLog.record("room_left")
        handler.removeCallbacksAndMessages(null)
        transport.send(JSONObject().put("t", "leave").toString())
        transport.disconnect()
        RoomStore.update { it.copy(connected = false, connecting = false, code = "", me = -1, host = -1,
            members = emptyList(), sending = false, profile = null, unread = 0, status = "함께할 구름을 찾아보세요", error = error) }
        getSystemService(NotificationManager::class.java).cancel(11)
        stopForeground(STOP_FOREGROUND_REMOVE)
        stopSelf()
    }
    override fun onDestroy() {
        stopped = true; generation++
        handler.removeCallbacksAndMessages(null)
        transport.shutdown()
        sounds.close(); audio.abandonAudioFocusRequest(focus); media.release()
        unregisterReceiver(noisy)
        if (RoomStore.service === this) {
            RoomStore.service = null
            RoomStore.update { it.copy(connected = false, connecting = false, code = "", members = emptyList(), sending = false, audioReady = false) }
        }
        super.onDestroy()
    }
    companion object {
        private const val CHANNEL = "room_audio"
        private const val NOTIFICATION = 10
        const val CONNECT = "com.cloudroom.CONNECT"
        const val LEAVE = "com.cloudroom.LEAVE"
        const val MUTE = "com.cloudroom.MUTE"
    }
}
