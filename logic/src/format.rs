//! 표시용 문구와 매핑. (main.js homeMarkup 인사말, formatClock/formatChatTime, soundKindName, 서버 오류 메시지 대응)
//!
//! 시계와 시간대는 쓰지 않는다. 호출자가 로컬 날짜/시간 조각을 넘긴다.

use std::borrow::Cow;

/// 로컬 날짜와 시각 조각.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalDateTime {
    /// 연 (JS `getFullYear`, 0 채우기 없음).
    pub year: i32,
    /// 월 1~12 (JS `getMonth() + 1`).
    pub month: u32,
    /// 일 1~31.
    pub day: u32,
    /// 시 0~23.
    pub hour: u32,
    /// 분 0~59.
    pub minute: u32,
}

/// 시각별 인사말: 5~11시 아침, 12~17시 오후, 18~21시 저녁, 그 외 밤. 범위 밖 값도 "밤" (JS 그대로).
pub fn greeting(hour: u32) -> &'static str {
    if (5..12).contains(&hour) {
        "좋은 아침이에요"
    } else if (12..18).contains(&hour) {
        "좋은 오후예요"
    } else if (18..22).contains(&hour) {
        "좋은 저녁이에요"
    } else {
        "좋은 밤이에요"
    }
}

/// 시계 문구 (formatClock). 24시간제는 `HH:MM`, 아니면 `오전/오후 H:MM` (12시간제 시는 0 채움 없음, 0시와 12시는 12).
pub fn format_clock(dt: &LocalDateTime, use_24h: bool) -> String {
    if use_24h {
        return format!("{:02}:{:02}", dt.hour, dt.minute);
    }
    let half = if dt.hour < 12 { "오전" } else { "오후" };
    let h12 = match dt.hour % 12 {
        0 => 12,
        h => h,
    };
    format!("{half} {h12}:{:02}", dt.minute)
}

/// 민 달력 일수 (1970-01-01 기준). Howard Hinnant의 days_from_civil.
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (i64::from(month) + 9) % 12;
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// 1970-01-01부터 센 날수를 (연, 월, 일)로 바꾼다. Howard Hinnant의 civil_from_days.
fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    ((yoe + era * 400 + i64::from(month <= 2)) as i32, month as u32, day as u32)
}

/// 유닉스 시각(초)에 시간대 차이(초)를 더한 로컬 날짜의 번호 (1970-01-01부터 센 날수).
pub fn local_day(seconds: i64, offset_seconds: i64) -> i64 {
    (seconds + offset_seconds).div_euclid(86_400)
}

/// 유닉스 시각(초)에 시간대 차이(초)를 더한 로컬 날짜와 시각.
pub fn local_time(seconds: i64, offset_seconds: i64) -> LocalDateTime {
    let (year, month, day) = civil_from_days(local_day(seconds, offset_seconds));
    let of_day = (seconds + offset_seconds).rem_euclid(86_400);
    LocalDateTime { year, month, day, hour: (of_day / 3600) as u32, minute: (of_day % 3600 / 60) as u32 }
}

/// `now`가 `msg`보다 며칠 뒤인지 (달력 날짜 기준). JS의 `Math.round(자정 차이 / 86400000)`와 같고, 일광절약 전환일에도 같다.
pub fn day_diff(now: &LocalDateTime, msg: &LocalDateTime) -> i64 {
    days_from_civil(now.year, now.month, now.day) - days_from_civil(msg.year, msg.month, msg.day)
}

/// 채팅 시각 문구 (formatChatTime): 오늘(또는 미래)은 시계만, 1일 전 `어제 ..`, 2일 전 `그저께 ..`, 그 이전은 `YYYY-MM-DD ..`.
/// 미래 날짜(`days < 0`)도 시계만 보인다 (JS 그대로). 연도는 0 채움 없이 그대로 출력.
pub fn format_chat_time(msg: &LocalDateTime, now: &LocalDateTime, use_24h: bool) -> String {
    let clock = format_clock(msg, use_24h);
    match day_diff(now, msg) {
        d if d <= 0 => clock,
        1 => format!("어제 {clock}"),
        2 => format!("그저께 {clock}"),
        _ => format!("{}-{:02}-{:02} {clock}", msg.year, msg.month, msg.day),
    }
}

