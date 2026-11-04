package com.cloudroom.android

import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import androidx.compose.foundation.*
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.grid.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.testTag
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.*
import androidx.compose.ui.window.Dialog
import kotlinx.coroutines.delay
import java.text.SimpleDateFormat
import java.util.*

@Composable
internal fun ExpandedSettingsScreen(state: RoomState, editName: () -> Unit, signIn: () -> Unit) {
    val p = LocalCloudPalette.current
    val context = LocalContext.current
    var tab by rememberSaveable { mutableIntStateOf(0) }
    var pending by remember { mutableStateOf<String?>(null) }
    var handle by remember { mutableStateOf(false) }
    var emoji by remember { mutableStateOf(false) }
    fun afterLeaving(action: String) {
        if (state.inRoom || state.connecting) pending = action
        else when (action) { "name" -> editName(); "handle" -> handle = true; "login" -> signIn() }
    }
    BoxWithConstraints(Modifier.fillMaxSize().testTag("settings")) {
        SettingsCloud(Modifier.clickable(interactionSource = remember { MutableInteractionSource() }, indication = null) {})
        val wide = maxWidth >= 600.dp
        Column(Modifier.fillMaxSize().padding(start = 28.dp, end = 28.dp, top = if (wide) 50.dp else 90.dp, bottom = 26.dp)) {
            Row(Modifier.fillMaxWidth().horizontalScroll(rememberScrollState()), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                listOf("소리", "디스플레이", "알림", "시스템", "계정").forEachIndexed { index, title ->
                    Box(Modifier.heightIn(min = 44.dp).clip(RoundedCornerShape(9.dp)).background(if (tab == index) p.accent else androidx.compose.ui.graphics.Color.Transparent)
                        .clickable { tab = index }.padding(horizontal = 14.dp, vertical = 10.dp), contentAlignment = Alignment.Center) {
                        Text(title, fontSize = 16.sp, color = if (tab == index) p.onAccent else p.subtle)
                    }
                }
            }
            Spacer(Modifier.height(22.dp))
            key(tab) {
                Column(Modifier.weight(1f).fillMaxWidth().verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                    when (tab) {
                        0 -> SoundSettings(state)
                        1 -> DisplaySettings(state)
                        2 -> {
                            SettingHeading("알림")
                            Text("메시지 수신 시", fontWeight = FontWeight.Bold)
                            PortSwitch("메시지 알림", state.preferences.chatNotify, true) { RoomStore.preferences(context) { old -> old.copy(chatNotify = it) } }
                            PortButton("휴대폰 알림 설정", {
                                (context as? MainActivity)?.requestNotifications()
                                openSystem(context, Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, context.packageName))
                            })
                            SettingHeading("알림음")
                            PortSwitch("메시지", state.preferences.chatSound, true) { RoomStore.preferences(context) { old -> old.copy(chatSound = it) } }
                            PortButton("메시지 알림음 미리 듣기", { AudioPreview.play(context, "sounds/Notifications/01_cloud_chat.wav") })
                            PortSwitch("구름 입장", state.preferences.enterSound, true) { RoomStore.preferences(context) { old -> old.copy(enterSound = it) } }
                            PortButton("입장 알림음 미리 듣기", { AudioPreview.play(context, "sounds/Notifications/02_cloud_enter.wav") })
                        }
                        3 -> {
                            SettingHeading("시스템")
                            PortSwitch("화면 켜짐 유지", state.preferences.keepScreenOn, true) { RoomStore.preferences(context) { old -> old.copy(keepScreenOn = it) } }
                            PortSwitch("백그라운드에서 자리비움", state.preferences.sleepOnBackground, true) { RoomStore.preferences(context) { old -> old.copy(sleepOnBackground = it) } }
                            SettingChoice("자리비움 타이머", state.preferences.idleMinutes, listOf(0, 5, 10, 30, 60), { if (it == 0) "사용 안 함" else "${it}분" }) {
                                RoomStore.preferences(context) { old -> old.copy(idleMinutes = it) }
                            }
                            Text("이 앱의 조작과 공유 중인 터치 시간을 기준으로 합니다.", fontSize = 12.sp, color = p.subtle)
                            SettingHeading("입력")
                            TouchInputSettings(state)
                            SettingHeading("시간")
                            PortSwitch("24시간제", state.preferences.use24h, true) { RoomStore.preferences(context) { old -> old.copy(use24h = it) } }
                            SettingHeading("고급")
                            PortSwitch("채팅 기록 보관", state.preferences.rememberChat, true) { RoomStore.preferences(context) { old -> old.copy(rememberChat = it) }; if (!it) ChatHistory.clear(context) }
                            PortButton("채팅 기록 삭제", { pending = "history" })
                            PortSwitch("로그 기록", state.preferences.logEnabled, true) { RoomStore.preferences(context) { old -> old.copy(logEnabled = it) }; if (it) DiagnosticLog.record("logging_enabled") }
                            if (state.preferences.logEnabled) PortButton("로그 내보내기", { DiagnosticLog.export(context) })
                            PortButton("배터리 사용 설정", { openSystem(context, Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.parse("package:${context.packageName}"))) })
                            PortButton("설정 초기화", { pending = "reset" })
                        }
                        else -> {
                            SettingHeading("계정")
                            Row(verticalAlignment = Alignment.CenterVertically) {
                                Box(Modifier.size(68.dp).background(p.pale, CircleShape).clickable { emoji = true }.semantics { contentDescription = "아이콘 변경" }, contentAlignment = Alignment.Center) {
                                    OriginalEmoji(state.emoji, Modifier.size(44.dp))
                                }
                                Column(Modifier.padding(start = 14.dp).weight(1f)) {
                                    Text(state.nick.ifBlank { "게스트" }, fontSize = 22.sp, fontWeight = FontWeight.Bold)
                                    if (state.handle.isNotBlank()) Text("@${state.handle}", fontSize = 14.sp, color = p.subtle)
                                }
                            }
                            if (state.identity == "account") Text("로그인 ID: ${state.username}", fontSize = 13.sp, color = p.subtle)
                            PortButton("별명 변경", { afterLeaving("name") })
                            if (state.identity == "account") {
                                PortButton("사용자명 변경", { afterLeaving("handle") })
                                PortButton("로그아웃", { pending = "logout" }, enabled = !state.authBusy)
                            } else {
                                PortButton("로그인 / 회원가입", { afterLeaving("login") })
                            }
                            state.authError?.let { Text(it, fontSize = 12.sp, color = androidx.compose.ui.graphics.Color(0xFFDF7373)) }
                        }
                    }
                }
            }
            Text("${BuildConfig.VERSION_NAME} · ${BuildConfig.DESKTOP_BASE}", color = p.subtle, fontSize = 12.sp, modifier = Modifier.padding(top = 16.dp))
        }
    }
    if (emoji) EmojiPicker(state) { emoji = false }
    if (handle) EditHandleDialog(state) { handle = false }
    pending?.let { action ->
        val text = when (action) {
            "logout" -> "정말 로그아웃 할까요?"
            "reset" -> "설정에서 변경한 모든 값을\n초기화 할까요?"
            "history" -> "이 기기에 보관한 채팅 기록을 삭제할까요?"
            else -> "계정 정보를 변경하려면 구름에서 떠나야 해요."
        }
        PortDialog(text, when (action) { "logout" -> "로그아웃"; "reset" -> "초기화"; "history" -> "삭제"; else -> "나가기" }, {
            pending = null
            when (action) {
                "logout" -> AccountController.logout()
                "reset" -> RoomStore.reset(context)
                "history" -> ChatHistory.clear(context)
                else -> { RoomStore.leave(); when (action) { "name" -> editName(); "handle" -> handle = true; "login" -> signIn() } }
            }
        }, "취소", { pending = null })
    }
}

