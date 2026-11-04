package com.cloudroom.android

import android.app.Activity
import android.widget.Toast
import androidx.activity.compose.BackHandler
import androidx.compose.foundation.*
import androidx.compose.foundation.interaction.MutableInteractionSource
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.rememberLazyListState
import androidx.compose.foundation.lazy.grid.*
import androidx.compose.foundation.shape.CircleShape
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.draw.*
import androidx.compose.ui.graphics.*
import androidx.compose.ui.platform.*
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.AnnotatedString
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.input.*
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.*
import androidx.compose.ui.window.Dialog
import androidx.core.view.WindowInsetsControllerCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlinx.coroutines.delay
import java.text.SimpleDateFormat
import java.util.*

@Composable
fun CloudroomApp(connect: (String, String, Boolean) -> Unit) {
    val state by RoomStore.state.collectAsStateWithLifecycle()
    val palette = paletteFor(if (state.preferences.systemTheme) { if (isSystemInDarkTheme()) state.preferences.darkTheme else state.preferences.lightTheme } else state.theme)
    val context = LocalContext.current
    var settings by rememberSaveable { mutableStateOf(false) }
    var editingName by rememberSaveable { mutableStateOf(false) }
    var leaving by remember { mutableStateOf(false) }
    var signingIn by rememberSaveable { mutableStateOf(false) }
    val nameNeeded = state.nick.isBlank() || editingName
    LaunchedEffect(state.identity, state.inRoom) {
        if (state.identity == "unknown") { settings = false; editingName = false }
    }
    SideEffect {
        (context as? Activity)?.window?.let { window ->
            window.statusBarColor = palette.sky.toArgb()
            window.navigationBarColor = palette.sky.toArgb()
            if (state.preferences.keepScreenOn) window.addFlags(android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            else window.clearFlags(android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON)
            WindowInsetsControllerCompat(window, window.decorView).apply {
                isAppearanceLightStatusBars = false
                isAppearanceLightNavigationBars = false
            }
        }
        val visible = state.foreground && state.inRoom && !settings && !signingIn
        if (state.chatVisible != visible) {
            RoomStore.update { it.copy(chatVisible = visible, unread = if (visible) 0 else it.unread) }
            if (visible) RoomStore.service?.markChatRead()
        }
    }
    BackHandler(enabled = settings || signingIn || state.inRoom || state.connecting || editingName) {
        when { settings -> settings = false; signingIn -> if (!state.authBusy) signingIn = false; editingName -> editingName = false
            state.inRoom -> leaving = true; state.connecting -> RoomStore.leave() }
    }
    CompositionLocalProvider(LocalCloudPalette provides palette, LocalContentColor provides palette.text) {
        MaterialTheme(colorScheme = lightColorScheme(primary = palette.accent, onPrimary = palette.onAccent,
            surface = palette.surface, onSurface = palette.text, background = palette.sky,
            surfaceVariant = palette.pale, onSurfaceVariant = palette.subtle, outline = palette.mid)) {
            Box(Modifier.fillMaxSize().background(palette.sky).imePadding()) {
                SkyBackdrop(session = state.inRoom)
                when {
                    !state.accountReady -> Box(Modifier.fillMaxSize(), contentAlignment = Alignment.Center) { CircularProgressIndicator(color = palette.onAccent) }
                    state.identity == "unknown" || signingIn -> AuthenticationScreen(state, { signingIn = false }, { AccountController.useGuest(); signingIn = false })
                    state.identity == "account" && state.handle.isBlank() -> HandleCompletionScreen(state)
                    nameNeeded -> NicknameScreen(state.nick) { nick ->
                        if (state.identity == "account") AccountController.changeNickname(nick) { editingName = false }
                        else { RoomStore.update { it.copy(nick = nick) }; RoomStore.save(context); editingName = false }
                    }
                    state.inRoom -> SessionScreen(state, { leaving = true })
                    else -> HomeScreen(state, connect)
                }
                if (settings && state.identity != "unknown") ExpandedSettingsScreen(state, { settings = false; editingName = true }, { settings = false; signingIn = true })
                if (!nameNeeded && state.identity != "unknown" && !signingIn) DropletButton(settings, { settings = !settings }, Modifier.align(Alignment.TopEnd).zIndex(20f).padding(top = 12.dp, end = 12.dp))
                (state.error ?: if (editingName) state.authError else null)?.let { error ->
                    Surface(Modifier.align(Alignment.TopCenter).padding(start = 20.dp, end = 66.dp, top = 12.dp),
                        color = palette.surface, shape = RoundedCornerShape(12.dp), shadowElevation = 4.dp) {
                        Row(verticalAlignment = Alignment.CenterVertically) {
                            Text(error, modifier = Modifier.weight(1f).padding(12.dp), fontSize = 13.sp, color = if (palette.dark) Color(0xFFF39B9B) else Color(0xFFDF7373))
                            IconButton(onClick = { RoomStore.update { it.copy(error = null, authError = null) } }) { OriginalGlyph(CloudGlyph.Close, Modifier.size(16.dp)) }
                        }
                    }
                }
                if (state.connecting && !state.inRoom) {
                    PortDialog("구름에 연결 중…", "취소", { RoomStore.leave() })
                }
                if (state.inRoom && !state.connected && !settings) {
                    PortDialog("서버와 연결이 끊겼습니다.\n재연결 시도 중", "떠나기", { RoomStore.leave() })
                }
                if (leaving) {
                    val delegate = state.isHost && state.members.any { it.slot != state.me && !it.offline }
                    PortDialog(if (delegate) "이 구름에서 떠날까요?\n호스트를 무작위로 다른 사람에게 위임합니다." else "이 구름에서 떠날까요?",
                        "떠나기", { RoomStore.leave(); leaving = false }, "취소", { leaving = false })
                }
                state.profile?.let { MemberProfileDialog(state, it) }
            }
        }
    }
}

@Composable
private fun DropletButton(open: Boolean, click: () -> Unit, modifier: Modifier) {
    val p = LocalCloudPalette.current
    Box(modifier.size(48.dp, 56.dp).clickable(onClick = click).semantics { contentDescription = if (open) "닫기" else "설정" }, contentAlignment = Alignment.Center) {
        OriginalGlyph(CloudGlyph.Droplet, Modifier.size(27.dp, 39.dp), if (p.dark) p.top else Color.White)
        if (open) OriginalGlyph(CloudGlyph.Close, Modifier.size(14.dp).offset(y = 8.dp))
    }
}

@Composable
private fun HomeScreen(state: RoomState, connect: (String, String, Boolean) -> Unit) {
    val p = LocalCloudPalette.current
    var code by rememberSaveable { mutableStateOf("") }
    var returnSeat by remember { mutableStateOf<SavedSeat?>(null) }
    val keyboard = LocalSoftwareKeyboardController.current
    BoxWithConstraints(Modifier.fillMaxSize().testTag("home")) {
        val wide = maxWidth >= 600.dp
        val compact = maxHeight < 430.dp
        val cloudWidth = if (wide) maxWidth * .53f else (maxWidth * 1.04f).coerceAtMost(420.dp)
        if (!compact || wide) {
            Column(Modifier.align(Alignment.TopEnd).padding(top = maxHeight * .13f, end = if (wide) maxWidth * .1f else 30.dp).widthIn(max = if (wide) 350.dp else maxWidth * .84f),
                horizontalAlignment = Alignment.End, verticalArrangement = Arrangement.spacedBy(6.dp)) {
                Text(greeting(), color = Color.White, fontSize = if (wide) 32.sp else 26.sp, fontWeight = FontWeight.Normal)
                Text("${state.nick} 님!", color = Color.White, fontSize = if (wide) 32.sp else 26.sp, maxLines = 2, overflow = TextOverflow.Ellipsis)
            }
            Box(Modifier.offset(x = if (wide) (-24).dp else (-40).dp, y = maxHeight * if (wide) .26f else .29f)
                .size(cloudWidth, cloudWidth * .66f).shadow(5.dp, OriginalCloudShape)
                .background(Brush.verticalGradient(listOf(p.top, if (p.dark) p.top else Color(0xFFEFF8FF))), OriginalCloudShape)
                .clip(OriginalCloudShape).clickable(enabled = !state.connecting) { keyboard?.hide(); connect("create", "", false) }
                .semantics { contentDescription = "구름 띄우기" }, contentAlignment = Alignment.Center) {
                Text("구름 띄우기", color = p.text, fontSize = 30.sp, fontWeight = FontWeight.Normal, modifier = Modifier.offset(x = 10.dp, y = cloudWidth * .14f))
            }
        }
        Column(Modifier.align(Alignment.BottomEnd).padding(end = 24.dp, bottom = if (compact) 22.dp else maxHeight * .11f)
            .width(if (wide) maxWidth * .43f else maxWidth * .76f), verticalArrangement = Arrangement.spacedBy(12.dp)) {
            Text("구름 찾기", fontSize = 28.sp, color = p.text, fontWeight = FontWeight.Normal)
            Row(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalAlignment = Alignment.CenterVertically) {
                Row(Modifier.weight(1f).height(56.dp).background(p.entry, RoundedCornerShape(13.dp)).padding(start = 14.dp), verticalAlignment = Alignment.CenterVertically) {
                    BasicTextField(code, { code = it.uppercase(Locale.ROOT).filterNot(Char::isWhitespace).take(6) },
                        modifier = Modifier.weight(1f).semantics { contentDescription = "코드 입력" },
                        enabled = !state.connecting, singleLine = true,
                        textStyle = TextStyle(color = p.onAccent, fontSize = 22.sp, letterSpacing = 2.sp), cursorBrush = SolidColor(p.onAccent),
                        keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Characters, keyboardType = KeyboardType.Ascii, imeAction = ImeAction.Go),
                        keyboardActions = KeyboardActions(onGo = { keyboard?.hide(); connect("join", code, false) }),
                        decorationBox = { inner -> Box { if (code.isEmpty()) Text("코드 입력", color = p.onAccent.copy(alpha = .85f), fontSize = 19.sp); inner() } })
                    IconButton(onClick = { keyboard?.hide(); connect("join", code, false) }, enabled = !state.connecting) {
                        OriginalGlyph(CloudGlyph.Arrow, Modifier.size(23.dp).semantics { contentDescription = "참가" }, p.onAccent)
                    }
                }
                Box(Modifier.size(56.dp).background(p.entry, RoundedCornerShape(13.dp)).clickable(enabled = !state.connecting) {
                    keyboard?.hide()
                    val previous = state.recentSeats.firstOrNull { it.expiresAt > System.currentTimeMillis() }
                    if (previous != null) returnSeat = previous else connect("join_random", "", false)
                }.semantics { contentDescription = "공개된 구름 찾기" }, contentAlignment = Alignment.Center) {
                    OriginalGlyph(CloudGlyph.Search, Modifier.size(27.dp), p.onAccent)
                }
            }
        }
        returnSeat?.let { seat -> PortDialog("이전에 참가했던 구름으로 돌아갈까요?\n${seat.code}", "돌아가기", {
            returnSeat = null; connect("resume", seat.code, false)
        }, "새 구름 찾기", { returnSeat = null; connect("join_random", "", false) }, dismissRequest = { returnSeat = null }) }
    }
}