/// 소리 종류 번호 -> 소리 이름 (soundKindName). 목록에 없으면 None (JS는 undefined라 재생하지 않음).
pub fn sound_kind_name(kind: i64) -> Option<&'static str> {
    Some(match kind {
        0 => "left",
        1 => "middle",
        2 => "wheel",
        3 => "right",
        4 => "side_back",
        5 => "side_forward",
        8 => "left_release",
        9 => "middle_release",
        10 => "right_release",
        11 => "left_hold",
        12 => "middle_hold",
        13 => "right_hold",
        16 => "key_normal",
        17 => "mod_tab",
        18 => "mod_caps",
        19 => "mod_shift_hold",
        20 => "mod_ctrl_hold",
        21 => "mod_alt_hold",
        22 => "mod_enter",
        23 => "mod_escape",
        24 => "mod_shift",
        25 => "mod_ctrl",
        26 => "mod_alt",
        32 => "pen_tap",
        33 => "pen_stroke",
        40 => "alpha_R1",
        41 => "alpha_R2",
        42 => "alpha_R3",
        43 => "alpha_R4",
        44 => "mod_space",
        45 => "mod_backspace",
        46 => "mod_shift_release",
        47 => "mod_ctrl_release",
        48 => "mod_alt_release",
        49 => "alpha_fallback",
        _ => return None,
    })
}

/// 세션 `error` 메시지 코드 -> 사용자 문구 (handleSessionMessage). 모르는 코드는 일반 문구.
pub fn session_error_message(code: &str) -> &'static str {
    match code {
        "not_found" => "구름을 찾지 못했습니다.",
        "room_full" => "구름이 가득 찼습니다.",
        "already_in_room" => "이미 구름에 참가 중입니다.",
        "server_full" => "서버가 가득 찼습니다.",
        "no_public_rooms" => "공개된 구름을 찾을 수 없어요.",
        _ => "참가하지 못했습니다.",
    }
}

/// 재연결 중 서버가 error를 보냈을 때 문구.
pub const RECONNECT_ROOM_CLOSED: &str = "구름이 닫혀 다시 연결하지 못했어요.";
/// 재연결 중 401일 때 문구.
pub const RECONNECT_AUTH_EXPIRED: &str = "로그인 인증이 만료되어 구름에 다시 연결할 수 없습니다.";
/// 입장 응답을 기다리는 동안 보이는 문구.
pub const WAITING_FOR_ROOM: &str = "구름 생성 응답을 기다리는 중...";
/// 입장 응답이 15초 안에 안 왔을 때 문구.
pub const ROOM_ACK_TIMEOUT: &str = "서버가 구름 생성 응답을 보내지 않았습니다.";

/// 연결 실패 사유 -> 문구 (connectSession, 재연결 중이 아니고 서버에 닿는 경우). 401이면 인증 만료, 아니면 사유를 괄호에 담는다.
/// 서버 도달 여부(`serverReachable`)와 `websocket_http_` 접두 분기는 I/O라 호출자가 정한다.
pub fn connect_error_message(reason: &str) -> String {
    if reason.contains("websocket_http_401") {
        "로그인 인증이 만료되어 구름에 연결할 수 없습니다.".to_string()
    } else {
        format!("서버에 연결하지 못했습니다. ({reason})")
    }
}

/// 로그인/가입 프롬프트의 서버 오류 코드 -> 문구 (submitPrompt catch). 로그인 단계 `invalid_credentials`에 `attempts`가 있으면
/// `(시도/최대)`를 보인다 (`max`가 없거나 0이면 5). 모르는 코드는 코드 문자열 그대로, 코드가 비면 일반 문구.
pub fn prompt_error_message<'a>(is_login_step: bool, code: &'a str, attempts: Option<i64>, max: Option<i64>) -> Cow<'a, str> {
    if is_login_step
        && code == "invalid_credentials"
        && let Some(a) = attempts.filter(|&a| a != 0)
    {
        let m = max.filter(|&m| m != 0).unwrap_or(5);
        return Cow::Owned(format!("비밀번호가 올바르지 않습니다. ({a}/{m})"));
    }
    let known = match code {
        "username_taken" => "이미 사용 중인 ID입니다.",
        "invalid_username" => "ID 형식이 올바르지 않습니다.",
        "invalid_password" => "비밀번호는 8~32자의 영문, 숫자, 특수문자만 사용할 수 있어요.",
        "weak_password" => "영문과 숫자를 포함해주세요.",
        "handle_taken" => "사용할 수 없는 사용자명입니다.",
        "invalid_handle" => "사용자명 형식이 올바르지 않습니다.",
        "invalid_credentials" => "ID 또는 비밀번호가 올바르지 않습니다.",
        "rate_limited" => "요청이 너무 많습니다. 잠시 후 다시 시도해주세요.",
        "unauthorized" => "로그인이 만료되었어요. 다시 로그인해주세요.",
        "" => "요청을 처리하지 못했습니다.",
        other => return Cow::Borrowed(other),
    };
    Cow::Borrowed(known)
}

