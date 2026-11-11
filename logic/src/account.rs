//! 계정/로그인 프롬프트 흐름. main.js의 promptDefinitions ~ openHome (L577-L760)과 설정 창의 계정 동작 (L2827-L2852)을 옮겼다.
//!
//! 시계, 파일, 네트워크, 타이머를 직접 쓰지 않는다. `Account::handle`이 효과 목록을 돌려주면 호스트가 실행하고,
//! 그 결과를 요청 번호가 담긴 입력으로 다시 넣는다. JS의 `await` 하나가 효과 하나와 입력 하나로 바뀐다.
//!
//! 이식 메모(JS 그대로 옮긴 이상한 동작은 "JS 그대로"로 표시):
//! - 응답이 늦게 와도 JS는 현재 화면을 따지지 않고 그대로 적용한다. 여기서도 같다(요청 번호를 모르는 응답만 버린다).
//! - 계정 확인 대화상자는 로그아웃만 열린다. 사용자명/별명 변경 대화상자는 JS에서 열리지 않는 죽은 코드지만 같이 옮겼다 (L432, L2846-L2850).

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

use crate::fields::{
    PromptStep, clamp_utf16, js_trim, live_hint, normalize_live, validate_confirm_match, validate_nickname, validate_password_submit,
    validate_step,
};
use crate::format::{login_lock_hint, prompt_error_message};
use crate::seat_returns::LEFT_GRACE_MS;

/// 서버 주소 기본값 (initialSettings.serverUrl, L119).
pub const DEFAULT_SERVER_URL: &str = "https://cr.nanliburusu.com/";
/// 로그인 잠금 응답에 `retryAfter`가 없을 때의 기본 대기 초 (L744).
pub const DEFAULT_LOCK_SECONDS: f64 = 180.0;
/// 잠금 안내 갱신 주기 ms (startLockTimer, L599).
pub const LOCK_TICK_MS: u64 = 1000;
/// 네트워크 오류 뒤 연결 끊김 팝업 확인까지 기다리는 ms (callApi, L636).
pub const OFFLINE_CHECK_MS: u64 = 60;
/// 로그인 만료 문구 (startFlow L3313 / messages.unauthorized).
pub const SESSION_EXPIRED: &str = "로그인이 만료되었어요. 다시 로그인해주세요.";

// ---------------------------------------------------------------------------------------------
// JS 값 보조 함수
// ---------------------------------------------------------------------------------------------

/// JS truthiness (`!!value`).
pub fn truthy(v: &Value) -> bool {
    match v {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// JS `Number(value)` 근사. 숫자/문자열/불리언/null만 다루고 배열과 객체는 NaN으로 본다.
pub fn js_number(v: &Value) -> f64 {
    match v {
        Value::Null => 0.0,
        Value::Bool(b) => f64::from(u8::from(*b)),
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::String(s) => {
            let t = js_trim(s);
            if t.is_empty() { 0.0 } else { t.parse::<f64>().unwrap_or(f64::NAN) }
        }
        _ => f64::NAN,
    }
}

/// 비어 있지 않은 문자열인가 (`if (settings.x)`).
pub fn has_text(v: &Option<String>) -> bool {
    v.as_deref().is_some_and(|s| !s.is_empty())
}

/// `a || b`처럼 값이 truthy면 문자열로, 아니면 None.
pub(crate) fn truthy_string(v: &Value) -> Option<String> {
    if !truthy(v) {
        return None;
    }
    Some(match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    })
}

/// 응답 객체의 속성 읽기. JS는 null/undefined 응답이면 TypeError를 던진다.
pub(crate) fn read<'a>(v: &'a Value, key: &str) -> Result<&'a Value, String> {
    static NULL: Value = Value::Null;
    match v {
        Value::Null => Err(format!("Cannot read properties of null (reading '{key}')")),
        other => Ok(other.get(key).unwrap_or(&NULL)),
    }
}

/// JS `encodeURIComponent`.
pub fn encode_uri_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// null이면 기본값으로 읽는다 (`{...initialSettings, ...loaded}`에서 null이 기본값을 덮는 경우를 값 타입에 맞게 흡수).
pub(crate) fn null_default<'de, D, T>(d: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::<T>::deserialize(d)?.unwrap_or_default())
}

/// 키가 있으면(값이 null이어도) Some. `"key" in settings` 검사용.
pub(crate) fn present<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    T::deserialize(d).map(Some)
}

/// 시각(ms) 값은 정수/실수 숫자만 받고 그 밖은 None으로 본다.
fn lenient_ms<'de, D: Deserializer<'de>>(d: D) -> Result<Option<i64>, D::Error> {
    Ok(match Option::<Value>::deserialize(d)? {
        Some(Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        _ => None,
    })
}

// ---------------------------------------------------------------------------------------------
// 서버 호출 타입
// ---------------------------------------------------------------------------------------------

/// HTTP 메서드.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Method {
    /// GET
    Get,
    /// POST
    Post,
    /// PUT
    Put,
}

impl Method {
    /// `invoke("api_request")`에 넘기는 문자열.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
        }
    }
}

/// `api_request`가 거절한 오류 문자열 (`error.message || error`). 서버 오류는 `code` 또는 `code|{json}` 모양이다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiError(pub String);

impl ApiError {
    /// 원문.
    pub fn raw(&self) -> &str {
        &self.0
    }

    /// 네트워크 오류인가: `^[a-z0-9_]+(\|.*)?$` 모양이 아니거나 `http_5xx`로 시작 (isNetworkError, L628).
    pub fn is_network(&self) -> bool {
        let text = self.0.as_str();
        let (head, tail) = match text.split_once('|') {
            Some((h, t)) => (h, Some(t)),
            None => (text, None),
        };
        let shaped = !head.is_empty()
            && head.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            && tail.is_none_or(|t| !t.contains(['\n', '\r', '\u{2028}', '\u{2029}']));
        let b = text.as_bytes();
        let http5xx = b.len() >= 8 && &b[..6] == b"http_5" && b[6].is_ascii_digit() && b[7].is_ascii_digit();
        !shaped || http5xx
    }

    /// 첫 `|` 앞의 코드와 뒤의 JSON (파싱 실패는 빈 객체) (submitPrompt catch, L736-L740).
    pub fn parts(&self) -> (&str, Value) {
        parse_error(&self.0)
    }
}

/// 오류 원문을 코드와 부가 정보로 나눈다 (L736-L740).
pub fn parse_error(raw: &str) -> (&str, Value) {
    match raw.find('|') {
        Some(i) => (&raw[..i], serde_json::from_str(&raw[i + 1..]).unwrap_or_else(|_| json!({}))),
        None => (raw, json!({})),
    }
}

// ---------------------------------------------------------------------------------------------
// 설정 값
// ---------------------------------------------------------------------------------------------

/// 계정 흐름이 읽고 쓰는 settings.json 키. 키 이름은 파일과 같다. 나머지 키는 호스트가 그대로 보존한다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AccountPrefs {
    /// 서버 주소. 기본 `https://cr.nanliburusu.com/` (L119).
    #[serde(deserialize_with = "null_default")]
    pub server_url: String,
    /// 로그인한 ID. 기본 null.
    pub username: Option<String>,
    /// 로그인 토큰. 기본 null.
    pub token: Option<String>,
    /// 게스트 여부. 기본 false.
    #[serde(deserialize_with = "null_default")]
    pub is_guest: bool,
    /// 별명. 기본 "".
    #[serde(deserialize_with = "null_default")]
    pub nickname: String,
    /// 사용자명. 기본 null.
    pub handle: Option<String>,
    /// 되돌아갈 자리 목록. 기본 [] (항목은 seat_returns 모듈이 해석한다).
    #[serde(deserialize_with = "null_default")]
    pub seat_returns: Vec<Value>,
    /// 다시 들어갈 구름 코드. 기본 null.
    pub resume_code: Option<String>,
    /// 다시 들어갈 자리 키. 기본 null.
    pub resume_key: Option<String>,
    /// 구름을 나간 시각(ms). 기본 null.
    #[serde(deserialize_with = "lenient_ms")]
    pub left_at: Option<i64>,
    /// 입장권. 기본 null.
    pub room_ticket: Option<Value>,
    /// 진단 로그 사용 여부. 기본 false (diagnosticLog가 이 값으로 걸러진다, L253).
    #[serde(deserialize_with = "null_default")]
    pub log_enabled: bool,
}

impl Default for AccountPrefs {
    fn default() -> Self {
        Self {
            server_url: DEFAULT_SERVER_URL.to_string(),
            username: None,
            token: None,
            is_guest: false,
            nickname: String::new(),
            handle: None,
            seat_returns: Vec::new(),
            resume_code: None,
            resume_key: None,
            left_at: None,
            room_ticket: None,
            log_enabled: false,
        }
    }
}

impl AccountPrefs {
    /// clearResume (L2328): 이어 들어갈 정보가 하나라도 있으면 모두 지우고 true. 호출자가 저장 효과를 낸다.
    pub fn clear_resume(&mut self) -> bool {
        let any = has_text(&self.resume_code)
            || has_text(&self.resume_key)
            || self.left_at.is_some_and(|t| t != 0)
            || self.room_ticket.as_ref().is_some_and(truthy);
        if !any {
            return false;
        }
        self.resume_code = None;
        self.resume_key = None;
        self.left_at = None;
        self.room_ticket = None;
        true
    }

    /// 로그인 정보와 자리 기록을 모두 지우고, 저장이 필요한지 돌려준다 (로그아웃 L2843, 만료 L3312).
    pub fn clear_credentials(&mut self) -> bool {
        self.username = None;
        self.token = None;
        self.nickname = String::new();
        self.handle = None;
        self.is_guest = false;
        self.seat_returns.clear();
        self.clear_resume()
    }
}

/// leftSeatValid (L2357): 방금 나간 자리가 아직 유효한가. 만료됐으면 기록을 지우고 저장 효과를 `fx`에 더한다.
pub fn left_seat_valid(now_ms: i64, prefs: &mut AccountPrefs, fx: &mut Vec<Effect>) -> bool {
    let Some(left_at) = prefs.left_at.filter(|&t| t != 0) else {
        return false;
    };
    if !has_text(&prefs.resume_code) || !has_text(&prefs.resume_key) || now_ms - left_at >= LEFT_GRACE_MS {
        if prefs.clear_resume() {
            fx.push(Effect::Persist { request: None });
        }
        return false;
    }
    true
}

// ---------------------------------------------------------------------------------------------
// 입력, 효과, 화면 모델
// ---------------------------------------------------------------------------------------------

/// 앱의 큰 화면 (JS의 `view`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// 입력 단계 카드.
    Prompt,
    /// 홈.
    Home,
    /// 구름 안.
    Session,
}

/// 계정 확인 대화상자 종류 (accountDialog, L146).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountDialog {
    /// 로그아웃 확인 (유일하게 열리는 종류).
    Logout,
    /// 사용자명 변경 확인 (JS에서 열리지 않음).
    ChangeHandle,
    /// 별명 변경 확인 (JS에서 열리지 않음).
    ChangeNickname,
}

/// 타이머 종류.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimerId {
    /// 로그인 잠금 안내 1초 반복 (lockTimer).
    Lock,
    /// 네트워크 오류 뒤 60ms 한 번 (callApi의 setTimeout).
    OfflineCheck,
}

/// 모달에 보이는 문구.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModalView {
    /// 본문.
    pub text: &'static str,
    /// 확인 버튼 글자.
    pub confirm: &'static str,
    /// 취소 버튼 글자.
    pub cancel: &'static str,
}

