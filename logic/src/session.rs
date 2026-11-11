//! 구름 입장·재연결·퇴장을 다루는 세션 상태 기계. main.js의 전역 변수와 async 흐름을 순수 리듀서로 옮겼다.
//!
//! 시계, 네트워크, 타이머, 화면을 직접 건드리지 않는다. 입력(`Input`)을 받아 상태를 바꾸고 바깥에 시킬 일(`Effect`)만 돌려준다.
//! JS의 `await`는 `Effect` 하나와, 나중에 같은 시도 번호를 달고 돌아오는 `Input` 하나로 나뉜다.
//! 주석의 `main.js Lnnn`은 옮겨 온 JS 줄 번호다. `FLAG`로 시작하는 주석은 JS의 이상한 동작을 그대로 옮겼다는 표시다.

use std::collections::{BTreeMap, VecDeque};
use std::fmt;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

use crate::format::{
    RECONNECT_AUTH_EXPIRED, RECONNECT_ROOM_CLOSED, ROOM_ACK_TIMEOUT, WAITING_FOR_ROOM, connect_error_message,
    session_error_message,
};
use crate::seat_returns::{
    LEFT_GRACE_MS, SeatSettings, find_return_seat, forget_seat, latest_return_seat, remember_seat, return_seats,
};

/// 입장 응답을 기다리는 최대 시간(ms). main.js L2247.
pub const ROOM_ACK_MS: u64 = 15_000;
/// 설정 저장을 모아서 하는 지연(ms). main.js L2337.
pub const PERSIST_DEBOUNCE_MS: u64 = 1_000;
/// 잠금 시각이 지난 뒤 화면을 갱신하기까지 더하는 여유(ms). main.js L1395.
const CHAT_LOCK_SLACK_MS: i64 = 50;
/// 연결 끊김 팝업의 재시도 확인 주기(ms). main.js L3269.
const OFFLINE_TICK_MS: u64 = 1_000;
/// API 네트워크 오류 뒤 오프라인 팝업을 띄우기까지의 지연(ms). main.js L637.
const API_OFFLINE_DELAY_MS: u64 = 60;
/// 기본 이모지. main.js L21.
const DEFAULT_EMOJI: &str = "1f4a7";
/// 자리비움 이모지. main.js L1770 근처의 SLEEP_EMOJI.
const SLEEP_EMOJI: &str = "1f634";

// ---------------------------------------------------------------------------------------------
// 설정
// ---------------------------------------------------------------------------------------------

/// 입장 입장권. settings.json의 roomTicket과 같은 모양.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomTicket {
    /// 입장권이 속한 구름 코드.
    pub code: Option<String>,
    /// 서버가 발급한 입장권 값.
    pub token: String,
}

/// 이 로직이 읽고 쓰는 settings.json 항목만 모은 구조. 나머지 키는 `seat.other`에 그대로 남는다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionPrefs {
    /// serverUrl, isGuest, username, seatReturns와 알 수 없는 나머지 키.
    #[serde(flatten)]
    pub seat: SeatSettings,
    /// 다시 들어갈 구름 코드.
    #[serde(rename = "resumeCode", default)]
    pub resume_code: Option<String>,
    /// 다시 들어갈 자리의 키.
    #[serde(rename = "resumeKey", default)]
    pub resume_key: Option<String>,
    /// 떠나기로 나간 시각(ms).
    #[serde(rename = "leftAt", default)]
    pub left_at: Option<i64>,
    /// 서버가 다시 켜졌을 때 방을 되살리는 입장권.
    #[serde(rename = "roomTicket", default)]
    pub room_ticket: Option<RoomTicket>,
    /// 서버가 발급한 게스트 식별 값.
    #[serde(default)]
    pub gid: Option<String>,
    /// 로그인 토큰.
    #[serde(default)]
    pub token: Option<String>,
    /// 표시 이름.
    #[serde(default)]
    pub nickname: String,
    /// 사용자명(@handle).
    #[serde(default)]
    pub handle: Option<String>,
    /// 내 이모지 코드.
    #[serde(default)]
    pub emoji: Option<String>,
    /// 새 구름을 공개로 만들지 여부.
    #[serde(rename = "pinPublic", default)]
    pub pin_public: bool,
    /// 새 구름의 채팅을 켤지 여부.
    #[serde(rename = "pinChat", default)]
    pub pin_chat: bool,
    /// 키보드 소리 묶음.
    #[serde(rename = "keyboardSound", default)]
    pub keyboard_sound: String,
    /// 마우스 소리 묶음.
    #[serde(rename = "mouseSound", default)]
    pub mouse_sound: String,
    /// 타블렛 소리 묶음.
    #[serde(rename = "tabletSound", default)]
    pub tablet_sound: String,
    /// 사용자별 음량(uid -> 0~100).
    #[serde(rename = "userVolumes", default)]
    pub user_volumes: Map<String, Value>,
    /// 진단 로그를 남길지 여부.
    #[serde(rename = "logEnabled", default)]
    pub log_enabled: bool,
}

impl SessionPrefs {
    /// 서버 주소.
    fn server_url(&self) -> &str {
        &self.seat.server_url
    }

    /// 표시 이름 (displayName, main.js L338).
    fn display_name(&self) -> String {
        let nickname = js_trim(&self.nickname);
        if !nickname.is_empty() {
            return nickname.to_string();
        }
        match nonempty(&self.handle) {
            Some(handle) => format!("@{handle}"),
            None => "게스트".to_string(),
        }
    }
}

/// 값이 있고 비어 있지 않으면 꺼낸다 (JS의 truthy 문자열).
fn nonempty(value: &Option<String>) -> Option<&str> {
    value.as_deref().filter(|s| !s.is_empty())
}

/// 0이 아닌 시각만 꺼낸다 (JS에서 0은 falsy).
fn nonzero(value: Option<i64>) -> Option<i64> {
    value.filter(|&v| v != 0)
}

/// JS의 trim과 같은 공백 기준으로 앞뒤를 자른다.
fn js_trim(text: &str) -> &str {
    text.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}')
}

/// JS 템플릿 문자열에서 undefined가 찍히는 모양.
fn js_opt<T: fmt::Display>(value: Option<T>) -> String {
    value.map_or_else(|| "undefined".to_string(), |v| v.to_string())
}

/// JS의 `Number(value) || 0`에 가까운 변환. NaN은 0으로 본다.
fn js_number(value: &Value) -> f64 {
    let n = match value {
        Value::Number(n) => n.as_f64().unwrap_or(f64::NAN),
        Value::String(s) => {
            let t = js_trim(s);
            if t.is_empty() { 0.0 } else { t.parse::<f64>().unwrap_or(f64::NAN) }
        }
        Value::Bool(b) => f64::from(u8::from(*b)),
        Value::Null => 0.0,
        _ => f64::NAN,
    };
    if n.is_nan() { 0.0 } else { n }
}

// ---------------------------------------------------------------------------------------------
// 서버 메시지
// ---------------------------------------------------------------------------------------------

/// JS의 `!!value`처럼 아무 JSON 값이나 불리언으로 읽는다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Truthy(pub bool);

impl<'de> Deserialize<'de> for Truthy {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Ok(Truthy(match value {
            Value::Null => false,
            Value::Bool(b) => b,
            Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0 && !f.is_nan()),
            Value::String(s) => !s.is_empty(),
            _ => true,
        }))
    }
}

impl Serialize for Truthy {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bool(self.0)
    }
}

/// 구름 참가자 한 명. 화면이 쓰는 나머지 필드는 `other`에 그대로 둔다.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Member {
    /// 자리 번호.
    #[serde(default)]
    pub slot: Option<i64>,
    /// 기기 식별 값.
    #[serde(default)]
    pub cid: Option<String>,
    /// 표시 이름.
    #[serde(default)]
    pub nick: Option<String>,
    /// 계정 식별 값.
    #[serde(default)]
    pub uid: Option<String>,
    /// 연결이 끊긴 채 자리를 지키는 중인지.
    #[serde(default)]
    pub offline: Truthy,
    /// 끊겼다가 돌아온 참가자인지.
    #[serde(default)]
    pub reconnected: Truthy,
    /// 위 필드 밖의 나머지 값.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

impl Member {
    /// 참가자를 구분하는 키 (`member.cid || slot-N`).
    fn key(&self) -> String {
        match nonempty(&self.cid) {
            Some(cid) => cid.to_string(),
            None => format!("slot-{}", js_opt(self.slot)),
        }
    }
}

/// 입장 응답(`joined`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Joined {
    /// 구름 코드.
    #[serde(default)]
    pub code: Option<String>,
    /// 내 자리 번호.
    #[serde(default)]
    pub me: Option<i64>,
    /// 호스트 자리 번호.
    #[serde(default)]
    pub host: Option<i64>,
    /// 참가자 목록.
    #[serde(default)]
    pub members: Option<Vec<Member>>,
    /// 공개 구름인지.
    #[serde(default)]
    pub public: Truthy,
    /// 채팅이 켜져 있는지.
    #[serde(default)]
    pub chat: Truthy,
    /// 채팅을 끌 수 있는 시간이 남은 길이(ms).
    #[serde(rename = "chatLock", default)]
    pub chat_lock: Option<Value>,
    /// 서버가 아닌 Rust가 붙여 주는 채팅 기록.
    #[serde(default)]
    pub history: Option<Value>,
}

/// 자리 키 발급(`resume`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ResumeMsg {
    /// 구름 코드.
    #[serde(default)]
    pub code: Option<String>,
    /// 새 자리 키.
    #[serde(default)]
    pub key: Option<String>,
}

/// 참가자 변동(`members`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct MembersMsg {
    /// 참가자 목록.
    #[serde(default)]
    pub members: Option<Vec<Member>>,
    /// 호스트 자리 번호.
    #[serde(default)]
    pub host: Option<i64>,
    /// 공개 구름인지.
    #[serde(default)]
    pub public: Truthy,
    /// 채팅이 켜져 있는지.
    #[serde(default)]
    pub chat: Truthy,
    /// 채팅을 끌 수 있는 시간이 남은 길이(ms).
    #[serde(rename = "chatLock", default)]
    pub chat_lock: Option<Value>,
}

/// 게스트 식별 값(`gid`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct GidMsg {
    /// 값. 문자열이 아니면 무시한다.
    #[serde(default)]
    pub gid: Option<Value>,
}

/// 입장권(`ticket`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct TicketMsg {
    /// 구름 코드.
    #[serde(default)]
    pub code: Option<String>,
    /// 입장권 값. 문자열이 아니면 무시한다.
    #[serde(default)]
    pub ticket: Option<Value>,
}

/// 오류(`error`).
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ErrorMsg {
    /// 오류 코드.
    #[serde(default)]
    pub error: Option<String>,
}

/// 이 로직이 해석하는 서버 메시지. 모르는 `t`는 `Other`로 받아 무시한다.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "t")]
pub enum ServerMessage {
    /// 입장 응답.
    #[serde(rename = "joined")]
    Joined(Joined),
    /// 자리 키.
    #[serde(rename = "resume")]
    Resume(ResumeMsg),
    /// 참가자 변동.
    #[serde(rename = "members")]
    Members(MembersMsg),
    /// 게스트 식별 값.
    #[serde(rename = "gid")]
    Gid(GidMsg),
    /// 입장권.
    #[serde(rename = "ticket")]
    Ticket(TicketMsg),
    /// 채팅 (그대로 넘긴다).
    #[serde(rename = "chat")]
    Chat,
    /// 채팅 제한 (그대로 넘긴다).
    #[serde(rename = "chat_blocked")]
    ChatBlocked,
    /// 프로필 (그대로 넘긴다).
    #[serde(rename = "profile")]
    Profile,
    /// 떠나기 확인.
    #[serde(rename = "left")]
    Left,
    /// 오류.
    #[serde(rename = "error")]
    Error(ErrorMsg),
    /// 그 밖의 모든 `t`.
    #[serde(other)]
    Other,
}

// ---------------------------------------------------------------------------------------------
// 상태 조각
// ---------------------------------------------------------------------------------------------

/// 입장 의도. main.js의 sessionIntent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Intent {
    /// 새 구름 만들기.
    Create,
    /// 코드로 참가.
    Join,
    /// 공개 구름 무작위 참가.
    Random,
    /// 끊긴 구름으로 복귀.
    Resume,
    /// 나간 자리를 되찾는 참가. 내부에서만 만든다.
    Rejoin,
}

impl Intent {
    /// JS 문자열 값.
    pub fn as_str(self) -> &'static str {
        match self {
            Intent::Create => "create",
            Intent::Join => "join",
            Intent::Random => "random",
            Intent::Resume => "resume",
            Intent::Rejoin => "rejoin",
        }
    }

    /// 자리 키로 들어가는 의도인지 (isResumeIntent, main.js L2353).
    fn is_resume(self) -> bool {
        matches!(self, Intent::Resume | Intent::Rejoin)
    }
}

/// 화면 종류.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// 홈.
    Home,
    /// 로그인·이름 입력 프롬프트.
    Prompt,
    /// 구름 안.
    Session,
}

impl View {
    /// JS 문자열 값.
    fn as_str(self) -> &'static str {
        match self {
            View::Home => "home",
            View::Prompt => "prompt",
            View::Session => "session",
        }
    }
}

/// 홈 화면에서 알림이 붙을 버튼.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeAnchor {
    /// 공개된 구름 찾기 버튼.
    Find,
    /// 코드 입력의 화살표 버튼.
    Join,
}

/// 리듀서가 요청하는 타이머 종류.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum TimerId {
    /// 입장 응답 대기 15초. 시도 번호를 함께 든다.
    RoomAck {
        /// 타이머를 건 시도 번호.
        attempt: u64,
    },
    /// 설정 저장 모으기.
    Persist,
    /// 채팅 잠금 시각 이후 화면 갱신.
    ChatLock,
    /// 연결 끊김 팝업의 1초 주기.
    OfflineTick,
    /// API 네트워크 오류 뒤 오프라인 확인.
    ApiOffline,
}

/// 서버 도달 확인을 요청한 이유.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Purpose {
    /// connectSession 실패 뒤 확인 (L2261).
    ConnectFailed {
        /// 실패한 시도 번호.
        attempt: u64,
        /// 실패 사유.
        reason: String,
    },
    /// 연결 끊김 팝업의 재시도 (L3275).
    OfflineTick,
    /// startFlow의 첫 확인 (L3295).
    StartFlow {
        /// 끝났을 때 offlineBusy를 풀어야 하는지.
        release: bool,
    },
}

/// 연결 시도가 끝났을 때 이어서 할 일 (JS에서 `await connectSession()` 뒤에 오는 코드).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cont {
    /// 아무것도 하지 않는다.
    Nothing,
    /// 연결 끊김 팝업 재시도가 끝났으니 offlineBusy를 푼다 (L3283).
    ReleaseBusy,
    /// 시작할 때 복귀 시도 (L3235): 실패하면 startFlow.
    Init,
    /// enterHome의 복귀 시도 (L2370): 실패하면 홈으로.
    Home {
        /// 끝났을 때 offlineBusy를 풀어야 하는지.
        release: bool,
    },
}

/// 연결 끊김 동안 기다리는 disconnect 뒤에 시작할 연결.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Waiting {
    /// 기다리는 시도 번호.
    attempt: u64,
    /// 이만큼의 disconnect가 끝나야 시작한다.
    wait_for: u64,
}

/// 연결 시도 중 도착해 쌓아 둔 이벤트.
#[derive(Debug, Clone, PartialEq, Eq)]
enum SessionEvent {
    /// 서버 메시지.
    Message {
        /// 원문.
        raw: String,
        /// Rust가 알림음을 이미 재생했는지.
        notified: bool,
        /// Rust가 토스트를 이미 띄웠는지.
        toasted: bool,
    },
    /// 입력 소리 바이너리.
    Binary {
        /// 3바이트 단위 이벤트.
        data: Vec<u8>,
        /// Rust가 소리를 이미 재생했는지.
        played: bool,
    },
    /// 소켓 닫힘.
    Closed {
        /// 닫힌 사유.
        reason: String,
    },
}

/// 쌓아 둔 이벤트와 그 이벤트의 연결 번호.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Pending {
    /// 이벤트가 속한 연결 번호.
    connection_id: u64,
    /// 이벤트 내용.
    event: SessionEvent,
}

/// 내 정보 조회 결과.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Me {
    /// 계정 ID.
    pub username: Option<String>,
    /// 닉네임.
    pub nickname: Option<String>,
    /// 사용자명.
    pub handle: Option<String>,
}

/// 프롬프트 단계.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptStep {
    /// ID 입력.
    Username,
    /// 닉네임 입력.
    Nickname,
}

/// 돌아가기 팝업의 선택.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReturnChoice {
    /// 이전 구름으로 돌아간다.
    Confirm,
    /// 무작위 구름으로 간다.
    Random,
    /// 팝업을 닫는다.
    Dismiss,
}

// ---------------------------------------------------------------------------------------------
// 입력과 효과
// ---------------------------------------------------------------------------------------------

/// 리듀서에 들어오는 모든 사건.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    /// 앱 시작 때 복귀할지 정한다 (initialize, main.js L3191~L3238).
    Start,
    /// 구름 만들기·참가·무작위 참가 요청. `Create`는 홈의 만들기 버튼과 같다 (L1836, L1853).
    Enter {
        /// 입장 의도.
        intent: Intent,
        /// 구름 코드. 없으면 빈 문자열.
        code: Option<String>,
    },
    /// 코드 입력창의 참가 버튼 (L1837). 입력 원문을 넘긴다.
    JoinClicked {
        /// 입력창 내용.
        text: String,
    },
    /// 공개된 구름 찾기 버튼 (L1844).
    FindClicked,
    /// 돌아가기 팝업의 선택 (L496).
    ReturnDialog(ReturnChoice),
    /// 사용자가 구름을 떠난다 (L1575, L2839).
    Leave {
        /// 자리를 남겨 두고 나갈지.
        keep_seat: bool,
    },
    /// 업데이트를 받기 시작한다 (L2944).
    UpdateStarting,
    /// `Effect::Connect`의 응답.
    ConnectFinished {
        /// 응답이 속한 시도 번호.
        attempt: u64,
        /// 처음 받은 메시지 원문들, 또는 오류 문구.
        result: Result<Vec<String>, String>,
    },
    /// `Effect::Disconnect`의 응답.
    DisconnectFinished {
        /// 실패하면 오류 문구.
        result: Result<(), String>,
    },
    /// session-message 이벤트 (L2665).
    ServerMessage {
        /// 이벤트의 연결 번호.
        connection_id: u64,
        /// 메시지 원문.
        raw: String,
        /// Rust가 알림음을 이미 재생했는지.
        notified: bool,
        /// Rust가 토스트를 이미 띄웠는지.
        toasted: bool,
    },
    /// session-binary 이벤트 (L2666).
    ServerBinary {
        /// 이벤트의 연결 번호.
        connection_id: u64,
        /// 입력 소리 바이트.
        data: Vec<u8>,
        /// Rust가 소리를 이미 재생했는지.
        played: bool,
    },
    /// session-closed 이벤트 (L2667).
    Closed {
        /// 이벤트의 연결 번호.
        connection_id: u64,
        /// 닫힌 사유. 비어 있으면 JS의 falsy와 같다.
        reason: String,
    },
    /// `Effect::CheckReachable`의 응답.
    Reachable {
        /// 요청 번호.
        check: u64,
        /// 서버에 닿았는지.
        ok: bool,
    },
    /// `Effect::FetchMe`의 응답.
    MeFetched(Result<Me, String>),
    /// 요청했던 타이머가 울렸다.
    Timer(TimerId),
    /// 백엔드의 server-unreachable 이벤트 (L2654).
    ServerUnreachable,
    /// API 호출이 네트워크 오류로 실패했다 (callApi, L637).
    ApiNetworkError,
    /// 자리비움 상태가 바뀌었다 (L1781).
    SleepingChanged(bool),
    /// 채팅 입력창 초안이 바뀌었다.
    ChatDraftChanged(String),
    /// 떠나기 확인 팝업이 열리거나 닫혔다.
    LeaveDialogChanged(bool),
    /// 이번 구름에서만 쓰는 사용자 음량이 바뀌었다 (L3139 setUserVolume).
    SessionVolume {
        /// 참가자 키(`cid` 또는 `slot-N`).
        key: String,
        /// 음량. 지우려면 None.
        volume: Option<f64>,
    },
}

