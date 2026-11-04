package com.cloudroom.android

import org.junit.Assert.*
import org.junit.Test

class KeyboardKeysTest {
    @Test fun desktopRowsIncludeEnglishShiftedSymbolsAndKoreanDubeolsik() {
        val rows = listOf("zxcvbnm,./<>?ㅋㅌㅊㅍㅠㅜㅡ", "asdfghjkl;':\"ㅁㄴㅇㄹㅎㅗㅓㅏㅣ", "qwertyuiop[]{}ㅂㅈㄷㄱㅅㅛㅕㅑㅐㅔㅃㅉㄸㄲㅆㅒㅖ", "1234567890-=!@#$%^&*()_+")
        rows.forEachIndexed { index, chars -> chars.forEach { key -> assertEquals("key row", 40 + index, KeyboardKeys.row(key.toString())) } }
        assertEquals(40, KeyboardKeys.row("Z")); assertEquals(41, KeyboardKeys.row("capital A"))
        assertEquals(42, KeyboardKeys.row("uppercase Q")); assertEquals(43, KeyboardKeys.row("1, key"))
    }
    @Test fun controlsMatchOnlyKnownKeyboardLabels() {
        assertEquals(44, KeyboardKeys.kind("Space, English (US)"))
        assertEquals(44, KeyboardKeys.kind("스페이스 키")); assertEquals(24, KeyboardKeys.kind("시프트 꺼짐"))
        assertEquals(45, KeyboardKeys.kind("지우기")); assertEquals(22, KeyboardKeys.kind("Done"))
        assertEquals(24, KeyboardKeys.kind("Shift off")); assertEquals(25, KeyboardKeys.kind("Control"))
        assertEquals(26, KeyboardKeys.kind("Alt")); assertEquals(23, KeyboardKeys.kind("Escape"))
        assertEquals(17, KeyboardKeys.kind("Tab")); assertEquals(18, KeyboardKeys.kind("Caps Lock"))
        assertNull(KeyboardKeys.kind("space themes")); assertNull(KeyboardKeys.kind("hello")); assertNull(KeyboardKeys.kind("가"))
    }
    @Test fun knownRowsAlwaysKeepTheirRowAndUnknownKeysUseRandomFallback() {
        for (row in 40..43) assertEquals(row, KeyboardKeys.output(row) { 43 })
        assertEquals(43, KeyboardKeys.output(49) { 43 })
        assertEquals(44, KeyboardKeys.output(44) { 43 })
        assertFalse(ClientPreferences.parse(org.json.JSONObject().put("randomAlphaRows", false)).json().has("randomAlphaRows"))
    }
    @Test fun modifierAndMouseKindsMatchDesktopPressReleaseProtocol() {
        assertEquals(KeyboardKeys.Press(0,11,8), KeyboardKeys.press(0))
        assertEquals(KeyboardKeys.Press(24,19,46), KeyboardKeys.press(24))
        assertEquals(KeyboardKeys.Press(25,20,47), KeyboardKeys.press(25))
        assertEquals(KeyboardKeys.Press(26,21,48), KeyboardKeys.press(26))
        assertNull(KeyboardKeys.press(44)); assertNull(KeyboardKeys.press(40))
        assertEquals("alpha_fallback", SoundNames.name(49))
    }
}
