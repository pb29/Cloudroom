package com.cloudroom.android

import androidx.compose.foundation.*
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.text.KeyboardActions
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.*
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalSoftwareKeyboardController
import androidx.compose.ui.semantics.*
import androidx.compose.ui.text.input.*
import androidx.compose.ui.unit.*
import androidx.compose.ui.window.Dialog
import kotlinx.coroutines.delay

@Composable
internal fun AuthenticationScreen(state: RoomState, done: () -> Unit, guest: () -> Unit) {
    val p = LocalCloudPalette.current
    var register by rememberSaveable { mutableStateOf(false) }
    var username by rememberSaveable { mutableStateOf("") }
    // Passwords deliberately use remember, never saved-state, preferences or logs.
    var password by remember { mutableStateOf("") }
    var confirmation by remember { mutableStateOf("") }
    var visible by remember { mutableStateOf(false) }
    var hint by remember { mutableStateOf<String?>(null) }
    var now by remember { mutableLongStateOf(System.currentTimeMillis()) }
    LaunchedEffect(state.authRetryAt) { while (System.currentTimeMillis() < state.authRetryAt) { now = System.currentTimeMillis(); delay(1000) }; now = System.currentTimeMillis() }
    val blocked = state.authBusy || now < state.authRetryAt
    val keyboard = LocalSoftwareKeyboardController.current
    fun submit() {
        val name = username.trim().lowercase()
        hint = when {
            !AccountRules.username(name) -> "ID는 3~32자 영문 소문자, 숫자, 밑줄, 마침표로 입력해주세요."
            password.isEmpty() -> "비밀번호를 입력해주세요."
            password.length > 128 -> "비밀번호 길이를 확인해주세요."
            register && !AccountRules.password(password) -> "비밀번호는 영문과 숫자를 포함한 8~32자로 입력해주세요."
            register && password != confirmation -> "비밀번호가 일치하지 않습니다."
            else -> null
        }
        if (hint != null || blocked) return
        keyboard?.hide()
        AccountController.authenticate(register, name, password) { password = ""; confirmation = ""; done() }
    }
    Box(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(horizontal = 24.dp, vertical = 36.dp), contentAlignment = Alignment.Center) {
        Surface(shape = RoundedCornerShape(24.dp), color = p.panel.copy(alpha = .96f), shadowElevation = 4.dp, modifier = Modifier.widthIn(max = 440.dp)) {
            Column(Modifier.padding(24.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(if (register) "계정 생성" else "로그인", fontSize = 24.sp, modifier = Modifier.align(Alignment.CenterHorizontally))
                Spacer(Modifier.height(4.dp))
                AccountField("ID", username, { username = it; hint = null; RoomStore.update { old -> old.copy(authError = null, authRetryAt = 0) } }, "ID 입력", enabled = !state.authBusy, keyboardType = KeyboardType.Ascii)
                if (register) TextButton(enabled = AccountRules.username(username.trim().lowercase()) && !blocked,
                    onClick = { AccountController.checkUsername(username.trim().lowercase()) { available -> hint = if (available) "사용 가능한 ID입니다." else "이미 사용 중인 ID입니다." } }) { Text("ID 중복 확인") }
                AccountField("비밀번호", password, { password = it; hint = null }, "비밀번호 입력", enabled = !state.authBusy,
                    password = !visible, keyboardType = KeyboardType.Password, onDone = { submit() })
                if (register) AccountField("비밀번호 확인", confirmation, { confirmation = it; hint = null }, "비밀번호 재입력",
                    enabled = !state.authBusy, password = !visible, keyboardType = KeyboardType.Password, onDone = { submit() })
                TextButton(onClick = { visible = !visible }) { Text(if (visible) "비밀번호 숨기기" else "비밀번호 보기", fontSize = 12.sp) }
                val error = if (now < state.authRetryAt) "${((state.authRetryAt - now + 999) / 1000).coerceAtLeast(1)}초 후 다시 시도해주세요." else state.authError ?: hint
                error?.let { Text(it, fontSize = 13.sp, color = if (hint == "사용 가능한 ID입니다.") p.text else if (p.dark) androidx.compose.ui.graphics.Color(0xFFF39B9B) else androidx.compose.ui.graphics.Color(0xFFDF7373)) }
                if (state.authBusy) CircularProgressIndicator(Modifier.size(22.dp).align(Alignment.CenterHorizontally), strokeWidth = 2.dp)
                PortButton(if (register) "회원가입" else "로그인", { submit() }, Modifier.fillMaxWidth(), enabled = !blocked)
                TextButton(onClick = { register = !register; password = ""; confirmation = ""; hint = null; RoomStore.update { it.copy(authError = null) } }, enabled = !blocked,
                    modifier = Modifier.align(Alignment.CenterHorizontally)) { Text(if (register) "이미 계정이 있어요. 로그인" else "계정을 만들고 싶어요.") }
                TextButton(onClick = { password = ""; confirmation = ""; guest() }, enabled = !state.authBusy, modifier = Modifier.align(Alignment.CenterHorizontally)) { Text("계정을 만들고 싶지 않아요.", fontSize = 13.sp) }
            }
        }
    }
}

@Composable
internal fun AccountField(label: String, value: String, change: (String) -> Unit, placeholder: String,
    enabled: Boolean = true, password: Boolean = false, keyboardType: KeyboardType = KeyboardType.Text, onDone: (() -> Unit)? = null) {
    val p = LocalCloudPalette.current
    Column {
        Text(label, fontSize = 14.sp, modifier = Modifier.padding(bottom = 7.dp))
        OutlinedTextField(value, change, modifier = Modifier.fillMaxWidth().semantics { contentDescription = label }, enabled = enabled,
            singleLine = true, placeholder = { Text(placeholder, fontSize = 16.sp) }, shape = RoundedCornerShape(14.dp),
            visualTransformation = if (password) PasswordVisualTransformation() else VisualTransformation.None,
            keyboardOptions = KeyboardOptions(keyboardType = keyboardType, imeAction = if (onDone == null) ImeAction.Next else ImeAction.Done),
            keyboardActions = KeyboardActions(onDone = { onDone?.invoke() }),
            colors = OutlinedTextFieldDefaults.colors(focusedContainerColor = p.pale, unfocusedContainerColor = p.pale,
                focusedBorderColor = androidx.compose.ui.graphics.Color.Transparent, unfocusedBorderColor = androidx.compose.ui.graphics.Color.Transparent,
                focusedTextColor = p.text, unfocusedTextColor = p.text))
    }
}

@Composable
internal fun HandleCompletionScreen(state: RoomState) {
    val p = LocalCloudPalette.current
    var value by rememberSaveable { mutableStateOf("") }
    var invalid by remember { mutableStateOf(false) }
    Box(Modifier.fillMaxSize().verticalScroll(rememberScrollState()).padding(24.dp), contentAlignment = Alignment.Center) {
        Surface(color = p.panel, shape = RoundedCornerShape(24.dp), modifier = Modifier.widthIn(max = 440.dp)) {
            Column(Modifier.padding(24.dp), verticalArrangement = Arrangement.spacedBy(16.dp)) {
                Text("사용자명 설정", fontSize = 23.sp)
                AccountField("사용자명", value, { value = it; invalid = false }, "사용자명 입력", enabled = !state.authBusy, keyboardType = KeyboardType.Ascii)
                Text("3~16자, 영문 소문자·숫자·밑줄·마침표를 사용할 수 있습니다.", fontSize = 12.sp, color = p.subtle)
                if (invalid) Text("사용자명 형식을 확인해주세요.")
                state.authError?.let { Text(it, color = androidx.compose.ui.graphics.Color(0xFFDF7373), fontSize = 13.sp) }
                PortButton("다음", { val clean = value.trim().lowercase(); if (AccountRules.handle(clean)) AccountController.changeHandle(clean) else invalid = true },
                    Modifier.fillMaxWidth(), enabled = !state.authBusy)
                TextButton(onClick = { AccountController.logout() }, enabled = !state.authBusy) { Text("로그아웃") }
            }
        }
    }
}

@Composable
internal fun EditHandleDialog(state: RoomState, close: () -> Unit) {
    val p = LocalCloudPalette.current
    var value by rememberSaveable { mutableStateOf(state.handle) }
    var invalid by remember { mutableStateOf(false) }
    Dialog(onDismissRequest = { if (!state.authBusy) close() }) {
        Surface(color = p.surface, shape = RoundedCornerShape(14.dp)) {
            Column(Modifier.padding(24.dp), verticalArrangement = Arrangement.spacedBy(14.dp)) {
                Text("사용자명 변경", fontSize = 22.sp)
                AccountField("사용자명", value, { value = it; invalid = false }, "사용자명 입력", enabled = !state.authBusy)
                if (invalid) Text("3~16자 영문 소문자·숫자·밑줄·마침표로 입력해주세요.", fontSize = 12.sp)
                state.authError?.let { Text(it, fontSize = 12.sp, color = androidx.compose.ui.graphics.Color(0xFFDF7373)) }
                Row(horizontalArrangement = Arrangement.spacedBy(10.dp)) {
                    PortButton("변경", { val clean = value.trim().lowercase(); if (AccountRules.handle(clean)) AccountController.changeHandle(clean, close) else invalid = true }, enabled = !state.authBusy)
                    PortButton("취소", close, secondary = true, enabled = !state.authBusy)
                }
            }
        }
    }
}
