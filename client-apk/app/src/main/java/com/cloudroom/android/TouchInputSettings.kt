package com.cloudroom.android

import android.content.ComponentName
import android.content.Intent
import android.os.Build
import android.provider.Settings
import androidx.compose.material3.*
import androidx.compose.runtime.*
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.sp

@Composable
internal fun TouchInputSettings(state: RoomState) {
    val context = LocalContext.current
    val p = LocalCloudPalette.current
    var explain by remember { mutableStateOf(false) }
    PortSwitch("터치 소리 공유", state.preferences.inputEnabled, true) { value -> RoomStore.preferences(context) { it.copy(inputEnabled = value) } }
    Text(when {
        !state.touchServiceEnabled -> "접근성 권한을 켜면 다른 앱을 쓰는 동안에도 터치 소리를 공유합니다."
        !state.preferences.inputEnabled -> "터치 공유가 꺼져 있습니다."
        !state.connected -> "구름에 참가하면 터치 감지가 시작됩니다."
        state.touchCaptureActive -> "백그라운드 터치 감지 중 · ${state.detectedTouches}회"
        else -> "터치 감지를 준비 중입니다."
    }, fontSize = 13.sp, color = p.subtle)
    PortButton(if (state.touchServiceEnabled) "접근성 설정" else "터치 감지 켜기", { explain = true })
    Text("일반 화면 터치는 마우스 클릭, 키보드 영역 터치는 키보드 소리로 보냅니다. 일반 터치는 150ms 이내에 떼면 클릭 한 번, 오래 누르면 누름·뗌 소리를 각각 보냅니다. 끌기도 오래 누른 터치로 처리하며 반복 소리는 보내지 않습니다. 영문 QWERTY·한글 두벌식의 일반 키는 R1(Z줄)·R2(A줄)·R3(Q줄)·R4(숫자줄)로 나눕니다. 인식 가능한 키는 항상 실제 줄로, 인식할 수 없는 일반 키만 R1~R4 중 무작위 소리로 보냅니다. 키보드가 제공하는 스페이스·지우기·엔터·탭·Caps Lock·Esc·Shift·Ctrl·Alt도 구분하며 보조 키는 누름·뗌을 지원합니다. 정보가 없는 키는 일반 키 소리입니다. USB·블루투스 키보드의 키 입력도 지원합니다. 입력란의 글자는 읽지 않으며 키 이름·좌표는 저장·전송하지 않습니다.", fontSize = 12.sp, color = p.subtle)
    if (Build.VERSION.SDK_INT < 33) Text("Android 12 이하는 앱이 제공하는 클릭·스크롤·텍스트 변경 알림만 감지합니다. 빈 영역·일부 게임·키보드는 누락될 수 있습니다.", fontSize = 12.sp, color = p.subtle)
    if (explain) AlertDialog(onDismissRequest = { explain = false }, title = { Text("백그라운드 터치 소리") },
        text = { Text("Cloudroom 접근성 서비스를 직접 켜 주세요. 구름에 참가하고 터치 공유를 켠 동안 일반 터치는 클릭 소리로, 키보드 터치는 키보드 소리로 보냅니다. 이를 위해 접근성의 창 조회 권한으로 키보드 창의 위치·크기와 키보드 버튼 이름만 확인합니다. USB·블루투스 키보드는 키 이벤트를 확인하고 원래 앱으로 그대로 전달합니다. 다른 앱의 화면 내용과 입력란의 글자는 읽지 않으며, 좌표는 구분에만 쓰고 소리 종류와 세기만 전송합니다.\n\nAndroid 13 이상에서 원래 터치를 바로 전달하며, 다른 화면 읽기 서비스와 함께 쓰면 조작이 충돌할 수 있습니다. 설치 출처에 따라 앱 정보 메뉴의 ‘제한된 설정 허용’을 먼저 켜야 할 수 있습니다.") },
        confirmButton = { TextButton(onClick = {
            explain = false
            val detail = Intent("android.settings.ACCESSIBILITY_DETAILS_SETTINGS")
                .putExtra(Intent.EXTRA_COMPONENT_NAME, ComponentName(context, TouchSoundService::class.java))
            try { context.startActivity(detail) } catch (_: Exception) { context.startActivity(Intent(Settings.ACTION_ACCESSIBILITY_SETTINGS)) }
        }) { Text("접근성 설정 열기") } },
        dismissButton = { TextButton(onClick = { explain = false }) { Text("취소") } })
}
