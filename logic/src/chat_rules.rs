//! 채팅 입력 규칙: 로컬 전송 제한, "진정하세요" 말풍선 상태, 입력창 규칙, 닉네임 말줄임.
//! (main.js CHAT_* 상수, sendChat, noteChatBlocked, setCalm, resetChatCooldown, chat_blocked 처리, autosizeChatInput, fitChatNicks 대응)

use crate::fields::{clamp_utf16, js_trim, js_trim_end};

/// 차단 시 기본 쿨다운 (ms).
pub const CHAT_COOLDOWN_MS: i64 = 5000;
/// 윈도우 안에서 허용하는 최대 전송 수.
pub const CHAT_BURST_COUNT: usize = 10;
/// 전송 수를 세는 윈도우 (ms).
pub const CHAT_WINDOW_MS: i64 = 10_000;
/// 입력창 maxlength (UTF-16 유닛, textarea는 줄바꿈을 1로 센다).
pub const CHAT_MAX_LEN: usize = 200;
/// 한 줄일 때 입력창 높이 (px) = 줄 높이 22 + 위아래 여백 20.
pub const CHAT_INPUT_MIN: i32 = 42;
/// 최대 높이 (px) = 22 * 5줄 + 20. 넘치면 입력창 안에서 스크롤된다.
pub const CHAT_INPUT_MAX: i32 = 130;
/// 입력창 줄 높이 (px, style.css `.chat-input`).
pub const CHAT_LINE_HEIGHT: i32 = 22;
/// 입력창 위아래 여백 합 (px, padding 10 + 10).
pub const CHAT_INPUT_PADDING: i32 = 20;
/// 입력창이 늘어나는 최대 줄 수.
pub const CHAT_MAX_LINES: i32 = 5;
/// 말풍선 느낌표 시작 개수.
pub const CALM_START: u32 = 3;
/// 말풍선 느낌표 최대 개수.
pub const CALM_MAX: u32 = 20;
/// 쿨다운 종료 후 말풍선이 더 머무는 시간 (ms). 리셋 타이머 = 차단 길이 + 1000.
pub const CALM_LINGER_MS: i64 = 1000;
/// 쿨다운 끝을 앞당기는 보정 (ms). `blockedUntil = now + ms - 150`.
pub const COOLDOWN_SLACK_MS: i64 = 150;

/// 보낼 때 쓰는 텍스트: `trim()` 후 비어 있으면 None. (sendChat 첫 줄)
pub fn prepare_send_text(raw: &str) -> Option<&str> {
    let t = js_trim(raw);
    if t.is_empty() { None } else { Some(t) }
}

/// 입력창 maxlength 적용 (UTF-16 유닛 200).
pub fn clamp_chat_input(raw: &str) -> &str {
    clamp_utf16(raw, CHAT_MAX_LEN)
}

/// 초안이 비었는지 (`!draft.trim()`, "chat-empty" 클래스 기준).
pub fn is_draft_empty(draft: &str) -> bool {
    js_trim(draft).is_empty()
}

/// 입력창 레이아웃. `multi`가 true면 버튼이 입력칸 밖 아래로 나가고 글자가 전체 폭을 쓴다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ComposeLayout {
    /// 두 줄 이상 모드.
    pub multi: bool,
    /// 입력창 높이 (px).
    pub height: i32,
}

/// 측정한 scrollHeight(px)로 레이아웃을 정한다. 줄 수는 규칙이 아니라 렌더 측정값이다 (autosizeChatInput).
/// 한 줄 폭에서 `scrollHeight > 42`면 multi, 높이는 42~130으로 자른다.
pub fn compose_layout(scroll_height: i32) -> ComposeLayout {
    let multi = scroll_height > CHAT_INPUT_MIN;
    let height = if multi { scroll_height.clamp(CHAT_INPUT_MIN, CHAT_INPUT_MAX) } else { CHAT_INPUT_MIN };
    ComposeLayout { multi, height }
}

/// 보이는 줄 수에 대한 높이 (px). 1~5줄로 자른다. (CSS 값에서 유도한 보조 함수, JS에는 없음)
pub fn height_for_lines(lines: i32) -> i32 {
    lines.clamp(1, CHAT_MAX_LINES) * CHAT_LINE_HEIGHT + CHAT_INPUT_PADDING
}