/// `connect_session` 명령에 그대로 넘기는 인자 (L2221~L2233). JSON 키 이름도 같다.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectParams {
    /// 시도 번호.
    pub connection_id: u64,
    /// 서버 주소.
    pub server_url: String,
    /// 표시 이름.
    pub nickname: String,
    /// 이모지 코드.
    pub emoji: String,
    /// 로그인 토큰.
    pub token: Option<String>,
    /// 키보드 소리 묶음.
    pub key_sound: String,
    /// 마우스 소리 묶음.
    pub mouse_sound: String,
    /// 타블렛 소리 묶음.
    pub pen_sound: String,
    /// 새 구름을 만드는지.
    pub create: bool,
    /// 구름 코드.
    pub code: Option<String>,
    /// 무작위 참가인지.
    pub random: bool,
    /// 자리 키.
    pub resume_key: Option<String>,
    /// 게스트 식별 값.
    pub gid: Option<String>,
    /// 입장권.
    pub ticket: Option<String>,
    /// 만들 구름을 공개로 할지.
    pub public: bool,
    /// 만들 구름의 채팅을 켤지.
    pub chat: bool,
}

/// 채팅 쪽으로 넘기는 일.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatEffect {
    /// 채팅 쿨다운을 초기화한다 (resetChatCooldown).
    ResetCooldown,
    /// 입장 응답의 기록으로 채팅을 복원한다 (restoreChat).
    Restore {
        /// 구름 코드.
        code: String,
        /// 서버가 실어 준 기록.
        history: Option<Value>,
    },
    /// 채팅 메시지를 받았다 (receiveChat).
    Receive {
        /// 메시지 원본.
        message: Value,
        /// 알림음을 이미 재생했는지.
        notified: bool,
        /// 토스트를 이미 띄웠는지.
        toasted: bool,
    },
    /// 채팅이 제한되었다 (chat_blocked).
    Blocked {
        /// 메시지 원본.
        message: Value,
    },
    /// 채팅 기록을 비운다 (chatLog = []).
    ClearLog,
}

/// 프로필 쪽으로 넘기는 일.
#[derive(Debug, Clone, PartialEq)]
pub enum ProfileEffect {
    /// 프로필 메시지를 받았다.
    Message {
        /// 메시지 원본.
        message: Value,
        /// 그때의 화면.
        view: View,
    },
    /// 프로필 정보와 새로고침 타이머를 지운다.
    Clear,
}

/// 소리 쪽으로 넘기는 일.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioEffect {
    /// 자리 배치를 모두 비운다 (seatBySlot.clear).
    ResetSeats,
    /// 자리 배치와 소리 상태를 맞춘다 (syncSeats).
    SyncSeats,
    /// 소리 상태만 Rust에 알린다 (syncSoundState).
    SyncSoundState,
    /// 입력 소리를 처리한다 (receiveSoundEvents).
    Receive {
        /// 3바이트 단위 이벤트.
        data: Vec<u8>,
        /// Rust가 이미 재생했는지.
        played: bool,
    },
}

/// 닫아야 할 팝업 모음.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Panels {
    /// 떠나기 확인.
    pub leave_dialog: bool,
    /// 채팅창.
    pub chat_dialog: bool,
    /// 공개 전환 안내.
    pub public_dialog: bool,
    /// 더보기 옵션.
    pub options: bool,
    /// 음소거 음량 팝업.
    pub mute_popup: bool,
}

/// 화면 쪽으로 넘기는 일.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewEffect {
    /// `view`를 바꾸고 다시 그린다.
    Changed(View),
    /// 화면만 다시 그린다.
    Render,
    /// 구름 화면을 부분 갱신한다. `force_render`면 갱신 결과와 관계없이 다시 그린다 (L2290).
    UpdateSessionView {
        /// 전체를 다시 그릴지.
        force_render: bool,
    },
    /// 돌아가기 팝업을 열거나 닫는다.
    ReturnDialog(bool),
    /// 멤버 메뉴를 닫는다.
    CloseMemberMenu,
    /// 말하는 중 표시를 모두 끈다.
    ClearSpeaking,
    /// 입장 알림에 쓰는 shownMembers를 비운다.
    ClearShownMembers,
    /// 팝업을 닫는다.
    ClosePanels(Panels),
}

/// 리듀서가 바깥에 시키는 모든 일.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// `connect_session` 호출. 응답은 `Input::ConnectFinished`.
    Connect(Box<ConnectParams>),
    /// `disconnect_session` 호출. 응답은 `Input::DisconnectFinished`.
    Disconnect {
        /// 서버에 떠난다고 알릴지.
        leave: bool,
    },
    /// `ping_server` 호출. 응답은 `Input::Reachable`.
    CheckReachable {
        /// 요청 번호.
        check: u64,
        /// 확인할 서버 주소.
        server_url: String,
    },
    /// 설정을 저장한다.
    Persist,
    /// 타이머를 하나 시작한다. 같은 id가 있으면 바꾼다.
    StartTimer {
        /// 타이머 종류.
        id: TimerId,
        /// 울리기까지의 시간(ms).
        after_ms: u64,
    },
    /// 타이머를 끈다.
    CancelTimer(TimerId),
    /// 구름 연결·참가 알림 (notify). 홈이고 `anchor`가 있으면 그 버튼 위에, 아니면 토스트로.
    Notify {
        /// 알림 문구.
        text: String,
        /// 보이는 시간(ms). 0이면 계속.
        duration_ms: u32,
        /// 붙일 버튼.
        anchor: Option<NoticeAnchor>,
    },
    /// 토스트를 띄운다 (showToast).
    Toast(String),
    /// 알림음을 재생한다 (playNotification).
    PlayNotification(&'static str),
    /// 진단 로그 한 줄. 로그 설정이 켜져 있을 때만 나온다.
    Log(String),
    /// console.error 한 줄.
    ConsoleError(String),
    /// 닫을 수 없는 연결 끊김 팝업을 띄운다 (showOffline).
    ShowOffline {
        /// 구름 안에서 끊겼는지.
        reconnecting: bool,
        /// 그때의 화면.
        view: View,
    },
    /// 연결 끊김 팝업을 지운다 (clearOffline).
    ClearOffline,
    /// macOS 입력 모니터링 권한을 확인한다 (promptInputAccess).
    PromptInputAccess,
    /// 오디오 재생 잠금을 푼다 (unlockAudio).
    UnlockAudio,
    /// 업데이트를 확인한다 (checkForUpdate).
    CheckForUpdate,
    /// 내 정보를 조회한다 (api/me). 응답은 `Input::MeFetched`.
    FetchMe,
    /// 프롬프트를 띄운다 (showPrompt).
    ShowPrompt {
        /// 단계.
        step: PromptStep,
        /// 첫 오류 문구.
        error: Option<String>,
    },
    /// 채팅 쪽 일.
    Chat(ChatEffect),
    /// 프로필 쪽 일.
    Profile(ProfileEffect),
    /// 소리 쪽 일.
    Audio(AudioEffect),
    /// 화면 쪽 일.
    View(ViewEffect),
}

// ---------------------------------------------------------------------------------------------
// 세션
// ---------------------------------------------------------------------------------------------

/// 입력을 처리하는 동안 쓰는 문맥.
struct Cx<'a> {
    /// 지금 시각(ms).
    now: i64,
    /// 설정.
    prefs: &'a mut SessionPrefs,
    /// 모은 효과.
    out: Vec<Effect>,
}

impl Cx<'_> {
    /// 진단 로그를 남긴다 (diagnosticLog). 설정이 꺼져 있으면 아무것도 하지 않는다.
    fn log(&mut self, text: impl Into<String>) {
        if self.prefs.log_enabled {
            self.out.push(Effect::Log(text.into()));
        }
    }

    /// 효과를 하나 더한다.
    fn push(&mut self, effect: Effect) {
        self.out.push(effect);
    }

    /// 설정 저장을 요청한다 (`void persist()`).
    fn persist(&mut self) {
        self.out.push(Effect::Persist);
    }
}

/// 구름 세션의 모든 상태. main.js의 전역 변수들을 한곳에 모았다.
#[derive(Debug, Clone)]
pub struct Session {
    /// 현재 화면.
    view: View,
    /// macOS 여부 (IS_MAC).
    is_mac: bool,
    /// 연결 시도 번호 (sessionAttemptId).
    attempt_id: u64,
    /// 소켓이 연결되었는지 (sessionConnected).
    connected: bool,
    /// 구름에 들어왔는지 (sessionJoined).
    joined: bool,
    /// 연결 시도 중인지 (sessionAttempting).
    attempting: bool,
    /// 입장 의도 (sessionIntent).
    intent: Intent,
    /// 되찾기가 실패하면 쓸 원래 의도 (sessionFallback).
    fallback: Option<Intent>,
    /// 연결 시도 중 도착한 이벤트 (pendingSessionEvents).
    pending: Vec<Pending>,
    /// 구름 코드 (roomCode).
    room_code: String,
    /// 내 자리 번호 (mySlot).
    my_slot: i64,
    /// 참가자 (sessionMembers).
    members: Vec<Member>,
    /// 공개 구름인지 (roomPublic).
    room_public: bool,
    /// 채팅이 켜져 있는지 (roomChat).
    room_chat: bool,
    /// 호스트 자리 번호 (roomHost).
    room_host: i64,
    /// 이 시각 이후엔 채팅을 끌 수 없다 (chatLockAt).
    chat_lock_at: i64,
    /// 자리비움 여부 (sleeping).
    sleeping: bool,
    /// 채팅 입력 초안 (chatDraft).
    chat_draft: String,
    /// 떠나기 확인 팝업이 열려 있는지 (leaveDialogOpen).
    leave_dialog_open: bool,
    /// 돌아가기 팝업이 열려 있는지 (returnDialogOpen).
    return_dialog_open: bool,
    /// 이번 구름에서만 쓰는 사용자 음량 (sessionVolumes).
    session_volumes: BTreeMap<String, f64>,
    /// 알림이 붙을 버튼 (noticeAnchor).
    notice_anchor: Option<NoticeAnchor>,
    /// 입장 응답 타이머를 건 시도 번호 (roomAckTimer).
    ack_timer: Option<u64>,
    /// 채팅 잠금 타이머가 걸려 있는지 (chatLockTimer).
    chat_lock_timer: bool,
    /// 저장 모으기 타이머가 걸려 있는지 (persistTimer).
    persist_timer: bool,
    /// API 오류 뒤 확인 타이머가 걸려 있는지.
    api_offline_timer: bool,
    /// 아직 보내지 않은 disconnect들 (sessionDisconnect 체인).
    disconnect_queue: VecDeque<bool>,
    /// disconnect가 진행 중인지.
    disconnect_in_flight: bool,
    /// 지금까지 요청한 disconnect 수.
    disconnect_enqueued: u64,
    /// 지금까지 끝난 disconnect 수.
    disconnect_done: u64,
    /// disconnect를 기다리는 연결 시도들.
    waiting: Vec<Waiting>,
    /// 시도별로 끝났을 때 이어서 할 일.
    conts: BTreeMap<u64, Cont>,
    /// 연결 끊김 팝업이 떠 있는지 (offline).
    offline: bool,
    /// 구름 안에서 끊겨 재연결 중인지 (reconnecting).
    reconnecting: bool,
    /// 다음 재시도까지 남은 초 (offlineRemaining).
    offline_remaining: u32,
    /// 재시도가 진행 중인지 (offlineBusy).
    offline_busy: bool,
    /// 1초 주기 타이머가 걸려 있는지 (offlineTimer).
    offline_timer: bool,
    /// 다음 도달 확인 번호.
    next_check: u64,
    /// 응답을 기다리는 도달 확인.
    checks: BTreeMap<u64, Purpose>,
    /// 내 정보 조회 응답을 기다리는지, 그리고 끝났을 때 busy를 풀지.
    awaiting_me: Option<bool>,
}

impl Session {
    /// 처음 켠 상태의 세션. `is_mac`은 macOS 여부.
    pub fn new(is_mac: bool) -> Self {
        Session {
            view: View::Home,
            is_mac,
            attempt_id: 0,
            connected: false,
            joined: false,
            attempting: false,
            intent: Intent::Create,
            fallback: None,
            pending: Vec::new(),
            room_code: String::new(),
            my_slot: -1,
            members: Vec::new(),
            room_public: false,
            room_chat: false,
            room_host: -1,
            chat_lock_at: 0,
            sleeping: false,
            chat_draft: String::new(),
            leave_dialog_open: false,
            return_dialog_open: false,
            session_volumes: BTreeMap::new(),
            notice_anchor: None,
            ack_timer: None,
            chat_lock_timer: false,
            persist_timer: false,
            api_offline_timer: false,
            disconnect_queue: VecDeque::new(),
            disconnect_in_flight: false,
            disconnect_enqueued: 0,
            disconnect_done: 0,
            waiting: Vec::new(),
            conts: BTreeMap::new(),
            offline: false,
            reconnecting: false,
            offline_remaining: 0,
            offline_busy: false,
            offline_timer: false,
            next_check: 0,
            checks: BTreeMap::new(),
            awaiting_me: None,
        }
    }

    /// 현재 화면.
    pub fn view(&self) -> View {
        self.view
    }
    /// 구름에 들어와 있는지.
    pub fn is_joined(&self) -> bool {
        self.joined
    }
    /// 연결 시도 중인지.
    pub fn is_attempting(&self) -> bool {
        self.attempting
    }
    /// 현재 연결 시도 번호.
    pub fn attempt_id(&self) -> u64 {
        self.attempt_id
    }
    /// 현재 입장 의도.
    pub fn intent(&self) -> Intent {
        self.intent
    }
    /// 현재 구름 코드.
    pub fn room_code(&self) -> &str {
        &self.room_code
    }
    /// 내 자리 번호. 없으면 -1.
    pub fn my_slot(&self) -> i64 {
        self.my_slot
    }
    /// 호스트 자리 번호. 없으면 -1.
    pub fn room_host(&self) -> i64 {
        self.room_host
    }
    /// 참가자 목록.
    pub fn members(&self) -> &[Member] {
        &self.members
    }
    /// 공개 구름인지.
    pub fn room_public(&self) -> bool {
        self.room_public
    }
    /// 채팅이 켜져 있는지.
    pub fn room_chat(&self) -> bool {
        self.room_chat
    }
    /// 채팅을 끌 수 있는 마지막 시각(ms). 채팅이 꺼져 있으면 0.
    pub fn chat_lock_at(&self) -> i64 {
        self.chat_lock_at
    }
    /// 연결 끊김 팝업이 떠 있는지.
    pub fn is_offline(&self) -> bool {
        self.offline
    }
    /// 구름 안에서 끊겨 다시 연결하는 중인지.
    pub fn is_reconnecting(&self) -> bool {
        self.reconnecting
    }
    /// 채팅 입력 초안.
    pub fn chat_draft(&self) -> &str {
        &self.chat_draft
    }

    /// 입력 하나를 처리하고 바깥에 시킬 일을 돌려준다.
    pub fn handle(&mut self, now_ms: i64, prefs: &mut SessionPrefs, input: Input) -> Vec<Effect> {
        let mut cx = Cx { now: now_ms, prefs, out: Vec::new() };
        self.step(&mut cx, input);
        cx.out
    }

    /// 입력을 갈래별로 나눈다.
    fn step(&mut self, cx: &mut Cx<'_>, input: Input) {
        match input {
            Input::Start => self.start(cx),
            Input::Enter { intent, code } => self.enter_room(cx, intent, code),
            Input::JoinClicked { text } => self.join_clicked(cx, &text),
            Input::FindClicked => self.find_clicked(cx),
            Input::ReturnDialog(choice) => self.return_dialog(cx, choice),
            Input::Leave { keep_seat } => self.leave_session(cx, keep_seat),
            Input::UpdateStarting => {
                // main.js L2944: 업데이트 전에 지금 구름의 자리를 남겨 둔다.
                if self.joined && !self.room_code.is_empty() {
                    cx.prefs.resume_code = Some(self.room_code.clone());
                    cx.prefs.left_at = Some(cx.now);
                    cx.persist();
                }
            }
            Input::ConnectFinished { attempt, result } => self.connect_finished(cx, attempt, result),
            Input::DisconnectFinished { result } => self.disconnect_finished(cx, result),
            Input::ServerMessage { connection_id, raw, notified, toasted } => {
                self.dispatch(cx, connection_id, SessionEvent::Message { raw, notified, toasted });
            }
            Input::ServerBinary { connection_id, data, played } => {
                self.dispatch(cx, connection_id, SessionEvent::Binary { data, played });
            }
            Input::Closed { connection_id, reason } => {
                self.dispatch(cx, connection_id, SessionEvent::Closed { reason });
            }
            Input::Reachable { check, ok } => self.reachable(cx, check, ok),
            Input::MeFetched(result) => self.me_fetched(cx, result),
            Input::Timer(id) => self.timer(cx, id),
            Input::ServerUnreachable => {
                // main.js L2655: 백엔드가 서버 무응답을 알렸다.
                if self.offline || self.view == View::Session || self.attempting || self.offline_busy {
                    return;
                }
                cx.log("offline: server health check failed (reported by backend)");
                self.show_offline(cx);
            }
            Input::ApiNetworkError => {
                // main.js L637: 60ms 뒤에 아직 오프라인이 아니고 구름 밖이면 팝업.
                if !self.offline {
                    self.api_offline_timer = true;
                    cx.push(Effect::StartTimer { id: TimerId::ApiOffline, after_ms: API_OFFLINE_DELAY_MS });
                }
            }
            Input::SleepingChanged(next) => self.sleeping = next,
            Input::ChatDraftChanged(text) => self.chat_draft = text,
            Input::LeaveDialogChanged(open) => self.leave_dialog_open = open,
            Input::SessionVolume { key, volume } => match volume {
                Some(v) => {
                    self.session_volumes.insert(key, v);
                }
                None => {
                    self.session_volumes.remove(&key);
                }
            },
        }
    }

