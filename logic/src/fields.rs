//! 입력 필드 검증과 실시간 정규화. (main.js promptDefinitions / promptValid / updatePrompt / submitPrompt / join-room 대응)
//!
//! 길이 단위 주의: JS의 `.length`와 `maxlength`는 UTF-16 코드 유닛, `Array.from` / `[...s]`는 코드 포인트다.
//! 각 함수 주석에 어느 쪽을 쓰는지 적어 두었다.

/// ID 입력칸 최대 길이 (maxlength, UTF-16 유닛).
pub const USERNAME_MAX: usize = 32;
/// 비밀번호 입력칸 최대 길이 (maxlength, UTF-16 유닛).
pub const PASSWORD_MAX: usize = 32;
/// 로그인/비밀번호 확인 단계의 검증 상한 (UTF-16 유닛).
pub const LOGIN_PASSWORD_MAX: usize = 128;
/// 사용자명 입력칸 최대 길이 (maxlength, UTF-16 유닛).
pub const HANDLE_MAX: usize = 16;
/// 별명 입력칸 최대 길이 (maxlength, UTF-16 유닛). 실제 검증 상한은 코드 포인트 128개.
pub const NICKNAME_INPUT_MAX_UNITS: usize = 512;
/// 별명 검증 상한 (코드 포인트, `Array.from(trimmed).length`).
pub const NICKNAME_MAX_CODE_POINTS: usize = 128;
/// 구름 코드 길이 (UTF-16 유닛, `code.length !== 6`).
pub const ROOM_CODE_LEN: usize = 6;

/// 프롬프트(입력 단계) 종류.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptStep {
    Username,
    Password,
    PasswordConfirm,
    Login,
    Handle,
    Nickname,
}

impl PromptStep {
    /// 입력칸 maxlength (UTF-16 유닛).
    pub fn max_len(self) -> usize {
        match self {
            Self::Username | Self::Password | Self::PasswordConfirm => 32,
            Self::Login => 128,
            Self::Handle => 16,
            Self::Nickname => 512,
        }
    }

    /// 입력칸 아래 기본 안내 문구.
    pub fn hint(self) -> &'static str {
        match self {
            Self::Username => "3~32자, 영문, 숫자, 밑줄, 마침표만 사용할 수 있습니다.",
            Self::Password => "8~32자, 영문과 숫자를 포함해야 하며 특수문자도 사용할 수 있습니다.",
            Self::PasswordConfirm => "입력한 비밀번호를 한 번 더 입력해주세요.",
            Self::Login => "계정 비밀번호를 입력해주세요.",
            Self::Handle => "3~16자, 영문, 숫자, 밑줄, 마침표만 사용할 수 있습니다.",
            Self::Nickname => "별명은 중복 설정 가능합니다.",
        }
    }
}

/// 필드 검증 오류.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FieldError {
    /// ID가 `[a-z0-9_.]{3,32}`이 아님.
    UsernameFormat,
    /// 비밀번호가 8~32 UTF-16 유닛이 아님.
    PasswordLength,
    /// 비밀번호에 ASCII 0x21~0x7e 밖의 문자가 있음.
    PasswordChars,
    /// 비밀번호에 영문 또는 숫자가 없음.
    PasswordWeak,
    /// 비밀번호 확인이 다름.
    PasswordMismatch,
    /// 비밀번호 확인 단계 입력이 비었거나 128 유닛 초과.
    ConfirmLength,
    /// 로그인 비밀번호가 비었거나 128 유닛 초과.
    LoginLength,
    /// 사용자명이 `[a-z0-9_.]{3,16}`이 아님.
    HandleFormat,
    /// 별명이 공백뿐이거나 비어 있음.
    NicknameEmpty,
    /// 별명이 코드 포인트 128개 초과.
    NicknameTooLong,
    /// 별명에 제어 문자 또는 방향 제어 문자가 있음.
    NicknameForbiddenChar,
    /// 구름 코드가 6자리(UTF-16 유닛)가 아님.
    RoomCodeLength,
}