/// 전송 시도 결과.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendDecision<'a> {
    /// 공백뿐이라 아무 일도 안 함.
    Empty,
    /// 전송 허용. 입력창을 비우고 서버로 보낸다.
    Send(&'a str),
    /// 로컬 제한에 걸림. 입력창은 그대로 두고 흔들기 효과를 준다.
    /// 주의: JS는 이때도 서버로 같은 메시지를 보낸다(서버가 chat_blocked로 답하면 `local_blocks`로 상쇄한다).
    Blocked(&'a str),
}

/// 서버 chat_blocked 처리 결과.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServerBlockedAction {
    /// 로컬에서 이미 처리한 차단이라 화면 효과 없음.
    Silent,
    /// 흔들기 효과를 주고 입력창에 마지막 보낸 글을 복원한다 (입력창이 비어 있을 때만).
    ShakeAndRestore,
}

/// 서버 `ms` 값을 JS `Number(message.ms) || 5000`처럼 해석한다. NaN/0이면 기본값, 소수는 버림(JS는 소수 그대로 쓴다).
pub fn server_block_ms(raw: f64) -> i64 {
    if raw.is_nan() || raw == 0.0 { CHAT_COOLDOWN_MS } else { raw as i64 }
}

/// 로컬 전송 제한과 "진정하세요" 말풍선 상태. 시계는 호출자가 `now_ms`로 넘긴다.
///
/// 타이머 대신 `calm_reset_at`을 저장하고 각 메서드 시작에서 `tick`으로 만료를 처리한다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatLimiter {
    blocked_until: i64,
    local_blocks: u32,
    sent_times: Vec<i64>,
    calm_on: bool,
    calm_exclamations: u32,
    calm_reset_at: Option<i64>,
    last_text: String,
}

impl Default for ChatLimiter {
    fn default() -> Self {
        Self::new()
    }
}

impl ChatLimiter {
    /// 초기 상태.
    pub fn new() -> Self {
        Self {
            blocked_until: 0,
            local_blocks: 0,
            sent_times: Vec::new(),
            calm_on: false,
            calm_exclamations: CALM_START,
            calm_reset_at: None,
            last_text: String::new(),
        }
    }

    /// 방에 (재)입장할 때 전부 초기화 (resetChatCooldown). 마지막 보낸 글(`lastChatText`)은 JS도 유지한다.
    pub fn reset(&mut self) {
        let last = std::mem::take(&mut self.last_text);
        *self = Self::new();
        self.last_text = last;
    }

    /// 말풍선 리셋 타이머 만료 처리: 말풍선 끄고 느낌표 3개로, 로컬 차단 횟수 0.
    pub fn tick(&mut self, now_ms: i64) {
        if let Some(at) = self.calm_reset_at
            && now_ms >= at
        {
            self.calm_reset_at = None;
            self.calm_on = false;
            self.calm_exclamations = CALM_START;
            self.local_blocks = 0;
        }
    }

    /// 쿨다운 중인지 ("chat-cooldown" 클래스, `Date.now() < chatBlockedUntil`).
    pub fn in_cooldown(&self, now_ms: i64) -> bool {
        now_ms < self.blocked_until
    }

    /// 말풍선 표시 여부. 먼저 `tick`을 호출해야 최신이다.
    pub fn calm_on(&self) -> bool {
        self.calm_on
    }

    /// 말풍선 느낌표 개수.
    pub fn calm_exclamations(&self) -> u32 {
        self.calm_exclamations
    }

    /// 말풍선 문구: `진정하세요 ! ! !` (느낌표는 공백으로 이어 붙인다).
    pub fn calm_text(&self) -> String {
        let marks = vec!["!"; self.calm_exclamations as usize];
        format!("진정하세요 {}", marks.join(" "))
    }

    /// 차단되어 비워 두지 못한 입력창에 되살릴 마지막 전송 글 (restoreBlockedChat).
    pub fn last_text(&self) -> &str {
        &self.last_text
    }