    // ----- 화면 -----

    /// `view`를 바꾸고 다시 그린다 (`view = X; render()`).
    fn set_view(&mut self, cx: &mut Cx<'_>, view: View) {
        self.view = view;
        // main.js L443~L444: render()는 구름 밖이면 팝업 상태를 닫고, 홈이 아니면 돌아가기 팝업도 닫는다.
        if view != View::Session {
            self.leave_dialog_open = false;
        }
        if view != View::Home {
            self.return_dialog_open = false;
        }
        cx.push(Effect::View(ViewEffect::Changed(view)));
    }

    /// 구름 연결·참가 알림 (notify, main.js L1903).
    fn notify(&self, cx: &mut Cx<'_>, text: impl Into<String>, duration_ms: u32) {
        let anchor = if self.view == View::Home { self.notice_anchor } else { None };
        cx.push(Effect::Notify { text: text.into(), duration_ms, anchor });
    }

    // ----- 시작과 입장 -----

    /// 앱 시작 때 복귀할지 정한다 (initialize, main.js L3191~L3238).
    fn start(&mut self, cx: &mut Cx<'_>) {
        return_seats(&mut cx.prefs.seat, cx.now); // L3191
        // L3192: 옛 버전이 남긴 자리 키를 유예 시간을 늘리지 않고 옮긴다.
        if let (Some(left), Some(code), Some(key)) =
            (nonzero(cx.prefs.left_at), nonempty(&cx.prefs.resume_code).map(str::to_string), nonempty(&cx.prefs.resume_key).map(str::to_string))
            && find_return_seat(&mut cx.prefs.seat, Some(&code), cx.now).is_none()
            && cx.now - left < LEFT_GRACE_MS
        {
            remember_seat(&mut cx.prefs.seat, &code, &key, false, true, left);
        }
        // L3234: 나간 지 얼마 안 된 자리가 있으면 먼저 복귀를 시도한다.
        if nonempty(&cx.prefs.resume_code).is_some() && nonempty(&cx.prefs.resume_key).is_some() && self.left_seat_valid(cx) {
            self.resume_session(cx, Cont::Init);
        } else {
            self.start_flow(cx, false);
        }
    }

    /// 방금 나간 구름의 자리가 아직 남아 있는지 (leftSeatValid, main.js L2357).
    fn left_seat_valid(&mut self, cx: &mut Cx<'_>) -> bool {
        let Some(left) = nonzero(cx.prefs.left_at) else { return false };
        if nonempty(&cx.prefs.resume_code).is_none() || nonempty(&cx.prefs.resume_key).is_none() || cx.now - left >= LEFT_GRACE_MS {
            self.clear_resume(cx);
            return false;
        }
        true
    }

    /// 복귀 기록을 모두 지운다 (clearResume, main.js L2328).
    fn clear_resume(&mut self, cx: &mut Cx<'_>) {
        let p = &mut *cx.prefs;
        if nonempty(&p.resume_code).is_none() && nonempty(&p.resume_key).is_none() && nonzero(p.left_at).is_none() && p.room_ticket.is_none() {
            return;
        }
        p.resume_code = None;
        p.resume_key = None;
        p.left_at = None;
        p.room_ticket = None;
        cx.persist();
    }

    /// 끊긴 구름으로 복귀를 시도한다 (resumeSession, main.js L2363).
    fn resume_session(&mut self, cx: &mut Cx<'_>, cont: Cont) {
        self.intent = Intent::Resume;
        self.connect_session(cx, cont);
    }

    /// 구름 만들기·참가·무작위 참가 (enterRoom, main.js L1853 / 만들기 버튼 L1836).
    fn enter_room(&mut self, cx: &mut Cx<'_>, intent: Intent, code: Option<String>) {
        if self.attempting {
            return;
        }
        if intent == Intent::Create && code.is_none() {
            // L1836: 만들기 버튼은 알림 위치를 비우고 구름 코드는 건드리지 않는다.
            self.notice_anchor = None;
        } else {
            self.notice_anchor = Some(if intent == Intent::Random { NoticeAnchor::Find } else { NoticeAnchor::Join });
            self.room_code = code.unwrap_or_default();
        }
        self.intent = intent;
        cx.push(Effect::UnlockAudio);
        self.connect_session(cx, Cont::Nothing);
    }

    /// 코드 입력창의 참가 버튼 (main.js L1837).
    fn join_clicked(&mut self, cx: &mut Cx<'_>, text: &str) {
        if self.attempting {
            return;
        }
        self.notice_anchor = Some(NoticeAnchor::Join);
        let code = js_trim(text).to_uppercase();
        if code.encode_utf16().count() != 6 {
            self.notify(cx, "구름 코드를 6자리로 입력해 주세요.", 5000);
            return;
        }
        self.intent = Intent::Join;
        self.room_code = code;
        cx.push(Effect::UnlockAudio);
        self.connect_session(cx, Cont::Nothing);
    }

    /// 공개된 구름 찾기 버튼 (main.js L1844).
    fn find_clicked(&mut self, cx: &mut Cx<'_>) {
        if self.attempting {
            return;
        }
        if latest_return_seat(&mut cx.prefs.seat, cx.now).is_some() {
            self.return_dialog_open = true;
            cx.push(Effect::View(ViewEffect::ReturnDialog(true)));
            return;
        }
        self.enter_room(cx, Intent::Random, None);
    }

    /// 돌아가기 팝업의 선택 (main.js L496~L507).
    fn return_dialog(&mut self, cx: &mut Cx<'_>, choice: ReturnChoice) {
        self.return_dialog_open = false;
        match choice {
            ReturnChoice::Dismiss => cx.push(Effect::View(ViewEffect::Render)),
            ReturnChoice::Confirm => {
                let seat = latest_return_seat(&mut cx.prefs.seat, cx.now).map(|s| s.code.clone());
                cx.push(Effect::View(ViewEffect::Render));
                match seat {
                    Some(code) => self.enter_room(cx, Intent::Join, Some(code)),
                    None => self.enter_room(cx, Intent::Random, None),
                }
            }
            ReturnChoice::Random => {
                cx.push(Effect::View(ViewEffect::Render));
                self.enter_room(cx, Intent::Random, None);
            }
        }
    }

    // ----- 연결 -----

    /// 구름 서버에 연결을 시작한다 (connectSession의 동기 부분, main.js L2203~L2220).
    fn connect_session(&mut self, cx: &mut Cx<'_>, cont: Cont) {
        if self.attempting {
            // L2204: 이미 시도 중이면 아무것도 하지 않고 돌아간다.
            self.run_cont(cx, cont);
            return;
        }
        if self.is_mac && !self.reconnecting {
            cx.push(Effect::PromptInputAccess); // L2206
        }
        self.attempt_id += 1;
        let attempt = self.attempt_id;
        self.pending.clear();
        self.connected = false;
        self.joined = false;
        self.attempting = true;
        self.fallback = None;
        // L2211: join이면 기억해 둔 자리가 있는지 찾아 rejoin으로 바꾼다.
        // FLAG: 코드가 빈 문자열이면 find_return_seat가 가장 최근의 공개 자리를 골라 준다 (JS의 `code ? … : …`와 같다).
        let seat = if self.intent == Intent::Join { find_return_seat(&mut cx.prefs.seat, Some(&self.room_code), cx.now).cloned() } else { None };
        if let Some(seat) = seat {
            self.fallback = Some(self.intent);
            self.intent = Intent::Rejoin;
            cx.prefs.resume_code = Some(seat.code);
            cx.prefs.resume_key = Some(seat.key);
            cx.prefs.left_at = Some(seat.left_at);
        }
        let code_text = if self.intent.is_resume() {
            cx.prefs.resume_code.clone().unwrap_or_else(|| "null".into())
        } else if self.intent == Intent::Join {
            self.room_code.clone()
        } else {
            "-".into()
        };
        cx.log(format!("session: connecting (intent={}, code={code_text})", self.intent.as_str()));
        self.conts.insert(attempt, cont);
        // L2219: 이전 disconnect가 끝나기를 기다린다.
        if self.disconnect_enqueued > self.disconnect_done {
            self.waiting.push(Waiting { attempt, wait_for: self.disconnect_enqueued });
        } else {
            self.send_connect(cx, attempt);
        }
    }

    /// disconnect를 기다린 뒤 실제 연결을 요청한다 (main.js L2220~L2234).
    fn send_connect(&mut self, cx: &mut Cx<'_>, attempt: u64) {
        if attempt != self.attempt_id {
            self.complete(cx, attempt); // L2220
            return;
        }
        let p = &*cx.prefs;
        let resume = self.intent.is_resume();
        let ticket = match (&p.room_ticket, self.intent) {
            (Some(t), Intent::Resume) if t.code == p.resume_code => Some(t.token.clone()),
            _ => None,
        };
        let params = ConnectParams {
            connection_id: attempt,
            server_url: p.server_url().to_string(),
            nickname: p.display_name(),
            emoji: if self.sleeping { SLEEP_EMOJI.to_string() } else { nonempty(&p.emoji).unwrap_or(DEFAULT_EMOJI).to_string() },
            token: p.token.clone(),
            key_sound: p.keyboard_sound.clone(),
            mouse_sound: p.mouse_sound.clone(),
            pen_sound: p.tablet_sound.clone(),
            create: self.intent == Intent::Create,
            code: if resume {
                p.resume_code.clone()
            } else if self.intent == Intent::Join {
                Some(self.room_code.clone())
            } else {
                None
            },
            random: self.intent == Intent::Random,
            resume_key: if resume { p.resume_key.clone() } else { None },
            gid: nonempty(&p.gid).map(str::to_string),
            ticket,
            public: self.intent == Intent::Create && p.pin_public,
            chat: self.intent == Intent::Create && p.pin_chat,
        };
        cx.push(Effect::Connect(Box::new(params)));
    }

    /// connect_session 호출이 끝났을 때 이어서 할 일을 한다 (`await connectSession()` 뒤).
    fn complete(&mut self, cx: &mut Cx<'_>, attempt: u64) {
        if let Some(cont) = self.conts.remove(&attempt) {
            self.run_cont(cx, cont);
        }
    }

    /// 이어서 할 일 하나를 실행한다. 판단은 그 시점의 `joined` 값으로 한다 (resumeSession의 반환값).
    fn run_cont(&mut self, cx: &mut Cx<'_>, cont: Cont) {
        match cont {
            Cont::Nothing => {}
            Cont::ReleaseBusy => self.offline_busy = false, // L3290
            Cont::Init => {
                // L3235: 복귀에 성공하면 끝, 아니면 startFlow.
                if !self.joined {
                    self.start_flow(cx, false);
                }
            }
            Cont::Home { release } => {
                // L2370: 복귀에 성공하면 끝, 아니면 홈 화면으로.
                if self.joined {
                    self.finish_flow(release);
                } else {
                    self.home_tail(cx, release);
                }
            }
        }
    }

    /// 연결 응답을 처리한다 (connectSession의 await 이후, main.js L2234~L2263).
    fn connect_finished(&mut self, cx: &mut Cx<'_>, attempt: u64, result: Result<Vec<String>, String>) {
        match result {
            Ok(messages) => {
                if attempt == self.attempt_id {
                    self.process_initial(cx, attempt, messages);
                }
                self.complete(cx, attempt);
            }
            Err(reason) => self.connect_failed(cx, attempt, &reason),
        }
    }

    /// 처음 받은 메시지와 쌓인 이벤트를 차례로 처리하고 응답 타이머를 건다 (main.js L2235~L2254).
    fn process_initial(&mut self, cx: &mut Cx<'_>, attempt: u64, messages: Vec<String>) {
        self.attempting = false;
        self.connected = true;
        for raw in messages {
            if attempt != self.attempt_id {
                return;
            }
            self.on_message(cx, &raw, false, false);
        }
        // `splice(0)`처럼 한꺼번에 꺼낸다. 도중에 시도가 바뀌면 남은 것은 버린다.
        let buffered: Vec<Pending> = std::mem::take(&mut self.pending);
        for event in buffered {
            if attempt != self.attempt_id {
                return;
            }
            self.dispatch(cx, event.connection_id, event.event);
        }
        if attempt != self.attempt_id {
            return;
        }
        if !self.joined {
            self.notify(cx, WAITING_FOR_ROOM, 0); // L2243
            self.cancel_ack(cx);
            self.ack_timer = Some(attempt);
            cx.push(Effect::StartTimer { id: TimerId::RoomAck { attempt }, after_ms: ROOM_ACK_MS });
        }
    }

    /// 연결 실패를 처리한다 (main.js L2255~L2262).
    fn connect_failed(&mut self, cx: &mut Cx<'_>, attempt: u64, reason: &str) {
        if attempt != self.attempt_id {
            self.complete(cx, attempt);
            return;
        }
        self.attempting = false;
        cx.push(Effect::ConsoleError(format!("Cloudroom WebSocket 연결 오류 {reason}")));
        cx.log(format!("session: connect failed (intent={}): {reason}", self.intent.as_str()));
        let unauthorized = reason.contains("websocket_http_401");
        if self.reconnecting && !unauthorized {
            self.show_offline(cx);
            self.complete(cx, attempt);
            return;
        }
        if self.reconnecting {
            self.reconnect_failed(cx, RECONNECT_AUTH_EXPIRED);
            self.complete(cx, attempt);
            return;
        }
        if !reason.contains("websocket_http_") {
            // L2261: 서버에 닿는지 확인한 뒤 이어간다.
            let purpose = Purpose::ConnectFailed { attempt, reason: reason.to_string() };
            self.request_check(cx, purpose);
            return;
        }
        self.notify(cx, connect_error_message(reason), 5000);
        self.complete(cx, attempt);
    }

    /// disconnect 응답을 처리하고 다음 disconnect와 기다리던 연결을 진행한다 (main.js L2503).
    fn disconnect_finished(&mut self, cx: &mut Cx<'_>, result: Result<(), String>) {
        self.disconnect_in_flight = false;
        self.disconnect_done += 1;
        if let Err(error) = result {
            cx.log(format!("session disconnect failed: {error}"));
        }
        self.pump_disconnect(cx);
        let done = self.disconnect_done;
        let (ready, rest): (Vec<Waiting>, Vec<Waiting>) = std::mem::take(&mut self.waiting).into_iter().partition(|w| w.wait_for <= done);
        self.waiting = rest;
        for w in ready {
            self.send_connect(cx, w.attempt);
        }
    }

    /// 대기 중인 disconnect가 있고 진행 중인 것이 없으면 하나를 보낸다.
    fn pump_disconnect(&mut self, cx: &mut Cx<'_>) {
        if self.disconnect_in_flight {
            return;
        }
        if let Some(leave) = self.disconnect_queue.pop_front() {
            self.disconnect_in_flight = true;
            cx.push(Effect::Disconnect { leave });
        }
    }

    // ----- 이벤트 분배 -----

    /// session 이벤트를 분배한다 (dispatchSessionEvent, main.js L2675).
    fn dispatch(&mut self, cx: &mut Cx<'_>, connection_id: u64, event: SessionEvent) {
        if connection_id != self.attempt_id {
            return; // 옛 연결의 이벤트는 버린다.
        }
        if self.attempting {
            self.pending.push(Pending { connection_id, event });
            return;
        }
        match event {
            SessionEvent::Message { raw, notified, toasted } => self.on_message(cx, &raw, notified, toasted),
            SessionEvent::Binary { data, played } => cx.push(Effect::Audio(AudioEffect::Receive { data, played })),
            SessionEvent::Closed { reason } => self.on_closed(cx, &reason),
        }
    }

    // ----- 서버 메시지 -----

    /// 서버 메시지 하나를 처리한다 (handleSessionMessage, main.js L2267).
    fn on_message(&mut self, cx: &mut Cx<'_>, raw: &str, notified: bool, toasted: bool) {
        let Ok(value) = serde_json::from_str::<Value>(raw) else { return }; // L2268
        // FLAG: 알려진 `t`인데 필드 형식이 다르면 JS는 어색한 값으로 계속하지만, 여기서는 메시지를 무시한다.
        let Ok(message) = serde_json::from_value::<ServerMessage>(value.clone()) else { return };
        match message {
            ServerMessage::Joined(m) => self.on_joined(cx, m),
            ServerMessage::Resume(m) => {
                // L2281
                let code = nonempty(&m.code).map_or_else(|| self.room_code.clone(), str::to_string);
                forget_seat(&mut cx.prefs.seat, &code);
                cx.prefs.resume_code = Some(code);
                cx.prefs.resume_key = nonempty(&m.key).map(str::to_string);
                cx.prefs.left_at = None;
                cx.persist();
            }
            ServerMessage::Members(m) => self.on_members(cx, m, notified),
            ServerMessage::Gid(m) => {
                // L2292
                if let Some(Value::String(gid)) = m.gid
                    && !gid.is_empty()
                    && cx.prefs.gid.as_deref() != Some(gid.as_str())
                {
                    cx.prefs.gid = Some(gid);
                    cx.persist();
                }
            }
            ServerMessage::Ticket(m) => {
                // L2295
                if self.joined
                    && m.code.is_some()
                    && m.code.as_deref() == Some(self.room_code.as_str())
                    && let Some(Value::String(token)) = m.ticket
                {
                    cx.prefs.room_ticket = Some(RoomTicket { code: m.code, token });
                    self.schedule_persist(cx);
                }
            }
            ServerMessage::Chat => cx.push(Effect::Chat(ChatEffect::Receive { message: value, notified, toasted })), // L2298
            ServerMessage::ChatBlocked => cx.push(Effect::Chat(ChatEffect::Blocked { message: value })), // L2299
            ServerMessage::Profile => cx.push(Effect::Profile(ProfileEffect::Message { message: value, view: self.view })), // L2305
            ServerMessage::Left => {
                // L2309
                cx.log("session: left (confirmed by server)");
                self.leave_session(cx, true);
            }
            ServerMessage::Error(m) => self.on_error(cx, &m),
            ServerMessage::Other => {}
        }
    }