impl FieldError {
    /// JS가 화면에 보이는 한국어 문구. (검증 실패 시 JS는 기본 안내 문구를 그대로 둔다. 그런 경우 그 안내 문구를 돌려준다.)
    pub fn message(self) -> &'static str {
        match self {
            Self::UsernameFormat => PromptStep::Username.hint(),
            Self::PasswordLength => PromptStep::Password.hint(),
            Self::PasswordChars => "비밀번호에 사용할 수 없는 문자가 있어요.",
            Self::PasswordWeak => "영문과 숫자를 포함해주세요.",
            Self::PasswordMismatch => "비밀번호가 일치하지 않아요.",
            Self::ConfirmLength => PromptStep::PasswordConfirm.hint(),
            Self::LoginLength => PromptStep::Login.hint(),
            Self::HandleFormat => PromptStep::Handle.hint(),
            Self::NicknameEmpty | Self::NicknameForbiddenChar => PromptStep::Nickname.hint(),
            Self::NicknameTooLong => "별명은 최대 128자까지 설정할 수 있습니다.",
            Self::RoomCodeLength => "구름 코드를 6자리로 입력해 주세요.",
        }
    }
}

/// UTF-16 코드 유닛 수 (JS `.length`).
pub fn utf16_len(s: &str) -> usize {
    s.encode_utf16().count()
}

/// 코드 포인트 수 (JS `Array.from(s).length`).
pub fn code_point_len(s: &str) -> usize {
    s.chars().count()
}

/// JS `String.prototype.trim`이 공백으로 보는 문자인지. (Rust `char::is_whitespace`와 다름: U+FEFF 포함, U+0085 제외)
pub fn is_js_whitespace(c: char) -> bool {
    matches!(c,
        '\u{0009}'..='\u{000D}' | '\u{0020}' | '\u{00A0}' | '\u{1680}'
        | '\u{2000}'..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}'
        | '\u{205F}' | '\u{3000}' | '\u{FEFF}')
}

/// JS `trim()` 동등.
pub fn js_trim(s: &str) -> &str {
    s.trim_matches(is_js_whitespace)
}

/// JS `trimEnd()` 동등.
pub fn js_trim_end(s: &str) -> &str {
    s.trim_end_matches(is_js_whitespace)
}

/// maxlength처럼 UTF-16 유닛 수가 `max`를 넘지 않게 앞에서 자른다. (서로게이트 쌍은 쪼개지 않음: 브라우저 붙여넣기 동작은 불확실)
pub fn clamp_utf16(s: &str, max: usize) -> &str {
    let mut units = 0;
    for (i, c) in s.char_indices() {
        units += c.len_utf16();
        if units > max {
            return &s[..i];
        }
    }
    s
}

fn is_id_char(c: char) -> bool {
    matches!(c, 'a'..='z' | '0'..='9' | '_' | '.')
}

/// 실시간 정규화. ID는 소문자화, 사용자명은 소문자화 후 허용 문자 외 제거, 나머지는 그대로. (updatePrompt)
pub fn normalize_live(step: PromptStep, raw: &str) -> String {
    match step {
        PromptStep::Username => raw.to_lowercase(),
        PromptStep::Handle => raw.to_lowercase().chars().filter(|&c| is_id_char(c)).collect(),
        _ => raw.to_string(),
    }
}

/// ID 검증: `/^[a-z0-9_.]{3,32}$/`. 허용 문자가 모두 ASCII라 글자 수 = UTF-16 유닛 수.
pub fn validate_username(value: &str) -> Result<(), FieldError> {
    let n = value.chars().count();
    if (3..=USERNAME_MAX).contains(&n) && value.chars().all(is_id_char) {
        Ok(())
    } else {
        Err(FieldError::UsernameFormat)
    }
}

/// 사용자명 검증: `/^[a-z0-9_.]{3,16}$/`.
pub fn validate_handle(value: &str) -> Result<(), FieldError> {
    let n = value.chars().count();
    if (3..=HANDLE_MAX).contains(&n) && value.chars().all(is_id_char) {
        Ok(())
    } else {
        Err(FieldError::HandleFormat)
    }
}

/// 비밀번호 입력 단계 검증 (promptValid): 길이만 본다. UTF-16 유닛 8~32.
pub fn validate_password_input(value: &str) -> Result<(), FieldError> {
    let n = utf16_len(value);
    if (8..=PASSWORD_MAX).contains(&n) {
        Ok(())
    } else {
        Err(FieldError::PasswordLength)
    }
}