@Composable
private fun SoundSettings(state: RoomState) {
    val context = LocalContext.current
    val p = LocalCloudPalette.current
    SettingHeading("스피커")
    VolumeSetting("스피커 음량", state.volume) { RoomStore.volume(context, it) }
    PortButton("휴대폰 출력 설정", { openSystem(context, Intent(Settings.ACTION_SOUND_SETTINGS)) })
    SettingHeading("장치")
    listOf("Device_Keyboard", "Device_Mouse", "Device_Pen").forEachIndexed { index, category ->
        val name = listOf("키보드", "마우스", "타블렛")[index]
        val volume = listOf(state.preferences.keyboardVolume, state.preferences.mouseVolume, state.preferences.penVolume)[index]
        val pack = listOf(state.preferences.keyboardPack, state.preferences.mousePack, state.preferences.penPack)[index]
        VolumeSetting("$name 음량", volume) { value -> RoomStore.preferences(context) { old -> when (index) {
            0 -> old.copy(keyboardVolume = value); 1 -> old.copy(mouseVolume = value); else -> old.copy(penVolume = value)
        } } }
        val packs = state.soundPacks.filter { it.category == category }
        SettingChoice("$name 소리", pack, packs.map { it.id }, { id -> packs.find { it.id == id }?.name ?: id }) { value -> RoomStore.preferences(context) { old -> when (index) {
            0 -> old.copy(keyboardPack = value); 1 -> old.copy(mousePack = value); else -> old.copy(penPack = value)
        } } }
        TextButton(onClick = { packs.find { it.id == pack }?.let { SoundCatalog.previewPath(context, it) }?.let { AudioPreview.play(context, it) } }) { Text("$name 소리 미리 듣기", fontSize = 12.sp) }
    }
    PortSwitch("내 입력 소리 듣기", state.preferences.listenSelf, true) { RoomStore.preferences(context) { old -> old.copy(listenSelf = it) } }
    PortSwitch("다른 사용자의 소리도 내가 선택한 소리로 듣기", state.preferences.othersUseMySounds, true) { RoomStore.preferences(context) { old -> old.copy(othersUseMySounds = it) } }
    PortSwitch("음소거 시 알림 소리도 끄기", state.preferences.muteNotificationsOnMute, true) { RoomStore.preferences(context) { old -> old.copy(muteNotificationsOnMute = it) } }
    PortSwitch("자리비움 상태 시 모든 사운드 음소거", state.preferences.muteOnIdle, true) { RoomStore.preferences(context) { old -> old.copy(muteOnIdle = it) } }
    PortSwitch("모든 유저 음소거", state.muted, state.inRoom) { RoomStore.service?.setMuted(it) }
    SettingHeading("효과")
    PortSwitch("가상 서라운드", state.preferences.spatialAudio, true) { RoomStore.preferences(context) { old -> old.copy(spatialAudio = it) } }
    PortSwitch("채널 밸런스", state.preferences.channelBalanceEnabled, true) { RoomStore.preferences(context) { old -> old.copy(channelBalanceEnabled = it) } }
    Text("밸런스 비율  ${state.preferences.channelBalance}:${100 - state.preferences.channelBalance}", fontSize = 14.sp)
    Slider(state.preferences.channelBalance.toFloat(), { RoomStore.preferences(context) { old -> old.copy(channelBalance = it.toInt()) } },
        valueRange = 55f..90f, enabled = state.preferences.channelBalanceEnabled)
    state.audioNote?.let { Text(it, fontSize = 12.sp, color = p.subtle) }
}