/// 입력 카드를 그리는 데 필요한 값 (promptMarkup, L560).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptView {
    /// 현재 단계.
    pub step: PromptStep,
    /// 제목. 비어 있으면 제목을 그리지 않는다.
    pub heading: &'static str,
    /// 입력칸 위 라벨.
    pub label: &'static str,
    /// 입력칸 자리표시자.
    pub placeholder: &'static str,
    /// 입력칸 앞 접두 글자 ("@").
    pub prefix: Option<&'static str>,
    /// 입력칸 최대 길이 (UTF-16 유닛).
    pub max_length: usize,
    /// 입력값(실시간 정규화가 끝난 값).
    pub value: String,
    /// 가려서 보이는가 (비밀번호 단계이고 눈 아이콘으로 켜지 않은 상태).
    pub masked: bool,
    /// 눈 아이콘이 있는가.
    pub eye_visible: bool,
    /// 입력칸이 잠겼는가 (로그인 잠금 중).
    pub input_disabled: bool,
    /// 다음 버튼을 누를 수 있는가.
    pub submit_enabled: bool,
    /// 입력칸 아래 문구: 잠금 안내, 오류, 실시간 안내, 기본 안내 중 하나.
    pub hint: String,
    /// 문구를 오류 색으로 그리는가 (마지막 그리기 시점의 값, L566).
    pub hint_is_error: bool,
    /// "← 돌아가기" 버튼이 보이는가.
    pub back_visible: bool,
    /// 아래 링크 글자 (게스트/되돌아가기 링크).
    pub link: Option<&'static str>,
    /// 오른쪽 첫 버튼 글자 ("무작위 설정").
    pub extra: Option<&'static str>,
    /// 오른쪽 둘째 버튼 글자 ("사용자명 사용").
    pub extra2: Option<&'static str>,
}

/// 단계별 고정 문구 (promptDefinitions, L577).
struct Def {
    heading: &'static str,
    label: &'static str,
    placeholder: &'static str,
    password: bool,
    link: Option<&'static str>,
    prefix: Option<&'static str>,
    extra: Option<&'static str>,
}

fn def(step: PromptStep) -> Def {
    match step {
        PromptStep::Username => Def { heading: "", label: "ID", placeholder: "ID 입력", password: false, link: Some("계정을 만들고 싶지 않아요."), prefix: None, extra: None },
        PromptStep::Password => Def { heading: "계정 생성", label: "비밀번호", placeholder: "비밀번호 입력", password: true, link: Some("← ID 다시 입력"), prefix: None, extra: None },
        PromptStep::PasswordConfirm => Def { heading: "비밀번호 확인", label: "비밀번호", placeholder: "비밀번호 재입력", password: true, link: Some("← 처음부터 다시"), prefix: None, extra: None },
        PromptStep::Login => Def { heading: "로그인", label: "비밀번호", placeholder: "비밀번호 입력", password: true, link: Some("← ID 다시 입력"), prefix: None, extra: None },
        PromptStep::Handle => Def { heading: "사용자명 설정", label: "사용자명", placeholder: "사용자명 입력", password: false, link: None, prefix: Some("@"), extra: None },
        PromptStep::Nickname => Def { heading: "별명 설정", label: "별명", placeholder: "별명 입력", password: false, link: None, prefix: None, extra: Some("무작위 설정") },
    }
}

/// 사용자 입력과 비동기 응답.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    /// 호스트가 직접 프롬프트를 연다 (showPrompt, L608). 시작 흐름의 `ShowPrompt` 효과에 대응한다.
    Show { step: PromptStep, value: String, error: String, cancelable: bool },
    /// 입력칸 내용이 바뀜 (updatePrompt, L642). 최대 길이와 실시간 정규화는 여기서 적용한다.
    Typed(String),
    /// 다음 버튼 클릭 (L664). 요청 중이면 버튼이 꺼져 있어 무시한다.
    Submit,
    /// 입력칸에서 Enter (L663). 버튼과 달리 요청 중에도 통과한다 (JS 그대로).
    Enter,
    /// "← 돌아가기" (L667).
    Back,
    /// "무작위 설정" (L673). `pick`은 `fields::random_nickname`이 현재 입력값을 피해 고른 별명.
    RandomNickname { pick: String },
    /// 눈 아이콘 (L655).
    TogglePasswordVisible,
    /// 아래 링크 클릭 (L681): ID 단계는 게스트 확인을 열고, 나머지는 ID 단계로 돌아간다.
    LinkClicked,
    /// 게스트 확인 대화상자의 "확인" (L685).
    GuestConfirmed,
    /// 게스트 확인 대화상자의 "취소" (L689).
    GuestCancelled,
    /// "사용자명 사용" (L679): 별명을 빈 값으로 저장한다.
    UseHandleAsNickname,
    /// 설정 창의 "별명 변경" (L2827).
    ChangeNickname,
    /// 설정 창의 "사용자명 변경" (L2831).
    ChangeHandle,
    /// 설정 창의 "로그아웃": 확인 대화상자를 연다 (L2834).
    Logout,
    /// 계정 확인 대화상자를 연다. JS에서는 로그아웃 외에는 쓰이지 않는다.
    OpenDialog(AccountDialog),
    /// 계정 확인 대화상자의 확인 (L2836).
    DialogConfirm,
    /// 계정 확인 대화상자의 취소 (L2835).
    DialogCancel,
    /// 홈으로 들어가기 (enterHome, L2369). 시작 흐름의 `EnterHome` 효과에 대응한다.
    EnterHome,
    /// `ResumeSession` 효과의 결과: 구름에 다시 들어갔는가.
    Resumed { request: u64, joined: bool },
    /// `Api` 효과의 결과.
    ApiFinished { request: u64, result: Result<Value, ApiError> },
    /// 요청 번호가 있는 `Persist` 효과가 끝남 (오류는 JS도 삼킨다, L3046).
    PersistFinished { request: u64 },
    /// 타이머가 울림.
    Timer(TimerId),
    /// 호스트가 구름 참가 여부를 알림 (`sessionJoined`).
    SessionJoined(bool),
    /// 호스트가 연결 끊김 팝업 상태를 알림 (`offline`).
    OfflineChanged(bool),
    /// 호스트가 화면 전환을 알림 (프롬프트 밖에서 `view`가 바뀔 때).
    ViewChanged(View),
}

/// 호스트가 실행할 효과.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// `invoke("api_request", {serverUrl, method, path, token, body})` (callApi, L633).
    Api { request: u64, server_url: String, method: Method, path: String, token: Option<String>, body: Option<Value> },
    /// 설정 저장 (persist, L3045). `request`가 있으면 끝난 뒤 `PersistFinished`를 넣는다.
    Persist { request: Option<u64> },
    /// 큰 화면 전환.
    SetView(View),
    /// 입력칸에 포커스.
    FocusInput,
    /// 설정 창을 닫는다.
    CloseSettings,
    /// 설정 창을 계정 탭으로 다시 열고 스크롤을 맨 위로 (L670).
    OpenSettingsAccountTab,
    /// 타이머 시작. `repeat`이면 `interval_ms`마다 반복.
    StartTimer { id: TimerId, interval_ms: u64, repeat: bool },
    /// 타이머 취소.
    CancelTimer(TimerId),
    /// 구름 안이면 바뀐 별명을 서버에 알림 (sendNick, L1787).
    SendNick,
    /// 구름에서 나간다 (leaveSession).
    LeaveSession,
    /// 채팅 캐시 삭제 (clearChatCache, L1208).
    ClearChatCache,
    /// 연결 끊김 팝업을 띄운다 (showOffline, L3259).
    ShowOffline,
    /// 구름에 다시 들어가기 시도 (resumeSession, L2363). 결과는 `Resumed`.
    ResumeSession { request: u64 },
    /// 진단 로그 한 줄 (`settings.logEnabled`일 때만 나온다).
    Log(String),
    /// 콘솔 오류 출력 (console.error).
    ConsoleError(String),
}

// ---------------------------------------------------------------------------------------------
// 내부 상태
// ---------------------------------------------------------------------------------------------

/// promptState (L212).
#[derive(Debug, Clone)]
struct Prompt {
    step: PromptStep,
    value: String,
    error: String,
    cancelable: bool,
    valid: bool,
    /// showPrompt 시점의 `settings.handle` 여부로 정해진다 (이후 갱신되지 않음, L613).
    extra2: bool,
    /// 잠금 해제 시각(ms). 0 또는 NaN이면 잠기지 않음.
    lock_until: f64,
    password_visible: bool,
    /// 마지막 그리기 이후 입력이 있었는가 (그러면 안내 문구는 DOM에서 직접 바뀐 상태).
    live: bool,
    /// 마지막 그리기 때 안내 문구가 오류 색이었는가.
    error_style: bool,
}

/// 제출 한 번의 문맥 (submitPrompt의 `step`, `value`).
#[derive(Debug, Clone)]
struct Ctx {
    step: PromptStep,
    value: String,
}

/// 응답이 오면 이어서 할 일.
#[derive(Debug, Clone)]
enum Call {
    Username(Ctx),
    Register(Ctx),
    Login(Ctx),
    HandleCheck(Ctx),
    HandleSet(Ctx),
    /// saveNickname의 PUT. `ctx`가 없으면 "사용자명 사용" 버튼에서 온 것.
    NicknamePut { nickname: String, ctx: Option<Ctx> },
    Logout,
}

/// 저장이 끝나면 이어서 할 일.
#[derive(Debug, Clone)]
enum After {
    /// 제출 흐름의 마지막 `await persist()` 뒤 finally: 버튼을 다시 켠다.
    Final,
    /// 가입 직후 저장 뒤 사용자명 단계로 (L722).
    Register,
    /// openHome의 저장 뒤 홈으로 (L758). `then_final`이면 이어서 마지막 저장.
    OpenHome { then_final: bool },
    /// 사용자명 저장 뒤 (L733-L734).
    Handle,
    /// 별명 저장 뒤 (L697). `submit`이면 이어서 마지막 저장.
    Nickname { submit: bool },
    /// 로그아웃 저장 뒤 ID 단계로 (L2844).
    Logout,
}

/// 요청 번호 하나에 걸린 대기 상태.
#[derive(Debug, Clone)]
enum Stage {
    Api { method: Method, path: String, call: Call },
    Persist(After),
    EnterResume,
}

/// 계정/로그인 상태 기계.
#[derive(Debug, Clone)]
pub struct Account {
    view: View,
    prompt: Option<Prompt>,
    prompt_from_settings: bool,
    pending_username: String,
    pending_password: String,
    guest_confirm_open: bool,
    dialog: Option<AccountDialog>,
    session_joined: bool,
    offline: bool,
    next_request: u64,
    pending: BTreeMap<u64, Stage>,
    busy: u32,
    lock_timer: bool,
}

impl Default for Account {
    fn default() -> Self {
        Self::new()
    }
}

fn is_locked(p: &Prompt, now_ms: i64) -> bool {
    p.lock_until != 0.0 && p.lock_until > now_ms as f64
}

impl Account {
    /// 시작 상태: 홈 화면, 열린 프롬프트 없음 (`view = "home"`, `promptState = null`).
    pub fn new() -> Self {
        Self {
            view: View::Home,
            prompt: None,
            prompt_from_settings: false,
            pending_username: String::new(),
            pending_password: String::new(),
            guest_confirm_open: false,
            dialog: None,
            session_joined: false,
            offline: false,
            next_request: 1,
            pending: BTreeMap::new(),
            busy: 0,
            lock_timer: false,
        }
    }