    /// 전송 시도 (sendChat). 최근 10초 안에 10개를 보냈거나 쿨다운 중이면 막는다(11번째부터).
    pub fn try_send<'a>(&mut self, now_ms: i64, raw: &'a str) -> SendDecision<'a> {
        self.tick(now_ms);
        let Some(text) = prepare_send_text(raw) else {
            return SendDecision::Empty;
        };
        if self.blocked_until != 0 && now_ms >= self.blocked_until {
            self.blocked_until = 0;
            self.sent_times.clear();
        }
        self.sent_times.retain(|&t| now_ms - t <= CHAT_WINDOW_MS);
        if now_ms < self.blocked_until || self.sent_times.len() >= CHAT_BURST_COUNT {
            self.local_blocks += 1;
            self.note_blocked(now_ms, CHAT_COOLDOWN_MS, true);
            return SendDecision::Blocked(text);
        }
        self.last_text = text.to_string();
        self.sent_times.push(now_ms);
        SendDecision::Send(text)
    }

    /// 서버가 `chat_blocked`를 보냈을 때 (handleSessionMessage). `ms`는 `server_block_ms`로 정한 값.
    pub fn on_server_blocked(&mut self, now_ms: i64, ms: i64) -> ServerBlockedAction {
        self.tick(now_ms);
        let count_attempt = self.local_blocks == 0;
        self.note_blocked(now_ms, ms, count_attempt);
        if self.local_blocks > 0 {
            self.local_blocks -= 1;
            ServerBlockedAction::Silent
        } else {
            ServerBlockedAction::ShakeAndRestore
        }
    }

    /// 쿨다운 시작/연장 (noteChatBlocked).
    fn note_blocked(&mut self, now_ms: i64, ms: i64, count_attempt: bool) {
        if now_ms >= self.blocked_until {
            self.calm_exclamations = CALM_START;
        } else if count_attempt {
            self.calm_exclamations = (self.calm_exclamations + 1).min(CALM_MAX);
        }
        self.blocked_until = now_ms + ms - COOLDOWN_SLACK_MS;
        self.calm_on = true;
        self.calm_reset_at = Some(now_ms + ms + CALM_LINGER_MS);
    }
}