@Composable
private fun NicknameScreen(initial: String, submit: (String) -> Unit) {
    val p = LocalCloudPalette.current
    var nick by rememberSaveable(initial) { mutableStateOf(initial) }
    var error by remember { mutableStateOf(false) }
    val keyboard = LocalSoftwareKeyboardController.current
    fun finish() {
        val clean = nick.trim()
        if (clean.isEmpty() || clean.codePointCount(0, clean.length) > 128 || clean.any { it.isISOControl() || it in '\u202a'..'\u202e' || it in '\u2066'..'\u2069' }) error = true
        else { keyboard?.hide(); submit(clean) }
    }
    Box(Modifier.fillMaxSize().padding(24.dp), contentAlignment = Alignment.Center) {
        Surface(color = p.panel.copy(alpha = .94f), shape = RoundedCornerShape(24.dp), shadowElevation = 4.dp, modifier = Modifier.widthIn(max = 440.dp)) {
            Column(Modifier.padding(26.dp)) {
                Text("별명 설정", fontSize = 23.sp, modifier = Modifier.align(Alignment.CenterHorizontally))
                Spacer(Modifier.height(24.dp)); Text("별명", fontSize = 15.sp)
                Spacer(Modifier.height(9.dp))
                Row(Modifier.fillMaxWidth().background(p.pale, RoundedCornerShape(15.dp)).padding(start = 16.dp, end = 6.dp), verticalAlignment = Alignment.CenterVertically) {
                    BasicTextField(nick, { nick = it; error = false }, Modifier.weight(1f).padding(vertical = 18.dp).semantics { contentDescription = "별명 입력" },
                        singleLine = true, textStyle = TextStyle(fontSize = 21.sp, color = p.text), cursorBrush = SolidColor(p.text),
                        keyboardOptions = KeyboardOptions(imeAction = ImeAction.Done), keyboardActions = KeyboardActions(onDone = { finish() }),
                        decorationBox = { inner -> Box { if (nick.isBlank()) Text("별명 입력", fontSize = 21.sp, color = p.subtle); inner() } })
                    Box(Modifier.size(44.dp).background(if (nick.isNotBlank()) p.accent else Color.Transparent, RoundedCornerShape(12.dp))
                        .clickable { finish() }.semantics { contentDescription = "다음" }, contentAlignment = Alignment.Center) {
                        OriginalGlyph(CloudGlyph.Arrow, Modifier.size(26.dp), if (nick.isNotBlank()) p.onAccent else p.subtle)
                    }
                }
                Text(if (error) "별명을 1~128자로 입력해주세요." else "별명은 중복 설정 가능합니다.", color = if (error) Color(0xFFDF7373) else p.subtle,
                    fontSize = 12.sp, modifier = Modifier.padding(top = 12.dp))
            }
        }
    }
}

