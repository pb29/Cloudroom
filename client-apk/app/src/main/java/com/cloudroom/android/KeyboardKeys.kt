package com.cloudroom.android

/** Keeps only sound categories; labels and characters are never retained or transmitted. */
internal object KeyboardKeys {
    private fun name(label: CharSequence?): String? {
        val raw = label?.toString()?.takeIf { it.length <= 96 } ?: return null
        if (raw == " ") return "space"
        return (if (raw.trim().length == 1) raw.trim() else raw.substringBefore(',').trim()).lowercase(java.util.Locale.ROOT)
    }
    private fun controlName(label: CharSequence?): String? {
        var value = name(label) ?: return null
        for (suffix in listOf(" on", " off", " pressed", " 켜짐", " 꺼짐", " 눌림")) value = value.removeSuffix(suffix)
        return value.removeSuffix(" key").removeSuffix(" 키")
    }
    fun special(label: CharSequence?): Int? = when (controlName(label)) {
        "space", "spacebar", "space bar", "스페이스", "스페이스바", "공백", "띄어쓰기", "スペース", "空格" -> 44
        "delete", "backspace", "delete key", "지우기", "삭제", "백스페이스", "뒤로 삭제", "削除", "退格" -> 45
        "enter", "return", "enter key", "done", "next", "go", "search", "send", "엔터", "입력", "줄바꿈", "완료", "다음", "이동", "검색", "전송", "改行", "確定", "回车" -> 22
        "tab", "tab key", "탭" -> 17
        "caps lock", "capslock", "대문자 잠금" -> 18
        "shift", "shift off", "shift on", "shift locked", "시프트", "대문자", "소문자", "uppercase", "lowercase", "쌍자음", "쌍자음 해제", "double consonants", "double consonant", "大文字", "小文字" -> 24
        "ctrl", "control", "control key", "컨트롤", "제어" -> 25
        "alt", "alt gr", "altgr", "option", "알트", "옵션" -> 26
        "esc", "escape", "escape key", "이스케이프" -> 23
        else -> null
    }
    fun row(label: CharSequence?): Int? {
        var value = name(label)?.removeSuffix(" key")?.removeSuffix(" 키") ?: return null
        for (prefix in listOf("capital ", "uppercase ", "대문자 ")) if (value.startsWith(prefix)) value = value.removePrefix(prefix)
        when (value) {
            "comma", "쉼표", "period", "full stop", "마침표", "slash", "forward slash", "슬래시", "question mark" -> return 40
            "semicolon", "colon", "apostrophe", "quote", "quotation mark", "세미콜론", "콜론", "따옴표" -> return 41
            "left bracket", "right bracket", "open bracket", "close bracket", "left brace", "right brace", "대괄호" -> return 42
            "minus", "hyphen", "equal", "equals", "plus", "underscore", "exclamation mark", "at sign", "hash", "percent", "달러", "느낌표" -> return 43
        }
        val key = value.singleOrNull() ?: return null
        return when (key) {
            in "zxcvbnm,./<>?ㅋㅌㅊㅍㅠㅜㅡ" -> 40
            in "asdfghjkl;':\"ㅁㄴㅇㄹㅎㅗㅓㅏㅣ" -> 41
            in "qwertyuiop[]{}ㅂㅈㄷㄱㅅㅛㅕㅑㅐㅔㅃㅉㄸㄲㅆㅒㅖ" -> 42
            in "1234567890-=!@#$%^&*()_+" -> 43
            else -> null
        }
    }
    fun kind(label: CharSequence?): Int? = special(label) ?: row(label)
    fun output(kind: Int, randomRow: () -> Int = { (40..43).random() }): Int =
        if (kind == 49) randomRow() else kind
    data class Press(val click: Int, val hold: Int, val release: Int)
    fun press(kind: Int): Press? = when (kind) {
        0 -> Press(0, 11, 8)
        24 -> Press(24, 19, 46)
        25 -> Press(25, 20, 47)
        26 -> Press(26, 21, 48)
        else -> null
    }
}