    /// 입장 응답 (`joined`, main.js L2269~L2280).
    fn on_joined(&mut self, cx: &mut Cx<'_>, m: Joined) {
        cx.push(Effect::Chat(ChatEffect::ResetCooldown));
        self.cancel_ack(cx);
        self.session_volumes.clear();
        let member_count = m.members.as_ref().map_or(0, Vec::len);
        cx.log(format!(
            "session: joined room={} slot={} host={} members={member_count} intent={}",
            js_opt(m.code.as_deref()),
            js_opt(m.me),
            js_opt(m.host),
            self.intent.as_str()
        ));
        let same_room = m.code.as_deref() == Some(self.room_code.as_str());
        let draft = if self.reconnecting && same_room { self.chat_draft.clone() } else { String::new() };
        if self.reconnecting {
            cx.log("session: reconnected after connection loss");
        }
        self.clear_offline(cx);
        self.joined = true;
        if let Some(code) = nonempty(&m.code) {
            self.room_code = code.to_string();
        }
        self.my_slot = m.me.unwrap_or(-1);
        self.members = m.members.unwrap_or_default();
        cx.push(Effect::Audio(AudioEffect::ResetSeats));
        cx.push(Effect::Audio(AudioEffect::SyncSeats));
        self.room_public = m.public.0;
        self.room_chat = m.chat.0;
        self.set_chat_lock(cx, m.chat_lock.as_ref());
        cx.push(Effect::Chat(ChatEffect::Restore { code: self.room_code.clone(), history: m.history }));
        self.chat_draft = draft;
        self.room_host = m.host.unwrap_or(-1);
        self.sleeping = false;
        cx.push(Effect::View(ViewEffect::ClosePanels(Panels { chat_dialog: true, options: true, mute_popup: true, ..Panels::default() })));
        self.set_view(cx, View::Session);
        if self.intent != Intent::Resume {
            cx.push(Effect::PlayNotification("cloud_enter")); // L2280
        }
    }

    /// 참가자 변동 (`members`, main.js L2285~L2291).
    fn on_members(&mut self, cx: &mut Cx<'_>, m: MembersMsg, notified: bool) {
        let next = m.members.unwrap_or_default();
        let host = m.host.unwrap_or(-1);
        self.log_member_changes(cx, &next, host);
        if !notified && self.should_announce(cx.prefs, &next) {
            cx.push(Effect::PlayNotification("cloud_enter")); // announceEntries, L2440
        }
        self.members = next;
        self.room_public = m.public.0;
        self.room_chat = m.chat.0;
        self.set_chat_lock(cx, m.chat_lock.as_ref());
        if self.room_chat {
            cx.push(Effect::View(ViewEffect::ClosePanels(Panels { chat_dialog: true, ..Panels::default() })));
        }
        self.room_host = host;
        cx.push(Effect::Audio(AudioEffect::SyncSeats));
        if self.view == View::Session {
            cx.push(Effect::View(ViewEffect::UpdateSessionView { force_render: self.leave_dialog_open }));
        }
    }

    /// 새로 들어온 참가자가 있어 입장음을 낼지 (announceEntries, main.js L2440).
    fn should_announce(&self, prefs: &SessionPrefs, next: &[Member]) -> bool {
        if self.members.is_empty() {
            return false;
        }
        let known: Vec<String> = self.members.iter().map(Member::key).collect();
        next.iter().any(|m| m.slot != Some(self.my_slot) && !m.reconnected.0 && !known.contains(&m.key()) && !self.is_muted(prefs, m))
    }

    /// 사용자 음량이 0이면 음소거다 (isMuted, main.js L3132).
    fn is_muted(&self, prefs: &SessionPrefs, member: &Member) -> bool {
        if member.slot == Some(self.my_slot) {
            return false;
        }
        let raw = match nonempty(&member.uid) {
            Some(uid) => prefs.user_volumes.get(uid).and_then(Value::as_f64),
            None => self.session_volumes.get(&member.key()).copied(),
        };
        raw.filter(|v| v.is_finite()).map_or(100.0, |v| v.clamp(0.0, 100.0)) == 0.0
    }

    /// 참가자 변동을 진단 로그로 남긴다 (logMemberChanges, main.js L2447).
    fn log_member_changes(&self, cx: &mut Cx<'_>, next: &[Member], host: i64) {
        if !cx.prefs.log_enabled {
            return;
        }
        let keyed = |list: &[Member]| -> Vec<(String, Member)> {
            let mut out: Vec<(String, Member)> = Vec::new();
            for m in list {
                match out.iter_mut().find(|(k, _)| *k == m.key()) {
                    Some(slot) => slot.1 = m.clone(), // Map.set은 첫 위치를 지키고 값만 바꾼다.
                    None => out.push((m.key(), m.clone())),
                }
            }
            out
        };
        let (before, after) = (keyed(&self.members), keyed(next));
        let who = |m: &Member| format!("{} (slot {})", js_opt(m.nick.as_deref()), js_opt(m.slot));
        for (key, member) in &after {
            match before.iter().find(|(k, _)| k == key).map(|(_, m)| m) {
                None => cx.log(format!("session: member joined: {}", who(member))),
                Some(old) if !old.offline.0 && member.offline.0 => cx.log(format!("session: member went offline (connection lost): {}", who(member))),
                Some(old) if old.offline.0 && !member.offline.0 => cx.log(format!("session: member came back online: {}", who(member))),
                Some(_) => {}
            }
        }
        for (key, member) in &before {
            if after.iter().any(|(k, _)| k == key) {
                continue;
            }
            if member.offline.0 {
                cx.log(format!("session: member removed after staying offline (grace expired): {}", who(member)));
            } else {
                cx.log(format!("session: member left: {}", who(member)));
            }
        }
        let old_host = self.members.iter().find(|m| m.slot == Some(self.room_host)).map(|m| m.nick.clone());
        let new_host = next.iter().find(|m| m.slot == Some(host)).map(|m| m.nick.clone());
        if !self.members.is_empty() && old_host != new_host {
            let name = |h: Option<Option<String>>| h.flatten().unwrap_or_else(|| "-".into());
            cx.log(format!("session: host changed: {} -> {}", name(old_host), name(new_host)));
        }
    }

    /// 오류 응답 (`error`, main.js L2310~L2326).
    fn on_error(&mut self, cx: &mut Cx<'_>, m: &ErrorMsg) {
        self.cancel_ack(cx);
        cx.log(format!("session: server error {} (intent={})", js_opt(m.error.as_deref()), self.intent.as_str()));
        let code = m.error.as_deref().unwrap_or("");
        if self.intent == Intent::Rejoin && code == "not_found" {
            // L2314: 대기 시간이 지나 자리가 정리되었다. 자리를 잊고 원래 의도로 한 번만 다시 시도한다.
            if let Some(resume_code) = cx.prefs.resume_code.clone() {
                forget_seat(&mut cx.prefs.seat, &resume_code);
            }
            let fallback = self.fallback.unwrap_or(Intent::Join);
            self.clear_resume(cx);
            self.leave_session(cx, false);
            self.intent = fallback;
            self.connect_session(cx, Cont::Nothing);
            return;
        }
        let resuming = self.intent == Intent::Resume;
        if resuming && code == "not_found" {
            // L2320
            if let Some(resume_code) = cx.prefs.resume_code.clone() {
                forget_seat(&mut cx.prefs.seat, &resume_code);
            }
            self.clear_resume(cx);
        }
        if self.reconnecting {
            self.reconnect_failed(cx, RECONNECT_ROOM_CLOSED); // L2321
            return;
        }
        let text = session_error_message(code);
        self.leave_session(cx, false);
        if !resuming {
            self.notify(cx, text, 5000);
        }
    }

    /// 소켓이 닫혔다 (handleSessionClosed, main.js L2465).
    fn on_closed(&mut self, cx: &mut Cx<'_>, reason: &str) {
        cx.log(format!(
            "session: socket closed (reason={}, joined={}, resumable={})",
            if reason.is_empty() { "-" } else { reason },
            self.joined,
            nonempty(&cx.prefs.resume_key).is_some()
        ));
        if !self.connected && !self.joined && !self.attempting {
            return;
        }
        self.cancel_ack(cx);
        let was_joined = self.joined;
        let resume_key = nonempty(&cx.prefs.resume_key).map(str::to_string);
        if was_joined && let Some(key) = &resume_key {
            remember_seat(&mut cx.prefs.seat, &self.room_code, key, self.room_public, false, cx.now);
            cx.persist();
        }
        if self.reconnecting && !was_joined {
            // L2471
            self.attempting = false;
            self.attempt_id += 1;
            self.connected = false;
            self.show_offline(cx);
            return;
        }
        if was_joined && resume_key.is_some() {
            // L2472: 화면은 그대로 두고 팝업을 띄운 채 같은 자리로 다시 연결한다.
            cx.push(Effect::View(ViewEffect::ClearSpeaking));
            cx.push(Effect::View(ViewEffect::CloseMemberMenu));
            self.attempting = false;
            self.attempt_id += 1;
            self.connected = false;
            self.joined = false;
            cx.push(Effect::Profile(ProfileEffect::Clear));
            self.leave_dialog_open = false;
            cx.push(Effect::View(ViewEffect::ClosePanels(Panels {
                leave_dialog: true,
                chat_dialog: true,
                public_dialog: true,
                options: true,
                mute_popup: true,
            })));
            self.reconnecting = true;
            self.show_offline(cx);
            return;
        }
        // L2479: 자리를 되찾을 수 없으면 홈으로 돌아간다.
        self.session_volumes.clear();
        self.attempting = false;
        self.attempt_id += 1;
        self.connected = false;
        self.joined = false;
        self.members.clear();
        cx.push(Effect::View(ViewEffect::ClearShownMembers));
        self.my_slot = -1;
        self.room_public = false;
        self.room_chat = false;
        cx.push(Effect::Chat(ChatEffect::ClearLog));
        self.chat_draft.clear();
        self.room_host = -1;
        cx.push(Effect::View(ViewEffect::ClosePanels(Panels { chat_dialog: true, options: true, mute_popup: true, ..Panels::default() })));
        cx.push(Effect::Audio(AudioEffect::SyncSoundState));
        if self.view == View::Session {
            self.set_view(cx, View::Home);
        }
        if was_joined {
            cx.push(Effect::Toast("서버 연결이 종료되었습니다.".into()));
        } else {
            let why = if reason.is_empty() { "연결이 종료되었습니다." } else { reason };
            self.notify(cx, format!("구름 서버 연결 실패: {why}"), 5000);
        }
    }

    // ----- 퇴장 -----

    /// 구름을 떠난다 (leaveSession, main.js L2487).
    fn leave_session(&mut self, cx: &mut Cx<'_>, keep_seat: bool) {
        cx.log(format!("session: leaving (joined={}, keepSeat={keep_seat})", self.joined));
        let key = nonempty(&cx.prefs.resume_key).map(str::to_string);
        if self.joined
            && let Some(key) = &key
            && cx.prefs.resume_code.as_deref() == Some(self.room_code.as_str())
        {
            remember_seat(&mut cx.prefs.seat, &self.room_code, key, self.room_public, true, cx.now); // L2490
            cx.persist();
        }
        // L2494: 정상적으로 나가면 서버가 5분 동안 자리를 남겨 두므로 그 안에 같은 코드로 돌아올 수 있다.
        if keep_seat && self.joined && nonempty(&cx.prefs.resume_code).is_some() && key.is_some() {
            cx.prefs.left_at = Some(cx.now);
            cx.prefs.room_ticket = None;
            cx.persist();
        } else {
            self.clear_resume(cx);
        }
        if self.reconnecting {
            self.clear_offline(cx);
        }
        cx.push(Effect::Profile(ProfileEffect::Clear));
        self.sleeping = false;
        self.session_volumes.clear();
        cx.push(Effect::View(ViewEffect::CloseMemberMenu));
        self.cancel_ack(cx);
        cx.push(Effect::View(ViewEffect::ClearSpeaking));
        self.attempting = false;
        self.attempt_id += 1;
        cx.push(Effect::Audio(AudioEffect::SyncSoundState));
        let leave = self.joined;
        self.disconnect_enqueued += 1; // L2503
        self.disconnect_queue.push_back(leave);
        self.pump_disconnect(cx);
        self.connected = false;
        self.joined = false;
        self.members.clear();
        cx.push(Effect::View(ViewEffect::ClearShownMembers));
        self.my_slot = -1;
        self.room_public = false;
        self.room_chat = false;
        self.chat_lock_at = 0;
        if self.chat_lock_timer {
            self.chat_lock_timer = false;
            cx.push(Effect::CancelTimer(TimerId::ChatLock));
        }
        cx.push(Effect::Chat(ChatEffect::ClearLog));
        self.chat_draft.clear();
        self.room_host = -1;
        self.leave_dialog_open = false;
        cx.push(Effect::View(ViewEffect::ClosePanels(Panels { chat_dialog: true, public_dialog: true, options: true, mute_popup: true, ..Panels::default() })));
        self.set_view(cx, View::Home);
        cx.push(Effect::Audio(AudioEffect::SyncSoundState));
    }

    /// 재연결에 실패해 홈으로 돌아간다 (reconnectFailed, main.js L2347).
    fn reconnect_failed(&mut self, cx: &mut Cx<'_>, message: &str) {
        cx.log(format!("session: reconnect failed: {message}"));
        self.clear_offline(cx);
        self.leave_session(cx, false);
        cx.push(Effect::Toast(message.to_string()));
    }

    // ----- 타이머와 저장 -----

    /// 입장 응답 타이머를 끈다 (`clearTimeout(roomAckTimer)`).
    fn cancel_ack(&mut self, cx: &mut Cx<'_>) {
        if let Some(attempt) = self.ack_timer.take() {
            cx.push(Effect::CancelTimer(TimerId::RoomAck { attempt }));
        }
    }

    /// 설정 저장을 1초 모아서 한다 (schedulePersist, main.js L2336).
    fn schedule_persist(&mut self, cx: &mut Cx<'_>) {
        self.persist_timer = true;
        cx.push(Effect::StartTimer { id: TimerId::Persist, after_ms: PERSIST_DEBOUNCE_MS });
    }

    /// 채팅 잠금 시각을 정한다 (setChatLock, main.js L2341).
    fn set_chat_lock(&mut self, cx: &mut Cx<'_>, chat_lock: Option<&Value>) {
        let ms = chat_lock.map_or(0.0, js_number).max(0.0);
        // 소수 ms는 버린다. 나머지는 JS와 같다.
        self.chat_lock_at = if self.room_chat { cx.now.saturating_add(ms as i64) } else { 0 };
        // scheduleChatLock (L1393)
        if self.chat_lock_timer {
            self.chat_lock_timer = false;
            cx.push(Effect::CancelTimer(TimerId::ChatLock));
        }
        if self.room_chat && self.chat_lock_at > cx.now {
            self.chat_lock_timer = true;
            let after = (self.chat_lock_at - cx.now + CHAT_LOCK_SLACK_MS).max(0) as u64;
            cx.push(Effect::StartTimer { id: TimerId::ChatLock, after_ms: after });
        }
    }

    /// 요청한 타이머가 울렸다.
    fn timer(&mut self, cx: &mut Cx<'_>, id: TimerId) {
        match id {
            TimerId::RoomAck { attempt } => {
                if self.ack_timer != Some(attempt) {
                    return; // 이미 지워진 타이머.
                }
                self.ack_timer = None;
                // L2247
                if attempt != self.attempt_id || self.joined {
                    return;
                }
                self.leave_session(cx, false);
                self.notify(cx, ROOM_ACK_TIMEOUT, 5000);
            }
            TimerId::Persist => {
                if self.persist_timer {
                    self.persist_timer = false;
                    cx.persist();
                }
            }
            TimerId::ChatLock => {
                // L1395
                if self.chat_lock_timer {
                    self.chat_lock_timer = false;
                    if self.view == View::Session {
                        cx.push(Effect::View(ViewEffect::UpdateSessionView { force_render: false }));
                    }
                }
            }
            TimerId::OfflineTick => self.offline_tick(cx),
            TimerId::ApiOffline => {
                if self.api_offline_timer {
                    self.api_offline_timer = false;
                    if !self.offline && self.view != View::Session {
                        self.show_offline(cx);
                    }
                }
            }
        }
    }

    // ----- 오프라인 -----

    /// 재시도 간격(초). 구름 안에서 끊겼다면 더 자주 시도한다 (offlineRetrySeconds, main.js L3247).
    fn offline_retry_seconds(&self) -> u32 {
        if self.reconnecting { 3 } else { 5 }
    }

    /// 연결 끊김 팝업을 지운다 (clearOffline, main.js L3250).
    fn clear_offline(&mut self, cx: &mut Cx<'_>) {
        let was_shown = self.offline;
        self.offline = false;
        self.reconnecting = false;
        if self.offline_timer {
            self.offline_timer = false;
            cx.push(Effect::CancelTimer(TimerId::OfflineTick));
        }
        if was_shown {
            cx.push(Effect::ClearOffline);
        }
    }

    /// 연결 끊김 팝업을 띄우고 재시도 주기를 건다 (showOffline, main.js L3259).
    fn show_offline(&mut self, cx: &mut Cx<'_>) {
        let was_shown = self.offline;
        self.offline = true;
        self.offline_remaining = self.offline_retry_seconds();
        if !was_shown {
            cx.log(format!("offline: showing connection lost popup (view={}, reconnecting={})", self.view.as_str(), self.reconnecting));
            cx.push(Effect::View(ViewEffect::CloseMemberMenu));
            cx.push(Effect::ShowOffline { reconnecting: self.reconnecting, view: self.view });
            cx.push(Effect::View(ViewEffect::Render));
        }
        if self.offline_timer {
            return;
        }
        self.offline_timer = true;
        cx.push(Effect::StartTimer { id: TimerId::OfflineTick, after_ms: OFFLINE_TICK_MS });
    }

    /// 1초마다 불리는 재시도 확인 (main.js L3269~L3277).
    fn offline_tick(&mut self, cx: &mut Cx<'_>) {
        if !self.offline_timer {
            return; // 이미 지워진 타이머.
        }
        if !self.offline {
            self.offline_timer = false;
            return;
        }
        cx.push(Effect::StartTimer { id: TimerId::OfflineTick, after_ms: OFFLINE_TICK_MS }); // setInterval이므로 다시 건다.
        if self.offline_busy || self.attempting {
            return;
        }
        self.offline_remaining = self.offline_remaining.saturating_sub(1);
        if self.offline_remaining > 0 {
            return;
        }
        self.offline_busy = true;
        self.request_check(cx, Purpose::OfflineTick);
    }

    /// 서버 도달 확인을 요청한다 (serverReachable, main.js L3241).
    fn request_check(&mut self, cx: &mut Cx<'_>, purpose: Purpose) {
        self.next_check += 1;
        let check = self.next_check;
        self.checks.insert(check, purpose);
        cx.push(Effect::CheckReachable { check, server_url: cx.prefs.server_url().to_string() });
    }