@Composable
private fun SessionScreen(state: RoomState, leave: () -> Unit) {
    val p = LocalCloudPalette.current
    var options by remember { mutableStateOf(false) }
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(Unit) { while (true) { delay(350); now = System.currentTimeMillis() } }
    BoxWithConstraints(Modifier.fillMaxSize().testTag("session")) {
        val wide = maxWidth >= 600.dp
        val compact = maxHeight < 430.dp
        val members = state.members.sortedWith(compareBy<Member> { it.offline }.thenBy { it.order })
        val participantHeight = if (compact) 58.dp else (maxHeight * .27f).coerceIn(100.dp, 200.dp)
        val panelModifier = Modifier.fillMaxSize().padding(start = 24.dp, end = 24.dp, top = 72.dp, bottom = 62.dp)
        if (wide && state.chatEnabled) Row(panelModifier, horizontalArrangement = Arrangement.spacedBy(24.dp)) {
            ParticipantPanel(state, members, now, Modifier.weight(1f).fillMaxHeight())
            ChatPanel(state, Modifier.weight(1.15f).fillMaxHeight().padding(end = 24.dp))
        } else Column(panelModifier) {
            ParticipantPanel(state, members, now,
                if (!state.chatEnabled) Modifier.weight(1f).fillMaxWidth()
                else Modifier.fillMaxWidth().height(participantHeight), compact = compact && state.chatEnabled)
            if (state.chatEnabled) {
                Spacer(Modifier.height(if (compact) 6.dp else 18.dp))
                ChatPanel(state, Modifier.weight(1f).fillMaxWidth())
            }
        }
        RoundControl(CloudGlyph.Leave, "구름에서 떠나기", leave, Modifier.align(Alignment.BottomStart).padding(14.dp))
        Box(Modifier.align(Alignment.BottomEnd).padding(14.dp)) {
            RoundControl(CloudGlyph.More, "더보기", { options = !options })
            DropdownMenu(expanded = options, onDismissRequest = { options = false }, modifier = Modifier.width(250.dp).background(p.surface)) {
                val clipboard = LocalClipboardManager.current
                val context = LocalContext.current
                Column(Modifier.padding(horizontal = 18.dp, vertical = 10.dp)) {
                    Row(Modifier.fillMaxWidth().heightIn(min = 44.dp), verticalAlignment = Alignment.CenterVertically) {
                        Text("구름 코드", modifier = Modifier.weight(1f), fontSize = 17.sp, fontWeight = FontWeight.Bold)
                        Text(state.code, color = p.text, fontSize = 17.sp, fontWeight = FontWeight.Bold,
                            modifier = Modifier.clickable { clipboard.setText(AnnotatedString(state.code)); Toast.makeText(context, "복사했어요", Toast.LENGTH_SHORT).show() }.padding(8.dp)
                                .semantics { contentDescription = "구름 코드 복사" })
                    }
                    HorizontalDivider(color = p.pale, thickness = 2.dp)
                    PortSwitch("공개 구름", state.public, state.isHost && state.connected) { RoomStore.service?.setPublic(it) }
                    PortSwitch("채팅", state.chatEnabled, state.isHost && state.connected && (!state.chatEnabled || state.chatUnlockAt > now)) { RoomStore.service?.setChat(it) }
                    PortSwitch("자리비움", state.manualAway, state.connected) { away -> RoomStore.update { it.copy(manualAway = away) }; RoomStore.service?.refreshIdle() }
                    PortSwitch("터치 소리 공유", state.preferences.inputEnabled, true) { value -> RoomStore.preferences(context) { it.copy(inputEnabled = value) } }
                }
            }
        }
    }
}

