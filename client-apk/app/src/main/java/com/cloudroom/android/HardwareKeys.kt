package com.cloudroom.android

import android.view.KeyEvent

/** Hardware key codes map to the original desktop sound protocol. System/media keys are ignored. */
internal object HardwareKeys {
    fun kind(code: Int): Int? {
        if (code in KeyEvent.KEYCODE_A..KeyEvent.KEYCODE_Z) return KeyboardKeys.row(('a' + code - KeyEvent.KEYCODE_A).toString())
        if (code in KeyEvent.KEYCODE_0..KeyEvent.KEYCODE_9) return 43
        return when (code) {
            KeyEvent.KEYCODE_COMMA, KeyEvent.KEYCODE_PERIOD, KeyEvent.KEYCODE_SLASH -> 40
            KeyEvent.KEYCODE_SEMICOLON, KeyEvent.KEYCODE_APOSTROPHE -> 41
            KeyEvent.KEYCODE_LEFT_BRACKET, KeyEvent.KEYCODE_RIGHT_BRACKET -> 42
            KeyEvent.KEYCODE_MINUS, KeyEvent.KEYCODE_EQUALS -> 43
            KeyEvent.KEYCODE_TAB -> 17
            KeyEvent.KEYCODE_CAPS_LOCK -> 18
            KeyEvent.KEYCODE_SHIFT_LEFT, KeyEvent.KEYCODE_SHIFT_RIGHT -> 24
            KeyEvent.KEYCODE_CTRL_LEFT, KeyEvent.KEYCODE_CTRL_RIGHT, KeyEvent.KEYCODE_META_LEFT, KeyEvent.KEYCODE_META_RIGHT -> 25
            KeyEvent.KEYCODE_ALT_LEFT, KeyEvent.KEYCODE_ALT_RIGHT -> 26
            KeyEvent.KEYCODE_ENTER, KeyEvent.KEYCODE_NUMPAD_ENTER -> 22
            KeyEvent.KEYCODE_ESCAPE -> 23
            KeyEvent.KEYCODE_SPACE -> 44
            KeyEvent.KEYCODE_DEL -> 45
            KeyEvent.KEYCODE_DPAD_UP, KeyEvent.KEYCODE_DPAD_DOWN, KeyEvent.KEYCODE_DPAD_LEFT, KeyEvent.KEYCODE_DPAD_RIGHT,
            KeyEvent.KEYCODE_MOVE_HOME, KeyEvent.KEYCODE_MOVE_END, KeyEvent.KEYCODE_PAGE_UP, KeyEvent.KEYCODE_PAGE_DOWN,
            KeyEvent.KEYCODE_INSERT, KeyEvent.KEYCODE_FORWARD_DEL, KeyEvent.KEYCODE_GRAVE, KeyEvent.KEYCODE_BACKSLASH,
            in KeyEvent.KEYCODE_F1..KeyEvent.KEYCODE_F12, in KeyEvent.KEYCODE_NUMPAD_0..KeyEvent.KEYCODE_NUMPAD_9 -> 49
            else -> null
        }
    }
}