@Composable
private fun DisplaySettings(state: RoomState) {
    val context = LocalContext.current
    val scale = state.preferences.chatScale / 100f
    SettingHeading("채팅 메시지 크기")
    Text("${state.preferences.chatScale}%", fontSize = 14.sp)
    Surface(color = LocalCloudPalette.current.pale, shape = RoundedCornerShape(8.dp)) {
        Text("안녕하세요! ☁️", fontSize = (16 * scale).sp, modifier = Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(12.dp))
    }
    Slider(state.preferences.chatScale.toFloat(), { value -> RoomStore.preferences(context) { it.copy(chatScale = value.toInt()) } }, valueRange = 80f..150f)
    SettingHeading("테마")
    SettingChoice("일반 테마", state.theme, listOf("cloudroom", "darkcloud", "pastel"), ::themeName, enabled = !state.preferences.systemTheme) {
        RoomStore.update { old -> old.copy(theme = it) }; RoomStore.save(context)
    }
    PortSwitch("시스템 연동", state.preferences.systemTheme, true) { RoomStore.preferences(context) { old -> old.copy(systemTheme = it) } }
    if (state.preferences.systemTheme) {
        SettingChoice("라이트 테마", state.preferences.lightTheme, listOf("cloudroom", "pastel"), ::themeName) { RoomStore.preferences(context) { old -> old.copy(lightTheme = it) } }
        SettingChoice("다크 테마", state.preferences.darkTheme, listOf("darkcloud"), ::themeName) { RoomStore.preferences(context) { old -> old.copy(darkTheme = it) } }
    }
}

@Composable
private fun VolumeSetting(label: String, volume: Float, change: (Float) -> Unit) {
    val p = LocalCloudPalette.current
    Row(Modifier.fillMaxWidth(), verticalAlignment = Alignment.CenterVertically) {
        Text(label, modifier = Modifier.weight(1f), fontSize = 16.sp)
        Text("${(volume * 100).toInt()}", fontSize = 16.sp)
    }
    Slider(volume, change, colors = SliderDefaults.colors(thumbColor = p.surface, activeTrackColor = p.accent, inactiveTrackColor = p.pale))
}