@Composable
private fun ParticipantPanel(state: RoomState, members: List<Member>, now: Long, modifier: Modifier, compact: Boolean = false) {
    Column(modifier, verticalArrangement = Arrangement.Center) {
        RoundControl(if (state.muted) CloudGlyph.Muted else CloudGlyph.Speaker,
            if (state.muted) "모든 유저 음소거 해제" else "모든 유저 음소거", RoomStore::mute,
            Modifier.height(38.dp), small = true, selected = state.muted)
        if (!compact) LazyVerticalGrid(columns = if (state.chatEnabled) GridCells.Fixed(1) else GridCells.Adaptive(140.dp), modifier = Modifier.fillMaxWidth().weight(1f, fill = false),
            verticalArrangement = Arrangement.spacedBy(3.dp), horizontalArrangement = Arrangement.spacedBy(6.dp)) {
            items(members, key = { it.cid }) { member -> MemberRow(state, member, now) }
        }
    }
}

@Composable
private fun MemberRow(state: RoomState, member: Member, now: Long) {
    val p = LocalCloudPalette.current
    val muted = member.cid in state.mutedMembers
    val speaking = !member.offline && now - (state.activity[member.slot] ?: 0L) < 650L
    var menu by remember { mutableStateOf(false) }
    Box {
        Row(Modifier.fillMaxWidth().height(52.dp).clip(RoundedCornerShape(14.dp)).clickable { menu = true }.padding(horizontal = 2.dp)
            .alpha(if (member.offline) .5f else 1f), verticalAlignment = Alignment.CenterVertically) {
            Box(Modifier.size(42.dp).background(if (speaking) p.accent else Color.Transparent, CircleShape), contentAlignment = Alignment.Center) {
                OriginalEmoji(if (muted) "1f507" else member.emoji, Modifier.size(32.dp))
            }
            Text(member.nick, color = p.text, fontWeight = FontWeight.Bold, fontSize = 17.sp, maxLines = 1,
                overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f).padding(start = 4.dp))
        }
        DropdownMenu(menu, { menu = false }, modifier = Modifier.background(p.surface)) {
            DropdownMenuItem(text = { Text("프로필") }, onClick = { RoomStore.service?.requestProfile(member.slot); menu = false })
            DropdownMenuItem(text = { Text(if (muted) "음소거 해제" else "음소거") }, enabled = member.slot != state.me,
                onClick = { RoomStore.muteMember(member.cid); menu = false })
            if (member.slot != state.me) {
                val context = LocalContext.current
                val volume = state.memberVolumes[member.uid.ifBlank { member.cid }] ?: 1f
                Column(Modifier.width(200.dp).padding(horizontal = 16.dp)) {
                    Text("음량 ${(volume * 100).toInt()}%", fontSize = 13.sp)
                    Slider(volume, { RoomStore.memberVolume(context, member, it) })
                }
            }
        }
    }
}