/// 로그인 잠금 안내 (lockHint). 남은 시간이 1시간 이상이면 "1시간", 아니면 올림한 분. 최소 1초로 본다.
pub fn login_lock_hint(remaining_ms: i64) -> String {
    let seconds = (remaining_ms + 999).div_euclid(1000).max(1);
    let label = if seconds >= 3600 { "1시간".to_string() } else { format!("{}분", (seconds + 59) / 60) };
    format!("비밀번호를 너무 많이 틀렸습니다. {label} 뒤 다시 시도해주세요.")
}

/// 지난 시간 문구 (formatElapsed, main.js L1537). 0인 시간은 빼고, 분은 시간이 있으면 0이어도 적는다.
pub fn format_elapsed(seconds: i64) -> String {
    let total = seconds.max(0);
    let (hours, minutes, rest) = (total / 3600, total % 3600 / 60, total % 60);
    let mut parts = Vec::new();
    if hours > 0 {
        parts.push(format!("{hours}시간"));
    }
    if hours > 0 || minutes > 0 {
        parts.push(format!("{minutes}분"));
    }
    parts.push(format!("{rest}초"));
    parts.join(" ")
}

/// 날짜와 시각 문구 `YYYY.MM.DD HH:MM:SS` (formatDateTime, main.js L1532). 초는 따로 받는다.
pub fn format_date_time(dt: &LocalDateTime, second: u32) -> String {
    format!("{}.{:02}.{:02} {:02}:{:02}:{:02}", dt.year, dt.month, dt.day, dt.hour, dt.minute, second)
}