@Composable
internal fun <T> SettingChoice(label: String, value: T, options: List<T>, name: (T) -> String, enabled: Boolean = true, select: (T) -> Unit) {
    val p = LocalCloudPalette.current
    var open by remember { mutableStateOf(false) }
    Text(label, fontSize = 15.sp)
    Box {
        PortButton(name(value), { open = true }, Modifier.fillMaxWidth(), enabled = enabled)
        DropdownMenu(open, { open = false }, modifier = Modifier.background(p.surface).heightIn(max = 280.dp)) {
            options.forEach { option -> DropdownMenuItem(text = { Text(name(option)) }, onClick = { select(option); open = false }) }
        }
    }
}

@Composable
internal fun EmojiPicker(state: RoomState, close: () -> Unit) {
    val context = LocalContext.current
    val p = LocalCloudPalette.current
    Dialog(onDismissRequest = close) {
        Surface(color = p.surface, shape = RoundedCornerShape(18.dp)) {
            Column(Modifier.padding(16.dp).heightIn(max = 450.dp)) {
                Text("아이콘 변경", fontSize = 21.sp)
                Spacer(Modifier.height(12.dp))
                LazyVerticalGrid(GridCells.Adaptive(44.dp), modifier = Modifier.weight(1f), verticalArrangement = Arrangement.spacedBy(4.dp), horizontalArrangement = Arrangement.spacedBy(4.dp)) {
                    items(state.emojiChoices, key = { it }) { code ->
                        Box(Modifier.size(44.dp).clip(RoundedCornerShape(9.dp)).background(if (state.emoji == code) p.pale else androidx.compose.ui.graphics.Color.Transparent)
                            .clickable { RoomStore.update { it.copy(emoji = code) }; RoomStore.save(context); RoomStore.service?.publishIdentity(); close() }
                            .semantics { contentDescription = "프로필 아이콘 $code" }, contentAlignment = Alignment.Center) { OriginalEmoji(code, Modifier.size(32.dp)) }
                    }
                }
                TextButton(onClick = close, modifier = Modifier.align(Alignment.End)) { Text("닫기") }
            }
        }
    }
}

@Composable
internal fun MemberProfileDialog(state: RoomState, profile: MemberProfile) {
    val p = LocalCloudPalette.current
    var emoji by remember { mutableStateOf(false) }
    fun close() { RoomStore.update { it.copy(profile = null, profileTarget = null, profileLoading = false) } }
    LaunchedEffect(profile.slot) {
        while (true) { delay(2000); if (RoomStore.state.value.connected) RoomStore.service?.requestProfile(profile.slot) }
    }
    Dialog(onDismissRequest = ::close) {
        Surface(color = p.surface, shape = RoundedCornerShape(14.dp)) {
            Column(Modifier.padding(24.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Box(Modifier.size(64.dp).background(p.pale, CircleShape).clickable(enabled = profile.slot == state.me) { emoji = true }, contentAlignment = Alignment.Center) {
                        OriginalEmoji(profile.emoji, Modifier.size(42.dp))
                    }
                    Column(Modifier.padding(start = 12.dp).weight(1f)) {
                        Text(profile.nick, fontSize = 21.sp, fontWeight = FontWeight.Bold)
                        if (profile.handle.isNotBlank()) Text("@${profile.handle}", fontSize = 13.sp, color = p.subtle)
                    }
                }
                profile.created?.let { Text("가입 시기: ${SimpleDateFormat("yyyy.MM.dd", Locale.getDefault()).format(Date(it * 1000))}", fontSize = 14.sp) }
                Text("이 구름에서 머무른 시간: ${profile.stayed / 3600}시간 ${profile.stayed / 60 % 60}분", fontSize = 14.sp)
                Text("이 구름에서 입력한 횟수: ${profile.events}회", fontSize = 14.sp)
                TextButton(onClick = ::close, modifier = Modifier.align(Alignment.End)) { Text("닫기") }
            }
        }
    }
    if (emoji) EmojiPicker(state) { emoji = false }
}

private fun openSystem(context: Context, intent: Intent) {
    runCatching { context.startActivity(intent) }.onFailure { RoomStore.update { it.copy(error = "휴대폰 설정을 열 수 없습니다.") } }
}