@Composable
private fun ChatPanel(state: RoomState, modifier: Modifier) {
    val p = LocalCloudPalette.current
    val list = rememberLazyListState()
    val scale = state.preferences.chatScale / 100f
    LaunchedEffect(state.chats.size) { if (state.chats.isNotEmpty()) list.animateScrollToItem(state.chats.lastIndex) }
    Column(modifier.testTag("chat-panel")) {
        LazyColumn(state = list, modifier = Modifier.weight(1f).fillMaxWidth(), contentPadding = PaddingValues(vertical = 8.dp),
            verticalArrangement = Arrangement.spacedBy((14 * scale).dp)) {
            items(state.chats, key = { it.id }) { line ->
                Column(Modifier.fillMaxWidth()) {
                    Row(verticalAlignment = Alignment.CenterVertically) {
                        OriginalEmoji(line.emoji, Modifier.size((22 * scale).dp))
                        Text(line.nick, fontSize = (13 * scale).sp, fontWeight = FontWeight.Bold, color = p.text,
                            maxLines = 1, overflow = TextOverflow.Ellipsis, modifier = Modifier.weight(1f).padding(start = 6.dp))
                        Text(remember(line.time, state.preferences.use24h) { SimpleDateFormat(if (state.preferences.use24h) "HH:mm" else "a h:mm", Locale.getDefault()).format(Date(line.time)) }, color = p.text, fontSize = (12 * scale).sp)
                    }
                    Text(line.text, color = p.text, fontSize = (16 * scale).sp, lineHeight = (21 * scale).sp, modifier = Modifier.padding(top = 3.dp))
                }
            }
        }
        Row(Modifier.fillMaxWidth().heightIn(min = 46.dp).background(p.mid, RoundedCornerShape(8.dp)).padding(start = (14 * scale).dp, end = 4.dp), verticalAlignment = Alignment.CenterVertically) {
            BasicTextField(state.draft, { value -> RoomStore.update { it.copy(draft = value) } },
                modifier = Modifier.weight(1f).padding(vertical = 11.dp).semantics { contentDescription = "메시지 입력" },
                textStyle = TextStyle(color = p.onAccent, fontSize = (16 * scale).sp, lineHeight = (22 * scale).sp), cursorBrush = SolidColor(p.onAccent), maxLines = 4,
                decorationBox = { inner -> Box { if (state.draft.isEmpty()) Text("메시지 입력...", color = p.onAccent.copy(alpha = .85f), fontSize = (16 * scale).sp); inner() } })
            IconButton(onClick = { RoomStore.service?.sendChat() }, enabled = state.connected && state.draft.isNotBlank() && !state.sending, modifier = Modifier.size(42.dp)) {
                Box(Modifier.size(30.dp).background(p.surface, CircleShape).alpha(if (state.draft.isBlank()) .55f else 1f), contentAlignment = Alignment.Center) {
                    if (state.sending) CircularProgressIndicator(Modifier.size(17.dp), strokeWidth = 2.dp)
                    else OriginalGlyph(CloudGlyph.Arrow, Modifier.size(18.dp).semantics { contentDescription = "메시지 전송" })
                }
            }
        }
    }
}