/// 채팅 닉네임을 칸 너비에 맞춰 줄인다 (fitChatNicks). `fits`는 후보 문자열이 칸에 들어가는지 측정하는 콜백.
/// 전체가 들어가면 그대로, 아니면 이진 탐색으로 앞 N글자(코드 포인트) + `..`. 뒤쪽 공백은 `trimEnd`로 뗀다.
/// 아주 좁아서 `..`도 안 들어가도 `..`를 돌려준다 (JS 그대로).
pub fn fit_chat_nick(full: &str, mut fits: impl FnMut(&str) -> bool) -> String {
    if fits(full) {
        return full.to_string();
    }
    let boundaries: Vec<usize> = full.char_indices().map(|(i, _)| i).chain(std::iter::once(full.len())).collect();
    let head = |n: usize| -> String { format!("{}..", js_trim_end(&full[..boundaries[n]])) };
    let count = boundaries.len() - 1;
    let mut low: i64 = 0;
    let mut high: i64 = count as i64 - 1;
    while low < high {
        let mid = (low + high + 1) / 2; // Math.ceil((low + high) / 2)
        if fits(&head(mid as usize)) {
            low = mid;
        } else {
            high = mid - 1;
        }
    }
    head(low.max(0) as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn send_n(l: &mut ChatLimiter, n: usize, start: i64, step: i64) -> i64 {
        let mut t = start;
        for i in 0..n {
            assert_eq!(l.try_send(t, "hi"), SendDecision::Send("hi"), "message {i}");
            t += step;
        }
        t
    }

    #[test]
    fn constants_match_js() {
        assert_eq!(CHAT_COOLDOWN_MS, 5000);
        assert_eq!(CHAT_BURST_COUNT, 10);
        assert_eq!(CHAT_WINDOW_MS, 10_000);
        assert_eq!(CHAT_INPUT_MIN, 42);
        assert_eq!(CHAT_INPUT_MAX, 130);
        assert_eq!(CHAT_MAX_LEN, 200);
        assert_eq!(height_for_lines(1), CHAT_INPUT_MIN);
        assert_eq!(height_for_lines(5), CHAT_INPUT_MAX);
    }

    #[test]
    fn empty_and_whitespace_ignored() {
        let mut l = ChatLimiter::new();
        assert_eq!(l.try_send(0, ""), SendDecision::Empty);
        assert_eq!(l.try_send(0, "  \n\t\u{3000}"), SendDecision::Empty);
        assert_eq!(l.try_send(0, "  안녕 \n"), SendDecision::Send("안녕"));
        assert_eq!(l.last_text(), "안녕");
    }

    #[test]
    fn ten_allowed_eleventh_blocked() {
        let mut l = ChatLimiter::new();
        send_n(&mut l, 10, 1000, 100);
        assert_eq!(l.try_send(2000, "hi"), SendDecision::Blocked("hi"));
        assert!(l.calm_on());
        assert_eq!(l.calm_exclamations(), 3);
        assert_eq!(l.calm_text(), "진정하세요 ! ! !");
        assert!(l.in_cooldown(2000));
        assert!(l.in_cooldown(2000 + 4849));
        assert!(!l.in_cooldown(2000 + 4850)); // 5000 - 150
    }

    #[test]
    fn window_boundary_is_inclusive() {
        let mut l = ChatLimiter::new();
        // 0ms에 10개 보냄
        for _ in 0..10 {
            assert!(matches!(l.try_send(0, "x"), SendDecision::Send(_)));
        }
        // 정확히 10000ms 뒤에는 아직 윈도우 안(<=)이라 막힌다
        assert!(matches!(l.try_send(10_000, "x"), SendDecision::Blocked(_)));
        // 10001ms면 기록이 윈도우 밖이라 다시 보낼 수 있다
        let mut l = ChatLimiter::new();
        for _ in 0..10 {
            l.try_send(0, "x");
        }
        assert!(matches!(l.try_send(10_001, "x"), SendDecision::Send(_)));
    }

    #[test]
    fn spread_messages_never_block() {
        let mut l = ChatLimiter::new();
        // 1.1초 간격: 10초 윈도우에 최대 10개
        send_n(&mut l, 30, 0, 1100);
    }

    #[test]
    fn blocked_attempts_extend_cooldown_and_grow_calm() {
        let mut l = ChatLimiter::new();
        send_n(&mut l, 10, 0, 10);
        assert!(matches!(l.try_send(1000, "x"), SendDecision::Blocked(_)));
        assert_eq!(l.calm_exclamations(), 3);
        assert!(matches!(l.try_send(1500, "x"), SendDecision::Blocked(_)));
        assert_eq!(l.calm_exclamations(), 4);
        assert_eq!(l.calm_text(), "진정하세요 ! ! ! !");
        // 쿨다운이 새 시도 시점부터 다시 5초
        assert!(l.in_cooldown(1500 + 4849));
        assert!(!l.in_cooldown(1500 + 4850));
    }

    #[test]
    fn calm_caps_at_twenty() {
        let mut l = ChatLimiter::new();
        send_n(&mut l, 10, 0, 1);
        for i in 0..40 {
            l.try_send(100 + i, "x");
        }
        assert_eq!(l.calm_exclamations(), 20);
        assert_eq!(l.calm_text().matches('!').count(), 20);
    }

    #[test]
    fn calm_resets_after_timer() {
        let mut l = ChatLimiter::new();
        send_n(&mut l, 10, 0, 1);
        l.try_send(100, "x");
        l.try_send(200, "x");
        assert_eq!(l.calm_exclamations(), 4);
        // 마지막 차단(200) + 5000 + 1000 = 6200에 꺼진다
        l.tick(6199);
        assert!(l.calm_on());
        l.tick(6200);
        assert!(!l.calm_on());
        assert_eq!(l.calm_exclamations(), 3);
    }

    #[test]
    fn calm_lingers_past_cooldown() {
        let mut l = ChatLimiter::new();
        send_n(&mut l, 10, 0, 1);
        l.try_send(100, "x");
        assert!(!l.in_cooldown(100 + 4850));
        l.tick(100 + 4850);
        assert!(l.calm_on()); // 쿨다운은 끝났지만 말풍선은 1.15초 더 남는다
    }

    #[test]
    fn send_after_cooldown_clears_history() {
        let mut l = ChatLimiter::new();
        send_n(&mut l, 10, 0, 1);
        assert!(matches!(l.try_send(50, "x"), SendDecision::Blocked(_)));
        // 쿨다운 종료 직후에는 보낸 기록이 비워져 다시 10개를 보낼 수 있다
        let t = 50 + 4850;
        send_n(&mut l, 10, t, 1);
        assert!(matches!(l.try_send(t + 10, "x"), SendDecision::Blocked(_)));
    }

    #[test]
    fn cooldown_blocks_even_with_empty_history() {
        let mut l = ChatLimiter::new();
        assert_eq!(l.on_server_blocked(1000, 5000), ServerBlockedAction::ShakeAndRestore);
        assert!(matches!(l.try_send(2000, "x"), SendDecision::Blocked("x")));
        assert!(matches!(l.try_send(2000 + 4850, "x"), SendDecision::Send("x")));
    }

    #[test]
    fn server_blocked_after_local_is_silent() {
        let mut l = ChatLimiter::new();
        send_n(&mut l, 10, 0, 1);
        assert!(matches!(l.try_send(100, "x"), SendDecision::Blocked(_)));
        assert_eq!(l.calm_exclamations(), 3);
        // 로컬 차단에 대한 서버 응답: 느낌표는 더 늘지 않고 효과도 없다
        assert_eq!(l.on_server_blocked(150, 5000), ServerBlockedAction::Silent);
        assert_eq!(l.calm_exclamations(), 3);
        // 이어지는 순수 서버 차단은 효과가 있고 느낌표가 는다
        assert_eq!(l.on_server_blocked(300, 5000), ServerBlockedAction::ShakeAndRestore);
        assert_eq!(l.calm_exclamations(), 4);
    }

    #[test]
    fn server_blocked_uses_server_ms() {
        let mut l = ChatLimiter::new();
        l.on_server_blocked(0, 30_000);
        assert!(l.in_cooldown(29_849));
        assert!(!l.in_cooldown(29_850));
        l.tick(30_999);
        assert!(l.calm_on());
        l.tick(31_000);
        assert!(!l.calm_on());
    }

    #[test]
    fn server_block_ms_parsing() {
        assert_eq!(server_block_ms(f64::NAN), 5000);
        assert_eq!(server_block_ms(0.0), 5000);
        assert_eq!(server_block_ms(2500.0), 2500);
        assert_eq!(server_block_ms(2500.9), 2500);
    }

    #[test]
    fn reset_clears_everything_but_last_text() {
        let mut l = ChatLimiter::new();
        send_n(&mut l, 10, 0, 1);
        l.try_send(20, "again");
        l.reset();
        assert!(!l.calm_on());
        assert_eq!(l.calm_exclamations(), 3);
        assert!(!l.in_cooldown(21));
        assert_eq!(l.last_text(), "hi");
        send_n(&mut l, 10, 30, 1);
    }

    #[test]
    fn local_blocks_reset_by_timer() {
        let mut l = ChatLimiter::new();
        send_n(&mut l, 10, 0, 1);
        l.try_send(20, "x"); // local_blocks = 1
        // 타이머가 지난 뒤 늦게 온 서버 응답은 효과가 있다
        assert_eq!(l.on_server_blocked(20 + 6001, 5000), ServerBlockedAction::ShakeAndRestore);
    }

    #[test]
    fn blocked_message_does_not_update_last_text() {
        let mut l = ChatLimiter::new();
        send_n(&mut l, 10, 0, 1);
        assert!(matches!(l.try_send(20, "blocked"), SendDecision::Blocked("blocked")));
        assert_eq!(l.last_text(), "hi");
    }

    #[test]
    fn compose_layout_rules() {
        assert_eq!(compose_layout(0), ComposeLayout { multi: false, height: 42 });
        assert_eq!(compose_layout(42), ComposeLayout { multi: false, height: 42 });
        assert_eq!(compose_layout(43), ComposeLayout { multi: true, height: 43 });
        assert_eq!(compose_layout(64), ComposeLayout { multi: true, height: 64 });
        assert_eq!(compose_layout(130), ComposeLayout { multi: true, height: 130 });
        assert_eq!(compose_layout(400), ComposeLayout { multi: true, height: 130 });
    }

    #[test]
    fn input_helpers() {
        assert_eq!(clamp_chat_input(&"가".repeat(250)).chars().count(), 200);
        assert_eq!(clamp_chat_input(&"😀".repeat(150)).chars().count(), 100);
        assert_eq!(clamp_chat_input("short"), "short");
        assert!(is_draft_empty(" \n "));
        assert!(!is_draft_empty(" a "));
        assert_eq!(prepare_send_text("\n"), None);
    }

    #[test]
    fn nick_fits_whole() {
        assert_eq!(fit_chat_nick("짧은별명", |_| true), "짧은별명");
    }

    #[test]
    fn nick_truncates_to_budget() {
        // 후보 길이(코드 포인트)가 8 이하일 때만 들어간다고 가정
        let fits = |s: &str| s.chars().count() <= 8;
        let out = fit_chat_nick("가나다라마바사아자차카타", fits);
        assert_eq!(out, "가나다라마바..");
        assert!(fits(&out));
    }

    #[test]
    fn nick_trims_trailing_space_before_dots() {
        let fits = |s: &str| s.chars().count() <= 7;
        // 앞 6글자 "ab cd " 의 뒤 공백은 떼고 ".." 를 붙인다
        assert_eq!(fit_chat_nick("ab cd efgh", fits), "ab cd..");
        let fits = |s: &str| s.chars().count() <= 5;
        assert_eq!(fit_chat_nick("ab  cdefgh", fits), "ab..");
    }

    #[test]
    fn nick_never_fits_returns_dots() {
        assert_eq!(fit_chat_nick("abcdef", |_| false), "..");
        assert_eq!(fit_chat_nick("", |_| false), "..");
        assert_eq!(fit_chat_nick("a", |_| false), "..");
    }

    #[test]
    fn nick_is_code_point_based() {
        let fits = |s: &str| s.chars().count() <= 5;
        assert_eq!(fit_chat_nick("😀😀😀😀😀😀😀😀", fits), "😀😀😀..");
    }
}