/// 개발 빌드 해시에 커서를 올렸을 때의 두 줄 (bindBuildTip, main.js L1549): 얼마 전에 빌드했는지와 빌드한 시각.
pub fn build_tip_text(elapsed_seconds: i64, built: &LocalDateTime, second: u32) -> String {
    format!("{} 전 빌드\n{}", format_elapsed(elapsed_seconds), format_date_time(built, second))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dt(year: i32, month: u32, day: u32, hour: u32, minute: u32) -> LocalDateTime {
        LocalDateTime { year, month, day, hour, minute }
    }

    #[test]
    fn days_become_calendar_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        // 윤년의 2월 29일과 그다음 날.
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
        assert_eq!(civil_from_days(19_783), (2024, 3, 1));
    }

    #[test]
    fn offset_can_move_the_date() {
        // 2026-03-01 16:30 UTC는 한국 시각으로 다음 날 01:30이다.
        let utc = 20_513 * 86_400 + 16 * 3600 + 30 * 60;
        let t = local_time(utc, 0);
        assert_eq!((t.year, t.month, t.day, t.hour, t.minute), (2026, 3, 1, 16, 30));
        let t = local_time(utc, 9 * 3600);
        assert_eq!((t.year, t.month, t.day, t.hour, t.minute), (2026, 3, 2, 1, 30));
        assert_eq!((local_day(utc, 0), local_day(utc, 9 * 3600)), (20_513, 20_514));
    }

    #[test]
    fn greeting_boundaries() {
        let cases = [
            (0, "좋은 밤이에요"), (4, "좋은 밤이에요"), (5, "좋은 아침이에요"), (11, "좋은 아침이에요"),
            (12, "좋은 오후예요"), (17, "좋은 오후예요"), (18, "좋은 저녁이에요"), (21, "좋은 저녁이에요"),
            (22, "좋은 밤이에요"), (23, "좋은 밤이에요"), (99, "좋은 밤이에요"),
        ];
        for (h, want) in cases {
            assert_eq!(greeting(h), want, "hour {h}");
        }
    }

    #[test]
    fn clock_12h() {
        assert_eq!(format_clock(&dt(2026, 1, 1, 0, 5), false), "오전 12:05");
        assert_eq!(format_clock(&dt(2026, 1, 1, 9, 0), false), "오전 9:00");
        assert_eq!(format_clock(&dt(2026, 1, 1, 11, 59), false), "오전 11:59");
        assert_eq!(format_clock(&dt(2026, 1, 1, 12, 0), false), "오후 12:00");
        assert_eq!(format_clock(&dt(2026, 1, 1, 13, 7), false), "오후 1:07");
        assert_eq!(format_clock(&dt(2026, 1, 1, 23, 59), false), "오후 11:59");
    }

    #[test]
    fn clock_24h() {
        assert_eq!(format_clock(&dt(2026, 1, 1, 0, 5), true), "00:05");
        assert_eq!(format_clock(&dt(2026, 1, 1, 9, 0), true), "09:00");
        assert_eq!(format_clock(&dt(2026, 1, 1, 23, 59), true), "23:59");
    }

    #[test]
    fn day_diff_calendar() {
        assert_eq!(day_diff(&dt(2026, 3, 1, 0, 0), &dt(2026, 2, 28, 23, 59)), 1);
        assert_eq!(day_diff(&dt(2024, 3, 1, 0, 0), &dt(2024, 2, 28, 12, 0)), 2); // 윤년
        assert_eq!(day_diff(&dt(2027, 1, 1, 0, 0), &dt(2026, 12, 31, 23, 59)), 1);
        assert_eq!(day_diff(&dt(2026, 11, 11, 8, 0), &dt(2026, 11, 11, 7, 0)), 0);
        assert_eq!(day_diff(&dt(2026, 11, 11, 8, 0), &dt(2026, 11, 12, 7, 0)), -1);
        assert_eq!(day_diff(&dt(2026, 1, 1, 0, 0), &dt(2025, 1, 1, 0, 0)), 365);
        assert_eq!(day_diff(&dt(1970, 1, 2, 0, 0), &dt(1970, 1, 1, 0, 0)), 1);
    }

    #[test]
    fn chat_time_labels() {
        let now = dt(2026, 11, 11, 15, 30);
        assert_eq!(format_chat_time(&dt(2026, 11, 11, 9, 5), &now, false), "오전 9:05");
        assert_eq!(format_chat_time(&dt(2026, 11, 11, 15, 30), &now, true), "15:30");
        assert_eq!(format_chat_time(&dt(2026, 11, 10, 23, 59), &now, false), "어제 오후 11:59");
        assert_eq!(format_chat_time(&dt(2026, 11, 10, 0, 0), &now, true), "어제 00:00");
        assert_eq!(format_chat_time(&dt(2026, 11, 9, 8, 15), &now, false), "그저께 오전 8:15");
        assert_eq!(format_chat_time(&dt(2026, 11, 8, 8, 15), &now, false), "2026-11-08 오전 8:15");
        assert_eq!(format_chat_time(&dt(2025, 1, 2, 18, 0), &now, true), "2025-01-02 18:00");
    }

    #[test]
    fn chat_time_across_month_and_year() {
        let now = dt(2026, 1, 1, 0, 10);
        assert_eq!(format_chat_time(&dt(2025, 12, 31, 23, 50), &now, true), "어제 23:50");
        assert_eq!(format_chat_time(&dt(2025, 12, 30, 23, 50), &now, true), "그저께 23:50");
        assert_eq!(format_chat_time(&dt(2025, 12, 29, 23, 50), &now, true), "2025-12-29 23:50");
    }

    #[test]
    fn chat_time_future_shows_clock_only() {
        let now = dt(2026, 11, 11, 15, 30);
        assert_eq!(format_chat_time(&dt(2026, 11, 12, 1, 0), &now, true), "01:00");
        assert_eq!(format_chat_time(&dt(2030, 1, 1, 13, 0), &now, false), "오후 1:00");
    }

    #[test]
    fn chat_time_year_not_padded() {
        let now = dt(2026, 1, 1, 0, 0);
        assert_eq!(format_chat_time(&dt(999, 1, 2, 0, 0), &now, true), "999-01-02 00:00");
    }

    #[test]
    fn sound_names() {
        assert_eq!(sound_kind_name(0), Some("left"));
        assert_eq!(sound_kind_name(5), Some("side_forward"));
        assert_eq!(sound_kind_name(16), Some("key_normal"));
        assert_eq!(sound_kind_name(40), Some("alpha_R1"));
        assert_eq!(sound_kind_name(48), Some("mod_alt_release"));
        assert_eq!(sound_kind_name(49), Some("alpha_fallback"));
        for k in [6, 7, 14, 15, 27, 31, 34, 39, 50, -1, 1000] {
            assert_eq!(sound_kind_name(k), None, "{k}");
        }
        let total = (-5..100).filter(|&k| sound_kind_name(k).is_some()).count();
        assert_eq!(total, 35);
    }

    #[test]
    fn session_errors() {
        assert_eq!(session_error_message("not_found"), "구름을 찾지 못했습니다.");
        assert_eq!(session_error_message("room_full"), "구름이 가득 찼습니다.");
        assert_eq!(session_error_message("already_in_room"), "이미 구름에 참가 중입니다.");
        assert_eq!(session_error_message("server_full"), "서버가 가득 찼습니다.");
        assert_eq!(session_error_message("no_public_rooms"), "공개된 구름을 찾을 수 없어요.");
        assert_eq!(session_error_message("whatever"), "참가하지 못했습니다.");
        assert_eq!(session_error_message(""), "참가하지 못했습니다.");
    }

    #[test]
    fn connect_errors() {
        assert_eq!(connect_error_message("websocket_http_401"), "로그인 인증이 만료되어 구름에 연결할 수 없습니다.");
        assert_eq!(connect_error_message("x websocket_http_401 y"), "로그인 인증이 만료되어 구름에 연결할 수 없습니다.");
        assert_eq!(connect_error_message("websocket_http_503"), "서버에 연결하지 못했습니다. (websocket_http_503)");
    }

    #[test]
    fn prompt_errors() {
        assert_eq!(prompt_error_message(false, "username_taken", None, None), "이미 사용 중인 ID입니다.");
        assert_eq!(prompt_error_message(false, "handle_taken", None, None), "사용할 수 없는 사용자명입니다.");
        assert_eq!(prompt_error_message(true, "invalid_credentials", None, None), "ID 또는 비밀번호가 올바르지 않습니다.");
        assert_eq!(prompt_error_message(true, "invalid_credentials", Some(2), Some(5)), "비밀번호가 올바르지 않습니다. (2/5)");
        assert_eq!(prompt_error_message(true, "invalid_credentials", Some(2), None), "비밀번호가 올바르지 않습니다. (2/5)");
        assert_eq!(prompt_error_message(true, "invalid_credentials", Some(0), Some(5)), "ID 또는 비밀번호가 올바르지 않습니다.");
        assert_eq!(prompt_error_message(false, "invalid_credentials", Some(2), Some(5)), "ID 또는 비밀번호가 올바르지 않습니다.");
        assert_eq!(prompt_error_message(false, "rate_limited", None, None), "요청이 너무 많습니다. 잠시 후 다시 시도해주세요.");
        assert_eq!(prompt_error_message(false, "unauthorized", None, None), "로그인이 만료되었어요. 다시 로그인해주세요.");
        assert_eq!(prompt_error_message(false, "weak_password", None, None), "영문과 숫자를 포함해주세요.");
        assert_eq!(prompt_error_message(false, "invalid_password", None, None), "비밀번호는 8~32자의 영문, 숫자, 특수문자만 사용할 수 있어요.");
        assert_eq!(prompt_error_message(false, "invalid_username", None, None), "ID 형식이 올바르지 않습니다.");
        assert_eq!(prompt_error_message(false, "invalid_handle", None, None), "사용자명 형식이 올바르지 않습니다.");
        assert_eq!(prompt_error_message(false, "something_else", None, None), "something_else");
        assert_eq!(prompt_error_message(false, "", None, None), "요청을 처리하지 못했습니다.");
    }

    #[test]
    fn lock_hint() {
        let p = "비밀번호를 너무 많이 틀렸습니다.";
        assert_eq!(login_lock_hint(180_000), format!("{p} 3분 뒤 다시 시도해주세요."));
        assert_eq!(login_lock_hint(180_001), format!("{p} 4분 뒤 다시 시도해주세요."));
        assert_eq!(login_lock_hint(1), format!("{p} 1분 뒤 다시 시도해주세요."));
        assert_eq!(login_lock_hint(-500), format!("{p} 1분 뒤 다시 시도해주세요."));
        assert_eq!(login_lock_hint(3_599_000), format!("{p} 60분 뒤 다시 시도해주세요."));
        assert_eq!(login_lock_hint(3_600_000), format!("{p} 1시간 뒤 다시 시도해주세요."));
        assert_eq!(login_lock_hint(7_200_000), format!("{p} 1시간 뒤 다시 시도해주세요."));
    }

    #[test]
    fn elapsed_drops_leading_zero_units() {
        assert_eq!(format_elapsed(-5), "0초");
        assert_eq!(format_elapsed(59), "59초");
        assert_eq!(format_elapsed(60), "1분 0초");
        assert_eq!(format_elapsed(3600), "1시간 0분 0초");
        assert_eq!(format_elapsed(3725), "1시간 2분 5초");
    }

    #[test]
    fn build_tip_has_two_lines() {
        assert_eq!(format_date_time(&dt(2026, 3, 7, 9, 5), 4), "2026.03.07 09:05:04");
        assert_eq!(build_tip_text(125, &dt(2026, 11, 11, 23, 30), 0), "2분 5초 전 빌드\n2026.11.11 23:30:00");
    }
}