    /// 서버 도달 확인의 응답.
    fn reachable(&mut self, cx: &mut Cx<'_>, check: u64, ok: bool) {
        let Some(purpose) = self.checks.remove(&check) else { return };
        match purpose {
            Purpose::ConnectFailed { attempt, reason } => {
                // L2261. FLAG: await 뒤에 시도 번호를 다시 확인하지 않는다. 그사이 다른 시도가 시작되었어도 그대로 알린다.
                if ok {
                    self.notify(cx, connect_error_message(&reason), 5000);
                } else {
                    self.show_offline(cx);
                }
                self.complete(cx, attempt);
            }
            Purpose::OfflineTick => {
                if !self.offline {
                    self.offline_busy = false; // L3277, finally
                    return;
                }
                self.offline_remaining = self.offline_retry_seconds();
                if !ok {
                    self.offline_busy = false;
                    return;
                }
                if self.reconnecting {
                    // L3280
                    cx.log("offline: server reachable again; resuming the cloud");
                    self.intent = Intent::Resume;
                    self.connect_session(cx, Cont::ReleaseBusy);
                } else {
                    // L3285
                    cx.log("offline: server reachable again; restarting flow");
                    self.clear_offline(cx);
                    cx.push(Effect::View(ViewEffect::Render));
                    self.start_flow(cx, true);
                }
            }
            Purpose::StartFlow { release } => self.start_flow_reachable(cx, ok, release),
        }
    }

    // ----- 시작 흐름 -----

    /// busy를 쥔 흐름이 끝났다.
    fn finish_flow(&mut self, release: bool) {
        if release {
            self.offline_busy = false;
        }
    }

    /// 서버에 닿는지 보고 홈이나 로그인으로 보낸다 (startFlow, main.js L3294).
    fn start_flow(&mut self, cx: &mut Cx<'_>, release: bool) {
        self.request_check(cx, Purpose::StartFlow { release });
    }

    /// startFlow의 도달 확인 이후 (main.js L3295~L3318).
    fn start_flow_reachable(&mut self, cx: &mut Cx<'_>, ok: bool, release: bool) {
        if !ok {
            self.show_offline(cx);
            self.finish_flow(release);
            return;
        }
        cx.push(Effect::CheckForUpdate);
        if cx.prefs.seat.is_guest && !js_trim(&cx.prefs.nickname).is_empty() {
            self.enter_home(cx, release); // L3298
            return;
        }
        if nonempty(&cx.prefs.token).is_some() {
            self.awaiting_me = Some(release);
            cx.push(Effect::FetchMe);
            return;
        }
        cx.push(Effect::ShowPrompt { step: PromptStep::Username, error: None });
        self.view = View::Prompt;
        self.return_dialog_open = false;
        self.leave_dialog_open = false;
        self.finish_flow(release);
    }

    /// 내 정보 조회의 응답 (main.js L3302~L3316).
    fn me_fetched(&mut self, cx: &mut Cx<'_>, result: Result<Me, String>) {
        let Some(release) = self.awaiting_me.take() else { return };
        match result {
            Ok(me) => {
                let p = &mut *cx.prefs;
                if let Some(name) = me.username.filter(|s| !s.is_empty()) {
                    p.seat.username = Some(name);
                }
                p.nickname = me.nickname.unwrap_or_default();
                p.handle = me.handle.filter(|s| !s.is_empty());
                let named = !p.nickname.is_empty() || p.handle.is_some();
                cx.persist();
                if named {
                    self.enter_home(cx, release);
                } else {
                    self.show_prompt(cx, PromptStep::Nickname, None);
                    self.finish_flow(release);
                }
            }
            Err(error) => {
                if error.contains("unauthorized") || error.contains("http_401") {
                    // L3310: 로그인이 만료되었다.
                    let p = &mut *cx.prefs;
                    p.seat.username = None;
                    p.token = None;
                    p.nickname = String::new();
                    p.handle = None;
                    p.seat.is_guest = false;
                    p.seat.seat_returns.clear();
                    self.clear_resume(cx);
                    cx.persist();
                    self.show_prompt(cx, PromptStep::Username, Some("로그인이 만료되었어요. 다시 로그인해주세요.".into()));
                } else {
                    self.show_offline(cx);
                }
                self.finish_flow(release);
            }
        }
    }

    /// 프롬프트 화면으로 바꾼다 (showPrompt, main.js L606).
    fn show_prompt(&mut self, cx: &mut Cx<'_>, step: PromptStep, error: Option<String>) {
        self.view = View::Prompt;
        self.return_dialog_open = false;
        self.leave_dialog_open = false;
        cx.push(Effect::ShowPrompt { step, error });
    }

    /// 로그인된 상태로 홈에 들어간다. 남은 자리가 있으면 먼저 복귀를 시도한다 (enterHome, main.js L2369).
    fn enter_home(&mut self, cx: &mut Cx<'_>, release: bool) {
        // FLAG: leftSeatValid()가 기록을 지우고 false를 돌려줘도 `!false`라서 그대로 복귀를 시도한다.
        // 그러면 resumeCode/resumeKey가 null인 채로 연결해 서버에는 코드 없는 `join`이 간다.
        if nonempty(&cx.prefs.resume_code).is_some() && nonempty(&cx.prefs.resume_key).is_some() && !self.left_seat_valid(cx) {
            self.resume_session(cx, Cont::Home { release });
            return;
        }
        self.home_tail(cx, release);
    }

    /// 복귀하지 않을 때 홈이나 게스트 프롬프트로 간다 (main.js L2371~L2372, openHome L758).
    fn home_tail(&mut self, cx: &mut Cx<'_>, release: bool) {
        if cx.prefs.seat.is_guest && nonempty(&cx.prefs.token).is_none() {
            self.set_view(cx, View::Home); // L2371: 게스트는 저장하지 않고 바로 홈.
        } else {
            cx.persist(); // openHome: `await persist()` 뒤에 홈.
            self.set_view(cx, View::Home);
        }
        self.finish_flow(release);
    }
}