    /// 요청 번호 시작값을 정한다. 시작 흐름(`Startup`)과 번호가 겹치지 않게 호스트가 쓴다.
    pub fn with_first_request(mut self, first: u64) -> Self {
        self.next_request = first;
        self
    }

    /// 현재 큰 화면.
    pub fn view(&self) -> View {
        self.view
    }

    /// 현재 단계.
    pub fn step(&self) -> Option<PromptStep> {
        self.prompt.as_ref().map(|p| p.step)
    }

    /// 입력칸의 현재 값 (`fields::random_nickname`에 현재 값을 넘길 때 쓴다).
    pub fn input_value(&self) -> &str {
        self.prompt.as_ref().map_or("", |p| p.value.as_str())
    }

    /// ID 확인 단계에서 기억해 둔 ID (pendingUsername).
    pub fn pending_username(&self) -> &str {
        &self.pending_username
    }

    /// 요청이 진행 중인가 (다음 버튼이 꺼진 상태).
    pub fn is_busy(&self) -> bool {
        self.busy > 0
    }

    /// 로그인 잠금 중인가 (isLocked, L587).
    pub fn locked(&self, now_ms: i64) -> bool {
        self.prompt.as_ref().is_some_and(|p| is_locked(p, now_ms))
    }

    /// 게스트 확인 대화상자 (L431).
    pub fn guest_confirm_view(&self) -> Option<ModalView> {
        self.guest_confirm_open.then_some(ModalView {
            text: "계정 없이도 사용할 수 있지만 일부 기능 사용에 제약이 있을 수 있습니다.",
            confirm: "확인",
            cancel: "취소",
        })
    }

    /// 계정 확인 대화상자 (L432).
    pub fn dialog_view(&self) -> Option<ModalView> {
        self.dialog.map(|d| ModalView {
            text: match d {
                AccountDialog::Logout => "정말 로그아웃 할까요?",
                AccountDialog::ChangeHandle => "사용자명을 변경하려면 구름에서 떠나야 해요.",
                AccountDialog::ChangeNickname => "별명을 수정하려면 구름에서 떠나야 해요.",
            },
            confirm: if d == AccountDialog::Logout { "로그아웃" } else { "나가기" },
            cancel: "취소",
        })
    }

    /// 입력 카드 화면 모델 (promptMarkup, L560).
    pub fn prompt_view(&self, now_ms: i64) -> Option<PromptView> {
        let p = self.prompt.as_ref()?;
        let d = def(p.step);
        let locked = is_locked(p, now_ms);
        let hint = if locked {
            login_lock_hint((p.lock_until - now_ms as f64).ceil() as i64)
        } else if !p.error.is_empty() {
            p.error.clone()
        } else if p.live {
            live_hint(p.step, &p.value).to_string()
        } else {
            p.step.hint().to_string()
        };
        Some(PromptView {
            step: p.step,
            heading: d.heading,
            label: d.label,
            placeholder: d.placeholder,
            prefix: d.prefix,
            max_length: p.step.max_len(),
            value: p.value.clone(),
            masked: d.password && !p.password_visible,
            eye_visible: d.password,
            input_disabled: locked,
            submit_enabled: p.valid && !locked && self.busy == 0,
            hint,
            hint_is_error: p.error_style,
            back_visible: p.cancelable,
            link: d.link,
            extra: d.extra,
            extra2: if p.extra2 { Some("사용자명 사용") } else { None },
        })
    }

    // ----- 내부 보조 -----

    fn alloc(&mut self, stage: Stage) -> u64 {
        let id = self.next_request;
        self.next_request += 1;
        self.pending.insert(id, stage);
        id
    }

    fn persist(&mut self, after: After) -> Effect {
        let request = self.alloc(Stage::Persist(after));
        Effect::Persist { request: Some(request) }
    }

    /// callApi (L633). `token`은 호출자가 정한 값 (기본 인자는 `settings.token`).
    fn api(&mut self, prefs: &AccountPrefs, method: Method, path: String, body: Option<Value>, token: Option<String>, call: Call) -> Effect {
        let request = self.alloc(Stage::Api { method, path: path.clone(), call });
        Effect::Api { request, server_url: prefs.server_url.clone(), method, path, token, body }
    }

    fn return_view(&self) -> View {
        if self.session_joined { View::Session } else { View::Home }
    }

    /// render()가 입력 카드를 새로 그리는 때의 부수 효과: 실시간 안내와 눈 아이콘 상태가 초기화된다.
    fn rendered(&mut self, now_ms: i64) {
        if let Some(p) = self.prompt.as_mut() {
            p.live = false;
            p.password_visible = false;
            p.error_style = !p.error.is_empty() || is_locked(p, now_ms);
        }
    }

    /// showPrompt (L608).
    pub fn show_prompt(&mut self, now_ms: i64, prefs: &AccountPrefs, step: PromptStep, value: String, error: String, cancelable: bool) -> Vec<Effect> {
        let mut fx = Vec::new();
        if self.lock_timer {
            self.lock_timer = false;
            fx.push(Effect::CancelTimer(TimerId::Lock));
        }
        self.prompt_from_settings = false;
        fx.push(Effect::CloseSettings);
        let valid = validate_step(step, &value).is_ok();
        self.prompt = Some(Prompt {
            step,
            value,
            error,
            cancelable,
            valid,
            extra2: step == PromptStep::Nickname && has_text(&prefs.handle),
            lock_until: 0.0,
            password_visible: false,
            live: false,
            error_style: false,
        });
        self.view = View::Prompt;
        self.rendered(now_ms);
        fx.push(Effect::SetView(View::Prompt));
        fx.push(Effect::FocusInput);
        fx
    }

    /// 입력칸 값을 바꾸고 updatePrompt의 나머지를 수행한다 (L642).
    fn set_value(&mut self, value: String) {
        if let Some(p) = self.prompt.as_mut() {
            p.value = value;
            p.valid = validate_step(p.step, &p.value).is_ok();
            p.error.clear();
            p.live = true;
        }
    }

    fn typed(&mut self, now_ms: i64, raw: &str) {
        let Some(p) = self.prompt.as_ref() else { return };
        if self.view != View::Prompt || is_locked(p, now_ms) {
            return;
        }
        let step = p.step;
        let value = normalize_live(step, clamp_utf16(raw, step.max_len()));
        self.set_value(value);
    }

    /// 요청 문맥을 만들고 제출을 시작한다 (submitPrompt, L700).
    fn submit(&mut self, now_ms: i64, prefs: &mut AccountPrefs) -> Vec<Effect> {
        let Some(p) = self.prompt.as_ref() else { return Vec::new() };
        if self.view != View::Prompt || is_locked(p, now_ms) || validate_step(p.step, &p.value).is_err() {
            return Vec::new();
        }
        let ctx = Ctx { step: p.step, value: p.value.clone() };
        self.busy += 1;
        let value = ctx.value.clone();
        match ctx.step {
            PromptStep::Username => {
                let path = format!("api/username?name={}", encode_uri_component(&value));
                vec![self.api(prefs, Method::Get, path, None, None, Call::Username(ctx))]
            }
            PromptStep::Password => match validate_password_submit(&value) {
                Err(e) => self.fail(now_ms, &ctx, e.message()),
                Ok(()) => {
                    self.pending_password = value;
                    let mut fx = self.show_prompt(now_ms, prefs, PromptStep::PasswordConfirm, String::new(), String::new(), false);
                    fx.push(self.persist(After::Final));
                    fx
                }
            },
            PromptStep::PasswordConfirm => match validate_confirm_match(&value, &self.pending_password) {
                Err(e) => self.fail(now_ms, &ctx, e.message()),
                Ok(()) => {
                    let body = json!({"username": self.pending_username, "password": value});
                    vec![self.api(prefs, Method::Post, "api/register".into(), Some(body), None, Call::Register(ctx))]
                }
            },
            PromptStep::Login => {
                let body = json!({"username": self.pending_username, "password": value});
                vec![self.api(prefs, Method::Post, "api/login".into(), Some(body), None, Call::Login(ctx))]
            }
            PromptStep::Handle => {
                let path = format!("api/handle?name={}", encode_uri_component(&value));
                vec![self.api(prefs, Method::Get, path, None, prefs.token.clone(), Call::HandleCheck(ctx))]
            }
            PromptStep::Nickname => {
                let nickname = match validate_nickname(&value) {
                    Ok(n) => n.to_string(),
                    Err(e) => return self.fail(now_ms, &ctx, e.message()),
                };
                self.save_nickname(prefs, nickname, Some(ctx))
            }
        }
    }

    /// saveNickname (L692). 토큰이 있으면 서버에 먼저 알린다.
    fn save_nickname(&mut self, prefs: &mut AccountPrefs, nickname: String, ctx: Option<Ctx>) -> Vec<Effect> {
        if has_text(&prefs.token) {
            let body = json!({"nickname": nickname});
            return vec![self.api(prefs, Method::Put, "api/nickname".into(), Some(body), prefs.token.clone(), Call::NicknamePut { nickname, ctx })];
        }
        self.finish_nickname(prefs, nickname, ctx.is_some())
    }

    /// saveNickname의 서버 호출 이후 (L697).
    fn finish_nickname(&mut self, prefs: &mut AccountPrefs, nickname: String, submit: bool) -> Vec<Effect> {
        self.prompt_from_settings = false;
        prefs.nickname = nickname;
        vec![self.persist(After::Nickname { submit })]
    }

    /// submitPrompt의 catch + finally (L735-L751).
    fn fail(&mut self, now_ms: i64, ctx: &Ctx, raw: &str) -> Vec<Effect> {
        self.busy = self.busy.saturating_sub(1);
        let (code, extra) = parse_error(raw);
        let mut fx = Vec::new();
        if ctx.step == PromptStep::Login && code == "locked" {
            // L742-L746: 잠금. 대기 시간은 `retryAfter`(없거나 0이면 180초).
            let retry = extra.get("retryAfter").filter(|v| truthy(v)).map_or(DEFAULT_LOCK_SECONDS, js_number);
            if let Some(p) = self.prompt.as_mut() {
                p.lock_until = now_ms as f64 + retry * 1000.0;
                p.error.clear();
                p.value.clear();
            }
            self.rendered(now_ms);
            if self.lock_timer {
                fx.push(Effect::CancelTimer(TimerId::Lock));
            }
            self.lock_timer = true;
            fx.push(Effect::StartTimer { id: TimerId::Lock, interval_ms: LOCK_TICK_MS, repeat: true });
            return fx;
        }
        let attempts = extra.get("attempts").and_then(Value::as_i64);
        let max = extra.get("max").and_then(Value::as_i64);
        let message = prompt_error_message(ctx.step == PromptStep::Login, code, attempts, max).into_owned();
        if let Some(p) = self.prompt.as_mut() {
            p.error = message;
            p.value = ctx.value.clone();
        }
        self.rendered(now_ms);
        fx.push(Effect::FocusInput);
        fx
    }

    /// 로그아웃 확인 뒤 서버 호출 이후 (L2842-L2844).
    fn finish_logout(&mut self, prefs: &mut AccountPrefs) -> Vec<Effect> {
        let mut fx = Vec::new();
        if prefs.clear_credentials() {
            fx.push(Effect::Persist { request: None });
        }
        fx.push(Effect::CloseSettings);
        fx.push(self.persist(After::Logout));
        fx
    }