@Composable
internal fun SettingHeading(title: String) { Text(title, fontSize = 22.sp, fontWeight = FontWeight.Bold, color = LocalCloudPalette.current.text) }

@Composable
internal fun PortSwitch(label: String, checked: Boolean, enabled: Boolean, change: (Boolean) -> Unit) {
    val p = LocalCloudPalette.current
    Row(Modifier.fillMaxWidth().heightIn(min = 48.dp), verticalAlignment = Alignment.CenterVertically) {
        Text(label, fontSize = 16.sp, fontWeight = FontWeight.Bold, modifier = Modifier.weight(1f).padding(end = 8.dp))
        Box(Modifier.size(54.dp, 48.dp).alpha(if (enabled) 1f else .5f)
            .toggleable(checked, enabled = enabled, role = Role.Switch, onValueChange = change), contentAlignment = Alignment.Center) {
            Box(Modifier.size(51.dp, 27.dp).background(if (checked) p.accent else if (p.dark) p.mid else Color(0xFFCFE3EF), CircleShape)) {
                Box(Modifier.offset(x = if (checked) 27.dp else 3.dp, y = 3.dp).size(21.dp).shadow(1.dp, CircleShape).background(p.surface, CircleShape))
            }
        }
    }
}

@Composable
private fun RoundControl(glyph: CloudGlyph, label: String, click: () -> Unit, modifier: Modifier = Modifier, small: Boolean = false, selected: Boolean = false) {
    val p = LocalCloudPalette.current
    Box(modifier.size(if (small) 38.dp else 44.dp).shadow(2.dp, CircleShape)
        .background(if (selected) p.accent else p.surface, CircleShape).clip(CircleShape).clickable(onClick = click).semantics { contentDescription = label }, contentAlignment = Alignment.Center) {
        OriginalGlyph(glyph, Modifier.size(if (small) 19.dp else 23.dp), if (selected) p.onAccent else p.text)
    }
}