// ---------------------------------------------------------------------------------------------
// 테스트
// ---------------------------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::seat_returns::{OFFLINE_GRACE_MS, find_return_seat as find_seat};
    use serde_json::json;

    const URL: &str = "http://127.0.0.1:8080/";

    fn base_prefs() -> SessionPrefs {
        serde_json::from_value(json!({
            "serverUrl": URL, "isGuest": true, "username": null, "seatReturns": [],
            "resumeCode": null, "resumeKey": null, "leftAt": null, "roomTicket": null,
            "gid": null, "token": null, "nickname": "", "handle": null, "emoji": "1f4a7",
            "pinPublic": false, "pinChat": false,
            "keyboardSound": "k", "mouseSound": "m", "tabletSound": "p",
            "userVolumes": {}, "logEnabled": true, "theme": "cloudroom"
        }))
        .expect("prefs")
    }

    /// 입력을 먹이고 모든 효과를 모아 두는 작은 구동기.
    struct Driver {
        s: Session,
        p: SessionPrefs,
        now: i64,
        all: Vec<Effect>,
    }

    impl Driver {
        fn new() -> Self {
            Driver { s: Session::new(false), p: base_prefs(), now: 1_000_000, all: Vec::new() }
        }
        fn feed(&mut self, input: Input) -> Vec<Effect> {
            let out = self.s.handle(self.now, &mut self.p, input);
            self.all.extend(out.clone());
            out
        }
        fn enter(&mut self, intent: Intent, code: Option<&str>) -> Vec<Effect> {
            self.feed(Input::Enter { intent, code: code.map(str::to_string) })
        }
        /// 연결 요청 효과에서 인자를 꺼낸다.
        fn connect_of(effects: &[Effect]) -> Option<ConnectParams> {
            effects.iter().find_map(|e| match e {
                Effect::Connect(p) => Some((**p).clone()),
                _ => None,
            })
        }
        fn reply(&mut self, attempt: u64, msgs: &[String]) -> Vec<Effect> {
            self.feed(Input::ConnectFinished { attempt, result: Ok(msgs.to_vec()) })
        }
        fn msg(&mut self, raw: String) -> Vec<Effect> {
            let id = self.s.attempt_id();
            self.feed(Input::ServerMessage { connection_id: id, raw, notified: false, toasted: false })
        }
        /// 만들기부터 입장 완료까지 한 번에 진행한다.
        fn create_room(&mut self, code: &str, key: &str) -> ConnectParams {
            let fx = self.enter(Intent::Create, None);
            let params = Self::connect_of(&fx).expect("connect");
            self.reply(params.connection_id, &[joined(code, 0, 0, 1), resume(code, key)]);
            params
        }
        /// 대기 중인 disconnect를 모두 끝낸다. 시작된 연결 인자를 돌려준다.
        fn finish_disconnects(&mut self) -> Option<ConnectParams> {
            let mut connect = None;
            while self.s.disconnect_in_flight {
                let fx = self.feed(Input::DisconnectFinished { result: Ok(()) });
                connect = connect.or_else(|| Self::connect_of(&fx));
            }
            connect
        }
        fn has(&self, f: impl Fn(&Effect) -> bool) -> bool {
            self.all.iter().any(f)
        }
        fn logs(&self) -> Vec<String> {
            self.all.iter().filter_map(|e| if let Effect::Log(l) = e { Some(l.clone()) } else { None }).collect()
        }
    }

    fn members_json(n: usize) -> Value {
        Value::Array((0..n).map(|i| json!({"slot": i, "cid": format!("c{i}"), "nick": format!("n{i}")})).collect())
    }
    fn joined(code: &str, me: i64, host: i64, n: usize) -> String {
        json!({"t": "joined", "code": code, "me": me, "host": host, "members": members_json(n), "public": false, "chat": false}).to_string()
    }
    fn resume(code: &str, key: &str) -> String {
        json!({"t": "resume", "code": code, "key": key}).to_string()
    }
    fn error(code: &str) -> String {
        json!({"t": "error", "error": code}).to_string()
    }
    fn notifies(fx: &[Effect]) -> Vec<String> {
        fx.iter().filter_map(|e| if let Effect::Notify { text, .. } = e { Some(text.clone()) } else { None }).collect()
    }
    fn timer_started(fx: &[Effect], id: TimerId) -> Option<u64> {
        fx.iter().find_map(|e| match e {
            Effect::StartTimer { id: i, after_ms } if *i == id => Some(*after_ms),
            _ => None,
        })
    }

    // ----- 기본 흐름 -----

    #[test]
    fn create_then_joined() {
        let mut d = Driver::new();
        let fx = d.enter(Intent::Create, None);
        let params = Driver::connect_of(&fx).expect("connect");
        assert_eq!(params.connection_id, 1);
        assert!(params.create && !params.random && params.code.is_none() && params.resume_key.is_none());
        assert_eq!(params.server_url, URL);
        assert_eq!(params.nickname, "게스트");
        assert_eq!((params.emoji.as_str(), params.key_sound.as_str()), ("1f4a7", "k"));
        assert!(d.s.is_attempting() && !d.s.is_joined());
        let fx = d.reply(1, &[joined("ABCDEF", 3, 3, 1), resume("ABCDEF", "key1")]);
        assert!(d.s.is_joined() && !d.s.is_attempting());
        assert_eq!((d.s.room_code(), d.s.my_slot(), d.s.room_host()), ("ABCDEF", 3, 3));
        assert_eq!(d.s.view(), View::Session);
        assert!(fx.contains(&Effect::PlayNotification("cloud_enter")));
        assert!(fx.contains(&Effect::Persist));
        assert_eq!(d.p.resume_code.as_deref(), Some("ABCDEF"));
        assert_eq!(d.p.resume_key.as_deref(), Some("key1"));
        assert_eq!(d.p.left_at, None);
        assert!(!fx.iter().any(|e| matches!(e, Effect::StartTimer { id: TimerId::RoomAck { .. }, .. })), "답이 왔으면 타이머는 없다");
    }

    #[test]
    fn create_uses_pinned_options_and_gid() {
        let mut d = Driver::new();
        d.p.pin_public = true;
        d.p.pin_chat = true;
        d.p.gid = Some("g1".into());
        d.p.token = Some("tok".into());
        d.p.nickname = " 나 ".into();
        let params = Driver::connect_of(&d.enter(Intent::Create, None)).expect("connect");
        assert!(params.public && params.chat);
        assert_eq!((params.gid.as_deref(), params.token.as_deref(), params.nickname.as_str()), (Some("g1"), Some("tok"), "나"));
        let wire = serde_json::to_value(&params).expect("json");
        assert_eq!(wire["connectionId"], 1);
        assert_eq!(wire["keySound"], "k");
        assert_eq!(wire["penSound"], "p");
        assert_eq!(wire["resumeKey"], Value::Null);
        assert_eq!(wire["public"], true);
        // 만들기가 아니면 공개·채팅 설정은 따라가지 않는다.
        let mut d2 = Driver::new();
        d2.p.pin_public = true;
        let p2 = Driver::connect_of(&d2.enter(Intent::Random, None)).expect("connect");
        assert!(p2.random && !p2.public && !p2.create);
    }

    #[test]
    fn join_with_code_without_seat_is_plain_join() {
        let mut d = Driver::new();
        let fx = d.enter(Intent::Join, Some("ABCDEF"));
        let params = Driver::connect_of(&fx).expect("connect");
        assert_eq!(params.code.as_deref(), Some("ABCDEF"));
        assert!(params.resume_key.is_none() && !params.create && !params.random);
        assert_eq!(d.s.intent(), Intent::Join);
        d.reply(1, &[joined("ABCDEF", 1, 0, 2), resume("ABCDEF", "k2")]);
        assert!(d.s.is_joined());
        assert_eq!(d.s.members().len(), 2);
    }

    #[test]
    fn join_clicked_validates_code_length() {
        let mut d = Driver::new();
        let fx = d.feed(Input::JoinClicked { text: "abc".into() });
        assert_eq!(notifies(&fx), vec!["구름 코드를 6자리로 입력해 주세요."]);
        assert!(Driver::connect_of(&fx).is_none());
        assert!(matches!(&fx[0], Effect::Notify { anchor: Some(NoticeAnchor::Join), duration_ms: 5000, .. }));
        let fx = d.feed(Input::JoinClicked { text: "  abcdef ".into() });
        assert_eq!(Driver::connect_of(&fx).and_then(|p| p.code).as_deref(), Some("ABCDEF"));
        assert!(fx.contains(&Effect::UnlockAudio));
    }

    #[test]
    fn enter_is_ignored_while_attempting() {
        let mut d = Driver::new();
        d.enter(Intent::Create, None);
        assert!(d.enter(Intent::Join, Some("ABCDEF")).is_empty());
        assert_eq!(d.s.attempt_id(), 1);
    }

    #[test]
    fn mac_prompts_input_access_except_when_reconnecting() {
        let mut d = Driver::new();
        d.s = Session::new(true);
        assert!(d.enter(Intent::Create, None).contains(&Effect::PromptInputAccess));
    }

    // ----- 되찾기 -----

    #[test]
    fn join_with_return_seat_becomes_rejoin() {
        let mut d = Driver::new();
        remember_seat(&mut d.p.seat, "ABCDEF", "old-key", true, true, d.now - 1000);
        let fx = d.enter(Intent::Join, Some("ABCDEF"));
        let params = Driver::connect_of(&fx).expect("connect");
        assert_eq!(d.s.intent(), Intent::Rejoin);
        assert_eq!((params.code.as_deref(), params.resume_key.as_deref()), (Some("ABCDEF"), Some("old-key")));
        assert!(params.ticket.is_none(), "rejoin에는 입장권을 쓰지 않는다");
        assert_eq!(d.p.left_at, Some(d.now - 1000));
        d.reply(1, &[joined("ABCDEF", 2, 0, 1), resume("ABCDEF", "new-key")]);
        assert_eq!(d.p.resume_key.as_deref(), Some("new-key"));
        assert!(find_seat(&mut d.p.seat, Some("ABCDEF"), d.now).is_none(), "resume 메시지가 옛 기록을 지운다");
    }

    #[test]
    fn rejoin_not_found_forgets_seat_and_retries_fallback_exactly_once() {
        let mut d = Driver::new();
        remember_seat(&mut d.p.seat, "ABCDEF", "missing", false, true, d.now);
        let first = Driver::connect_of(&d.enter(Intent::Join, Some("ABCDEF"))).expect("first");
        assert_eq!(first.resume_key.as_deref(), Some("missing"));
        let fx = d.reply(1, &[error("not_found")]);
        // 자리를 잊고, 옛 연결을 끊은 뒤에야 새 연결을 시작한다.
        assert!(find_seat(&mut d.p.seat, Some("ABCDEF"), d.now).is_none());
        assert!(fx.contains(&Effect::Disconnect { leave: false }));
        assert!(Driver::connect_of(&fx).is_none(), "disconnect가 끝나기 전에는 연결하지 않는다");
        assert!(notifies(&fx).is_empty(), "재시도 중에는 알리지 않는다");
        assert_eq!(d.s.intent(), Intent::Join);
        assert_eq!(d.p.resume_key, None);
        let second = d.finish_disconnects().expect("retry connect");
        // leaveSession이 번호를 한 번, connectSession이 또 한 번 올린다.
        assert_eq!(second.connection_id, 3);
        assert_eq!((second.resume_key, second.code.as_deref()), (None, Some("ABCDEF")));
        // 두 번째도 not_found면 더 재시도하지 않고 알림.
        let fx = d.reply(second.connection_id, &[error("not_found")]);
        assert_eq!(notifies(&fx), vec!["구름을 찾지 못했습니다."]);
        assert_eq!(d.all.iter().filter(|e| matches!(e, Effect::Connect(_))).count(), 2);
    }

    #[test]
    fn rejoin_fallback_comes_from_session_fallback() {
        // sessionFallback이 비어 있으면 "join" (L2316).
        let mut d = Driver::new();
        d.p.resume_code = Some("ABCDEF".into());
        d.p.resume_key = Some("k".into());
        d.s.intent = Intent::Rejoin;
        d.s.room_code = "ABCDEF".into();
        d.s.attempt_id = 4;
        d.s.attempting = true;
        d.s.fallback = None;
        d.s.conts.insert(4, Cont::Nothing);
        d.reply(4, &[error("not_found")]);
        assert_eq!(d.s.intent(), Intent::Join);
    }

    // ----- 오류 코드 -----

    #[test]
    fn every_error_code_has_its_message() {
        let cases = [
            ("not_found", "구름을 찾지 못했습니다."),
            ("room_full", "구름이 가득 찼습니다."),
            ("already_in_room", "이미 구름에 참가 중입니다."),
            ("server_full", "서버가 가득 찼습니다."),
            ("no_public_rooms", "공개된 구름을 찾을 수 없어요."),
            ("anything_else", "참가하지 못했습니다."),
        ];
        for (code, text) in cases {
            let mut d = Driver::new();
            d.enter(Intent::Join, Some("ABCDEF"));
            let fx = d.reply(1, &[error(code)]);
            assert_eq!(notifies(&fx), vec![text.to_string()], "{code}");
            assert!(fx.contains(&Effect::Disconnect { leave: false }), "{code}");
            assert!(!d.s.is_joined() && d.s.view() == View::Home, "{code}");
        }
        // 오류 코드가 없으면 일반 문구.
        let mut d = Driver::new();
        d.enter(Intent::Random, None);
        let fx = d.reply(1, &[json!({"t": "error"}).to_string()]);
        assert_eq!(notifies(&fx), vec!["참가하지 못했습니다."]);
    }

    #[test]
    fn resume_errors_are_silent_and_clear_the_record() {
        let setup = |d: &mut Driver| {
            d.p.resume_code = Some("ABCDEF".into());
            d.p.resume_key = Some("k".into());
            d.p.room_ticket = Some(RoomTicket { code: Some("ABCDEF".into()), token: "t".into() });
            remember_seat(&mut d.p.seat, "ABCDEF", "k", true, false, d.now);
        };
        // not_found: 자리 기록과 복귀 기록을 모두 지운다.
        let mut d = Driver::new();
        setup(&mut d);
        let params = Driver::connect_of(&d.s_resume()).expect("connect");
        assert_eq!(params.ticket.as_deref(), Some("t"));
        let fx = d.reply(1, &[error("not_found")]);
        assert!(notifies(&fx).is_empty(), "복귀 중 오류는 알리지 않는다");
        assert_eq!((d.p.resume_code.clone(), d.p.resume_key.clone(), d.p.room_ticket.clone()), (None, None, None));
        assert!(find_seat(&mut d.p.seat, Some("ABCDEF"), d.now).is_none());
        // 다른 오류: leaveSession이 복귀 기록은 지우지만 자리 기록(seatReturns)은 남는다.
        let mut d = Driver::new();
        setup(&mut d);
        d.s_resume();
        let fx = d.reply(1, &[error("room_full")]);
        assert!(notifies(&fx).is_empty());
        assert_eq!(d.p.resume_key, None);
        assert!(find_seat(&mut d.p.seat, Some("ABCDEF"), d.now).is_some());
    }

    impl Driver {
        /// 복귀 의도로 직접 연결을 시작한다 (테스트용 지름길).
        fn s_resume(&mut self) -> Vec<Effect> {
            let mut cx = Cx { now: self.now, prefs: &mut self.p, out: Vec::new() };
            self.s.resume_session(&mut cx, Cont::Nothing);
            let out = cx.out;
            self.all.extend(out.clone());
            out
        }
    }

    // ----- 시작 복귀 -----

    #[test]
    fn startup_resumes_recent_left_seat_with_ticket() {
        let mut d = Driver::new();
        d.p.resume_code = Some("ABCDEF".into());
        d.p.resume_key = Some("k".into());
        d.p.left_at = Some(d.now - 10_000);
        d.p.room_ticket = Some(RoomTicket { code: Some("ABCDEF".into()), token: "tk".into() });
        let fx = d.feed(Input::Start);
        let params = Driver::connect_of(&fx).expect("resume connect");
        assert_eq!(d.s.intent(), Intent::Resume);
        assert_eq!((params.code.as_deref(), params.resume_key.as_deref(), params.ticket.as_deref()), (Some("ABCDEF"), Some("k"), Some("tk")));
        let fx = d.reply(1, &[joined("ABCDEF", 0, 0, 1)]);
        assert!(d.s.is_joined());
        assert!(!fx.contains(&Effect::PlayNotification("cloud_enter")), "복귀에는 입장음이 없다");
        assert!(!d.has(|e| matches!(e, Effect::CheckReachable { .. })), "복귀에 성공하면 startFlow를 하지 않는다");
    }

    #[test]
    fn startup_resume_without_ticket_or_with_other_rooms_ticket_sends_none() {
        for ticket in [None, Some(RoomTicket { code: Some("ZZZZZZ".into()), token: "x".into() })] {
            let mut d = Driver::new();
            d.p.resume_code = Some("ABCDEF".into());
            d.p.resume_key = Some("k".into());
            d.p.left_at = Some(d.now - 1);
            d.p.room_ticket = ticket;
            let params = Driver::connect_of(&d.feed(Input::Start)).expect("connect");
            assert_eq!(params.ticket, None);
        }
    }

    #[test]
    fn startup_resume_failure_falls_through_to_start_flow() {
        let mut d = Driver::new();
        d.p.resume_code = Some("ABCDEF".into());
        d.p.resume_key = Some("k".into());
        d.p.left_at = Some(d.now - 1);
        d.feed(Input::Start);
        let fx = d.reply(1, &[error("room_full")]);
        assert!(notifies(&fx).is_empty(), "복귀 오류는 알리지 않는다");
        assert!(fx.iter().any(|e| matches!(e, Effect::CheckReachable { .. })), "startFlow로 이어진다");
    }

    #[test]
    fn startup_expired_left_seat_is_cleared_and_not_resumed() {
        let mut d = Driver::new();
        d.p.resume_code = Some("ABCDEF".into());
        d.p.resume_key = Some("k".into());
        d.p.left_at = Some(d.now - LEFT_GRACE_MS);
        let fx = d.feed(Input::Start);
        assert!(Driver::connect_of(&fx).is_none());
        assert_eq!(d.p.resume_key, None);
        assert!(fx.iter().any(|e| matches!(e, Effect::CheckReachable { .. })));
    }

    #[test]
    fn startup_without_left_at_goes_to_start_flow_then_enter_home_resumes() {
        let mut d = Driver::new();
        d.p.resume_code = Some("ABCDEF".into());
        d.p.resume_key = Some("k".into());
        d.p.nickname = "닉".into();
        let fx = d.feed(Input::Start);
        assert!(Driver::connect_of(&fx).is_none(), "leftAt이 없으면 시작 때는 복귀하지 않는다 (L3234)");
        let check = match &fx[..] {
            [Effect::CheckReachable { check, .. }] => *check,
            other => panic!("unexpected {other:?}"),
        };
        let fx = d.feed(Input::Reachable { check, ok: true });
        assert!(fx.contains(&Effect::CheckForUpdate));
        // enterHome(L2370)이 복귀를 시도한다.
        let params = Driver::connect_of(&fx).expect("enterHome resume");
        assert_eq!(d.s.intent(), Intent::Resume);
        assert_eq!(params.resume_key.as_deref(), Some("k"));
        d.reply(1, &[joined("ABCDEF", 0, 0, 1)]);
        assert!(d.s.is_joined());
    }

    #[test]
    fn startup_flow_guest_goes_home_and_unreachable_shows_offline() {
        let mut d = Driver::new();
        d.p.nickname = "닉".into();
        let fx = d.feed(Input::Start);
        let check = if let Some(Effect::CheckReachable { check, server_url }) = fx.first() {
            assert_eq!(server_url, URL);
            *check
        } else {
            panic!("expected check")
        };
        let fx = d.feed(Input::Reachable { check, ok: false });
        assert!(fx.iter().any(|e| matches!(e, Effect::ShowOffline { reconnecting: false, view: View::Home })));
        assert!(d.s.is_offline());
        assert_eq!(timer_started(&fx, TimerId::OfflineTick), Some(1000));

        let mut d = Driver::new();
        d.p.nickname = "닉".into();
        let fx = d.feed(Input::Start);
        let check = if let Some(Effect::CheckReachable { check, .. }) = fx.first() { *check } else { panic!("check") };
        let fx = d.feed(Input::Reachable { check, ok: true });
        // L2371: 토큰 없는 게스트는 저장 없이 바로 홈.
        assert!(!fx.contains(&Effect::Persist) && fx.contains(&Effect::View(ViewEffect::Changed(View::Home))));
        // 토큰이 있으면 openHome이 저장한 뒤 홈 (L758).
        let mut d = Driver::new();
        d.p.nickname = "닉".into();
        d.p.token = Some("tok".into());
        d.feed(Input::Start);
        let fx = d.feed(Input::Reachable { check: 1, ok: true });
        let persist_at = fx.iter().position(|e| *e == Effect::Persist).expect("persist");
        let home_at = fx.iter().position(|e| *e == Effect::View(ViewEffect::Changed(View::Home))).expect("home");
        assert!(persist_at < home_at);
    }

    #[test]
    fn startup_token_flow_variants() {
        let run = |me: Result<Me, String>| {
            let mut d = Driver::new();
            d.p.seat.is_guest = false;
            d.p.token = Some("tok".into());
            d.p.resume_code = Some("ABCDEF".into());
            let fx = d.feed(Input::Start);
            let check = if let Some(Effect::CheckReachable { check, .. }) = fx.first() { *check } else { panic!("check") };
            let fx = d.feed(Input::Reachable { check, ok: true });
            assert!(fx.contains(&Effect::FetchMe));
            let fx = d.feed(Input::MeFetched(me));
            (d, fx)
        };
        let (d, fx) = run(Ok(Me { username: Some("u".into()), nickname: Some("닉".into()), handle: None }));
        assert_eq!((d.p.seat.username.as_deref(), d.p.nickname.as_str()), (Some("u"), "닉"));
        assert!(fx.contains(&Effect::View(ViewEffect::Changed(View::Home))));
        let (d, fx) = run(Ok(Me::default()));
        assert!(fx.contains(&Effect::ShowPrompt { step: PromptStep::Nickname, error: None }));
        assert_eq!(d.s.view(), View::Prompt);
        let (d, fx) = run(Err("http_401".into()));
        assert!(fx.contains(&Effect::ShowPrompt { step: PromptStep::Username, error: Some("로그인이 만료되었어요. 다시 로그인해주세요.".into()) }));
        assert_eq!((d.p.token.clone(), d.p.resume_code.clone()), (None, None));
        let (d, _) = run(Err("network down".into()));
        assert!(d.s.is_offline());
    }

    // ----- 연결 끊김 / 재연결 -----

    fn in_room(d: &mut Driver, public: bool) {
        d.enter(Intent::Create, None);
        let joined = json!({"t": "joined", "code": "ABCDEF", "me": 1, "host": 1, "members": members_json(2), "public": public, "chat": false}).to_string();
        d.reply(1, &[joined, resume("ABCDEF", "key1")]);
        assert!(d.s.is_joined());
    }

    #[test]
    fn connection_lost_in_room_goes_offline_and_reconnects() {
        let mut d = Driver::new();
        in_room(&mut d, true);
        d.feed(Input::ChatDraftChanged("쓰던 말".into()));
        let id = d.s.attempt_id();
        let fx = d.feed(Input::Closed { connection_id: id, reason: "closed".into() });
        assert!(d.s.is_reconnecting() && d.s.is_offline() && !d.s.is_joined());
        assert_eq!(d.s.view(), View::Session, "화면과 멤버는 그대로");
        assert_eq!(d.s.members().len(), 2);
        assert!(fx.iter().any(|e| matches!(e, Effect::ShowOffline { reconnecting: true, view: View::Session })));
        let seat = find_seat(&mut d.p.seat, Some("ABCDEF"), d.now).cloned().expect("seat");
        assert_eq!((seat.key.as_str(), seat.expires_at, seat.public), ("key1", d.now + OFFLINE_GRACE_MS, true));
        assert_eq!(timer_started(&fx, TimerId::OfflineTick), Some(1000));
        assert_ne!(d.s.attempt_id(), id, "옛 연결 이벤트를 버리도록 번호가 오른다");

        // 구름 안: 3초 주기. 틱 2번은 그냥 지나가고 3번째에 확인한다.
        for _ in 0..2 {
            let fx = d.feed(Input::Timer(TimerId::OfflineTick));
            assert!(!fx.iter().any(|e| matches!(e, Effect::CheckReachable { .. })));
            assert_eq!(timer_started(&fx, TimerId::OfflineTick), Some(1000));
        }
        let fx = d.feed(Input::Timer(TimerId::OfflineTick));
        let check = if let Some(Effect::CheckReachable { check, .. }) = fx.iter().find(|e| matches!(e, Effect::CheckReachable { .. })) { *check } else { panic!("check") };
        // 확인이 진행되는 동안 틱은 아무것도 하지 않는다 (offlineBusy).
        for _ in 0..5 {
            assert!(!d.feed(Input::Timer(TimerId::OfflineTick)).iter().any(|e| matches!(e, Effect::CheckReachable { .. })));
        }
        let fx = d.feed(Input::Reachable { check, ok: true });
        let params = Driver::connect_of(&fx).expect("resume connect");
        assert_eq!(d.s.intent(), Intent::Resume);
        assert_eq!((params.code.as_deref(), params.resume_key.as_deref()), (Some("ABCDEF"), Some("key1")));
        assert!(!fx.contains(&Effect::PromptInputAccess));
        // 연결 중에도 틱은 쉰다.
        assert!(!d.feed(Input::Timer(TimerId::OfflineTick)).iter().any(|e| matches!(e, Effect::CheckReachable { .. })));
        let fx = d.reply(params.connection_id, &[joined("ABCDEF", 1, 1, 2)]);
        assert!(d.s.is_joined() && !d.s.is_reconnecting() && !d.s.is_offline());
        assert!(fx.contains(&Effect::ClearOffline));
        assert!(fx.contains(&Effect::CancelTimer(TimerId::OfflineTick)));
        assert!(!fx.contains(&Effect::PlayNotification("cloud_enter")));
        assert_eq!(d.s.chat_draft(), "쓰던 말", "같은 구름이면 채팅 초안을 지킨다");
        assert!(!d.s.offline_busy, "재연결이 끝나면 busy가 풀린다");
        assert_eq!(d.s.room_code(), "ABCDEF");
    }

    #[test]
    fn offline_outside_a_room_retries_every_five_seconds_and_restarts_flow() {
        let mut d = Driver::new();
        d.p.nickname = "닉".into();
        d.s.show_offline_for_test(&mut d.p, d.now);
        assert!(d.s.is_offline() && !d.s.is_reconnecting());
        let mut ticks = 0;
        let check = loop {
            ticks += 1;
            let fx = d.feed(Input::Timer(TimerId::OfflineTick));
            if let Some(Effect::CheckReachable { check, .. }) = fx.iter().find(|e| matches!(e, Effect::CheckReachable { .. })) {
                break *check;
            }
            assert!(ticks < 10);
        };
        assert_eq!(ticks, 5);
        // 닿지 않으면 다시 5초.
        let fx = d.feed(Input::Reachable { check, ok: false });
        assert!(fx.is_empty());
        assert!(!d.s.offline_busy);
        let mut ticks = 0;
        let check = loop {
            ticks += 1;
            let fx = d.feed(Input::Timer(TimerId::OfflineTick));
            if let Some(Effect::CheckReachable { check, .. }) = fx.iter().find(|e| matches!(e, Effect::CheckReachable { .. })) {
                break *check;
            }
        };
        assert_eq!(ticks, 5);
        let fx = d.feed(Input::Reachable { check, ok: true });
        assert!(!d.s.is_offline());
        assert!(fx.contains(&Effect::ClearOffline) && fx.contains(&Effect::CancelTimer(TimerId::OfflineTick)));
        // startFlow가 다시 서버를 확인하고, 그 사이 busy가 유지된다.
        let second = if let Some(Effect::CheckReachable { check, .. }) = fx.iter().find(|e| matches!(e, Effect::CheckReachable { .. })) { *check } else { panic!("startFlow check") };
        assert!(d.s.offline_busy);
        d.feed(Input::Reachable { check: second, ok: true });
        assert!(!d.s.offline_busy);
        assert_eq!(d.s.view(), View::Home);
    }

    impl Session {
        /// 테스트용: showOffline을 직접 부른다.
        fn show_offline_for_test(&mut self, prefs: &mut SessionPrefs, now: i64) {
            let mut cx = Cx { now, prefs, out: Vec::new() };
            self.show_offline(&mut cx);
        }
    }

    #[test]
    fn reconnect_connect_failure_paths() {
        // 일반 실패: 팝업을 유지하고 다시 시도한다.
        let mut d = Driver::new();
        in_room(&mut d, false);
        let id = d.s.attempt_id();
        d.feed(Input::Closed { connection_id: id, reason: "closed".into() });
        let params = d.reconnect_attempt();
        let fx = d.feed(Input::ConnectFinished { attempt: params.connection_id, result: Err("websocket_connect: refused".into()) });
        assert!(d.s.is_offline() && d.s.is_reconnecting() && d.s.view() == View::Session);
        assert!(notifies(&fx).is_empty() && !fx.iter().any(|e| matches!(e, Effect::CheckReachable { .. })));
        assert!(!d.s.offline_busy);
        assert_eq!(d.s.offline_remaining, 3);

        // 401: 홈으로 돌아가고 토스트.
        let mut d = Driver::new();
        in_room(&mut d, false);
        let id = d.s.attempt_id();
        d.feed(Input::Closed { connection_id: id, reason: "closed".into() });
        let params = d.reconnect_attempt();
        let fx = d.feed(Input::ConnectFinished { attempt: params.connection_id, result: Err("websocket_http_401".into()) });
        assert!(!d.s.is_offline() && !d.s.is_reconnecting());
        assert_eq!(d.s.view(), View::Home);
        assert!(fx.contains(&Effect::Toast("로그인 인증이 만료되어 구름에 다시 연결할 수 없습니다.".into())));
        assert_eq!(d.p.resume_key, None, "재연결 실패는 복귀 기록을 지운다");
        assert!(fx.contains(&Effect::ClearOffline));
    }

    #[test]
    fn reconnect_server_error_returns_home_with_toast() {
        let mut d = Driver::new();
        in_room(&mut d, false);
        let id = d.s.attempt_id();
        d.feed(Input::Closed { connection_id: id, reason: "closed".into() });
        let params = d.reconnect_attempt();
        let fx = d.reply(params.connection_id, &[error("not_found")]);
        assert!(fx.contains(&Effect::Toast("구름이 닫혀 다시 연결하지 못했어요.".into())));
        assert!(notifies(&fx).is_empty());
        assert_eq!(d.s.view(), View::Home);
        assert!(!d.s.is_offline());
        assert_eq!(d.p.resume_code, None);
    }

    impl Driver {
        /// 오프라인 틱을 돌려 재연결 시도까지 진행하고 연결 인자를 돌려준다.
        fn reconnect_attempt(&mut self) -> ConnectParams {
            let mut check = None;
            for _ in 0..3 {
                let fx = self.feed(Input::Timer(TimerId::OfflineTick));
                if let Some(Effect::CheckReachable { check: c, .. }) = fx.iter().find(|e| matches!(e, Effect::CheckReachable { .. })) {
                    check = Some(*c);
                }
            }
            let fx = self.feed(Input::Reachable { check: check.expect("check requested"), ok: true });
            Driver::connect_of(&fx).expect("connect")
        }
    }

    #[test]
    fn connect_failure_outside_room_checks_reachability() {
        // 닿지 않으면 오프라인 팝업.
        let mut d = Driver::new();
        d.enter(Intent::Join, Some("ABCDEF"));
        let fx = d.feed(Input::ConnectFinished { attempt: 1, result: Err("websocket_connect: dns".into()) });
        assert!(fx.iter().any(|e| matches!(e, Effect::ConsoleError(_))));
        let check = if let Some(Effect::CheckReachable { check, .. }) = fx.iter().find(|e| matches!(e, Effect::CheckReachable { .. })) { *check } else { panic!("check") };
        let fx = d.feed(Input::Reachable { check, ok: false });
        assert!(d.s.is_offline() && fx.iter().any(|e| matches!(e, Effect::ShowOffline { .. })));
        // websocket_http_는 확인 없이 바로 알림 (401 문구 포함).
        for (reason, text) in [
            ("websocket_http_401", "로그인 인증이 만료되어 구름에 연결할 수 없습니다."),
            ("websocket_http_503", "서버에 연결하지 못했습니다. (websocket_http_503)"),
        ] {
            let mut d = Driver::new();
            d.enter(Intent::Create, None);
            let fx = d.feed(Input::ConnectFinished { attempt: 1, result: Err(reason.into()) });
            assert_eq!(notifies(&fx), vec![text.to_string()]);
            assert!(!d.s.is_attempting());
        }
    }

    #[test]
    fn network_failure_preserves_resume_key() {
        let mut d = Driver::new();
        remember_seat(&mut d.p.seat, "ABCDEF", "keep-me", false, true, d.now);
        d.enter(Intent::Join, Some("ABCDEF"));
        let fx = d.feed(Input::ConnectFinished { attempt: 1, result: Err("temporary connection failure".into()) });
        let check = if let Some(Effect::CheckReachable { check, .. }) = fx.first().filter(|e| matches!(e, Effect::ConsoleError(_))).and(fx.iter().find(|e| matches!(e, Effect::CheckReachable { .. }))) { *check } else { panic!("check") };
        let fx = d.feed(Input::Reachable { check, ok: true });
        assert_eq!(notifies(&fx), vec!["서버에 연결하지 못했습니다. (temporary connection failure)"]);
        assert_eq!(find_seat(&mut d.p.seat, Some("ABCDEF"), d.now).map(|s| s.key.clone()).as_deref(), Some("keep-me"));
        assert!(!fx.iter().any(|e| matches!(e, Effect::Disconnect { .. })), "연결 실패에서는 기록을 건드리지 않는다");
        // 다시 시도하면 같은 키로 들어간다.
        let again = Driver::connect_of(&d.enter(Intent::Join, Some("ABCDEF"))).expect("connect");
        assert_eq!(again.resume_key.as_deref(), Some("keep-me"));
    }

    // ----- 낡은 이벤트와 버퍼 -----

    #[test]
    fn stale_connection_events_are_ignored() {
        let mut d = Driver::new();
        in_room(&mut d, false);
        let before = d.s.clone().members.len();
        let id = d.s.attempt_id();
        for stale in [0, id + 1, id.wrapping_sub(1)] {
            let fx = d.feed(Input::ServerMessage { connection_id: stale, raw: json!({"t": "left"}).to_string(), notified: false, toasted: false });
            assert!(fx.is_empty());
            let fx = d.feed(Input::Closed { connection_id: stale, reason: "late old close".into() });
            assert!(fx.is_empty());
            assert!(d.feed(Input::ServerBinary { connection_id: stale, data: vec![1, 2, 3], played: false }).is_empty());
        }
        assert!(d.s.is_joined() && d.p.resume_key.is_some() && d.s.members().len() == before);
        // 현재 번호의 binary는 소리 효과로 넘어간다.
        let fx = d.feed(Input::ServerBinary { connection_id: id, data: vec![1, 2, 3], played: true });
        assert_eq!(fx, vec![Effect::Audio(AudioEffect::Receive { data: vec![1, 2, 3], played: true })]);
    }

    #[test]
    fn events_before_connect_finishes_are_buffered_and_replayed_in_order() {
        let mut d = Driver::new();
        d.enter(Intent::Join, Some("ABCDEF"));
        let m = |d: &mut Driver, raw: String| d.feed(Input::ServerMessage { connection_id: 1, raw, notified: false, toasted: false });
        assert!(m(&mut d, json!({"t": "gid", "gid": "g-9"}).to_string()).is_empty());
        assert!(m(&mut d, json!({"t": "members", "members": members_json(3), "host": 0}).to_string()).is_empty());
        assert!(d.feed(Input::ServerBinary { connection_id: 1, data: vec![9, 9, 9], played: false }).is_empty());
        assert_eq!(d.p.gid, None, "아직 처리하지 않는다");
        let fx = d.reply(1, &[joined("ABCDEF", 1, 0, 2)]);
        // joined(처음 메시지) -> gid -> members -> binary 순서.
        let pos = |f: &dyn Fn(&Effect) -> bool| fx.iter().position(f).expect("effect");
        let joined_at = pos(&|e| matches!(e, Effect::Chat(ChatEffect::Restore { .. })));
        let members_at = pos(&|e| matches!(e, Effect::View(ViewEffect::UpdateSessionView { .. })));
        let audio_at = pos(&|e| matches!(e, Effect::Audio(AudioEffect::Receive { .. })));
        assert!(joined_at < members_at && members_at < audio_at);
        assert_eq!(d.p.gid.as_deref(), Some("g-9"));
        assert_eq!(d.s.members().len(), 3);
        assert!(d.s.pending.is_empty());
    }

    #[test]
    fn buffered_events_stop_when_a_buffered_message_leaves() {
        let mut d = Driver::new();
        d.enter(Intent::Join, Some("ABCDEF"));
        d.feed(Input::ServerMessage { connection_id: 1, raw: json!({"t": "left"}).to_string(), notified: false, toasted: false });
        d.feed(Input::ServerMessage { connection_id: 1, raw: json!({"t": "gid", "gid": "late"}).to_string(), notified: false, toasted: false });
        d.reply(1, &[joined("ABCDEF", 1, 0, 1)]);
        assert!(!d.s.is_joined());
        assert_eq!(d.p.gid, None, "시도가 바뀐 뒤의 남은 이벤트는 버린다");
    }

    #[test]
    fn connect_result_of_an_abandoned_attempt_changes_nothing() {
        let mut d = Driver::new();
        d.enter(Intent::Create, None);
        d.feed(Input::Leave { keep_seat: false });
        let before_view = d.s.view();
        let fx = d.reply(1, &[joined("ABCDEF", 0, 0, 1)]);
        assert!(fx.is_empty() && !d.s.is_joined() && d.s.view() == before_view);
        let fx = d.feed(Input::ConnectFinished { attempt: 1, result: Err("x".into()) });
        assert!(fx.is_empty());
    }

    // ----- 응답 대기 -----

    #[test]
    fn room_ack_times_out_after_fifteen_seconds() {
        let mut d = Driver::new();
        d.enter(Intent::Create, None);
        let fx = d.reply(1, &[]);
        assert_eq!(timer_started(&fx, TimerId::RoomAck { attempt: 1 }), Some(15_000));
        assert!(matches!(&fx[0], Effect::Notify { text, duration_ms: 0, .. } if text == "구름 생성 응답을 기다리는 중..."));
        assert!(!d.s.is_joined() && !d.s.is_attempting());
        let fx = d.feed(Input::Timer(TimerId::RoomAck { attempt: 1 }));
        assert!(fx.contains(&Effect::Disconnect { leave: false }));
        assert_eq!(notifies(&fx), vec!["서버가 구름 생성 응답을 보내지 않았습니다."]);
        assert_eq!(d.s.view(), View::Home);
    }

    #[test]
    fn room_ack_timer_is_cancelled_by_late_joined_and_ignored_when_stale() {
        let mut d = Driver::new();
        d.enter(Intent::Create, None);
        d.reply(1, &[]);
        let fx = d.msg(joined("ABCDEF", 0, 0, 1));
        assert!(fx.contains(&Effect::CancelTimer(TimerId::RoomAck { attempt: 1 })));
        assert!(d.s.is_joined());
        assert!(d.feed(Input::Timer(TimerId::RoomAck { attempt: 1 })).is_empty());
        // 취소된 뒤 울린 낡은 타이머.
        let mut d = Driver::new();
        d.enter(Intent::Create, None);
        d.reply(1, &[]);
        d.feed(Input::Leave { keep_seat: false });
        assert!(d.feed(Input::Timer(TimerId::RoomAck { attempt: 1 })).is_empty());
    }

    // ----- 퇴장 -----

    #[test]
    fn rapid_leave_then_enter_waits_for_the_disconnect() {
        let mut d = Driver::new();
        d.create_room("ABCDEF", "key1");
        let fx = d.feed(Input::Leave { keep_seat: true });
        assert!(fx.contains(&Effect::Disconnect { leave: true }));
        assert_eq!((d.p.left_at, d.p.resume_key.as_deref()), (Some(d.now), Some("key1")));
        let fx = d.enter(Intent::Join, Some("ABCDEF"));
        assert!(Driver::connect_of(&fx).is_none(), "disconnect가 끝나야 연결한다");
        assert_eq!(d.s.intent(), Intent::Rejoin);
        let params = d.finish_disconnects().expect("connect after disconnect");
        assert_eq!(params.resume_key.as_deref(), Some("key1"));
        assert_eq!(params.connection_id, d.s.attempt_id());
    }

    #[test]
    fn disconnects_are_serialized_and_abandoned_waiters_never_connect() {
        let mut d = Driver::new();
        d.create_room("ABCDEF", "k");
        let first = d.feed(Input::Leave { keep_seat: false });
        assert!(first.contains(&Effect::Disconnect { leave: true }));
        d.enter(Intent::Create, None);
        // 기다리는 중에 다시 떠나면 대기 중이던 연결은 포기하고 disconnect는 줄을 선다.
        let second = d.feed(Input::Leave { keep_seat: false });
        assert!(!second.iter().any(|e| matches!(e, Effect::Disconnect { .. })), "앞의 disconnect가 끝나기 전에는 보내지 않는다");
        let fx = d.feed(Input::DisconnectFinished { result: Err("boom".into()) });
        assert!(fx.contains(&Effect::Disconnect { leave: false }));
        assert!(d.logs().contains(&"session disconnect failed: boom".to_string()));
        let fx = d.feed(Input::DisconnectFinished { result: Ok(()) });
        assert!(Driver::connect_of(&fx).is_none());
        assert!(!d.has(|e| matches!(e, Effect::Connect(p) if p.connection_id == 2)));
    }

    #[test]
    fn leave_without_keep_seat_clears_resume_and_remembers_the_seat() {
        let mut d = Driver::new();
        d.create_room("ABCDEF", "key1");
        d.feed(Input::Leave { keep_seat: false });
        assert_eq!((d.p.resume_code.clone(), d.p.resume_key.clone(), d.p.left_at), (None, None, None));
        let seat = find_seat(&mut d.p.seat, Some("ABCDEF"), d.now).cloned().expect("seat remembered");
        assert_eq!((seat.key.as_str(), seat.expires_at), ("key1", d.now + LEFT_GRACE_MS));
    }

    #[test]
    fn server_left_message_keeps_the_seat() {
        let mut d = Driver::new();
        d.create_room("ABCDEF", "key1");
        d.msg(json!({"t": "left"}).to_string());
        assert_eq!((d.p.left_at, d.p.resume_key.as_deref()), (Some(d.now), Some("key1")));
        assert!(!d.s.is_joined() && d.s.view() == View::Home);
    }

    #[test]
    fn closed_outside_a_room_notifies_and_goes_home() {
        let mut d = Driver::new();
        d.enter(Intent::Create, None);
        d.reply(1, &[]);
        let fx = d.feed(Input::Closed { connection_id: 1, reason: String::new() });
        assert_eq!(notifies(&fx), vec!["구름 서버 연결 실패: 연결이 종료되었습니다."]);
        // 구름에 들어온 뒤 자리 키 없이 닫히면 토스트.
        let mut d = Driver::new();
        d.enter(Intent::Create, None);
        d.reply(1, &[joined("ABCDEF", 0, 0, 1)]);
        assert!(d.p.resume_key.is_none());
        let id = d.s.attempt_id();
        let fx = d.feed(Input::Closed { connection_id: id, reason: "x".into() });
        assert!(fx.contains(&Effect::Toast("서버 연결이 종료되었습니다.".into())));
        assert_eq!(d.s.view(), View::Home);
        // 아무 연결도 없을 때 닫힘은 무시한다.
        let mut d = Driver::new();
        assert!(d.feed(Input::Closed { connection_id: 0, reason: "x".into() }).iter().all(|e| matches!(e, Effect::Log(_))));
    }

    // ----- 메시지 해석 -----

    #[test]
    fn gid_ticket_and_unknown_messages() {
        let mut d = Driver::new();
        d.create_room("ABCDEF", "key1");
        // gid: 문자열이고 달라졌을 때만 저장.
        assert!(d.msg(json!({"t": "gid", "gid": "g1"}).to_string()).contains(&Effect::Persist));
        assert!(d.msg(json!({"t": "gid", "gid": "g1"}).to_string()).is_empty());
        assert!(d.msg(json!({"t": "gid", "gid": 5}).to_string()).is_empty());
        assert!(d.msg(json!({"t": "gid", "gid": ""}).to_string()).is_empty());
        // ticket: 같은 구름일 때만, 저장은 1초 모아서.
        assert!(d.msg(json!({"t": "ticket", "code": "ZZZZZZ", "ticket": "x"}).to_string()).is_empty());
        let fx = d.msg(json!({"t": "ticket", "code": "ABCDEF", "ticket": "tk1"}).to_string());
        assert_eq!(fx, vec![Effect::StartTimer { id: TimerId::Persist, after_ms: 1000 }]);
        assert_eq!(d.p.room_ticket, Some(RoomTicket { code: Some("ABCDEF".into()), token: "tk1".into() }));
        assert_eq!(d.feed(Input::Timer(TimerId::Persist)), vec![Effect::Persist]);
        assert!(d.feed(Input::Timer(TimerId::Persist)).is_empty());
        // 모르는 t, 깨진 JSON은 무시.
        assert!(d.msg(json!({"t": "weird"}).to_string()).is_empty());
        assert!(d.msg("not json".into()).is_empty());
        assert!(d.msg("{}".into()).is_empty());
    }

    #[test]
    fn chat_and_profile_are_passed_through() {
        let mut d = Driver::new();
        d.create_room("ABCDEF", "key1");
        let chat = json!({"t": "chat", "text": "안녕"});
        let id = d.s.attempt_id();
        let fx = d.feed(Input::ServerMessage { connection_id: id, raw: chat.to_string(), notified: true, toasted: false });
        assert_eq!(fx, vec![Effect::Chat(ChatEffect::Receive { message: chat, notified: true, toasted: false })]);
        let blocked = json!({"t": "chat_blocked", "ms": 5000});
        assert_eq!(d.msg(blocked.to_string()), vec![Effect::Chat(ChatEffect::Blocked { message: blocked })]);
        let profile = json!({"t": "profile", "slot": 1});
        assert_eq!(d.msg(profile.to_string()), vec![Effect::Profile(ProfileEffect::Message { message: profile, view: View::Session })]);
    }

    #[test]
    fn members_updates_state_announces_entries_and_logs_changes() {
        let mut d = Driver::new();
        d.create_room("ABCDEF", "key1"); // 멤버 c0 하나, 내 자리 0
        let members = json!({"t": "members", "host": 0, "public": true, "chat": true, "chatLock": 300000,
            "members": [{"slot": 0, "cid": "c0", "nick": "n0"}, {"slot": 1, "cid": "c1", "nick": "n1"}]});
        let fx = d.msg(members.to_string());
        assert!(fx.contains(&Effect::PlayNotification("cloud_enter")));
        assert!(d.s.room_public() && d.s.room_chat());
        assert_eq!(d.s.chat_lock_at(), d.now + 300_000);
        assert_eq!(timer_started(&fx, TimerId::ChatLock), Some(300_050));
        assert!(fx.contains(&Effect::View(ViewEffect::UpdateSessionView { force_render: false })));
        assert!(d.logs().contains(&"session: member joined: n1 (slot 1)".to_string()));
        // notified=true면 입장음을 다시 내지 않는다. 음소거한 참가자도 마찬가지.
        let more = json!({"t": "members", "host": 0, "members": [{"slot": 0, "cid": "c0"}, {"slot": 1, "cid": "c1"}, {"slot": 2, "cid": "c2"}]});
        let id = d.s.attempt_id();
        let fx = d.feed(Input::ServerMessage { connection_id: id, raw: more.to_string(), notified: true, toasted: false });
        assert!(!fx.contains(&Effect::PlayNotification("cloud_enter")));
        d.feed(Input::SessionVolume { key: "c3".into(), volume: Some(0.0) });
        let muted = json!({"t": "members", "host": 0, "members": [{"slot": 0, "cid": "c0"}, {"slot": 1, "cid": "c1"}, {"slot": 2, "cid": "c2"}, {"slot": 3, "cid": "c3"}]});
        assert!(!d.msg(muted.to_string()).contains(&Effect::PlayNotification("cloud_enter")));
        // 돌아온 참가자는 알리지 않는다.
        let back = json!({"t": "members", "host": 0, "members": [{"slot": 0, "cid": "c0"}, {"slot": 5, "cid": "c5", "reconnected": true}]});
        assert!(!d.msg(back.to_string()).contains(&Effect::PlayNotification("cloud_enter")));
        // 떠난 참가자와 호스트 변경 로그.
        let logs = d.logs();
        assert!(logs.contains(&"session: member left: undefined (slot 1)".to_string()), "{logs:?}");
        // 떠나기 확인 팝업이 열려 있으면 전체를 다시 그린다.
        d.feed(Input::LeaveDialogChanged(true));
        let fx = d.msg(members.to_string());
        assert!(fx.contains(&Effect::View(ViewEffect::UpdateSessionView { force_render: true })));
    }

    #[test]
    fn host_change_and_offline_member_logs() {
        let mut d = Driver::new();
        d.create_room("ABCDEF", "k");
        let two = json!({"t": "members", "host": 0, "members": [{"slot": 0, "cid": "a", "nick": "A"}, {"slot": 1, "cid": "b", "nick": "B"}]});
        d.msg(two.to_string());
        let next = json!({"t": "members", "host": 1, "members": [{"slot": 0, "cid": "a", "nick": "A", "offline": true}, {"slot": 1, "cid": "b", "nick": "B"}]});
        d.msg(next.to_string());
        let logs = d.logs();
        assert!(logs.contains(&"session: member went offline (connection lost): A (slot 0)".to_string()));
        // 호스트는 이전 호스트(roomHost=0 → 이름 "A")에서 새 호스트 "B"로 바뀐다.
        assert!(logs.contains(&"session: host changed: A -> B".to_string()), "{logs:?}");
        let gone = json!({"t": "members", "host": 1, "members": [{"slot": 1, "cid": "b", "nick": "B"}]});
        d.msg(gone.to_string());
        assert!(d.logs().contains(&"session: member removed after staying offline (grace expired): A (slot 0)".to_string()));
    }

    #[test]
    fn logging_is_off_when_the_setting_is_off() {
        let mut d = Driver::new();
        d.p.log_enabled = false;
        d.create_room("ABCDEF", "k");
        assert!(d.logs().is_empty());
    }

    // ----- 설정 직렬화 -----

    #[test]
    fn prefs_roundtrip_keeps_unknown_keys_and_names() {
        let mut p = base_prefs();
        p.resume_code = Some("ABCDEF".into());
        p.room_ticket = Some(RoomTicket { code: Some("ABCDEF".into()), token: "t".into() });
        remember_seat(&mut p.seat, "GHJKLM", "k", true, true, 1000);
        let v = serde_json::to_value(&p).expect("json");
        for key in [
            "serverUrl", "isGuest", "username", "seatReturns", "resumeCode", "resumeKey", "leftAt", "roomTicket", "gid", "token", "nickname", "handle",
            "emoji", "pinPublic", "pinChat", "keyboardSound", "mouseSound", "tabletSound", "userVolumes", "logEnabled", "theme",
        ] {
            assert!(v.get(key).is_some(), "{key}");
        }
        assert_eq!(v["roomTicket"], json!({"code": "ABCDEF", "token": "t"}));
        assert_eq!(v["seatReturns"][0]["code"], "GHJKLM");
        let back: SessionPrefs = serde_json::from_value(v).expect("back");
        assert_eq!(back, p);
    }

    #[test]
    fn prefs_accept_sparse_settings() {
        let p: SessionPrefs = serde_json::from_value(json!({"serverUrl": "x"})).expect("sparse");
        assert_eq!((p.resume_key, p.left_at, p.nickname.as_str(), p.pin_public), (None, None, "", false));
    }

    #[test]
    fn server_messages_parse_leniently() {
        let m: ServerMessage = serde_json::from_str(r#"{"t":"joined","code":"ABCDEF","me":2,"public":1,"members":[{"slot":2,"nick":"a","offline":null,"extra":7}],"unknown":1}"#).expect("joined");
        match m {
            ServerMessage::Joined(j) => {
                assert!(j.public.0 && !j.chat.0);
                let member = &j.members.as_ref().expect("members")[0];
                assert_eq!(member.other.get("extra"), Some(&json!(7)));
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(serde_json::from_str::<ServerMessage>(r#"{"t":"zzz","a":1}"#), Ok(ServerMessage::Other)));
        assert!(matches!(serde_json::from_str::<ServerMessage>(r#"{"t":"left","x":1}"#), Ok(ServerMessage::Left)));
    }

    // ----- 홈 화면 입력 -----

    #[test]
    fn find_with_return_seat_opens_dialog_then_confirm_joins_it() {
        let mut d = Driver::new();
        remember_seat(&mut d.p.seat, "ABCDEF", "k", false, true, d.now);
        let fx = d.feed(Input::FindClicked);
        assert_eq!(fx, vec![Effect::View(ViewEffect::ReturnDialog(true))]);
        let fx = d.feed(Input::ReturnDialog(ReturnChoice::Confirm));
        let params = Driver::connect_of(&fx).expect("connect");
        assert_eq!((params.resume_key.as_deref(), params.code.as_deref()), (Some("k"), Some("ABCDEF")));
        // 무작위를 고르면 자리 키 없이 무작위 참가.
        let mut d = Driver::new();
        remember_seat(&mut d.p.seat, "ABCDEF", "k", true, true, d.now);
        d.feed(Input::FindClicked);
        let params = Driver::connect_of(&d.feed(Input::ReturnDialog(ReturnChoice::Random))).expect("connect");
        assert!(params.random && params.resume_key.is_none());
        // 자리가 없으면 곧바로 무작위.
        let mut d = Driver::new();
        assert!(Driver::connect_of(&d.feed(Input::FindClicked)).expect("connect").random);
    }

    // ----- 오프라인 보조 입력 -----

    #[test]
    fn server_unreachable_guard_and_api_error_timer() {
        let mut d = Driver::new();
        let fx = d.feed(Input::ServerUnreachable);
        assert!(d.s.is_offline() && fx.iter().any(|e| matches!(e, Effect::ShowOffline { .. })));
        assert!(d.feed(Input::ServerUnreachable).is_empty(), "이미 오프라인이면 무시");
        let mut d = Driver::new();
        in_room(&mut d, false);
        assert!(d.feed(Input::ServerUnreachable).is_empty(), "구름 안에서는 무시");
        // callApi 네트워크 오류: 60ms 뒤 구름 밖일 때만.
        let mut d = Driver::new();
        assert_eq!(timer_started(&d.feed(Input::ApiNetworkError), TimerId::ApiOffline), Some(60));
        d.feed(Input::Timer(TimerId::ApiOffline));
        assert!(d.s.is_offline());
        let mut d = Driver::new();
        d.feed(Input::ApiNetworkError);
        in_room_after_error(&mut d);
        d.feed(Input::Timer(TimerId::ApiOffline));
        assert!(!d.s.is_offline());
    }

    fn in_room_after_error(d: &mut Driver) {
        d.enter(Intent::Create, None);
        d.reply(d.s.attempt_id(), &[joined("ABCDEF", 0, 0, 1)]);
    }

    #[test]
    fn update_starting_marks_the_current_room_for_resume() {
        let mut d = Driver::new();
        d.create_room("ABCDEF", "k");
        let fx = d.feed(Input::UpdateStarting);
        assert_eq!(fx, vec![Effect::Persist]);
        assert_eq!((d.p.resume_code.as_deref(), d.p.left_at), (Some("ABCDEF"), Some(d.now)));
        let mut d = Driver::new();
        assert!(d.feed(Input::UpdateStarting).is_empty());
    }

    #[test]
    fn sleeping_changes_the_emoji_sent_on_connect() {
        let mut d = Driver::new();
        d.feed(Input::SleepingChanged(true));
        assert_eq!(Driver::connect_of(&d.enter(Intent::Create, None)).expect("connect").emoji, "1f634");
    }

    // ----- guest-rejoin.test.js 시나리오 -----

    /// 서버가 맡아 둔 자리를 흉내 낸다: 구름 코드 -> (슬롯, 현재 키).
    struct FakeRoom {
        slot: i64,
        key: String,
    }

    #[test]
    fn guest_1_direct_return_and_a_b_a_keep_the_same_slot() {
        let mut d = Driver::new();
        let room = FakeRoom { slot: 5, key: "original".into() };
        d.enter(Intent::Create, None);
        d.reply(1, &[joined("ABCDEF", room.slot, room.slot, 1), resume("ABCDEF", &room.key)]);
        let original_key = d.p.resume_key.clone();
        d.feed(Input::Leave { keep_seat: true });
        d.finish_disconnects();
        // 다른 구름 B를 만들고 떠난다.
        let fx = d.enter(Intent::Create, None);
        d.finish_disconnects();
        let _ = fx;
        let id = d.s.attempt_id();
        d.reply(id, &[joined("BBBBBB", 0, 0, 1), resume("BBBBBB", "bkey")]);
        d.feed(Input::Leave { keep_seat: true });
        d.finish_disconnects();
        // A로 다시 들어간다. 같은 키로 resume을 요청하고 같은 슬롯으로 돌아온다.
        d.enter(Intent::Join, Some("ABCDEF"));
        let params = d.finish_disconnects().or_else(|| d.all.iter().rev().find_map(|e| if let Effect::Connect(p) = e { Some((**p).clone()) } else { None })).expect("connect");
        assert_eq!(params.resume_key, original_key);
        assert_eq!(d.s.intent(), Intent::Rejoin);
        d.reply(params.connection_id, &[joined("ABCDEF", room.slot, room.slot, 1), resume("ABCDEF", "renewed")]);
        assert_eq!(d.s.my_slot(), room.slot);
        assert_eq!(d.s.members().len(), 1);
        assert!(d.s.members().iter().all(|m| !m.offline.0));
        assert_ne!(d.p.resume_key, original_key);
    }

    #[test]
    fn guest_2_home_dialog_resumes_previous_seat_but_random_does_not() {
        let mut d = Driver::new();
        in_room_public(&mut d);
        let code = d.s.room_code().to_string();
        d.feed(Input::Leave { keep_seat: true });
        assert_eq!(latest_return_seat(&mut d.p.seat, d.now).map(|s| s.code.clone()), Some(code.clone()));
        d.finish_disconnects();
        // 무작위 참가는 자리 키를 쓰지 않는다.
        let fx = d.enter(Intent::Random, None);
        let params = Driver::connect_of(&fx).or_else(|| d.finish_disconnects()).expect("random connect");
        assert!(params.random && params.resume_key.is_none());
        d.feed(Input::Leave { keep_seat: true });
        d.finish_disconnects();
        // 돌아가기: 가장 최근의 자리 코드로 join.
        let seat_code = latest_return_seat(&mut d.p.seat, d.now).map(|s| s.code.clone()).expect("seat");
        assert_eq!(seat_code, code);
        let fx = d.enter(Intent::Join, Some(&seat_code));
        let params = Driver::connect_of(&fx).expect("connect");
        assert!(params.resume_key.is_some());
        d.reply(params.connection_id, &[joined(&code, 2, 2, 1), resume(&code, "k2")]);
        assert_eq!(d.s.room_code(), code);
        assert_eq!(d.s.members().iter().filter(|m| !m.offline.0).count(), 1);
    }

    fn in_room_public(d: &mut Driver) {
        d.enter(Intent::Create, None);
        let joined = json!({"t": "joined", "code": "PUBLIC", "me": 2, "host": 2, "members": members_json(1), "public": true}).to_string();
        d.reply(1, &[joined, resume("PUBLIC", "pk")]);
    }

    #[test]
    fn guest_3_saved_keys_survive_restart_and_stale_events_cannot_remove_the_seat() {
        let mut first = Driver::new();
        first.create_room("ABCDEF", "key1");
        first.feed(Input::Leave { keep_seat: true });
        // 재시작: 직렬화한 설정으로 새 세션을 만든다.
        let saved = serde_json::to_string(&first.p).expect("save");
        let mut d = Driver::new();
        d.p = serde_json::from_str(&saved).expect("load");
        let params = Driver::connect_of(&d.enter(Intent::Join, Some("ABCDEF"))).expect("connect");
        assert_eq!(params.resume_key.as_deref(), Some("key1"));
        d.reply(1, &[joined("ABCDEF", 0, 0, 1), resume("ABCDEF", "key2")]);
        // connectionId 0의 left와 closed는 새 자리를 지우지 못한다.
        assert!(d.feed(Input::ServerMessage { connection_id: 0, raw: json!({"t": "left"}).to_string(), notified: false, toasted: false }).is_empty());
        assert!(d.feed(Input::Closed { connection_id: 0, reason: "late old close".into() }).is_empty());
        assert!(d.s.is_joined());
        assert_eq!(d.p.resume_key.as_deref(), Some("key2"));
    }

    #[test]
    fn guest_4_not_found_drops_only_the_missing_key_and_retries_normal_join_once() {
        let mut d = Driver::new();
        remember_seat(&mut d.p.seat, "ABCDEF", "missing-key", false, true, d.now);
        remember_seat(&mut d.p.seat, "OTHERS", "other-key", false, true, d.now);
        let first = Driver::connect_of(&d.enter(Intent::Join, Some("ABCDEF"))).expect("first");
        assert_eq!(first.resume_key.as_deref(), Some("missing-key"));
        d.reply(1, &[error("not_found")]);
        let second = d.finish_disconnects().expect("second");
        assert_eq!(second.resume_key, None);
        d.reply(second.connection_id, &[joined("ABCDEF", 1, 0, 2), resume("ABCDEF", "fresh")]);
        let attempts = d.all.iter().filter(|e| matches!(e, Effect::Connect(_))).count();
        assert_eq!(attempts, 2);
        assert!(d.s.is_joined());
        assert_eq!(d.s.members().len(), 2);
        assert!(d.s.members().iter().all(|m| !m.offline.0));
        assert!(find_seat(&mut d.p.seat, Some("OTHERS"), d.now).is_some(), "다른 구름의 키는 남는다");
    }

    #[test]
    fn guest_5_rapid_re_entry_waits_for_the_previous_disconnect() {
        let mut d = Driver::new();
        d.create_room("ABCDEF", "key1");
        d.feed(Input::Leave { keep_seat: true });
        let fx = d.enter(Intent::Join, Some("ABCDEF"));
        assert!(Driver::connect_of(&fx).is_none());
        assert!(d.s.is_attempting());
        let params = d.finish_disconnects().expect("connect");
        d.reply(params.connection_id, &[joined("ABCDEF", 0, 0, 1), resume("ABCDEF", "k3")]);
        assert_eq!(d.s.members().len(), 1);
        assert!(d.s.members().iter().all(|m| !m.offline.0));
    }

    #[test]
    fn guest_6_network_failure_preserves_the_key_for_another_attempt() {
        let mut d = Driver::new();
        d.create_room("ABCDEF", "key1");
        d.feed(Input::Leave { keep_seat: true });
        d.finish_disconnects();
        let key = find_seat(&mut d.p.seat, Some("ABCDEF"), d.now).map(|s| s.key.clone()).expect("seat");
        let fx = d.enter(Intent::Join, Some("ABCDEF"));
        assert!(Driver::connect_of(&fx).is_some());
        let id = d.s.attempt_id();
        let fx = d.feed(Input::ConnectFinished { attempt: id, result: Err("temporary connection failure".into()) });
        let check = if let Some(Effect::CheckReachable { check, .. }) = fx.iter().find(|e| matches!(e, Effect::CheckReachable { .. })) { *check } else { panic!("check") };
        d.feed(Input::Reachable { check, ok: true });
        assert_eq!(find_seat(&mut d.p.seat, Some("ABCDEF"), d.now).map(|s| s.key.clone()), Some(key.clone()));
        // 연결이 돌아오면 같은 키로 들어간다. 실패한 시도가 남긴 disconnect는 없다.
        let params = Driver::connect_of(&d.enter(Intent::Join, Some("ABCDEF"))).or_else(|| d.finish_disconnects()).expect("connect");
        assert_eq!(params.resume_key.as_deref(), Some(key.as_str()));
        d.reply(params.connection_id, &[joined("ABCDEF", 0, 0, 1), resume("ABCDEF", "k9")]);
        assert_eq!(d.s.members().len(), 1);
    }

    #[test]
    fn guest_7_server_restart_recreates_room_with_ticket_and_a_ticket_cannot_be_reused() {
        let mut host = Driver::new();
        host.p.pin_public = true;
        host.p.pin_chat = true;
        let params = Driver::connect_of(&host.enter(Intent::Create, None)).expect("create");
        assert!(params.public && params.chat);
        let created = json!({"t": "joined", "code": "ABCDEF", "me": 3, "host": 3, "members": members_json(1), "public": true, "chat": true, "chatLock": 300000}).to_string();
        host.reply(1, &[created, resume("ABCDEF", "hostkey")]);
        assert!(host.s.room_public() && host.s.room_chat());
        assert!(host.s.chat_lock_at() > host.now, "만든 직후에도 채팅을 끌 수 있다");
        // 다른 사람이 들어오고 입장권이 온다.
        let two = json!({"t": "members", "host": 3, "public": true, "chat": true, "chatLock": 299000, "members": members_json(2)});
        host.msg(two.to_string());
        host.msg(json!({"t": "ticket", "code": "ABCDEF", "ticket": "host-ticket"}).to_string());
        let mut other = Driver::new();
        other.enter(Intent::Join, Some("ABCDEF"));
        other.reply(1, &[joined("ABCDEF", 1, 3, 2), resume("ABCDEF", "otherkey")]);
        other.msg(json!({"t": "ticket", "code": "ABCDEF", "ticket": "other-ticket"}).to_string());
        assert_eq!(other.p.room_ticket.as_ref().map(|t| t.token.as_str()), Some("other-ticket"));
        let wire = json!({"t": "resume", "code": "ABCDEF", "key": other.p.resume_key, "ticket": other.p.room_ticket.as_ref().map(|t| &t.token)}).to_string();
        assert!(wire.len() < 1024);

        // 서버가 멈춘다. 둘 다 재연결 모드로 들어가고 화면과 멤버는 그대로다.
        for peer in [&mut host, &mut other] {
            let id = peer.s.attempt_id();
            peer.feed(Input::Closed { connection_id: id, reason: "closed".into() });
            assert!(peer.s.is_reconnecting());
            assert_eq!(peer.s.view(), View::Session);
            assert_eq!(peer.s.members().len(), 2);
        }
        // 서버가 돌아오면 먼저 온 쪽이 방을 입장권으로 되살린다.
        let params = other.reconnect_attempt();
        assert_eq!(params.ticket.as_deref(), Some("other-ticket"));
        assert_eq!(params.resume_key.as_deref(), Some("otherkey"));
        let revived = json!({"t": "joined", "code": "ABCDEF", "me": 1, "host": 1, "members": members_json(2), "public": true, "chat": true}).to_string();
        other.reply(params.connection_id, &[revived]);
        assert!(other.s.is_joined() && !other.s.is_reconnecting());
        assert_eq!(other.s.room_code(), "ABCDEF");
        assert!(other.s.room_public() && other.s.room_chat());
        // 원래 호스트가 돌아오면 자리와 호스트 권한을 되찾는다.
        let params = host.reconnect_attempt();
        assert_eq!(params.ticket.as_deref(), Some("host-ticket"));
        let back = json!({"t": "joined", "code": "ABCDEF", "me": 3, "host": 3, "members": members_json(2), "public": true, "chat": true}).to_string();
        host.reply(params.connection_id, &[back]);
        assert!(host.s.is_joined() && host.s.members().len() == 2);
        assert_eq!((host.s.my_slot(), host.s.room_host()), (3, 3));
        other.msg(json!({"t": "members", "host": 3, "public": true, "chat": true, "members": members_json(2)}).to_string());
        assert_eq!(other.s.room_host(), 3);

        // 이미 쓴 입장권으로는 자리를 다시 얻지 못한다: 서버가 오류로 답한다.
        let mut thief = Driver::new();
        thief.p.resume_code = Some("ABCDEF".into());
        thief.p.resume_key = Some("stale".into());
        thief.p.room_ticket = Some(RoomTicket { code: Some("ABCDEF".into()), token: "host-ticket".into() });
        let params = Driver::connect_of(&thief.s_resume()).expect("connect");
        assert_eq!((params.resume_key.as_deref(), params.ticket.as_deref()), (Some("stale"), Some("host-ticket")));
        thief.reply(params.connection_id, &[error("not_found")]);
        assert!(!thief.s.is_joined());
    }

    #[test]
    fn js_helpers_match_javascript() {
        assert_eq!(js_number(&json!("12")), 12.0);
        assert_eq!(js_number(&json!("abc")), 0.0);
        assert_eq!(js_number(&json!(null)), 0.0);
        assert_eq!(js_number(&json!(true)), 1.0);
        assert_eq!(js_number(&json!([1])), 0.0);
        assert_eq!(js_trim("\u{feff} a \n"), "a");
        assert_eq!(js_opt::<i64>(None), "undefined");
    }
}