    /// enterHome의 끝부분 (L2371-L2372).
    fn enter_home_tail(&mut self, prefs: &AccountPrefs) -> Vec<Effect> {
        if prefs.is_guest && !has_text(&prefs.token) {
            self.view = View::Home;
            return vec![Effect::SetView(View::Home)];
        }
        vec![self.persist(After::OpenHome { then_final: false })]
    }

    // ----- 입력 처리 -----

    /// 입력 하나를 처리하고 호스트가 실행할 효과를 돌려준다.
    pub fn handle(&mut self, now_ms: i64, prefs: &mut AccountPrefs, input: Input) -> Vec<Effect> {
        match input {
            Input::Show { step, value, error, cancelable } => self.show_prompt(now_ms, prefs, step, value, error, cancelable),
            Input::Typed(raw) => {
                self.typed(now_ms, &raw);
                Vec::new()
            }
            Input::Submit => {
                if self.busy > 0 {
                    return Vec::new();
                }
                self.submit(now_ms, prefs)
            }
            Input::Enter => self.submit(now_ms, prefs),
            Input::Back => {
                // L667-L672: 취소 가능한 프롬프트의 돌아가기.
                if self.view != View::Prompt || !self.prompt.as_ref().is_some_and(|p| p.cancelable) {
                    return Vec::new();
                }
                self.view = self.return_view();
                let mut fx = vec![Effect::SetView(self.view)];
                if self.prompt_from_settings {
                    self.prompt_from_settings = false;
                    fx.push(Effect::OpenSettingsAccountTab);
                }
                fx
            }
            Input::RandomNickname { pick } => {
                if self.view != View::Prompt || self.step() != Some(PromptStep::Nickname) {
                    return Vec::new();
                }
                self.set_value(pick);
                vec![Effect::FocusInput]
            }
            Input::TogglePasswordVisible => {
                if let Some(p) = self.prompt.as_mut().filter(|p| def(p.step).password) {
                    p.password_visible = !p.password_visible;
                    return vec![Effect::FocusInput];
                }
                Vec::new()
            }
            Input::LinkClicked => {
                if self.view != View::Prompt {
                    return Vec::new();
                }
                match self.step() {
                    Some(PromptStep::Username) => {
                        self.guest_confirm_open = true;
                        self.rendered(now_ms);
                        Vec::new()
                    }
                    Some(step) if def(step).link.is_some() => {
                        self.show_prompt(now_ms, prefs, PromptStep::Username, String::new(), String::new(), false)
                    }
                    _ => Vec::new(),
                }
            }
            Input::GuestConfirmed => {
                if !self.guest_confirm_open {
                    return Vec::new();
                }
                // L685-L688: 게스트로 시작. 저장은 별명을 정할 때까지 하지 않는다(clearResume이 저장하면 같이 저장됨, JS 그대로).
                let mut fx = Vec::new();
                prefs.seat_returns.clear();
                if prefs.clear_resume() {
                    fx.push(Effect::Persist { request: None });
                }
                self.guest_confirm_open = false;
                prefs.username = None;
                prefs.token = None;
                prefs.is_guest = true;
                fx.extend(self.show_prompt(now_ms, prefs, PromptStep::Nickname, String::new(), String::new(), false));
                fx
            }
            Input::GuestCancelled => {
                self.guest_confirm_open = false;
                self.rendered(now_ms);
                Vec::new()
            }
            Input::UseHandleAsNickname => {
                if self.view != View::Prompt || !self.prompt.as_ref().is_some_and(|p| p.step == PromptStep::Nickname && p.extra2) {
                    return Vec::new();
                }
                // L679: submitPrompt를 거치지 않으므로 버튼 잠금, 잠금 검사, 마지막 저장이 없다.
                self.save_nickname(prefs, String::new(), None)
            }
            Input::ChangeNickname => {
                // L2827: showPrompt가 promptFromSettings를 지우므로 그 뒤에 켠다.
                let value = prefs.nickname.clone();
                let fx = self.show_prompt(now_ms, prefs, PromptStep::Nickname, value, String::new(), true);
                self.prompt_from_settings = true;
                fx
            }
            Input::ChangeHandle => {
                let value = prefs.handle.clone().unwrap_or_default();
                let fx = self.show_prompt(now_ms, prefs, PromptStep::Handle, value, String::new(), true);
                self.prompt_from_settings = true;
                fx
            }
            Input::Logout => {
                self.dialog = Some(AccountDialog::Logout);
                Vec::new()
            }
            Input::OpenDialog(d) => {
                self.dialog = Some(d);
                Vec::new()
            }
            Input::DialogCancel => {
                self.dialog = None;
                Vec::new()
            }
            Input::DialogConfirm => self.dialog_confirm(now_ms, prefs),
            Input::EnterHome => {
                // L2369-L2370: 이어 들어갈 자리가 있는데 "방금 나간" 자리가 아니면 먼저 다시 들어가 본다.
                let mut fx = Vec::new();
                if has_text(&prefs.resume_code) && has_text(&prefs.resume_key) && !left_seat_valid(now_ms, prefs, &mut fx) {
                    let request = self.alloc(Stage::EnterResume);
                    fx.push(Effect::ResumeSession { request });
                    return fx;
                }
                fx.extend(self.enter_home_tail(prefs));
                fx
            }
            Input::Resumed { request, joined } => match self.pending.remove(&request) {
                Some(Stage::EnterResume) if !joined => self.enter_home_tail(prefs),
                _ => Vec::new(),
            },
            Input::ApiFinished { request, result } => self.api_finished(now_ms, prefs, request, result),
            Input::PersistFinished { request } => self.persist_finished(now_ms, prefs, request),
            Input::Timer(id) => self.timer(now_ms, id),
            Input::SessionJoined(joined) => {
                self.session_joined = joined;
                Vec::new()
            }
            Input::OfflineChanged(offline) => {
                self.offline = offline;
                Vec::new()
            }
            Input::ViewChanged(view) => {
                self.view = view;
                Vec::new()
            }
        }
    }

    /// 계정 확인 대화상자의 확인 (L2836-L2852).
    fn dialog_confirm(&mut self, now_ms: i64, prefs: &mut AccountPrefs) -> Vec<Effect> {
        let Some(action) = self.dialog.take() else { return Vec::new() };
        let mut fx = Vec::new();
        if self.view == View::Session {
            fx.push(Effect::LeaveSession);
            // leaveSession이 구름을 떠난 상태로 만든다고 가정한다(추측).
            self.session_joined = false;
        }
        match action {
            AccountDialog::Logout => {
                fx.push(Effect::ClearChatCache);
                if has_text(&prefs.token) {
                    // 실패해도 로그아웃은 계속된다 (L2841).
                    fx.push(self.api(prefs, Method::Post, "api/logout".into(), None, prefs.token.clone(), Call::Logout));
                } else {
                    fx.extend(self.finish_logout(prefs));
                }
            }
            AccountDialog::ChangeHandle => {
                let value = prefs.handle.clone().unwrap_or_default();
                fx.extend(self.show_prompt(now_ms, prefs, PromptStep::Handle, value, String::new(), true));
            }
            AccountDialog::ChangeNickname => {
                let value = prefs.nickname.clone();
                fx.extend(self.show_prompt(now_ms, prefs, PromptStep::Nickname, value, String::new(), true));
            }
        }
        fx
    }

    /// 타이머 처리: 잠금 안내 (startLockTimer, L596) 와 연결 끊김 확인 (callApi, L636).
    fn timer(&mut self, now_ms: i64, id: TimerId) -> Vec<Effect> {
        match id {
            TimerId::OfflineCheck => {
                if !self.offline && self.view != View::Session {
                    self.offline = true;
                    return vec![Effect::ShowOffline];
                }
                Vec::new()
            }
            TimerId::Lock => {
                if !self.lock_timer {
                    return Vec::new();
                }
                let lock_until = self.prompt.as_ref().map_or(0.0, |p| p.lock_until);
                if self.view != View::Prompt || lock_until == 0.0 || lock_until.is_nan() {
                    self.lock_timer = false;
                    return vec![Effect::CancelTimer(TimerId::Lock)];
                }
                if !self.locked(now_ms) {
                    self.lock_timer = false;
                    if let Some(p) = self.prompt.as_mut() {
                        p.lock_until = 0.0;
                        p.error.clear();
                    }
                    self.rendered(now_ms);
                    return vec![Effect::CancelTimer(TimerId::Lock), Effect::FocusInput];
                }
                Vec::new()
            }
        }
    }

    /// callApi의 오류 부수 효과 (L634-L639).
    fn network_side_effects(&mut self, prefs: &AccountPrefs, method: Method, path: &str, err: &ApiError) -> Vec<Effect> {
        let mut fx = Vec::new();
        if !err.is_network() {
            return fx;
        }
        if prefs.log_enabled {
            fx.push(Effect::Log(format!("api: network error on {} {}: {}", method.as_str(), path, err.raw())));
        }
        if !self.offline {
            fx.push(Effect::StartTimer { id: TimerId::OfflineCheck, interval_ms: OFFLINE_CHECK_MS, repeat: false });
        }
        fx
    }

    fn api_finished(&mut self, now_ms: i64, prefs: &mut AccountPrefs, request: u64, result: Result<Value, ApiError>) -> Vec<Effect> {
        let Some(Stage::Api { method, path, call }) = self.pending.remove(&request) else {
            return Vec::new();
        };
        let mut fx = Vec::new();
        if let Err(e) = &result {
            fx.extend(self.network_side_effects(prefs, method, &path, e));
        }
        match call {
            Call::Logout => {
                if let Err(e) = &result {
                    fx.push(Effect::ConsoleError(e.raw().to_string()));
                }
                fx.extend(self.finish_logout(prefs));
            }
            Call::NicknamePut { nickname, ctx } => match result {
                Ok(_) => fx.extend(self.finish_nickname(prefs, nickname, ctx.is_some())),
                // 404/405는 구버전 서버라서 서버 저장 없이 로컬에만 저장한다 (L694-L695).
                Err(e) if e.raw().contains("404") || e.raw().contains("405") => {
                    fx.extend(self.finish_nickname(prefs, nickname, ctx.is_some()));
                }
                Err(e) => match ctx {
                    Some(ctx) => fx.extend(self.fail(now_ms, &ctx, e.raw())),
                    None => {
                        // L679-L680: "사용자명 사용"의 오류는 코드 해석 없이 원문을 보인다.
                        if let Some(p) = self.prompt.as_mut() {
                            p.error = e.raw().to_string();
                        }
                        self.rendered(now_ms);
                    }
                },
            },
            Call::Username(ctx) => fx.extend(self.after_username(now_ms, prefs, ctx, result)),
            Call::Register(ctx) => fx.extend(self.after_auth(now_ms, prefs, ctx, result, true)),
            Call::Login(ctx) => fx.extend(self.after_auth(now_ms, prefs, ctx, result, false)),
            Call::HandleCheck(ctx) => fx.extend(self.after_handle_check(now_ms, prefs, ctx, result)),
            Call::HandleSet(ctx) => fx.extend(self.after_handle_set(now_ms, prefs, ctx, result)),
        }
        fx
    }