/// 비밀번호 제출 검증: 길이, 출력 가능한 ASCII만, 영문+숫자 포함 순서로 검사한다. (submitPrompt)
pub fn validate_password_submit(value: &str) -> Result<(), FieldError> {
    validate_password_input(value)?;
    if value.is_empty() || !value.chars().all(|c| ('\u{21}'..='\u{7e}').contains(&c)) {
        return Err(FieldError::PasswordChars);
    }
    if !value.chars().any(|c| c.is_ascii_alphabetic()) || !value.chars().any(|c| c.is_ascii_digit()) {
        return Err(FieldError::PasswordWeak);
    }
    Ok(())
}

/// 비밀번호 확인 단계 입력 검증: 비어 있지 않고 128 유닛 이하 (UTF-16).
pub fn validate_confirm_input(value: &str) -> Result<(), FieldError> {
    let n = utf16_len(value);
    if n > 0 && n <= LOGIN_PASSWORD_MAX {
        Ok(())
    } else {
        Err(FieldError::ConfirmLength)
    }
}

/// 비밀번호 확인 제출 검증: 처음 입력한 비밀번호와 같아야 한다.
pub fn validate_confirm_match(value: &str, original: &str) -> Result<(), FieldError> {
    if value == original { Ok(()) } else { Err(FieldError::PasswordMismatch) }
}

/// 로그인 비밀번호 검증: 비어 있지 않고 128 유닛 이하 (UTF-16).
pub fn validate_login_password(value: &str) -> Result<(), FieldError> {
    let n = utf16_len(value);
    if n > 0 && n <= LOGIN_PASSWORD_MAX {
        Ok(())
    } else {
        Err(FieldError::LoginLength)
    }
}