@Composable
internal fun PortButton(text: String, click: () -> Unit, modifier: Modifier = Modifier, secondary: Boolean = false, enabled: Boolean = true) {
    val p = LocalCloudPalette.current
    val fill = if (secondary) p.pale else p.accent
    val ink = if (secondary) p.text else p.onAccent
    Button(onClick = click, enabled = enabled, modifier = modifier.heightIn(min = 44.dp), shape = RoundedCornerShape(9.dp),
        contentPadding = PaddingValues(horizontal = 18.dp, vertical = 10.dp), elevation = null,
        colors = ButtonDefaults.buttonColors(containerColor = fill, contentColor = ink,
            disabledContainerColor = p.pale, disabledContentColor = p.subtle)) {
        Text(text, fontSize = 16.sp, fontWeight = FontWeight.Bold)
    }
}

@Composable
internal fun PortDialog(message: String, confirm: String, action: () -> Unit, cancel: String? = null, dismiss: () -> Unit = {}, dismissRequest: (() -> Unit)? = null) {
    val p = LocalCloudPalette.current
    Dialog(onDismissRequest = dismissRequest ?: dismiss) {
        Surface(color = p.surface, shape = RoundedCornerShape(14.dp), shadowElevation = 5.dp) {
            Column(Modifier.padding(24.dp), horizontalAlignment = Alignment.CenterHorizontally) {
                Text(message, fontSize = 17.sp, fontWeight = FontWeight.Bold, color = p.text, lineHeight = 26.sp)
                Spacer(Modifier.height(20.dp))
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    PortButton(confirm, action)
                    if (cancel != null) PortButton(cancel, dismiss, secondary = true)
                }
            }
        }
    }
}

private fun greeting(): String = when (Calendar.getInstance().get(Calendar.HOUR_OF_DAY)) {
    in 5..11 -> "좋은 아침이에요"; in 12..17 -> "좋은 오후예요"; in 18..21 -> "좋은 저녁이에요"; else -> "좋은 밤이에요"
}
internal fun themeName(theme: String) = when (theme) { "darkcloud" -> "먹구름"; "pastel" -> "파스텔"; else -> "구름" }