    /// ID 확인 응답 (L709-L712).
    fn after_username(&mut self, now_ms: i64, prefs: &mut AccountPrefs, ctx: Ctx, result: Result<Value, ApiError>) -> Vec<Effect> {
        let r = match result {
            Ok(v) => v,
            Err(e) => return self.fail(now_ms, &ctx, e.raw()),
        };
        let valid = match read(&r, "valid") {
            Ok(v) => truthy(v),
            Err(m) => return self.fail(now_ms, &ctx, &m),
        };
        if !valid {
            return self.fail(now_ms, &ctx, "ID 형식이 올바르지 않습니다.");
        }
        self.pending_username = ctx.value.clone();
        let next = if r.get("available").is_some_and(truthy) { PromptStep::Password } else { PromptStep::Login };
        let mut fx = self.show_prompt(now_ms, prefs, next, String::new(), String::new(), false);
        fx.push(self.persist(After::Final));
        fx
    }

    /// 가입(L719-L722)과 로그인(L724-L727) 응답.
    fn after_auth(&mut self, now_ms: i64, prefs: &mut AccountPrefs, ctx: Ctx, result: Result<Value, ApiError>, register: bool) -> Vec<Effect> {
        let auth = match result {
            Ok(v) => v,
            Err(e) => return self.fail(now_ms, &ctx, e.raw()),
        };
        let fields = (|| -> Result<_, String> {
            Ok((
                read(&auth, "username")?.as_str().map(str::to_string),
                read(&auth, "token")?.as_str().map(str::to_string),
                truthy_string(read(&auth, "nickname")?).unwrap_or_default(),
                truthy_string(read(&auth, "handle")?),
            ))
        })();
        let (username, token, nickname, handle) = match fields {
            Ok(f) => f,
            Err(m) => return self.fail(now_ms, &ctx, &m),
        };
        let mut fx = Vec::new();
        prefs.seat_returns.clear();
        if prefs.clear_resume() {
            fx.push(Effect::Persist { request: None });
        }
        prefs.username = username;
        prefs.token = token;
        prefs.is_guest = false;
        prefs.nickname = nickname;
        prefs.handle = handle;
        if register {
            self.pending_password.clear();
            fx.push(self.persist(After::Register));
        } else if !prefs.nickname.is_empty() || has_text(&prefs.handle) {
            fx.push(self.persist(After::OpenHome { then_final: true }));
        } else {
            fx.extend(self.show_prompt(now_ms, prefs, PromptStep::Nickname, String::new(), String::new(), false));
            fx.push(self.persist(After::Final));
        }
        fx
    }

    /// 사용자명 중복 확인 응답 (L729-L732).
    fn after_handle_check(&mut self, now_ms: i64, prefs: &mut AccountPrefs, ctx: Ctx, result: Result<Value, ApiError>) -> Vec<Effect> {
        let r = match result {
            Ok(v) => v,
            Err(e) => return self.fail(now_ms, &ctx, e.raw()),
        };
        match read(&r, "valid") {
            Err(m) => return self.fail(now_ms, &ctx, &m),
            Ok(v) if !truthy(v) => return self.fail(now_ms, &ctx, "invalid_handle"),
            Ok(_) => {}
        }
        if !r.get("available").is_some_and(truthy) {
            return self.fail(now_ms, &ctx, "handle_taken");
        }
        let body = json!({"handle": ctx.value});
        vec![self.api(prefs, Method::Put, "api/handle".into(), Some(body), prefs.token.clone(), Call::HandleSet(ctx))]
    }

    /// 사용자명 저장 응답 (L732-L734).
    fn after_handle_set(&mut self, now_ms: i64, prefs: &mut AccountPrefs, ctx: Ctx, result: Result<Value, ApiError>) -> Vec<Effect> {
        let me = match result {
            Ok(v) => v,
            Err(e) => return self.fail(now_ms, &ctx, e.raw()),
        };
        let handle = match read(&me, "handle") {
            Ok(v) => truthy_string(v).unwrap_or_else(|| ctx.value.clone()),
            Err(m) => return self.fail(now_ms, &ctx, &m),
        };
        prefs.handle = Some(handle);
        vec![self.persist(After::Handle)]
    }