/// 별명에 쓸 수 없는 문자: C0, DEL, C1 제어 문자와 U+202A~202E, U+2066~2069 방향 제어.
pub fn is_forbidden_nickname_char(c: char) -> bool {
    matches!(c, '\u{0000}'..='\u{001f}' | '\u{007f}'..='\u{009f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

/// 별명 검증. 성공하면 저장할 값(`trim()` 결과)을 돌려준다.
/// 길이는 코드 포인트 기준(trim 후), 금지 문자 검사는 trim 전 원본 전체에 한다. (JS 그대로)
pub fn validate_nickname(value: &str) -> Result<&str, FieldError> {
    let trimmed = js_trim(value);
    if trimmed.is_empty() {
        return Err(FieldError::NicknameEmpty);
    }
    if code_point_len(trimmed) > NICKNAME_MAX_CODE_POINTS {
        return Err(FieldError::NicknameTooLong);
    }
    if value.chars().any(is_forbidden_nickname_char) {
        return Err(FieldError::NicknameForbiddenChar);
    }
    Ok(trimmed)
}

/// 입력 중 입력칸 아래에 보이는 문구. 별명이 128 코드 포인트 이상이면 상한 안내, 아니면 기본 안내. (updatePrompt)
pub fn live_hint(step: PromptStep, value: &str) -> &'static str {
    if step == PromptStep::Nickname && code_point_len(js_trim(value)) >= NICKNAME_MAX_CODE_POINTS {
        FieldError::NicknameTooLong.message()
    } else {
        step.hint()
    }
}

/// 단계별 제출 가능 여부 판정 (promptValid). 확인 단계의 일치 검사는 제외.
pub fn validate_step(step: PromptStep, value: &str) -> Result<(), FieldError> {
    match step {
        PromptStep::Username => validate_username(value),
        PromptStep::Password => validate_password_input(value),
        PromptStep::PasswordConfirm => validate_confirm_input(value),
        PromptStep::Login => validate_login_password(value),
        PromptStep::Handle => validate_handle(value),
        PromptStep::Nickname => validate_nickname(value).map(|_| ()),
    }
}

/// 구름 코드 정규화: `trim().toUpperCase()`. 대문자화로 길이가 변할 수 있다(예: ß -> SS).
pub fn normalize_room_code(raw: &str) -> String {
    js_trim(raw).to_uppercase()
}

/// 구름 코드 검증: 정규화 후 UTF-16 유닛 6개여야 한다. 허용 문자 검사는 JS에 없다.
pub fn validate_room_code(raw: &str) -> Result<String, FieldError> {
    let code = normalize_room_code(raw);
    if utf16_len(&code) == ROOM_CODE_LEN { Ok(code) } else { Err(FieldError::RoomCodeLength) }
}

/// 쉼표 구분 단어 목록 파싱. 공백과 따옴표를 벗기고 빈 항목은 버린다. (main.js 인라인은 `split(",")`, txt 파일은 `'a', 'b'` 형식)
pub fn parse_word_list(src: &str) -> Vec<&str> {
    src.split(',')
        .map(|w| w.trim().trim_matches(|c| c == '\'' || c == '"').trim())
        .filter(|w| !w.is_empty())
        .collect()
}

/// 무작위 별명 재추첨 최대 횟수. (JS는 무한 루프지만 호출자 RNG가 고정값이면 멈추지 않으므로 상한을 둠)
const RANDOM_NICK_MAX_TRIES: usize = 1000;

/// 무작위 별명 `"형용사 동물"`. 현재 입력값과 같으면 다시 뽑는다(조합이 2개 이상일 때만).
/// `rand(n)`은 `0..n`의 값을 돌려줘야 한다. 형용사 -> 동물 순으로 호출한다. 목록이 비면 None (JS는 "undefined undefined").
pub fn random_nickname(
    adjectives: &[&str],
    animals: &[&str],
    current: &str,
    rand: &mut impl FnMut(usize) -> usize,
) -> Option<String> {
    if adjectives.is_empty() || animals.is_empty() {
        return None;
    }
    let can_differ = adjectives.len() * animals.len() > 1;
    let mut last = String::new();
    for _ in 0..RANDOM_NICK_MAX_TRIES {
        let a = adjectives.get(rand(adjectives.len()) % adjectives.len())?;
        let b = animals.get(rand(animals.len()) % animals.len())?;
        last = format!("{a} {b}");
        if !(last == current && can_differ) {
            return Some(last);
        }
    }
    Some(last)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn username_rules() {
        assert!(validate_username("abc").is_ok());
        assert!(validate_username("a_b.c9").is_ok());
        assert!(validate_username(&"a".repeat(32)).is_ok());
        assert_eq!(validate_username(&"a".repeat(33)), Err(FieldError::UsernameFormat));
        assert_eq!(validate_username("ab"), Err(FieldError::UsernameFormat));
        assert_eq!(validate_username("Abc"), Err(FieldError::UsernameFormat));
        assert_eq!(validate_username("a b"), Err(FieldError::UsernameFormat));
        assert_eq!(validate_username("abc\n"), Err(FieldError::UsernameFormat));
        assert_eq!(validate_username("가나다"), Err(FieldError::UsernameFormat));
        assert_eq!(validate_username(""), Err(FieldError::UsernameFormat));
    }

    #[test]
    fn username_live_lowercases_only() {
        assert_eq!(normalize_live(PromptStep::Username, "AbC_1 X"), "abc_1 x");
        // 켈빈 기호 K(U+212A)는 JS와 Rust 모두 'k'로 소문자화된다.
        assert_eq!(normalize_live(PromptStep::Username, "\u{212A}"), "k");
    }

    #[test]
    fn handle_live_strips_disallowed() {
        assert_eq!(normalize_live(PromptStep::Handle, "Ab-C_d.e 가!"), "abc_d.e");
        assert_eq!(normalize_live(PromptStep::Handle, "İ"), "i");
        assert_eq!(normalize_live(PromptStep::Nickname, "Ab C"), "Ab C");
        assert_eq!(normalize_live(PromptStep::Login, "Ab C"), "Ab C");
    }

    #[test]
    fn handle_rules() {
        assert!(validate_handle("abc").is_ok());
        assert!(validate_handle(&"a".repeat(16)).is_ok());
        assert_eq!(validate_handle(&"a".repeat(17)), Err(FieldError::HandleFormat));
        assert_eq!(validate_handle("ab"), Err(FieldError::HandleFormat));
        assert_eq!(validate_handle("A_b"), Err(FieldError::HandleFormat));
    }

    #[test]
    fn password_length_in_utf16_units() {
        assert!(validate_password_input("12345678").is_ok());
        assert_eq!(validate_password_input("1234567"), Err(FieldError::PasswordLength));
        assert!(validate_password_input(&"a".repeat(32)).is_ok());
        assert_eq!(validate_password_input(&"a".repeat(33)), Err(FieldError::PasswordLength));
        // 이모지 4개 = 8 유닛이라 길이는 통과한다 (이후 문자 검사에서 걸림)
        assert!(validate_password_input("😀😀😀😀").is_ok());
        assert_eq!(validate_password_submit("😀😀😀😀"), Err(FieldError::PasswordChars));
        // 한글 7자는 7 유닛
        assert_eq!(validate_password_input("가나다라마바사"), Err(FieldError::PasswordLength));
    }

    #[test]
    fn password_submit_rules() {
        assert!(validate_password_submit("abcd1234").is_ok());
        assert!(validate_password_submit("a1!@#$%^&*()_+~").is_ok());
        assert_eq!(validate_password_submit("abcd 1234"), Err(FieldError::PasswordChars));
        assert_eq!(validate_password_submit("abcd123가"), Err(FieldError::PasswordChars));
        assert_eq!(validate_password_submit("abcdefgh"), Err(FieldError::PasswordWeak));
        assert_eq!(validate_password_submit("12345678"), Err(FieldError::PasswordWeak));
        assert_eq!(validate_password_submit("!!!!!!!!"), Err(FieldError::PasswordWeak));
        assert_eq!(validate_password_submit("a1"), Err(FieldError::PasswordLength));
    }

    #[test]
    fn confirm_and_login() {
        assert!(validate_confirm_input("x").is_ok());
        assert_eq!(validate_confirm_input(""), Err(FieldError::ConfirmLength));
        assert!(validate_confirm_input(&"x".repeat(128)).is_ok());
        assert_eq!(validate_confirm_input(&"x".repeat(129)), Err(FieldError::ConfirmLength));
        assert!(validate_login_password("가").is_ok());
        assert_eq!(validate_login_password(""), Err(FieldError::LoginLength));
        assert_eq!(validate_login_password(&"x".repeat(129)), Err(FieldError::LoginLength));
        assert!(validate_confirm_match("a", "a").is_ok());
        assert_eq!(validate_confirm_match("a", "b"), Err(FieldError::PasswordMismatch));
    }

    #[test]
    fn nickname_rules() {
        assert_eq!(validate_nickname("  별명  "), Ok("별명"));
        assert_eq!(validate_nickname("   "), Err(FieldError::NicknameEmpty));
        assert_eq!(validate_nickname(""), Err(FieldError::NicknameEmpty));
        assert!(validate_nickname(&"가".repeat(128)).is_ok());
        assert_eq!(validate_nickname(&"가".repeat(129)), Err(FieldError::NicknameTooLong));
        // 코드 포인트 기준: 이모지(UTF-16 2유닛) 128개도 통과
        assert!(validate_nickname(&"😀".repeat(128)).is_ok());
        assert_eq!(validate_nickname(&"😀".repeat(129)), Err(FieldError::NicknameTooLong));
        // trim 후 길이를 센다
        assert!(validate_nickname(&format!("  {}  ", "a".repeat(128))).is_ok());
    }

    #[test]
    fn nickname_forbidden_chars() {
        for c in ['\u{0}', '\u{1f}', '\u{7f}', '\u{85}', '\u{9f}', '\u{202a}', '\u{202e}', '\u{2066}', '\u{2069}', '\n', '\t'] {
            let v = format!("a{c}b");
            assert_eq!(validate_nickname(&v), Err(FieldError::NicknameForbiddenChar), "{c:?}");
        }
        // 경계 바로 밖은 허용: U+00A0, U+2028, U+2029, U+202F, U+2065, U+206A, U+200E(LRM)
        for c in ['\u{a0}', '\u{2028}', '\u{202f}', '\u{2065}', '\u{206a}', '\u{200e}'] {
            assert!(validate_nickname(&format!("a{c}b")).is_ok(), "{c:?}");
        }
        // 금지 문자 검사는 trim 전 값에 한다: 앞뒤 개행은 trim돼도 거부된다 (JS 그대로)
        assert_eq!(validate_nickname("\nabc"), Err(FieldError::NicknameForbiddenChar));
        assert_eq!(validate_nickname("abc\u{0}"), Err(FieldError::NicknameForbiddenChar));
    }

    #[test]
    fn js_trim_differs_from_rust_trim() {
        assert_eq!(js_trim("\u{feff}a\u{feff}"), "a"); // Rust trim()은 FEFF를 안 벗긴다
        assert_eq!(js_trim("\u{85}a\u{85}"), "\u{85}a\u{85}"); // Rust trim()은 U+0085를 벗긴다
        assert_eq!(js_trim("\u{3000}\u{a0} a \u{2028}"), "a");
        assert_eq!(js_trim_end(" a b  \u{feff}"), " a b");
        assert_eq!(validate_nickname("\u{feff}"), Err(FieldError::NicknameEmpty));
    }

    #[test]
    fn live_hint_switches_at_128() {
        assert_eq!(live_hint(PromptStep::Nickname, &"a".repeat(127)), "별명은 중복 설정 가능합니다.");
        assert_eq!(live_hint(PromptStep::Nickname, &"a".repeat(128)), "별명은 최대 128자까지 설정할 수 있습니다.");
        assert_eq!(live_hint(PromptStep::Nickname, &format!(" {} ", "a".repeat(127))), "별명은 중복 설정 가능합니다.");
        assert_eq!(live_hint(PromptStep::Username, &"a".repeat(500)), PromptStep::Username.hint());
    }

    #[test]
    fn validate_step_dispatch() {
        assert!(validate_step(PromptStep::Username, "abc").is_ok());
        assert!(validate_step(PromptStep::Password, "abcd1234").is_ok());
        assert!(validate_step(PromptStep::PasswordConfirm, "x").is_ok());
        assert!(validate_step(PromptStep::Login, "x").is_ok());
        assert!(validate_step(PromptStep::Handle, "abc").is_ok());
        assert!(validate_step(PromptStep::Nickname, "x").is_ok());
        assert!(validate_step(PromptStep::Nickname, " ").is_err());
    }

    #[test]
    fn max_lengths_and_clamp() {
        assert_eq!(PromptStep::Username.max_len(), 32);
        assert_eq!(PromptStep::Password.max_len(), 32);
        assert_eq!(PromptStep::PasswordConfirm.max_len(), 32);
        assert_eq!(PromptStep::Login.max_len(), 128);
        assert_eq!(PromptStep::Handle.max_len(), 16);
        assert_eq!(PromptStep::Nickname.max_len(), 512);
        assert_eq!(clamp_utf16("abcdef", 3), "abc");
        assert_eq!(clamp_utf16("가나다", 2), "가나");
        assert_eq!(clamp_utf16("a😀b", 2), "a"); // 이모지는 2유닛이라 쪼개지 않고 버림
        assert_eq!(clamp_utf16("a😀b", 3), "a😀");
        assert_eq!(clamp_utf16("abc", 10), "abc");
    }

    #[test]
    fn messages_match_js() {
        assert_eq!(FieldError::PasswordChars.message(), "비밀번호에 사용할 수 없는 문자가 있어요.");
        assert_eq!(FieldError::PasswordWeak.message(), "영문과 숫자를 포함해주세요.");
        assert_eq!(FieldError::PasswordMismatch.message(), "비밀번호가 일치하지 않아요.");
        assert_eq!(FieldError::RoomCodeLength.message(), "구름 코드를 6자리로 입력해 주세요.");
        assert_eq!(FieldError::UsernameFormat.message(), "3~32자, 영문, 숫자, 밑줄, 마침표만 사용할 수 있습니다.");
        assert_eq!(FieldError::HandleFormat.message(), "3~16자, 영문, 숫자, 밑줄, 마침표만 사용할 수 있습니다.");
        assert_eq!(FieldError::PasswordLength.message(), "8~32자, 영문과 숫자를 포함해야 하며 특수문자도 사용할 수 있습니다.");
        assert_eq!(FieldError::LoginLength.message(), "계정 비밀번호를 입력해주세요.");
        assert_eq!(FieldError::ConfirmLength.message(), "입력한 비밀번호를 한 번 더 입력해주세요.");
        assert_eq!(FieldError::NicknameEmpty.message(), "별명은 중복 설정 가능합니다.");
        assert_eq!(FieldError::NicknameForbiddenChar.message(), "별명은 중복 설정 가능합니다.");
        assert_eq!(FieldError::NicknameTooLong.message(), "별명은 최대 128자까지 설정할 수 있습니다.");
    }

    #[test]
    fn room_code() {
        assert_eq!(validate_room_code("abc123"), Ok("ABC123".to_string()));
        assert_eq!(validate_room_code("  abc123 \n"), Ok("ABC123".to_string()));
        assert_eq!(validate_room_code("abc12"), Err(FieldError::RoomCodeLength));
        assert_eq!(validate_room_code("abc1234"), Err(FieldError::RoomCodeLength));
        assert_eq!(validate_room_code(""), Err(FieldError::RoomCodeLength));
        // 허용 문자 검사는 JS에 없다 (서버가 거른다): 한글 6자도 통과
        assert_eq!(validate_room_code("가나다라마바"), Ok("가나다라마바".to_string()));
        // 대문자화로 길이가 바뀐다: ß -> SS 이므로 "ßabcd"(5) -> "SSABCD"(6)
        assert_eq!(validate_room_code("ßabcd"), Ok("SSABCD".to_string()));
        // UTF-16 기준: 이모지 3개 = 6유닛
        assert!(validate_room_code("😀😀😀").is_ok());
        // 내부 공백은 그대로 둔다
        assert_eq!(validate_room_code("ab cd1"), Ok("AB CD1".to_string()));
    }

    #[test]
    fn word_list_parsing() {
        assert_eq!(parse_word_list("a,b,c"), vec!["a", "b", "c"]);
        assert_eq!(parse_word_list("'가냘픈', '가엾은'\n"), vec!["가냘픈", "가엾은"]);
        assert_eq!(parse_word_list("\"x\" , ,y,"), vec!["x", "y"]);
        assert!(parse_word_list("").is_empty());
    }

    #[test]
    fn random_nickname_uses_indices() {
        let adj = ["빠른", "느린", "큰"];
        let ani = ["고양이", "강아지"];
        let mut calls = Vec::new();
        let mut rng = |n: usize| {
            calls.push(n);
            1
        };
        assert_eq!(random_nickname(&adj, &ani, "", &mut rng), Some("느린 강아지".to_string()));
        assert_eq!(calls, vec![3, 2]); // 형용사 -> 동물 순서
    }

    #[test]
    fn random_nickname_rerolls_on_duplicate() {
        let adj = ["a", "b"];
        let ani = ["x"];
        let mut seq = [0usize, 0, 1, 0].into_iter();
        let mut rng = |_n: usize| seq.next().unwrap_or(0);
        // 첫 추첨 "a x" == 현재값 -> 다시 뽑아 "b x"
        assert_eq!(random_nickname(&adj, &ani, "a x", &mut rng), Some("b x".to_string()));
    }

    #[test]
    fn random_nickname_single_combo_and_empty() {
        let mut rng = |_n: usize| 0;
        assert_eq!(random_nickname(&["a"], &["x"], "a x", &mut rng), Some("a x".to_string()));
        assert_eq!(random_nickname(&[], &["x"], "", &mut rng), None);
        assert_eq!(random_nickname(&["a"], &[], "", &mut rng), None);
    }

    #[test]
    fn random_nickname_constant_rng_terminates() {
        let mut rng = |_n: usize| 0;
        assert_eq!(random_nickname(&["a", "b"], &["x"], "a x", &mut rng), Some("a x".to_string()));
    }

    #[test]
    fn random_nickname_out_of_range_rng_is_safe() {
        let mut rng = |_n: usize| 999;
        assert!(random_nickname(&["a", "b"], &["x", "y", "z"], "", &mut rng).is_some());
    }

    #[test]
    fn random_nickname_passes_own_validation() {
        let adj = parse_word_list("'가냘픈', '푸른'");
        let ani = parse_word_list("'고양이', '뱀'");
        let mut i = 0;
        let mut rng = |n: usize| {
            i += 1;
            i % n
        };
        let nick = random_nickname(&adj, &ani, "", &mut rng).unwrap_or_default();
        assert!(validate_nickname(&nick).is_ok());
    }
}