    fn persist_finished(&mut self, now_ms: i64, prefs: &mut AccountPrefs, request: u64) -> Vec<Effect> {
        let Some(Stage::Persist(after)) = self.pending.remove(&request) else {
            return Vec::new();
        };
        let mut fx = Vec::new();
        match after {
            After::Final => self.busy = self.busy.saturating_sub(1),
            After::Register => {
                fx.extend(self.show_prompt(now_ms, prefs, PromptStep::Handle, String::new(), String::new(), false));
                fx.push(self.persist(After::Final));
            }
            After::OpenHome { then_final } => {
                self.view = View::Home;
                fx.push(Effect::SetView(View::Home));
                if then_final {
                    fx.push(self.persist(After::Final));
                }
            }
            After::Handle => {
                // L734: 취소 가능한 프롬프트(설정에서 연 것)면 돌아가고, 아니면 별명 단계로.
                if self.prompt.as_ref().is_some_and(|p| p.cancelable) {
                    self.prompt_from_settings = false;
                    if self.session_joined {
                        fx.push(Effect::SendNick);
                    }
                    self.view = self.return_view();
                    fx.push(Effect::SetView(self.view));
                } else {
                    fx.extend(self.show_prompt(now_ms, prefs, PromptStep::Nickname, String::new(), String::new(), false));
                }
                fx.push(self.persist(After::Final));
            }
            After::Nickname { submit } => {
                if self.session_joined {
                    fx.push(Effect::SendNick);
                }
                self.view = self.return_view();
                fx.push(Effect::SetView(self.view));
                if submit {
                    fx.push(self.persist(After::Final));
                }
            }
            After::Logout => {
                fx.extend(self.show_prompt(now_ms, prefs, PromptStep::Username, String::new(), String::new(), false));
            }
        }
        fx
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;

    const T0: i64 = 1_000_000;

    type PendingApi = (u64, Method, String, Option<String>, Option<Value>);

    /// 호스트 역할: 효과를 실행하는 척하고 Persist는 바로 완료시키며 Api는 대기열에 둔다.
    struct Drv {
        acct: Account,
        prefs: AccountPrefs,
        now: i64,
        fx: Vec<Effect>,
        apis: VecDeque<PendingApi>,
        persists: usize,
    }

    impl Drv {
        fn new() -> Self {
            Self { acct: Account::new(), prefs: AccountPrefs::default(), now: T0, fx: Vec::new(), apis: VecDeque::new(), persists: 0 }
        }

        fn send(&mut self, input: Input) -> Vec<Effect> {
            let mut all = Vec::new();
            let mut queue = VecDeque::from([input]);
            while let Some(i) = queue.pop_front() {
                let out = self.acct.handle(self.now, &mut self.prefs, i);
                for e in &out {
                    match e {
                        Effect::Persist { request } => {
                            self.persists += 1;
                            if let Some(r) = request {
                                queue.push_back(Input::PersistFinished { request: *r });
                            }
                        }
                        Effect::Api { request, method, path, token, body, .. } => {
                            self.apis.push_back((*request, *method, path.clone(), token.clone(), body.clone()));
                        }
                        _ => {}
                    }
                }
                all.extend(out);
            }
            self.fx.extend(all.clone());
            all
        }

        fn typ(&mut self, s: &str) {
            self.send(Input::Typed(s.to_string()));
        }

        /// 가장 오래된 Api 요청에 응답한다.
        fn reply(&mut self, result: Result<Value, &str>) -> Vec<Effect> {
            let (request, ..) = self.apis.pop_front().expect("pending api");
            self.send(Input::ApiFinished { request, result: result.map_err(|e| ApiError(e.to_string())) })
        }

        fn next_api(&mut self) -> (Method, String, Option<String>, Option<Value>) {
            let (_, m, p, t, b) = self.apis.front().cloned().expect("pending api");
            (m, p, t, b)
        }

        fn view(&self) -> PromptView {
            self.acct.prompt_view(self.now).expect("prompt")
        }

        fn show(&mut self, step: PromptStep) {
            self.send(Input::Show { step, value: String::new(), error: String::new(), cancelable: false });
        }

        /// ID 입력부터 비밀번호 단계 진입까지.
        fn start_username(&mut self, name: &str, available: bool) {
            self.show(PromptStep::Username);
            self.typ(name);
            self.send(Input::Submit);
            self.reply(Ok(json!({"valid": true, "available": available})));
        }
    }

    fn auth(nick: &str, handle: Option<&str>) -> Value {
        json!({"username": "alice", "token": "tok1", "nickname": nick, "handle": handle})
    }

    #[test]
    fn new_user_full_path() {
        let mut d = Drv::new();
        d.show(PromptStep::Username);
        let v = d.view();
        assert_eq!((v.heading, v.label, v.placeholder), ("", "ID", "ID 입력"));
        assert_eq!(v.hint, "3~32자, 영문, 숫자, 밑줄, 마침표만 사용할 수 있습니다.");
        assert_eq!(v.link, Some("계정을 만들고 싶지 않아요."));
        assert!(!v.submit_enabled && !v.back_visible);

        d.typ("Alice");
        assert_eq!(d.view().value, "alice");
        assert!(d.view().submit_enabled);
        let fx = d.send(Input::Submit);
        assert!(d.acct.is_busy());
        assert!(!d.view().submit_enabled);
        assert!(matches!(&fx[0], Effect::Api { method: Method::Get, path, token: None, body: None, server_url, .. }
            if path == "api/username?name=alice" && server_url == DEFAULT_SERVER_URL));
        d.reply(Ok(json!({"valid": true, "available": true})));
        assert!(!d.acct.is_busy());
        assert_eq!(d.acct.pending_username(), "alice");
        let v = d.view();
        assert_eq!((v.heading, v.step, v.masked, v.eye_visible), ("계정 생성", PromptStep::Password, true, true));
        assert_eq!(v.link, Some("← ID 다시 입력"));
        assert_eq!(v.value, "");

        // 비밀번호: 영문만 있으면 제출 시 약한 비밀번호 오류
        d.typ("abcdefgh");
        d.send(Input::Submit);
        assert!(d.apis.is_empty());
        assert_eq!(d.view().hint, "영문과 숫자를 포함해주세요.");
        assert!(d.view().hint_is_error);
        d.typ("abc12345!");
        assert_eq!(d.view().hint, "8~32자, 영문과 숫자를 포함해야 하며 특수문자도 사용할 수 있습니다.");
        d.send(Input::Submit);
        let v = d.view();
        assert_eq!((v.step, v.heading, v.placeholder), (PromptStep::PasswordConfirm, "비밀번호 확인", "비밀번호 재입력"));
        assert_eq!(v.link, Some("← 처음부터 다시"));

        // 확인: 다르면 오류, 같으면 가입
        d.typ("abc12345?");
        d.send(Input::Enter);
        assert!(d.apis.is_empty());
        assert_eq!(d.view().hint, "비밀번호가 일치하지 않아요.");
        assert_eq!(d.view().value, "abc12345?");
        d.typ("abc12345!");
        let fx = d.send(Input::Submit);
        assert!(matches!(&fx[0], Effect::Api { method: Method::Post, path, token: None, body: Some(b), .. }
            if path == "api/register" && *b == json!({"username": "alice", "password": "abc12345!"})));
        d.reply(Ok(auth("", None)));
        assert_eq!(d.prefs.token.as_deref(), Some("tok1"));
        assert_eq!(d.prefs.username.as_deref(), Some("alice"));
        assert!(!d.prefs.is_guest);
        let v = d.view();
        assert_eq!((v.step, v.heading, v.prefix, v.max_length), (PromptStep::Handle, "사용자명 설정", Some("@"), 16));

        // 사용자명: 대문자와 금지 문자는 실시간으로 걸러진다
        d.typ("Bob-Smith!");
        assert_eq!(d.view().value, "bobsmith");
        let fx = d.send(Input::Submit);
        assert!(matches!(&fx[0], Effect::Api { method: Method::Get, path, token: Some(t), .. }
            if path == "api/handle?name=bobsmith" && t == "tok1"));
        d.reply(Ok(json!({"valid": true, "available": true})));
        let (m, p, t, b) = d.next_api();
        assert_eq!((m, p.as_str(), t.as_deref()), (Method::Put, "api/handle", Some("tok1")));
        assert_eq!(b, Some(json!({"handle": "bobsmith"})));
        d.reply(Ok(json!({"handle": "bobsmith"})));
        assert_eq!(d.prefs.handle.as_deref(), Some("bobsmith"));
        let v = d.view();
        assert_eq!((v.step, v.heading, v.extra, v.extra2), (PromptStep::Nickname, "별명 설정", Some("무작위 설정"), Some("사용자명 사용")));
        assert!(!v.back_visible);

        // 별명 -> 홈
        d.typ("  달빛 여우  ");
        d.send(Input::Submit);
        let (m, p, _, b) = d.next_api();
        assert_eq!((m, p.as_str()), (Method::Put, "api/nickname"));
        assert_eq!(b, Some(json!({"nickname": "달빛 여우"})));
        let fx = d.reply(Ok(json!({})));
        assert_eq!(d.prefs.nickname, "달빛 여우");
        assert!(fx.contains(&Effect::SetView(View::Home)));
        assert_eq!(d.acct.view(), View::Home);
        assert!(!d.acct.is_busy());
        assert!(!fx.contains(&Effect::SendNick));
    }

    #[test]
    fn existing_user_login_success() {
        let mut d = Drv::new();
        d.prefs.seat_returns = vec![json!({"x": 1})];
        d.prefs.resume_code = Some("ABCDEF".into());
        d.prefs.resume_key = Some("k".into());
        d.prefs.left_at = Some(5);
        d.start_username("alice", false);
        let v = d.view();
        assert_eq!((v.step, v.heading, v.max_length), (PromptStep::Login, "로그인", 128));
        assert_eq!(v.hint, "계정 비밀번호를 입력해주세요.");
        d.typ("pw");
        let fx = d.send(Input::Submit);
        assert!(matches!(&fx[0], Effect::Api { method: Method::Post, path, token: None, body: Some(b), .. }
            if path == "api/login" && *b == json!({"username": "alice", "password": "pw"})));
        let fx = d.reply(Ok(auth("달", Some("moon"))));
        assert!(fx.contains(&Effect::SetView(View::Home)));
        assert!(d.prefs.seat_returns.is_empty());
        assert!(d.prefs.resume_code.is_none() && d.prefs.left_at.is_none());
        assert_eq!(d.prefs.handle.as_deref(), Some("moon"));
        assert_eq!(d.acct.view(), View::Home);
        assert!(!d.acct.is_busy());
    }

    #[test]
    fn login_without_names_goes_to_nickname() {
        let mut d = Drv::new();
        d.start_username("alice", false);
        d.typ("pw");
        d.send(Input::Submit);
        d.reply(Ok(auth("", None)));
        assert_eq!(d.view().step, PromptStep::Nickname);
        assert_eq!(d.view().extra2, None);
        assert_eq!(d.acct.view(), View::Prompt);
    }

    #[test]
    fn wrong_password_shows_remaining_attempts() {
        let mut d = Drv::new();
        d.start_username("alice", false);
        d.typ("wrong");
        d.send(Input::Submit);
        d.reply(Err(r#"invalid_credentials|{"attempts":2,"max":5}"#));
        let v = d.view();
        assert_eq!(v.hint, "비밀번호가 올바르지 않습니다. (2/5)");
        assert!(v.hint_is_error);
        assert_eq!(v.value, "wrong");
        assert!(!d.acct.is_busy());
        assert!(!d.apis.is_empty() || d.acct.step() == Some(PromptStep::Login));
        // max가 없으면 5
        d.send(Input::Submit);
        d.reply(Err(r#"invalid_credentials|{"attempts":4}"#));
        assert_eq!(d.view().hint, "비밀번호가 올바르지 않습니다. (4/5)");
        // attempts가 없으면 일반 문구
        d.send(Input::Submit);
        d.reply(Err("invalid_credentials"));
        assert_eq!(d.view().hint, "ID 또는 비밀번호가 올바르지 않습니다.");
        // 입력하면 오류가 지워지고 기본 안내로 돌아가지만 색은 그대로(JS 그대로)
        d.typ("wrong2");
        let v = d.view();
        assert_eq!(v.hint, "계정 비밀번호를 입력해주세요.");
        assert!(v.hint_is_error);
        // 다른 오류 코드
        d.send(Input::Submit);
        d.reply(Err("rate_limited"));
        assert_eq!(d.view().hint, "요청이 너무 많습니다. 잠시 후 다시 시도해주세요.");
        d.send(Input::Submit);
        d.reply(Err("something_new"));
        assert_eq!(d.view().hint, "something_new");
    }

    #[test]
    fn lockout_and_timer_expiry() {
        let mut d = Drv::new();
        d.start_username("alice", false);
        d.typ("wrong");
        d.send(Input::Submit);
        let fx = d.reply(Err(r#"locked|{"retryAfter":120}"#));
        assert!(fx.contains(&Effect::StartTimer { id: TimerId::Lock, interval_ms: 1000, repeat: true }));
        let v = d.view();
        assert!(v.input_disabled && !v.submit_enabled && v.hint_is_error);
        assert_eq!(v.hint, "비밀번호를 너무 많이 틀렸습니다. 2분 뒤 다시 시도해주세요.");
        assert_eq!(v.value, "");
        // 잠금 중에는 입력과 제출이 무시된다
        d.typ("abc");
        assert_eq!(d.view().value, "");
        assert!(d.send(Input::Enter).is_empty());
        // 1초 뒤: 아직 잠김, 안내 문구가 줄어든다
        d.now += 61_000;
        assert!(d.send(Input::Timer(TimerId::Lock)).is_empty());
        assert_eq!(d.view().hint, "비밀번호를 너무 많이 틀렸습니다. 1분 뒤 다시 시도해주세요.");
        // 만료 시각 정확히: 풀림
        d.now = T0 + 120_000;
        let fx = d.send(Input::Timer(TimerId::Lock));
        assert_eq!(fx, vec![Effect::CancelTimer(TimerId::Lock), Effect::FocusInput]);
        let v = d.view();
        assert!(!v.input_disabled && !v.hint_is_error);
        assert_eq!(v.hint, "계정 비밀번호를 입력해주세요.");
        // 타이머는 한 번 더 울려도 아무 일 없다
        assert!(d.send(Input::Timer(TimerId::Lock)).is_empty());
        d.typ("right");
        assert!(d.view().submit_enabled);
    }

    #[test]
    fn lockout_default_and_hour_label() {
        let mut d = Drv::new();
        d.start_username("alice", false);
        d.typ("x");
        d.send(Input::Submit);
        d.reply(Err("locked"));
        // retryAfter 없음 -> 180초 -> 3분
        assert_eq!(d.view().hint, "비밀번호를 너무 많이 틀렸습니다. 3분 뒤 다시 시도해주세요.");
        // 프롬프트를 다시 열면 타이머가 취소되고 잠금은 사라진다 (새 promptState)
        let fx = d.send(Input::LinkClicked);
        assert!(fx.contains(&Effect::CancelTimer(TimerId::Lock)));
        assert!(!d.acct.locked(d.now));
        // 1시간 이상
        d.start_username("alice", false);
        d.typ("x");
        d.send(Input::Submit);
        d.reply(Err(r#"locked|{"retryAfter":3600}"#));
        assert_eq!(d.view().hint, "비밀번호를 너무 많이 틀렸습니다. 1시간 뒤 다시 시도해주세요.");
        // 다른 단계에서 locked는 그냥 코드 문자열
        d.show(PromptStep::Handle);
        d.typ("abc");
        d.send(Input::Submit);
        d.reply(Err(r#"locked|{"retryAfter":9}"#));
        assert_eq!(d.view().hint, "locked");
        assert!(!d.acct.locked(d.now));
    }

    #[test]
    fn lock_timer_stops_when_view_changes() {
        let mut d = Drv::new();
        d.start_username("alice", false);
        d.typ("x");
        d.send(Input::Submit);
        d.reply(Err(r#"locked|{"retryAfter":60}"#));
        d.send(Input::ViewChanged(View::Home));
        let fx = d.send(Input::Timer(TimerId::Lock));
        assert_eq!(fx, vec![Effect::CancelTimer(TimerId::Lock)]);
    }

    #[test]
    fn network_error_at_each_step() {
        let net = "error sending request for url (https://x/api): connection refused";
        // 1) ID 확인
        let mut d = Drv::new();
        d.prefs.log_enabled = true;
        d.show(PromptStep::Username);
        d.typ("alice");
        d.send(Input::Submit);
        let fx = d.reply(Err(net));
        assert!(fx.contains(&Effect::StartTimer { id: TimerId::OfflineCheck, interval_ms: 60, repeat: false }));
        assert!(fx.iter().any(|e| matches!(e, Effect::Log(l) if l.starts_with("api: network error on GET api/username?name=alice: error sending"))));
        assert_eq!(d.view().hint, net);
        assert_eq!(d.view().value, "alice");
        assert!(!d.acct.is_busy());
        // 60ms 뒤 연결 끊김 팝업
        assert_eq!(d.send(Input::Timer(TimerId::OfflineCheck)), vec![Effect::ShowOffline]);
        // 이미 offline이면 타이머를 걸지 않는다
        d.send(Input::Submit);
        let fx = d.reply(Err(net));
        assert!(!fx.iter().any(|e| matches!(e, Effect::StartTimer { .. })));

        // 2) 로그인
        let mut d = Drv::new();
        d.start_username("alice", false);
        d.typ("pw");
        d.send(Input::Submit);
        d.reply(Err("http_503"));
        assert_eq!(d.view().hint, "http_503");
        assert!(d.acct.step() == Some(PromptStep::Login));
        // 4xx 코드는 네트워크 오류가 아니다
        d.send(Input::Submit);
        let fx = d.reply(Err("http_404"));
        assert!(!fx.iter().any(|e| matches!(e, Effect::StartTimer { .. })));

        // 3) 가입
        let mut d = Drv::new();
        d.pending_to_confirm();
        d.send(Input::Submit);
        let fx = d.reply(Err(net));
        assert_eq!(d.view().hint, net);
        assert!(fx.iter().any(|e| matches!(e, Effect::StartTimer { id: TimerId::OfflineCheck, .. })));
        assert_eq!(d.acct.step(), Some(PromptStep::PasswordConfirm));
        // 서버가 ID를 이미 쓰는 중이면 확인 단계에 오류가 보인다
        d.send(Input::Submit);
        d.reply(Err("username_taken"));
        assert_eq!(d.view().hint, "이미 사용 중인 ID입니다.");

        // 4) 사용자명
        let mut d = Drv::new();
        d.prefs.token = Some("t".into());
        d.show(PromptStep::Handle);
        d.typ("abc");
        d.send(Input::Submit);
        d.reply(Err(net));
        assert_eq!(d.view().hint, net);
        d.send(Input::Submit);
        d.reply(Ok(json!({"valid": true, "available": true})));
        d.reply(Err(net));
        assert_eq!(d.view().hint, net);
        assert!(d.prefs.handle.is_none());

        // 5) 별명 (서버 저장 실패는 화면에 오류, 로컬 저장 안 함)
        let mut d = Drv::new();
        d.prefs.token = Some("t".into());
        d.show(PromptStep::Nickname);
        d.typ("달");
        d.send(Input::Submit);
        d.reply(Err(net));
        assert_eq!(d.view().hint, net);
        assert_eq!(d.prefs.nickname, "");
        assert_eq!(d.acct.view(), View::Prompt);

        // 6) 로그아웃: 네트워크 오류여도 로그아웃은 계속된다
        let mut d = Drv::new();
        d.prefs.token = Some("t".into());
        d.send(Input::Logout);
        d.send(Input::DialogConfirm);
        let fx = d.reply(Err(net));
        assert!(fx.iter().any(|e| matches!(e, Effect::ConsoleError(m) if m == net)));
        assert!(d.prefs.token.is_none());
        assert_eq!(d.acct.step(), Some(PromptStep::Username));

        // 7) 오프라인 확인 타이머는 구름 안에서는 팝업을 띄우지 않는다
        let mut d = Drv::new();
        d.send(Input::ViewChanged(View::Session));
        assert!(d.send(Input::Timer(TimerId::OfflineCheck)).is_empty());
    }

    impl Drv {
        /// 가입 확인 단계까지 진행한다.
        fn pending_to_confirm(&mut self) {
            self.start_username("alice", true);
            self.typ("abc12345");
            self.send(Input::Submit);
            self.typ("abc12345");
        }
    }

    #[test]
    fn nickname_put_404_is_tolerated_and_guest_skips_server() {
        let mut d = Drv::new();
        d.prefs.token = Some("t".into());
        d.show(PromptStep::Nickname);
        d.typ("달");
        d.send(Input::Submit);
        let fx = d.reply(Err("http_404"));
        assert_eq!(d.prefs.nickname, "달");
        assert!(fx.contains(&Effect::SetView(View::Home)));
        // 405도 마찬가지
        d.show(PromptStep::Nickname);
        d.typ("별");
        d.send(Input::Submit);
        d.reply(Err("http_405"));
        assert_eq!(d.prefs.nickname, "별");
        // 토큰 없음: 서버 호출 없이 바로 저장
        let mut d = Drv::new();
        d.show(PromptStep::Nickname);
        d.typ("게스트");
        d.send(Input::Submit);
        assert!(d.apis.is_empty());
        assert_eq!(d.prefs.nickname, "게스트");
        assert_eq!(d.acct.view(), View::Home);
    }

    #[test]
    fn guest_path_confirm_and_cancel() {
        let mut d = Drv::new();
        d.prefs.seat_returns = vec![json!(1)];
        d.prefs.username = Some("old".into());
        d.prefs.token = Some("tok".into());
        d.show(PromptStep::Username);
        // 링크 -> 확인 대화상자
        assert!(d.acct.guest_confirm_view().is_none());
        d.send(Input::LinkClicked);
        let m = d.acct.guest_confirm_view().expect("modal");
        assert_eq!(m.text, "계정 없이도 사용할 수 있지만 일부 기능 사용에 제약이 있을 수 있습니다.");
        assert_eq!((m.confirm, m.cancel), ("확인", "취소"));
        // 취소: 아무것도 바뀌지 않는다
        d.send(Input::GuestCancelled);
        assert!(d.acct.guest_confirm_view().is_none());
        assert_eq!(d.prefs.token.as_deref(), Some("tok"));
        assert_eq!(d.acct.step(), Some(PromptStep::Username));
        // 확인: 게스트 상태, 저장은 하지 않는다
        d.send(Input::LinkClicked);
        let before = d.persists;
        d.send(Input::GuestConfirmed);
        assert_eq!(d.persists, before);
        assert!(d.prefs.is_guest && d.prefs.token.is_none() && d.prefs.username.is_none());
        assert!(d.prefs.seat_returns.is_empty());
        assert_eq!(d.acct.step(), Some(PromptStep::Nickname));
        assert!(d.acct.guest_confirm_view().is_none());
        d.typ("손님");
        d.send(Input::Submit);
        assert!(d.apis.is_empty());
        assert_eq!(d.prefs.nickname, "손님");
        assert_eq!(d.acct.view(), View::Home);
        // 확인 없이 GuestConfirmed는 무시
        assert!(d.send(Input::GuestConfirmed).is_empty());
    }

    #[test]
    fn guest_confirm_persists_if_resume_was_cleared() {
        let mut d = Drv::new();
        d.prefs.resume_code = Some("ABCDEF".into());
        d.show(PromptStep::Username);
        d.send(Input::LinkClicked);
        let fx = d.send(Input::GuestConfirmed);
        // clearResume이 저장을 요청하면 게스트 상태도 같이 저장된다 (JS 그대로)
        assert_eq!(fx[0], Effect::Persist { request: None });
    }

    #[test]
    fn link_goes_back_to_username_from_later_steps() {
        let mut d = Drv::new();
        d.start_username("alice", false);
        assert_eq!(d.acct.step(), Some(PromptStep::Login));
        d.send(Input::LinkClicked);
        assert_eq!(d.acct.step(), Some(PromptStep::Username));
        assert_eq!(d.view().value, "");
        // 사용자명/별명 단계에는 링크가 없다
        d.show(PromptStep::Handle);
        assert!(d.send(Input::LinkClicked).is_empty());
        assert_eq!(d.acct.step(), Some(PromptStep::Handle));
    }

    #[test]
    fn change_handle_and_nickname_from_settings_with_back() {
        let mut d = Drv::new();
        d.prefs.token = Some("t".into());
        d.prefs.nickname = "달".into();
        d.prefs.handle = Some("moon".into());
        d.send(Input::ViewChanged(View::Home));
        // 별명 변경 -> 값이 채워지고 돌아가기가 보인다
        let fx = d.send(Input::ChangeNickname);
        assert!(fx.contains(&Effect::CloseSettings));
        let v = d.view();
        assert_eq!((v.step, v.value.as_str(), v.back_visible, v.submit_enabled), (PromptStep::Nickname, "달", true, true));
        assert_eq!(v.extra2, Some("사용자명 사용"));
        let fx = d.send(Input::Back);
        assert_eq!(fx, vec![Effect::SetView(View::Home), Effect::OpenSettingsAccountTab]);
        assert_eq!(d.acct.view(), View::Home);
        // 두 번째 Back은 설정을 다시 열지 않는다 (promptFromSettings가 꺼졌다)
        let fx = d.send(Input::Back);
        assert!(fx.is_empty() || !fx.contains(&Effect::OpenSettingsAccountTab));

        // 사용자명 변경 -> 저장 -> 돌아가기 없이 원래 화면
        d.send(Input::ChangeHandle);
        let v = d.view();
        assert_eq!((v.step, v.value.as_str(), v.back_visible), (PromptStep::Handle, "moon", true));
        d.typ("Sun.Light");
        assert_eq!(d.view().value, "sun.light");
        d.send(Input::Submit);
        d.reply(Ok(json!({"valid": true, "available": true})));
        d.reply(Ok(json!({"handle": "sun.light"})));
        assert_eq!(d.prefs.handle.as_deref(), Some("sun.light"));
        assert_eq!(d.acct.view(), View::Home);
        assert!(!d.acct.is_busy());

        // 구름 안에서 별명 변경: 저장 뒤 구름으로 돌아가고 별명을 알린다
        d.send(Input::SessionJoined(true));
        d.send(Input::ViewChanged(View::Session));
        d.send(Input::ChangeNickname);
        d.typ("새 별명");
        d.send(Input::Submit);
        let fx = d.reply(Ok(json!({})));
        assert!(fx.contains(&Effect::SendNick));
        assert!(fx.contains(&Effect::SetView(View::Session)));
        assert_eq!(d.prefs.nickname, "새 별명");
        // 구름 안에서 Back
        d.send(Input::ChangeHandle);
        let fx = d.send(Input::Back);
        assert_eq!(fx, vec![Effect::SetView(View::Session), Effect::OpenSettingsAccountTab]);
    }

    #[test]
    fn use_handle_and_random_nickname() {
        let mut d = Drv::new();
        d.prefs.token = Some("t".into());
        d.prefs.handle = Some("moon".into());
        d.show(PromptStep::Nickname);
        d.send(Input::RandomNickname { pick: "빠른 여우".into() });
        assert_eq!(d.view().value, "빠른 여우");
        assert!(d.view().submit_enabled);
        // 사용자명 사용: 빈 별명을 서버에 저장
        d.send(Input::UseHandleAsNickname);
        let (m, p, _, b) = d.next_api();
        assert_eq!((m, p.as_str(), b), (Method::Put, "api/nickname", Some(json!({"nickname": ""}))));
        assert!(!d.acct.is_busy());
        d.reply(Err("http_500"));
        // 오류는 코드 해석 없이 원문
        assert_eq!(d.view().hint, "http_500");
        d.send(Input::UseHandleAsNickname);
        d.reply(Ok(json!({})));
        assert_eq!(d.prefs.nickname, "");
        assert_eq!(d.acct.view(), View::Home);
        // 무작위 설정은 별명 단계에서만
        d.show(PromptStep::Handle);
        assert!(d.send(Input::RandomNickname { pick: "x".into() }).is_empty());
        assert!(d.send(Input::UseHandleAsNickname).is_empty());
    }

    #[test]
    fn logout_flow() {
        // 로그인 상태 + 구름 안
        let mut d = Drv::new();
        d.prefs.token = Some("tok".into());
        d.prefs.username = Some("alice".into());
        d.prefs.nickname = "달".into();
        d.prefs.handle = Some("moon".into());
        d.prefs.seat_returns = vec![json!(1)];
        d.prefs.resume_code = Some("ABCDEF".into());
        d.send(Input::ViewChanged(View::Session));
        d.send(Input::SessionJoined(true));
        d.send(Input::Logout);
        let m = d.acct.dialog_view().expect("dialog");
        assert_eq!((m.text, m.confirm, m.cancel), ("정말 로그아웃 할까요?", "로그아웃", "취소"));
        // 취소
        d.send(Input::DialogCancel);
        assert!(d.acct.dialog_view().is_none());
        assert_eq!(d.prefs.token.as_deref(), Some("tok"));
        // 확인
        d.send(Input::Logout);
        let fx = d.send(Input::DialogConfirm);
        assert_eq!(fx[0], Effect::LeaveSession);
        assert_eq!(fx[1], Effect::ClearChatCache);
        assert!(matches!(&fx[2], Effect::Api { method: Method::Post, path, token: Some(t), body: None, .. } if path == "api/logout" && t == "tok"));
        assert!(d.acct.dialog_view().is_none());
        let fx = d.reply(Ok(json!({})));
        assert!(fx.contains(&Effect::Persist { request: None }));
        assert!(d.prefs.token.is_none() && d.prefs.username.is_none() && d.prefs.handle.is_none());
        assert_eq!(d.prefs.nickname, "");
        assert!(d.prefs.seat_returns.is_empty() && d.prefs.resume_code.is_none());
        assert_eq!(d.acct.step(), Some(PromptStep::Username));
        assert_eq!(d.acct.view(), View::Prompt);

        // 게스트 로그아웃: 서버 호출 없음
        let mut d = Drv::new();
        d.prefs.is_guest = true;
        d.prefs.nickname = "손님".into();
        d.send(Input::Logout);
        let fx = d.send(Input::DialogConfirm);
        assert!(!fx.iter().any(|e| matches!(e, Effect::Api { .. })));
        assert!(!fx.contains(&Effect::LeaveSession));
        assert!(!d.prefs.is_guest);
        assert_eq!(d.acct.step(), Some(PromptStep::Username));
        // 확인 대화상자가 없으면 DialogConfirm은 무시
        assert!(d.send(Input::DialogConfirm).is_empty());
    }

    #[test]
    fn dead_change_dialogs_still_port() {
        let mut d = Drv::new();
        d.prefs.handle = Some("moon".into());
        d.send(Input::ViewChanged(View::Session));
        d.send(Input::SessionJoined(true));
        d.send(Input::OpenDialog(AccountDialog::ChangeHandle));
        assert_eq!(d.acct.dialog_view().expect("d").text, "사용자명을 변경하려면 구름에서 떠나야 해요.");
        assert_eq!(d.acct.dialog_view().expect("d").confirm, "나가기");
        let fx = d.send(Input::DialogConfirm);
        assert_eq!(fx[0], Effect::LeaveSession);
        assert_eq!(d.view().value, "moon");
        // 이 경로는 promptFromSettings를 켜지 않으므로 Back은 설정을 열지 않는다
        let fx = d.send(Input::Back);
        assert_eq!(fx, vec![Effect::SetView(View::Home)]);
        d.send(Input::OpenDialog(AccountDialog::ChangeNickname));
        assert_eq!(d.acct.dialog_view().expect("d").text, "별명을 수정하려면 구름에서 떠나야 해요.");
    }

    #[test]
    fn live_normalisation_and_limits() {
        let mut d = Drv::new();
        d.show(PromptStep::Username);
        d.typ("A_b.C9");
        assert_eq!(d.view().value, "a_b.c9");
        d.typ("한글");
        assert_eq!(d.view().value, "한글");
        assert!(!d.view().submit_enabled);
        d.typ(&"a".repeat(40));
        assert_eq!(d.view().value.len(), 32);
        assert!(d.view().submit_enabled);

        d.show(PromptStep::Handle);
        d.typ("Ab Cd-Ef_G.한1");
        assert_eq!(d.view().value, "abcdef_g.1");
        d.typ("ab");
        assert!(!d.view().submit_enabled);
        d.typ("abc");
        assert!(d.view().submit_enabled);
        d.typ(&"x".repeat(30));
        assert_eq!(d.view().value.len(), 16);

        d.show(PromptStep::Nickname);
        d.typ("   ");
        assert!(!d.view().submit_enabled);
        d.typ(&"가".repeat(128));
        assert_eq!(d.view().hint, "별명은 최대 128자까지 설정할 수 있습니다.");
        assert!(d.view().submit_enabled);
        d.typ(&"가".repeat(129));
        assert!(!d.view().submit_enabled);
        d.typ("a\u{202e}b");
        assert!(!d.view().submit_enabled);
        d.typ("달빛");
        assert_eq!(d.view().hint, "별명은 중복 설정 가능합니다.");

        // 눈 아이콘
        d.show(PromptStep::Password);
        assert!(d.view().masked);
        d.send(Input::TogglePasswordVisible);
        assert!(!d.view().masked);
        d.send(Input::TogglePasswordVisible);
        assert!(d.view().masked);
        d.send(Input::TogglePasswordVisible);
        // 렌더(오류 표시 등) 뒤에는 다시 가려진다
        d.typ("abcdefgh");
        d.send(Input::Submit);
        assert!(d.view().masked);
        // 비밀번호는 정규화하지 않는다
        d.show(PromptStep::Login);
        d.typ("PassWord");
        assert_eq!(d.view().value, "PassWord");
        d.show(PromptStep::Handle);
        assert!(!d.view().masked && !d.view().eye_visible);
    }

    #[test]
    fn enter_works_while_busy_but_button_does_not() {
        let mut d = Drv::new();
        d.show(PromptStep::Username);
        d.typ("alice");
        d.send(Input::Submit);
        assert!(d.send(Input::Submit).is_empty());
        let fx = d.send(Input::Enter);
        assert!(matches!(fx[0], Effect::Api { .. }));
        assert_eq!(d.apis.len(), 2);
        // 둘 다 응답이 오면 둘 다 적용된다 (JS 그대로)
        d.reply(Ok(json!({"valid": true, "available": true})));
        d.reply(Ok(json!({"valid": true, "available": false})));
        assert_eq!(d.acct.step(), Some(PromptStep::Login));
        assert!(!d.acct.is_busy());
    }

    #[test]
    fn server_error_codes_and_username_validation() {
        let mut d = Drv::new();
        d.show(PromptStep::Username);
        d.typ("alice");
        d.send(Input::Submit);
        d.reply(Ok(json!({"valid": false})));
        assert_eq!(d.view().hint, "ID 형식이 올바르지 않습니다.");
        d.send(Input::Submit);
        d.reply(Ok(Value::Null));
        assert!(d.view().hint.starts_with("Cannot read properties of null"));
        for (code, text) in [
            ("invalid_username", "ID 형식이 올바르지 않습니다."),
            ("invalid_password", "비밀번호는 8~32자의 영문, 숫자, 특수문자만 사용할 수 있어요."),
            ("unauthorized", "로그인이 만료되었어요. 다시 로그인해주세요."),
            ("username_taken", "이미 사용 중인 ID입니다."),
        ] {
            d.send(Input::Submit);
            d.reply(Err(code));
            assert_eq!(d.view().hint, text, "{code}");
        }
        // 사용자명: 형식/중복
        d.show(PromptStep::Handle);
        d.typ("abc");
        d.send(Input::Submit);
        d.reply(Ok(json!({"valid": false})));
        assert_eq!(d.view().hint, "사용자명 형식이 올바르지 않습니다.");
        d.send(Input::Submit);
        d.reply(Ok(json!({"valid": true, "available": false})));
        assert_eq!(d.view().hint, "사용할 수 없는 사용자명입니다.");
        assert_eq!(d.apis.len(), 0);
    }

    #[test]
    fn handle_step_continues_to_nickname_when_not_cancelable() {
        let mut d = Drv::new();
        d.prefs.token = Some("t".into());
        d.show(PromptStep::Handle);
        d.typ("abc");
        d.send(Input::Submit);
        d.reply(Ok(json!({"valid": true, "available": true})));
        // 응답에 handle이 없으면 입력값
        d.reply(Ok(json!({})));
        assert_eq!(d.prefs.handle.as_deref(), Some("abc"));
        assert_eq!(d.acct.step(), Some(PromptStep::Nickname));
        // showPrompt 시점에 handle이 있었으므로 "사용자명 사용" 버튼이 보인다
        assert_eq!(d.view().extra2, Some("사용자명 사용"));
    }

    #[test]
    fn enter_home_variants() {
        // 일반
        let mut d = Drv::new();
        d.prefs.token = Some("t".into());
        let fx = d.send(Input::EnterHome);
        assert!(fx.contains(&Effect::SetView(View::Home)));
        // 게스트 (토큰 없음): 저장 없이 홈
        let mut d = Drv::new();
        d.prefs.is_guest = true;
        let before = d.persists;
        let fx = d.send(Input::EnterHome);
        assert_eq!(fx, vec![Effect::SetView(View::Home)]);
        assert_eq!(d.persists, before);
        // 이어 들어갈 자리가 있고 "방금 나간" 자리가 아님 -> 다시 들어가 보기
        let mut d = Drv::new();
        d.prefs.token = Some("t".into());
        d.prefs.resume_code = Some("ABCDEF".into());
        d.prefs.resume_key = Some("k".into());
        let fx = d.send(Input::EnterHome);
        let Effect::ResumeSession { request } = fx[0].clone() else { panic!("{fx:?}") };
        assert!(d.send(Input::Resumed { request, joined: true }).is_empty());
        // 실패하면 홈으로
        let fx = d.send(Input::EnterHome);
        let Effect::ResumeSession { request } = fx[0].clone() else { panic!("{fx:?}") };
        let fx = d.send(Input::Resumed { request, joined: false });
        assert!(fx.contains(&Effect::SetView(View::Home)));
        // 방금 나간 자리가 유효하면 다시 들어가지 않는다
        d.prefs.left_at = Some(T0 - 1000);
        let fx = d.send(Input::EnterHome);
        assert!(!fx.iter().any(|e| matches!(e, Effect::ResumeSession { .. })));
        // 만료됐으면 기록을 지우고 저장한 뒤에도 다시 들어가 본다 (JS는 이미 평가한 조건으로 resumeSession을 부른다)
        d.prefs.left_at = Some(T0 - LEFT_GRACE_MS);
        let fx = d.send(Input::EnterHome);
        assert!(fx.contains(&Effect::Persist { request: None }));
        assert!(d.prefs.resume_code.is_none());
        assert!(fx.iter().any(|e| matches!(e, Effect::ResumeSession { .. })));
    }

    #[test]
    fn stale_or_unknown_replies_are_ignored() {
        let mut d = Drv::new();
        d.show(PromptStep::Username);
        assert!(d.send(Input::ApiFinished { request: 999, result: Ok(json!({})) }).is_empty());
        assert!(d.send(Input::PersistFinished { request: 999 }).is_empty());
        assert!(d.send(Input::Resumed { request: 999, joined: true }).is_empty());
        assert!(d.send(Input::Back).is_empty());
        // 프롬프트 밖에서의 입력은 무시
        d.send(Input::ViewChanged(View::Home));
        assert!(d.send(Input::Submit).is_empty());
        d.typ("abc");
        assert_eq!(d.view().value, "");
    }

    #[test]
    fn api_error_helpers() {
        for ok in ["invalid_credentials", "locked|{\"retryAfter\":3}", "http_404", "a1_b"] {
            assert!(!ApiError(ok.into()).is_network(), "{ok}");
        }
        for net in ["http_500", "http_503|x", "Error: failed", "", "Locked", "a|b\nc", "connection refused"] {
            assert!(ApiError(net.into()).is_network(), "{net}");
        }
        let e = ApiError(r#"invalid_credentials|{"attempts":1}"#.into());
        let (code, extra) = e.parts();
        assert_eq!((code, extra["attempts"].as_i64()), ("invalid_credentials", Some(1)));
        let (code, extra) = parse_error("locked|not json");
        assert_eq!((code, extra), ("locked", json!({})));
        assert_eq!(encode_uri_component("a b/한"), "a%20b%2F%ED%95%9C");
        assert_eq!(Method::Put.as_str(), "PUT");
    }

    #[test]
    fn prefs_json_keys_and_defaults() {
        let p: AccountPrefs = serde_json::from_value(json!({})).expect("defaults");
        assert_eq!(p, AccountPrefs::default());
        assert_eq!(p.server_url, "https://cr.nanliburusu.com/");
        let p: AccountPrefs = serde_json::from_value(json!({
            "serverUrl": "http://x/", "username": "a", "token": "t", "isGuest": true, "nickname": null, "handle": "h",
            "seatReturns": [1], "resumeCode": "ABCDEF", "resumeKey": "k", "leftAt": 12.0, "roomTicket": {"a": 1}, "logEnabled": true
        }))
        .expect("parse");
        assert_eq!((p.nickname.as_str(), p.left_at, p.is_guest), ("", Some(12), true));
        let v = serde_json::to_value(&p).expect("ser");
        for k in ["serverUrl", "username", "token", "isGuest", "nickname", "handle", "seatReturns", "resumeCode", "resumeKey", "leftAt", "roomTicket", "logEnabled"] {
            assert!(v.get(k).is_some(), "{k}");
        }
        assert_eq!(v.as_object().map(|o| o.len()), Some(12));
    }
}
