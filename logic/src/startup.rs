//! 앱 시작 순서와 업데이트 팝업 상태. main.js의 initialize (L3158-L3240), startFlow (L3294), 업데이트 함수 (L2941-L3012)를 옮겼다.
//!
//! 시계, 파일, 네트워크를 쓰지 않는다. `Startup::handle`이 효과를 돌려주면 호스트가 실행하고 결과를 요청 번호가 담긴 입력으로 넣는다.
//! 결과를 기다리는(`await`) 호출은 요청 번호가 있는 효과이고, 기다리지 않는(`void`) 호출은 요청 번호가 없다.
//! 계정 화면은 `account::Account`가 맡는다: `ShowPrompt`와 `EnterHome` 효과를 그쪽 입력(`Show`, `EnterHome`)으로 넘긴다.
//!
//! 이식 메모:
//! - 첫 `diagnosticLog`는 설정을 읽기 전이라 `logEnabled`가 항상 거짓이어서 실제로는 아무것도 남기지 않는다 (L3161, JS 그대로).
//! - 구름에 다시 들어가는 데 성공하면 `startFlow`를 건너뛰므로 서버 확인과 업데이트 확인이 시작되지 않는다 (L3234-L3237, JS 그대로).
//! - 이벤트 리스너: global-input, presence, server-unreachable, update-info, update-state, global-input-error, session-message, session-binary, session-closed.
//! - 소리 목록, 테마 같은 호스트 일은 `HostTask` 성격의 효과로만 알린다.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::account::{
    AccountPrefs, ApiError, Method, OFFLINE_CHECK_MS, SESSION_EXPIRED, TimerId, has_text, js_number, left_seat_valid, null_default, present,
    read, truthy, truthy_string,
};
use crate::changelog::{ChangelogEntry, plan_launch};
use crate::fields::{PromptStep, js_trim};
use crate::seat_returns::{LEFT_GRACE_MS, SeatReturn, SeatSettings, find_return_seat, remember_seat, return_seats};

/// 앱 버전을 읽지 못했을 때의 기본값 (`let appVersion = "0.1.0"`, L241).
pub const DEFAULT_APP_VERSION: &str = "0.1.0";
/// 채널 밸런스 최소 (L33).
pub const BALANCE_MIN: f64 = 55.0;
/// 채널 밸런스 최대 (L34).
pub const BALANCE_MAX: f64 = 90.0;
/// 최소 창 크기를 정하는 기준 크기 (W, H, L10-L11)와 비율 (MIN_FIT, L390).
pub const STAGE_W: f64 = 951.0;
/// 기준 높이.
pub const STAGE_H: f64 = 692.0;
/// 최소 창 크기 비율.
pub const MIN_FIT: f64 = 0.75;
/// 채팅 알림 아이콘 만들기를 미루는 시간 ms (L3225).
pub const CHAT_ICON_DELAY_MS: u64 = 3000;

// ---------------------------------------------------------------------------------------------
// 한 번만 보여 주는 안내
// ---------------------------------------------------------------------------------------------

/// 한 번만 보여 주는 안내 (noticeSeen, L177). 기록은 settings.json이 아니라 webview 저장소(`cloudroom.seenNotices`)에 이름으로 남는다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Notice {
    /// 공개 구름 켜기 안내: 방장이 공개 스위치를 처음 켤 때 (L2103).
    Public,
    /// 채팅 켜기 안내: 방장이 채팅 스위치를 처음 켤 때 (L2065).
    Chat,
    /// 기본값 고정 안내: 위 두 안내 중 하나에 처음 답한 직후 한 번 (noticeAnswered, L1328).
    PinTip,
}

impl Notice {
    /// 저장소에 남는 이름.
    pub fn key(self) -> &'static str {
        match self {
            Self::Public => "public",
            Self::Chat => "chat",
            Self::PinTip => "pinTip",
        }
    }
}

/// 본 안내의 기록 (이번 실행 동안의 메모리 기록 + 저장소 기록을 합친 것).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Notices {
    seen: BTreeSet<Notice>,
}

impl Notices {
    /// 저장소에서 읽은 이름 목록으로 만든다. 모르는 이름은 버린다.
    pub fn from_keys<'a>(keys: impl IntoIterator<Item = &'a str>) -> Self {
        let seen = keys
            .into_iter()
            .filter_map(|k| [Notice::Public, Notice::Chat, Notice::PinTip].into_iter().find(|n| n.key() == k))
            .collect();
        Self { seen }
    }

    /// noticeSeen (L177).
    pub fn seen(&self, notice: Notice) -> bool {
        self.seen.contains(&notice)
    }

    /// markNoticeSeen (L181).
    pub fn mark(&mut self, notice: Notice) {
        self.seen.insert(notice);
    }

    /// noticeAnswered (L1327): 안내에 답했다고 기록하고, 기본값 고정 안내를 지금 띄워야 하면 true.
    pub fn answered(&mut self, notice: Notice) -> bool {
        self.mark(notice);
        if self.seen(Notice::PinTip) {
            return false;
        }
        self.mark(Notice::PinTip);
        true
    }
}

// ---------------------------------------------------------------------------------------------
// 설정 값
// ---------------------------------------------------------------------------------------------

fn some_true() -> Option<bool> {
    Some(true)
}

fn default_balance() -> Value {
    json!(60)
}

fn default_true() -> bool {
    true
}

/// 시작 흐름이 읽고 쓰는 settings.json 키. 키 이름은 파일과 같다. 계정 관련 키는 `account`에 평평하게 들어 있다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StartupPrefs {
    /// 계정과 이어 들어가기 키들 (serverUrl, token, nickname, resumeCode 등).
    #[serde(flatten)]
    pub account: AccountPrefs,
    /// 마지막으로 본 앱 버전. 기본 null (L123).
    pub last_seen_version: Option<String>,
    /// 사용자별 음량. 기본 {} (L123).
    #[serde(deserialize_with = "null_default")]
    pub user_volumes: Map<String, Value>,
    /// 예전 음소거 목록. 파일에 있을 때만 값이 있고, 읽으면 지운다 (L3184).
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub muted_users: Option<Value>,
    /// 예전 공개 구름 안내 기록 (L3175).
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub public_notice_seen: Option<Value>,
    /// 예전 채팅 안내 기록.
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub chat_notice_seen: Option<Value>,
    /// 예전 기본값 고정 안내 기록.
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub pin_tip_seen: Option<Value>,
    /// 채널 밸런스 비율. 기본 60. 숫자가 아닌 값도 파일에 있을 수 있어 원본 값으로 둔다 (L3203).
    #[serde(default = "default_balance")]
    pub channel_balance: Value,
    /// 채널 밸런스 사용. 기본 true.
    #[serde(deserialize_with = "null_default", default = "default_true")]
    pub channel_balance_enabled: bool,
    /// 출력 장치 id. 기본 null.
    pub speaker_device: Option<String>,
    /// 출력 장치 이름. 기본 null.
    pub speaker_device_name: Option<String>,
    /// 키보드 소리 묶음. 파일에 없으면 None (그러면 카탈로그의 기본 묶음으로 채운다, L103).
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub keyboard_sound: Option<Option<String>>,
    /// 마우스 소리 묶음. 키가 없으면 None.
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub mouse_sound: Option<Option<String>>,
    /// 타블렛 소리 묶음. 키가 없으면 None.
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub tablet_sound: Option<Option<String>>,
    /// 닫을 때 트레이로. 기본 true. 백엔드에는 값 그대로 넘긴다 (L3220).
    #[serde(default = "some_true")]
    pub minimize_to_tray: Option<bool>,
    /// 시스템 시작 시 실행. 기본 false.
    #[serde(deserialize_with = "null_default")]
    pub start_with_system: bool,
    /// 최소화 시 절전. 기본 true. `!== false`로 판정한다 (L3226).
    #[serde(default = "some_true")]
    pub sleep_on_minimize: Option<bool>,
    /// 알파벳 줄 무작위. 기본 true. `!!`로 판정한다 (L3227).
    #[serde(deserialize_with = "null_default", default = "default_true")]
    pub random_alpha_rows: bool,
    /// 채팅 트레이 알림. 기본 true. `!== false`로 판정한다 (L1150).
    #[serde(default = "some_true")]
    pub chat_tray_notify: Option<bool>,
    /// 채팅 작업표시줄 깜빡임. 기본 true. `!== false`로 판정한다.
    #[serde(default = "some_true")]
    pub chat_taskbar_flash: Option<bool>,
}

impl Default for StartupPrefs {
    fn default() -> Self {
        Self {
            account: AccountPrefs::default(),
            last_seen_version: None,
            user_volumes: Map::new(),
            muted_users: None,
            public_notice_seen: None,
            chat_notice_seen: None,
            pin_tip_seen: None,
            channel_balance: default_balance(),
            channel_balance_enabled: true,
            speaker_device: None,
            speaker_device_name: None,
            keyboard_sound: None,
            mouse_sound: None,
            tablet_sound: None,
            minimize_to_tray: Some(true),
            start_with_system: false,
            sleep_on_minimize: Some(true),
            random_alpha_rows: true,
            chat_tray_notify: Some(true),
            chat_taskbar_flash: Some(true),
        }
    }
}

/// 소리 묶음 한 종류의 카탈로그 (soundPackHasAudio / defaultSoundPack, L92-L101). 호스트가 자산 목록으로 만든다.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PackSet {
    /// 소리 파일이 하나라도 있는 묶음 id.
    pub valid: Vec<String>,
    /// 기본 묶음 id (소리가 있는 첫 묶음, 없으면 첫 묶음, 없으면 "").
    pub default: String,
}

/// 소리 카탈로그: 키보드("Key"), 마우스("Mouse"), 타블렛("Pen").
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SoundCatalog {
    /// 키보드.
    pub key: PackSet,
    /// 마우스.
    pub mouse: PackSet,
    /// 타블렛.
    pub pen: PackSet,
}

// ---------------------------------------------------------------------------------------------
// 업데이트 타입
// ---------------------------------------------------------------------------------------------

/// 서버의 업데이트 정보. 버전과 해시 외의 값(주소 등)은 그대로 보존해 `apply_update`에 돌려준다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpdateInfo {
    /// 새 버전.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub version: Value,
    /// 내려받을 파일의 해시.
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub sha256: Value,
    /// 나머지 필드.
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// 앱을 켤 때 백엔드가 시작한 자동 업데이트의 상태 (`update_state`, L2998).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UpdateStateData {
    /// 업데이트 정보. 없으면 무시한다.
    #[serde(default)]
    pub info: Option<UpdateInfo>,
    /// "downloading"이면 받는 중, 그 밖은 실패로 본다.
    #[serde(default)]
    pub status: Option<String>,
    /// 실패 사유. "update_failed"는 알리지 않는다.
    #[serde(default)]
    pub error: Option<String>,
}

/// 팝업 상태 (`updateStatus`, L239).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateStatus {
    /// 새 버전 안내.
    Idle,
    /// 받는 중.
    Downloading,
    /// 실패.
    Error,
}

/// 업데이트 팝업에 보이는 것 (updatePopupMarkup, L2924).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdatePopupView {
    /// 안내 문구.
    pub text: String,
    /// 버튼 글자. 받는 중에는 버튼이 없다.
    pub button: Option<&'static str>,
}

/// 앱 빌드 정보 (`app_build`). 개발 빌드에서만 해시가 있다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildInfo {
    /// 빌드 해시.
    #[serde(default)]
    pub hash: Option<String>,
}

/// 출력 장치 한 개 (`list_output_devices`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputDevice {
    /// 장치 id.
    pub id: String,
    /// 표시 이름.
    pub name: String,
}

// ---------------------------------------------------------------------------------------------
// 입력과 효과
// ---------------------------------------------------------------------------------------------

/// 시작 흐름에 들어가는 입력.
#[derive(Debug, Clone, PartialEq)]
pub enum Input {
    /// `initialize()` 시작.
    Begin,
    /// 값 없이 끝나는 호출(리스너 등록, 저장, 장치/트레이 설정 등)이 끝남.
    Done { request: u64, result: Result<(), String> },
    /// `get_diagnostic_log_path` 결과.
    LogPath { request: u64, result: Result<String, String> },
    /// `app_version` 결과.
    VersionKnown { request: u64, result: Result<String, String> },
    /// `app_build` 결과.
    BuildKnown { request: u64, result: Result<Option<BuildInfo>, String> },
    /// `load_settings` 결과. 파일의 JSON 그대로.
    SettingsLoaded { request: u64, result: Result<Value, String> },
    /// `list_output_devices` 결과.
    DevicesListed { request: u64, result: Result<Vec<OutputDevice>, String> },
    /// `resumeSession` 결과.
    Resumed { request: u64, joined: bool },
    /// `ping_server` 결과 (오류는 false로 접어서 넣는다, L3243).
    PingFinished { request: u64, reachable: bool },
    /// `api_request` 결과 (api/me).
    ApiFinished { request: u64, result: Result<Value, ApiError> },
    /// `check_update` 결과. 새 버전이 없으면 `Ok(None)`.
    UpdateChecked { request: u64, result: Result<Option<UpdateInfo>, String> },
    /// `update_state` 결과.
    UpdateStateFetched { request: u64, result: Result<Option<UpdateStateData>, String> },
    /// `apply_update` 결과.
    UpdateApplied { request: u64, result: Result<(), String> },
    /// 백엔드가 1시간마다 알리는 `update-info` 이벤트 (L2659).
    UpdateInfo(Option<UpdateInfo>),
    /// 백엔드의 `update-state` 이벤트 (L2660).
    UpdateState(Option<UpdateStateData>),
    /// `update-progress` 이벤트 (L3166).
    UpdateProgress { received: f64, total: f64 },
    /// 업데이트 버튼. 구름 안이면 그 구름 코드를 함께 준다 (`sessionJoined && roomCode`).
    StartUpdate { room_code: Option<String> },
    /// 연결 끊김 재시도에서 서버에 닿았을 때 `startFlow`를 다시 한다 (L3288).
    StartFlow,
    /// 타이머가 울림.
    Timer(TimerId),
    /// 호스트가 연결 끊김 팝업 상태를 알림.
    OfflineChanged(bool),
}

/// 호스트가 실행할 효과.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// invoke `get_diagnostic_log_path` (L3160).
    GetDiagnosticLogPath { request: u64 },
    /// `installGlobalInputListener` (L2635): global-input 등 9개 이벤트 리스너 등록 (이름은 모듈 문서 참고).
    InstallEventListeners { request: u64 },
    /// invoke `app_version` (L3164).
    AppVersion { request: u64 },
    /// invoke `app_build` (L3165).
    AppBuild { request: u64 },
    /// 개발 빌드 표시를 단다 (mountDevBadge, L1561).
    MountDevBadge { hash: String },
    /// listen `update-progress` (L3167).
    ListenUpdateProgress { request: u64 },
    /// invoke `load_settings` (L3173).
    LoadSettings { request: u64 },
    /// 안내 기록 저장소에 이름을 남긴다 (markNoticeSeen, L3180).
    MarkNoticeSeen(Notice),
    /// 설정 저장 (invoke `save_settings` + syncSplitClicks + syncSoundState, L3045). `request`가 있으면 끝난 뒤 `Done`.
    Persist { request: Option<u64> },
    /// 예전 채팅 기록을 localStorage에서 `import_chat_cache`로 옮긴다 (L1213).
    MigrateLegacyChatCache,
    /// invoke `set_min_window_size` (applyMinWindowSize, L391). 기다리지 않는다.
    SetMinWindowSize { width: u32, height: u32 },
    /// 테마를 칠한다 (applyTheme, L329).
    ApplyTheme,
    /// 시스템 라이트/다크 변경을 듣는다 (`systemTheme`일 때만 반응, L3207).
    ListenSystemTheme,
    /// invoke `set_sound_catalog` 뒤 소리 상태를 보낸다 (L3209). 기다리지 않는다.
    SendSoundCatalog,
    /// 첫 pointerdown에서 `listenSelf`면 오디오를 깨운다 (L3210).
    ArmAudioUnlock,
    /// invoke `list_output_devices` (loadAudioDevices, L3087).
    ListOutputDevices { request: u64 },
    /// 설정 창의 출력 장치 목록 (저장된 장치가 목록에 없으면 맨 앞에 끼워 넣은 것).
    SetAudioDevices(Vec<OutputDevice>),
    /// invoke `set_output_device` (applyAudioOutput, L3123).
    SetOutputDevice { request: u64, name: Option<String> },
    /// invoke `set_minimize_to_tray` (L3220).
    SetMinimizeToTray { request: u64, enabled: Option<bool> },
    /// invoke `set_start_with_system` (L3222). 기다리지 않는다.
    SetStartWithSystem { enabled: bool },
    /// invoke `set_chat_alerts` (syncChatAlerts, L1149). 기다리지 않는다.
    SetChatAlerts { tray: bool, flash: bool },
    /// 지연 뒤 채팅 알림 아이콘을 만든다 (ensureChatIcons, L1154).
    EnsureChatIcons { delay_ms: u64 },
    /// invoke `set_sleep_on_minimize` (L3226).
    SetSleepOnMinimize { request: u64, enabled: bool },
    /// invoke `set_random_alpha_rows` (L3227).
    SetRandomAlphaRows { request: u64, enabled: bool },
    /// invoke `set_split_clicks` 계산과 전송 (syncSplitClicks, L3036). 기다리지 않는다.
    SyncSplitClicks,
    /// 업데이트 후 첫 실행의 패치노트 팝업을 `index`번 항목부터 연다 (L3233).
    OpenChangelog { index: usize },
    /// 구름에 다시 들어가기 (resumeSession, L2363).
    ResumeSession { request: u64 },
    /// invoke `ping_server` (serverReachable, L3243).
    PingServer { request: u64, server_url: String },
    /// invoke `check_update` (L3010, L2979).
    CheckUpdate { request: u64, server_url: String },
    /// invoke `update_state` (L3297).
    UpdateState { request: u64 },
    /// invoke `apply_update` (L2967).
    ApplyUpdate { request: u64, info: UpdateInfo },
    /// invoke `api_request` (callApi, L633).
    Api { request: u64, server_url: String, method: Method, path: String, token: Option<String>, body: Option<Value> },
    /// 홈으로 들어간다 (enterHome → 계정 쪽 `Input::EnterHome`).
    EnterHome,
    /// 입력 단계를 연다 (showPrompt → 계정 쪽 `Input::Show`, 값은 "").
    ShowPrompt { step: PromptStep, error: String },
    /// 연결 끊김 팝업 (showOffline, L3259).
    ShowOffline,
    /// 업데이트 팝업을 다시 그린다 (`update_popup()`을 읽는다).
    RefreshUpdatePopup,
    /// 토스트.
    Toast(String),
    /// 타이머 시작.
    StartTimer { id: TimerId, interval_ms: u64, repeat: bool },
    /// 진단 로그 한 줄 (`logEnabled`일 때만 나온다, L253).
    Log(String),
    /// 콘솔 경고/오류.
    Console(String),
}

/// 시작 직후 처음 보이는 화면.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FirstView {
    /// 입력 단계 (오류 문구 포함).
    Prompt(PromptStep, String),
    /// 홈 (enterHome).
    Home,
    /// 구름 안 (다시 들어가기 성공).
    Session,
    /// 서버에 닿지 않아 홈 위에 연결 끊김 팝업.
    Offline,
}

// ---------------------------------------------------------------------------------------------
// 상태 기계
// ---------------------------------------------------------------------------------------------

/// 응답을 기다리는 위치.
#[derive(Debug, Clone, Copy)]
enum Step {
    LogPath,
    Listeners,
    Version,
    Build,
    ProgressListener,
    Settings,
    MigratePersist,
    HexPersist,
    Devices,
    AudioOutput,
    SoundPersist,
    Tray,
    Sleep,
    Alpha,
    SeenPersist,
    Resume,
    Ping,
    ApiMe,
    MePersist { home: bool },
    ExpiredPersist,
    StartupUpdateCheck,
    StartupUpdateState,
    UpdatePersist,
    UpdateLatest { attempt: u8 },
    UpdateApply { attempt: u8 },
}

/// 시작 흐름과 업데이트 팝업의 상태 기계.
#[derive(Debug, Clone)]
pub struct Startup {
    changelog: Vec<ChangelogEntry>,
    sounds: SoundCatalog,
    app_version: String,
    build_hash: String,
    next_request: u64,
    pending: BTreeMap<u64, Step>,
    offline: bool,
    info: Option<UpdateInfo>,
    status: UpdateStatus,
    progress: u32,
    changelog_index: Option<usize>,
    first_view: Option<FirstView>,
}

impl Startup {
    /// `changelog`는 `load_changelog`로 읽은 패치노트, `sounds`는 소리 카탈로그.
    pub fn new(changelog: Vec<ChangelogEntry>, sounds: SoundCatalog) -> Self {
        Self {
            changelog,
            sounds,
            app_version: DEFAULT_APP_VERSION.to_string(),
            build_hash: String::new(),
            next_request: 1,
            pending: BTreeMap::new(),
            offline: false,
            info: None,
            status: UpdateStatus::Idle,
            progress: 0,
            changelog_index: None,
            first_view: None,
        }
    }

    /// 요청 번호 시작값을 정한다. 계정 쪽과 겹치지 않게 호스트가 쓴다.
    pub fn with_first_request(mut self, first: u64) -> Self {
        self.next_request = first;
        self
    }

    /// 읽은 앱 버전.
    pub fn app_version(&self) -> &str {
        &self.app_version
    }

    /// 개발 빌드 해시. 정식 빌드는 "".
    pub fn build_hash(&self) -> &str {
        &self.build_hash
    }

    /// 열린 패치노트의 시작 위치.
    pub fn changelog_index(&self) -> Option<usize> {
        self.changelog_index
    }

    /// 시작 직후 처음 보인 화면. 아직 정해지지 않았으면 None.
    pub fn first_view(&self) -> Option<&FirstView> {
        self.first_view.as_ref()
    }

    /// 업데이트 팝업 상태.
    pub fn update_status(&self) -> UpdateStatus {
        self.status
    }

    /// 받기 진행률 (0-100).
    pub fn update_progress(&self) -> u32 {
        self.progress
    }

    /// 새 업데이트 정보.
    pub fn update_info(&self) -> Option<&UpdateInfo> {
        self.info.as_ref()
    }

    /// 업데이트 팝업 (updatePopupMarkup, L2924). 정보가 없으면 팝업이 없다.
    pub fn update_popup(&self) -> Option<UpdatePopupView> {
        self.info.as_ref()?;
        let busy = self.status == UpdateStatus::Downloading;
        let text = if busy {
            if self.progress >= 100 { "설치하고 다시 시작하는 중...".to_string() } else { format!("업데이트 받는 중... {}%", self.progress) }
        } else if self.status == UpdateStatus::Error {
            "업데이트에 실패했어요.".to_string()
        } else {
            "새로운 버전을 사용할 수 있어요.".to_string()
        };
        let button = if busy { None } else if self.status == UpdateStatus::Error { Some("다시 시도") } else { Some("업데이트") };
        Some(UpdatePopupView { text, button })
    }

    fn alloc(&mut self, step: Step) -> u64 {
        let id = self.next_request;
        self.next_request += 1;
        self.pending.insert(id, step);
        id
    }

    fn persist(&mut self, step: Step) -> Effect {
        let request = self.alloc(step);
        Effect::Persist { request: Some(request) }
    }

    /// 입력 하나를 처리하고 호스트가 실행할 효과를 돌려준다.
    pub fn handle(&mut self, now_ms: i64, prefs: &mut StartupPrefs, input: Input) -> Vec<Effect> {
        match input {
            Input::Begin => {
                // L3160: 진단 로그 위치부터 확인한다.
                let request = self.alloc(Step::LogPath);
                vec![Effect::GetDiagnosticLogPath { request }]
            }
            Input::LogPath { request, result } => {
                if !self.take(request, |s| matches!(s, Step::LogPath)) {
                    return Vec::new();
                }
                let mut fx = Vec::new();
                match result {
                    // 설정을 읽기 전이라 logEnabled는 항상 false다 (JS 그대로).
                    Ok(path) if prefs.account.log_enabled => fx.push(Effect::Log(format!("diagnostic logging active; file={path}"))),
                    Ok(_) => {}
                    Err(e) => fx.push(Effect::Console(format!("진단 로그 위치를 확인하지 못했습니다. {e}"))),
                }
                let request = self.alloc(Step::Listeners);
                fx.push(Effect::InstallEventListeners { request });
                fx
            }
            Input::Done { request, result } => self.done(now_ms, prefs, request, result),
            Input::VersionKnown { request, result } => {
                if !self.take(request, |s| matches!(s, Step::Version)) {
                    return Vec::new();
                }
                let mut fx = Vec::new();
                match result {
                    Ok(v) => self.app_version = v,
                    Err(e) => fx.push(Effect::Console(e)),
                }
                let request = self.alloc(Step::Build);
                fx.push(Effect::AppBuild { request });
                fx
            }
            Input::BuildKnown { request, result } => {
                if !self.take(request, |s| matches!(s, Step::Build)) {
                    return Vec::new();
                }
                let mut fx = Vec::new();
                match result {
                    Ok(info) => self.build_hash = info.and_then(|i| i.hash).unwrap_or_default(),
                    Err(e) => fx.push(Effect::Console(e)),
                }
                if !self.build_hash.is_empty() {
                    fx.push(Effect::MountDevBadge { hash: self.build_hash.clone() });
                }
                let request = self.alloc(Step::ProgressListener);
                fx.push(Effect::ListenUpdateProgress { request });
                fx
            }
            Input::SettingsLoaded { request, result } => {
                if !self.take(request, |s| matches!(s, Step::Settings)) {
                    return Vec::new();
                }
                self.settings_loaded(now_ms, prefs, result)
            }
            Input::DevicesListed { request, result } => {
                if !self.take(request, |s| matches!(s, Step::Devices)) {
                    return Vec::new();
                }
                let mut fx = Vec::new();
                match result {
                    Ok(mut list) => {
                        // L3090: 저장된 장치가 목록에 없으면 맨 앞에 끼워 넣는다.
                        if let Some(id) = prefs.speaker_device.as_deref().filter(|s| !s.is_empty())
                            && !list.iter().any(|d| d.id == id)
                        {
                            let name = prefs.speaker_device_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| "현재 선택된 출력 장치".to_string());
                            list.insert(0, OutputDevice { id: id.to_string(), name });
                        }
                        fx.push(Effect::SetAudioDevices(list));
                    }
                    Err(e) => fx.push(Effect::Console(format!("오디오 출력 장치 목록을 읽지 못했습니다. {e}"))),
                }
                let name = prefs.speaker_device.clone().filter(|s| !s.is_empty());
                let request = self.alloc(Step::AudioOutput);
                fx.push(Effect::SetOutputDevice { request, name });
                fx
            }
            Input::Resumed { request, joined } => {
                if !self.take(request, |s| matches!(s, Step::Resume)) {
                    return Vec::new();
                }
                if joined {
                    // L3236: 성공하면 startFlow를 건너뛴다.
                    self.first_view = Some(FirstView::Session);
                    return Vec::new();
                }
                self.start_flow(prefs)
            }
            Input::PingFinished { request, reachable } => {
                if !self.take(request, |s| matches!(s, Step::Ping)) {
                    return Vec::new();
                }
                self.after_ping(prefs, reachable)
            }
            Input::ApiFinished { request, result } => {
                if !self.take(request, |s| matches!(s, Step::ApiMe)) {
                    return Vec::new();
                }
                self.after_me(prefs, result)
            }
            Input::UpdateChecked { request, result } => self.update_checked(prefs, request, result),
            Input::UpdateStateFetched { request, result } => {
                if !self.take(request, |s| matches!(s, Step::StartupUpdateState)) {
                    return Vec::new();
                }
                // L3298: 오류는 삼킨다.
                match result {
                    Ok(state) => self.apply_update_state(state),
                    Err(_) => Vec::new(),
                }
            }
            Input::UpdateApplied { request, result } => self.update_applied(prefs, request, result),
            Input::UpdateInfo(info) => self.apply_update_info(info),
            Input::UpdateState(state) => self.apply_update_state(state),
            Input::UpdateProgress { received, total } => {
                // L3168-L3170: 진행률은 항상 갱신하고, 문구는 받는 중일 때만 바꾼다.
                self.progress = if total > 0.0 { (received * 100.0 / total).floor().clamp(0.0, 100.0) as u32 } else { 0 };
                if self.status == UpdateStatus::Downloading { vec![Effect::RefreshUpdatePopup] } else { Vec::new() }
            }
            Input::StartUpdate { room_code } => self.start_update(now_ms, prefs, room_code),
            Input::StartFlow => self.start_flow(prefs),
            Input::Timer(TimerId::OfflineCheck) => {
                if !self.offline {
                    self.offline = true;
                    return vec![Effect::ShowOffline];
                }
                Vec::new()
            }
            Input::Timer(TimerId::Lock) => Vec::new(),
            Input::OfflineChanged(offline) => {
                self.offline = offline;
                Vec::new()
            }
        }
    }

    /// 요청 번호가 기대한 위치의 것이면 꺼내고 true.
    fn take(&mut self, request: u64, expect: impl Fn(&Step) -> bool) -> bool {
        if self.pending.get(&request).is_some_and(&expect) {
            self.pending.remove(&request);
            true
        } else {
            false
        }
    }

    // ----- initialize 단계 -----

    /// 값 없이 끝나는 호출들의 완료 처리.
    fn done(&mut self, now_ms: i64, prefs: &mut StartupPrefs, request: u64, result: Result<(), String>) -> Vec<Effect> {
        let Some(step) = self.pending.remove(&request) else { return Vec::new() };
        let mut fx = Vec::new();
        match step {
            Step::Listeners => {
                // L2670: 실패는 콘솔에만 남기고 계속한다.
                if let Err(e) = result {
                    fx.push(Effect::Console(format!("전역 입력 감지 연결 실패 {e}")));
                }
                let request = self.alloc(Step::Version);
                fx.push(Effect::AppVersion { request });
            }
            Step::ProgressListener => {
                if let Err(e) = result {
                    fx.push(Effect::Console(e));
                }
                let request = self.alloc(Step::Settings);
                fx.push(Effect::LoadSettings { request });
            }
            Step::MigratePersist => fx.extend(self.after_migration(now_ms, prefs)),
            Step::HexPersist => fx.extend(self.load_devices()),
            Step::AudioOutput => fx.extend(self.after_audio(now_ms, prefs)),
            Step::SoundPersist => fx.extend(self.minimize_to_tray(prefs)),
            Step::Tray => {
                if let Err(e) = result {
                    fx.push(Effect::Console(e));
                }
                fx.extend(self.after_tray(prefs));
            }
            Step::Sleep => {
                if let Err(e) = result {
                    fx.push(Effect::Console(e));
                }
                let request = self.alloc(Step::Alpha);
                fx.push(Effect::SetRandomAlphaRows { request, enabled: prefs.random_alpha_rows });
            }
            Step::Alpha => {
                if let Err(e) = result {
                    fx.push(Effect::Console(e));
                }
                fx.extend(self.after_alpha(now_ms, prefs));
            }
            Step::SeenPersist => fx.extend(self.after_seen(now_ms, prefs)),
            Step::UpdatePersist => fx.extend(self.begin_download(prefs)),
            Step::MePersist { home } => {
                if home {
                    self.first_view = Some(FirstView::Home);
                    fx.push(Effect::EnterHome);
                } else {
                    self.first_view = Some(FirstView::Prompt(PromptStep::Nickname, String::new()));
                    fx.push(Effect::ShowPrompt { step: PromptStep::Nickname, error: String::new() });
                }
            }
            Step::ExpiredPersist => {
                self.first_view = Some(FirstView::Prompt(PromptStep::Username, SESSION_EXPIRED.to_string()));
                fx.push(Effect::ShowPrompt { step: PromptStep::Username, error: SESSION_EXPIRED.to_string() });
            }
            _ => {}
        }
        fx
    }

    /// 설정 읽기 직후 (L3173-L3190).
    fn settings_loaded(&mut self, now_ms: i64, prefs: &mut StartupPrefs, result: Result<Value, String>) -> Vec<Effect> {
        let mut fx = Vec::new();
        // 읽기에 실패하면 기본 설정으로 계속한다 (L3173).
        *prefs = StartupPrefs::default();
        match result {
            Ok(Value::Null) => {}
            Ok(v) => match serde_json::from_value::<StartupPrefs>(v) {
                Ok(loaded) => *prefs = loaded,
                Err(e) => fx.push(Effect::Console(format!("settings.json을 해석하지 못했습니다. {e}"))),
            },
            Err(e) => fx.push(Effect::Console(e)),
        }
        // 예전 버전의 안내 기록과 음소거 목록을 옮긴다 (L3174-L3190).
        let mut migrated = false;
        for (legacy, notice) in [
            (prefs.public_notice_seen.take(), Notice::Public),
            (prefs.chat_notice_seen.take(), Notice::Chat),
            (prefs.pin_tip_seen.take(), Notice::PinTip),
        ] {
            let Some(value) = legacy else { continue };
            if truthy(&value) {
                fx.push(Effect::MarkNoticeSeen(notice));
            }
            migrated = true;
        }
        if let Some(Value::Array(muted)) = prefs.muted_users.take()
            && !muted.is_empty()
        {
            for uid in muted {
                let key = match uid {
                    Value::String(s) => s,
                    other => other.to_string(),
                };
                prefs.user_volumes.insert(key, json!(0));
            }
            migrated = true;
        }
        prefs.muted_users = None;
        if migrated {
            fx.push(self.persist(Step::MigratePersist));
        } else {
            fx.extend(self.after_migration(now_ms, prefs));
        }
        fx
    }

    /// 자리 기록 정리부터 장치 확인 직전까지 (L3191-L3216).
    fn after_migration(&mut self, now_ms: i64, prefs: &mut StartupPrefs) -> Vec<Effect> {
        let mut fx = Vec::new();
        // returnSeats(settings): 만료된 자리를 지운다. 예전 클라이언트의 돌아갈 키를 자리 기록으로 옮긴다.
        with_seats(&mut prefs.account, |s| {
            return_seats(s, now_ms);
        });
        if let (Some(left_at), Some(code), Some(key)) = (prefs.account.left_at.filter(|&t| t != 0), prefs.account.resume_code.clone(), prefs.account.resume_key.clone())
            && !code.is_empty()
            && !key.is_empty()
        {
            let found = with_seats(&mut prefs.account, |s| find_return_seat(s, Some(&code), now_ms).is_some());
            // 유예 시간을 늘리지 않고 옮긴다 (L3194).
            if !found && now_ms - left_at < LEFT_GRACE_MS {
                with_seats(&mut prefs.account, |s| remember_seat(s, &code, &key, false, true, left_at));
            }
        }
        fx.push(Effect::MigrateLegacyChatCache);
        let width = (STAGE_W * MIN_FIT).ceil().max(517.0) as u32;
        let height = (STAGE_H * MIN_FIT).ceil().max(450.0) as u32;
        fx.push(Effect::SetMinWindowSize { width, height });
        // L3199-L3200: 채널 밸런스 보정.
        if prefs.channel_balance.as_f64() == Some(50.0) && !prefs.channel_balance_enabled {
            prefs.channel_balance = json!(60);
        }
        let n = js_number(&prefs.channel_balance);
        let n = if n.is_nan() || n == 0.0 { 60.0 } else { n };
        prefs.channel_balance = number_value(n.clamp(BALANCE_MIN, BALANCE_MAX));
        fx.push(Effect::ApplyTheme);
        fx.push(Effect::ListenSystemTheme);
        fx.push(Effect::SendSoundCatalog);
        fx.push(Effect::ArmAudioUnlock);
        // L3211: 예전 형식(해시)의 출력 장치 id는 버린다.
        let speaker = prefs.speaker_device.as_deref().unwrap_or("");
        if speaker.len() >= 32 && speaker.bytes().all(|b| b.is_ascii_hexdigit()) {
            prefs.speaker_device = None;
            prefs.speaker_device_name = None;
            fx.push(self.persist(Step::HexPersist));
            return fx;
        }
        fx.extend(self.load_devices());
        fx
    }

    fn load_devices(&mut self) -> Vec<Effect> {
        let request = self.alloc(Step::Devices);
        vec![Effect::ListOutputDevices { request }]
    }

    /// 출력 장치 적용 뒤 (L3214-L3219).
    fn after_audio(&mut self, _now_ms: i64, prefs: &mut StartupPrefs) -> Vec<Effect> {
        let mut fx = Vec::new();
        if prefs.account.server_url.is_empty() {
            prefs.account.server_url = crate::account::DEFAULT_SERVER_URL.to_string();
        }
        let mut corrected = false;
        for (slot, set) in [
            (&mut prefs.keyboard_sound, &self.sounds.key),
            (&mut prefs.mouse_sound, &self.sounds.mouse),
            (&mut prefs.tablet_sound, &self.sounds.pen),
        ] {
            // 키가 없으면 기본 묶음이 먼저 들어간다 (initialSettings).
            let current = slot.take().unwrap_or_else(|| Some(set.default.clone()));
            if current.as_deref().is_some_and(|id| set.valid.iter().any(|v| v == id)) {
                *slot = Some(current);
            } else {
                *slot = Some(Some(set.default.clone()));
                corrected = true;
            }
        }
        if corrected {
            fx.push(self.persist(Step::SoundPersist));
        } else {
            fx.extend(self.minimize_to_tray(prefs));
        }
        fx
    }

    fn minimize_to_tray(&mut self, prefs: &StartupPrefs) -> Vec<Effect> {
        let request = self.alloc(Step::Tray);
        vec![Effect::SetMinimizeToTray { request, enabled: prefs.minimize_to_tray }]
    }

    /// 트레이 설정 뒤 (L3221-L3226).
    fn after_tray(&mut self, prefs: &StartupPrefs) -> Vec<Effect> {
        let mut fx = Vec::new();
        // 앱 경로가 바뀌었을 수 있어(업데이트) 켜져 있으면 등록을 다시 맞춘다.
        if prefs.start_with_system {
            fx.push(Effect::SetStartWithSystem { enabled: true });
        }
        fx.push(Effect::SetChatAlerts { tray: prefs.chat_tray_notify != Some(false), flash: prefs.chat_taskbar_flash != Some(false) });
        fx.push(Effect::EnsureChatIcons { delay_ms: CHAT_ICON_DELAY_MS });
        let request = self.alloc(Step::Sleep);
        fx.push(Effect::SetSleepOnMinimize { request, enabled: prefs.sleep_on_minimize != Some(false) });
        fx
    }

    /// 버전 판정과 패치노트 (L3228-L3234).
    fn after_alpha(&mut self, now_ms: i64, prefs: &mut StartupPrefs) -> Vec<Effect> {
        let mut fx = vec![Effect::SyncSplitClicks];
        let has_account = !js_trim(&prefs.account.nickname).is_empty() || has_text(&prefs.account.token);
        let plan = plan_launch(&self.changelog, &self.app_version, prefs.last_seen_version.as_deref(), has_account);
        self.changelog_index = plan.dialog_index;
        if plan.save_seen_version {
            prefs.last_seen_version = Some(self.app_version.clone());
            fx.push(self.persist(Step::SeenPersist));
            return fx;
        }
        fx.extend(self.after_seen(now_ms, prefs));
        fx
    }

    fn after_seen(&mut self, now_ms: i64, prefs: &mut StartupPrefs) -> Vec<Effect> {
        let mut fx = Vec::new();
        if let Some(index) = self.changelog_index {
            fx.push(Effect::OpenChangelog { index });
        }
        // L3235: 이어 들어갈 구름이 있으면 먼저 다시 들어가 본다.
        if has_text(&prefs.account.resume_code) && has_text(&prefs.account.resume_key) {
            let mut inner = Vec::new();
            let valid = left_seat_valid(now_ms, &mut prefs.account, &mut inner);
            if !inner.is_empty() {
                fx.push(Effect::Persist { request: None });
            }
            if valid {
                let request = self.alloc(Step::Resume);
                fx.push(Effect::ResumeSession { request });
                return fx;
            }
        }
        fx.extend(self.start_flow(prefs));
        fx
    }

    // ----- startFlow -----

    fn start_flow(&mut self, prefs: &StartupPrefs) -> Vec<Effect> {
        let request = self.alloc(Step::Ping);
        vec![Effect::PingServer { request, server_url: prefs.account.server_url.clone() }]
    }

    fn after_ping(&mut self, prefs: &mut StartupPrefs, reachable: bool) -> Vec<Effect> {
        let mut fx = Vec::new();
        if !reachable {
            self.offline = true;
            self.first_view = Some(FirstView::Offline);
            fx.push(Effect::ShowOffline);
            return fx;
        }
        // L3296-L3297: 업데이트 확인은 기다리지 않는다.
        fx.extend(self.check_for_update(prefs));
        let request = self.alloc(Step::StartupUpdateState);
        fx.push(Effect::UpdateState { request });
        let account = &prefs.account;
        if account.is_guest && !account.nickname.is_empty() {
            self.first_view = Some(FirstView::Home);
            fx.push(Effect::EnterHome);
        } else if has_text(&account.token) {
            let (server_url, token) = (account.server_url.clone(), account.token.clone());
            let request = self.alloc(Step::ApiMe);
            fx.push(Effect::Api { request, server_url, method: Method::Get, path: "api/me".to_string(), token, body: None });
        } else {
            self.first_view = Some(FirstView::Prompt(PromptStep::Username, String::new()));
            fx.push(Effect::ShowPrompt { step: PromptStep::Username, error: String::new() });
        }
        fx
    }

    /// `/api/me` 응답 (L3302-L3316).
    fn after_me(&mut self, prefs: &mut StartupPrefs, result: Result<Value, ApiError>) -> Vec<Effect> {
        let mut fx = Vec::new();
        let account = &mut prefs.account;
        let failure = match result {
            Ok(me) => match (read(&me, "username"), read(&me, "nickname"), read(&me, "handle")) {
                (Ok(u), Ok(n), Ok(h)) => {
                    if let Some(name) = truthy_string(u) {
                        account.username = Some(name);
                    }
                    account.nickname = truthy_string(n).unwrap_or_default();
                    account.handle = truthy_string(h);
                    let home = !account.nickname.is_empty() || has_text(&account.handle);
                    fx.push(self.persist(Step::MePersist { home }));
                    return fx;
                }
                (Err(m), _, _) | (_, Err(m), _) | (_, _, Err(m)) => m,
            },
            Err(e) => {
                if e.is_network() {
                    if account.log_enabled {
                        fx.push(Effect::Log(format!("api: network error on GET api/me: {}", e.raw())));
                    }
                    if !self.offline {
                        fx.push(Effect::StartTimer { id: TimerId::OfflineCheck, interval_ms: OFFLINE_CHECK_MS, repeat: false });
                    }
                }
                e.raw().to_string()
            }
        };
        if failure.contains("unauthorized") || failure.contains("http_401") {
            // L3311-L3313: 로그인 만료. 자격 증명을 지우고 ID 단계로.
            if account.clear_credentials() {
                fx.push(Effect::Persist { request: None });
            }
            fx.push(self.persist(Step::ExpiredPersist));
        } else {
            self.offline = true;
            self.first_view = Some(FirstView::Offline);
            fx.push(Effect::ShowOffline);
        }
        fx
    }

    // ----- 업데이트 -----

    /// checkForUpdate (L3007): 개발 빌드이거나 받는 중이면 하지 않는다. 기다리지 않는다.
    fn check_for_update(&mut self, prefs: &StartupPrefs) -> Vec<Effect> {
        if !self.build_hash.is_empty() || self.status == UpdateStatus::Downloading {
            return Vec::new();
        }
        let request = self.alloc(Step::StartupUpdateCheck);
        vec![Effect::CheckUpdate { request, server_url: prefs.account.server_url.clone() }]
    }

    fn update_checked(&mut self, prefs: &StartupPrefs, request: u64, result: Result<Option<UpdateInfo>, String>) -> Vec<Effect> {
        let Some(step) = self.pending.get(&request).copied() else { return Vec::new() };
        match step {
            Step::StartupUpdateCheck => {
                self.pending.remove(&request);
                match result {
                    Ok(info) => self.apply_update_info(info),
                    Err(e) if prefs.account.log_enabled => vec![Effect::Log(format!("update check failed: {e}"))],
                    Err(_) => Vec::new(),
                }
            }
            Step::UpdateLatest { attempt } => {
                self.pending.remove(&request);
                self.after_latest(prefs, attempt, result)
            }
            _ => Vec::new(),
        }
    }

    /// applyUpdateInfo (L2990): 받는 중에는 바꾸지 않고, 새 버전이나 새 해시일 때만 팝업을 바꾼다.
    fn apply_update_info(&mut self, info: Option<UpdateInfo>) -> Vec<Effect> {
        if self.status == UpdateStatus::Downloading {
            return Vec::new();
        }
        let Some(info) = info else { return Vec::new() };
        let changed = self.info.as_ref().is_none_or(|cur| cur.version != info.version || cur.sha256 != info.sha256);
        if !changed {
            return Vec::new();
        }
        self.info = Some(info);
        self.status = UpdateStatus::Idle;
        vec![Effect::RefreshUpdatePopup]
    }

    /// applyUpdateState (L2998): 정보가 있으면 받는 중 또는 실패 팝업으로 바꾼다.
    fn apply_update_state(&mut self, state: Option<UpdateStateData>) -> Vec<Effect> {
        let Some(state) = state else { return Vec::new() };
        let Some(info) = state.info else { return Vec::new() };
        self.info = Some(info);
        self.status = if state.status.as_deref() == Some("downloading") { UpdateStatus::Downloading } else { UpdateStatus::Error };
        self.progress = 0;
        let mut fx = vec![Effect::RefreshUpdatePopup];
        if self.status == UpdateStatus::Error
            && let Some(error) = state.error.filter(|e| !e.is_empty() && e != "update_failed")
        {
            fx.push(Effect::Toast(format!("업데이트에 실패했습니다. ({error})")));
        }
        fx
    }

    /// startUpdate (L2941).
    fn start_update(&mut self, now_ms: i64, prefs: &mut StartupPrefs, room_code: Option<String>) -> Vec<Effect> {
        if self.info.is_none() || self.status == UpdateStatus::Downloading {
            return Vec::new();
        }
        // L2945-L2949: 구름 안이면 업데이트 뒤 같은 구름으로 돌아오도록 기록한다.
        if let Some(code) = room_code.filter(|c| !c.is_empty()) {
            prefs.account.resume_code = Some(code);
            prefs.account.left_at = Some(now_ms);
            return vec![self.persist(Step::UpdatePersist)];
        }
        self.begin_download(prefs)
    }

    fn begin_download(&mut self, prefs: &StartupPrefs) -> Vec<Effect> {
        self.status = UpdateStatus::Downloading;
        self.progress = 0;
        let mut fx = vec![Effect::RefreshUpdatePopup];
        fx.extend(self.fetch_latest(prefs, 0));
        fx
    }

    /// fetchUpdateInfo (L2979): 받기 전에 서버의 최신 정보를 다시 읽는다.
    fn fetch_latest(&mut self, prefs: &StartupPrefs, attempt: u8) -> Vec<Effect> {
        let request = self.alloc(Step::UpdateLatest { attempt });
        vec![Effect::CheckUpdate { request, server_url: prefs.account.server_url.clone() }]
    }

    fn after_latest(&mut self, prefs: &StartupPrefs, attempt: u8, result: Result<Option<UpdateInfo>, String>) -> Vec<Effect> {
        let mut fx = Vec::new();
        let latest = match result {
            Ok(Some(info)) => Some(info),
            // 새 버전이 없으면(false) 이미 최신이다.
            Ok(None) => {
                self.info = None;
                self.status = UpdateStatus::Idle;
                fx.push(Effect::RefreshUpdatePopup);
                fx.push(Effect::Toast("이미 최신 버전이에요.".to_string()));
                return fx;
            }
            // 확인하지 못했으면(null) 가진 정보로 계속한다.
            Err(e) => {
                if prefs.account.log_enabled {
                    fx.push(Effect::Log(format!("update check failed: {e}")));
                }
                None
            }
        };
        if let Some(info) = latest {
            self.info = Some(info);
        }
        if let Some(info) = self.info.clone() {
            let request = self.alloc(Step::UpdateApply { attempt });
            fx.push(Effect::ApplyUpdate { request, info });
        }
        fx
    }

    fn update_applied(&mut self, prefs: &StartupPrefs, request: u64, result: Result<(), String>) -> Vec<Effect> {
        let Some(Step::UpdateApply { attempt }) = self.pending.get(&request).copied() else { return Vec::new() };
        self.pending.remove(&request);
        // 성공하면 앱이 다시 시작되므로 팝업은 그대로 둔다 (L2967-L2968).
        let Err(e) = result else { return Vec::new() };
        let mut fx = Vec::new();
        if prefs.account.log_enabled {
            fx.push(Effect::Log(format!("update failed (attempt {}): {e}", attempt + 1)));
        }
        // sha256이 맞지 않으면 한 번 더 최신 정보로 다시 시도한다.
        if e.contains("sha256_mismatch") && attempt == 0 {
            fx.extend(self.fetch_latest(prefs, 1));
            return fx;
        }
        self.status = UpdateStatus::Error;
        fx.push(Effect::RefreshUpdatePopup);
        fx.push(Effect::Toast(format!("업데이트에 실패했습니다. ({e})")));
        fx
    }
}

/// 계정 설정의 자리 기록만 `seat_returns` 모듈에 빌려주고, 결과를 다시 받아 적는다.
fn with_seats<R>(account: &mut AccountPrefs, f: impl FnOnce(&mut SeatSettings) -> R) -> R {
    let mut seats = SeatSettings {
        server_url: account.server_url.clone(),
        is_guest: account.is_guest,
        username: account.username.clone(),
        seat_returns: account.seat_returns.iter().filter_map(|v| serde_json::from_value::<SeatReturn>(v.clone()).ok()).collect(),
        other: Map::new(),
    };
    let out = f(&mut seats);
    account.seat_returns = seats.seat_returns.iter().filter_map(|s| serde_json::to_value(s).ok()).collect();
    out
}

/// 정수로 떨어지면 정수 JSON으로 쓴다 (JS 숫자 출력과 같게).
fn number_value(n: f64) -> Value {
    if n.fract() == 0.0 { json!(n as i64) } else { json!(n) }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::changelog::ChangelogSection;

    const NOW: i64 = 10_000_000;

    fn entry(version: &str, show: bool) -> ChangelogEntry {
        ChangelogEntry {
            tagline: Some("t".into()),
            date: None,
            version: Some(version.into()),
            show_after_launch: show,
            sections: vec![ChangelogSection { number: None, items: vec!["x".into()] }],
        }
    }

    fn catalog() -> SoundCatalog {
        let set = |ids: &[&str]| PackSet { valid: ids.iter().map(|s| s.to_string()).collect(), default: ids[0].to_string() };
        SoundCatalog { key: set(&["cherry", "topre"]), mouse: set(&["basic"]), pen: set(&["pen1"]) }
    }

    fn info(version: &str, sha: &str) -> UpdateInfo {
        UpdateInfo { version: json!(version), sha256: json!(sha), rest: Map::from_iter([("url".to_string(), json!("https://x/u.exe"))]) }
    }

    /// 호스트 역할: 효과마다 미리 정한 답을 입력으로 돌려준다.
    struct Host {
        version: Result<String, String>,
        build: Result<Option<BuildInfo>, String>,
        settings: Result<Value, String>,
        devices: Vec<OutputDevice>,
        resumed: bool,
        reachable: bool,
        me: Result<Value, ApiError>,
        check: Result<Option<UpdateInfo>, String>,
        state: Result<Option<UpdateStateData>, String>,
    }

    impl Host {
        fn new(settings: Value) -> Self {
            Self {
                version: Ok("0.1.4".into()),
                build: Ok(None),
                settings: Ok(settings),
                devices: vec![OutputDevice { id: "dev1".into(), name: "스피커".into() }],
                resumed: true,
                reachable: true,
                me: Ok(json!({})),
                check: Ok(None),
                state: Ok(None),
            }
        }
    }

    struct Drv {
        st: Startup,
        prefs: StartupPrefs,
        host: Host,
        fx: Vec<Effect>,
        /// 수동으로 답할 업데이트 호출.
        hold_updates: bool,
        held: VecDeque<Effect>,
    }

    fn name(e: &Effect) -> String {
        format!("{e:?}").split(|c: char| !c.is_alphanumeric()).next().unwrap_or("").to_string()
    }

    impl Drv {
        fn new(host: Host) -> Self {
            let changelog = vec![entry("0.1.5", true), entry("0.1.4", true)];
            Self { st: Startup::new(changelog, catalog()), prefs: StartupPrefs::default(), host, fx: Vec::new(), hold_updates: false, held: VecDeque::new() }
        }

        fn run(&mut self, input: Input) {
            let mut queue = VecDeque::from([input]);
            while let Some(i) = queue.pop_front() {
                let out = self.st.handle(NOW, &mut self.prefs, i);
                for e in &out {
                    if let Some(next) = self.answer(e) {
                        queue.push_back(next);
                    }
                }
                self.fx.extend(out);
            }
        }

        fn answer(&mut self, e: &Effect) -> Option<Input> {
            let h = &self.host;
            Some(match e {
                Effect::GetDiagnosticLogPath { request } => Input::LogPath { request: *request, result: Ok("/tmp/log".into()) },
                Effect::InstallEventListeners { request } | Effect::ListenUpdateProgress { request } => Input::Done { request: *request, result: Ok(()) },
                Effect::AppVersion { request } => Input::VersionKnown { request: *request, result: h.version.clone() },
                Effect::AppBuild { request } => Input::BuildKnown { request: *request, result: h.build.clone() },
                Effect::LoadSettings { request } => Input::SettingsLoaded { request: *request, result: h.settings.clone() },
                Effect::Persist { request: Some(r) } => Input::Done { request: *r, result: Ok(()) },
                Effect::ListOutputDevices { request } => Input::DevicesListed { request: *request, result: Ok(h.devices.clone()) },
                Effect::SetOutputDevice { request, .. }
                | Effect::SetMinimizeToTray { request, .. }
                | Effect::SetSleepOnMinimize { request, .. }
                | Effect::SetRandomAlphaRows { request, .. } => Input::Done { request: *request, result: Ok(()) },
                Effect::ResumeSession { request } => Input::Resumed { request: *request, joined: h.resumed },
                Effect::PingServer { request, .. } => Input::PingFinished { request: *request, reachable: h.reachable },
                Effect::Api { request, .. } => Input::ApiFinished { request: *request, result: h.me.clone() },
                Effect::UpdateState { request } => Input::UpdateStateFetched { request: *request, result: h.state.clone() },
                Effect::CheckUpdate { request, .. } if !self.hold_updates => Input::UpdateChecked { request: *request, result: h.check.clone() },
                Effect::CheckUpdate { .. } | Effect::ApplyUpdate { .. } if self.hold_updates => {
                    self.held.push_back(e.clone());
                    return None;
                }
                Effect::ApplyUpdate { request, .. } => Input::UpdateApplied { request: *request, result: Ok(()) },
                _ => return None,
            })
        }

        fn names(&self) -> Vec<String> {
            self.fx.iter().map(name).collect()
        }

        fn boot(&mut self) {
            self.run(Input::Begin);
        }

        /// 보류 중인 가장 오래된 업데이트 호출에 답한다.
        fn answer_held(&mut self, check: Option<Result<Option<UpdateInfo>, String>>, apply: Option<Result<(), String>>) {
            let e = self.held.pop_front().expect("held");
            let input = match e {
                Effect::CheckUpdate { request, .. } => Input::UpdateChecked { request, result: check.expect("check answer") },
                Effect::ApplyUpdate { request, .. } => Input::UpdateApplied { request, result: apply.expect("apply answer") },
                other => panic!("{other:?}"),
            };
            self.run(input);
        }
    }

    #[test]
    fn startup_no_account_call_order() {
        let mut d = Drv::new(Host::new(json!({})));
        d.boot();
        // initialize + startFlow 의 모든 호출이 JS 순서 그대로 나온다.
        let expected = [
            "GetDiagnosticLogPath", "InstallEventListeners", "AppVersion", "AppBuild", "ListenUpdateProgress", "LoadSettings",
            "MigrateLegacyChatCache", "SetMinWindowSize", "ApplyTheme", "ListenSystemTheme", "SendSoundCatalog", "ArmAudioUnlock",
            "ListOutputDevices", "SetAudioDevices", "SetOutputDevice",
            // 소리 묶음은 기본값으로 채워져 유효하므로 따로 저장하지 않는다
            "SetMinimizeToTray", "SetChatAlerts", "EnsureChatIcons", "SetSleepOnMinimize", "SetRandomAlphaRows", "SyncSplitClicks",
            // lastSeenVersion 이 없으므로 저장 (계정이 없어 패치노트는 없음)
            "Persist", "PingServer", "CheckUpdate", "UpdateState", "ShowPrompt",
        ];
        assert_eq!(d.names(), expected);
        assert_eq!(d.fx.last(), Some(&Effect::ShowPrompt { step: PromptStep::Username, error: String::new() }));
        assert_eq!(d.st.first_view(), Some(&FirstView::Prompt(PromptStep::Username, String::new())));
        assert_eq!(d.prefs.last_seen_version.as_deref(), Some("0.1.4"));
        assert_eq!(d.st.changelog_index(), None);
        assert!(d.fx.contains(&Effect::SetMinWindowSize { width: 714, height: 519 }));
        assert!(d.fx.contains(&Effect::SetChatAlerts { tray: true, flash: true }));
        assert!(d.fx.contains(&Effect::EnsureChatIcons { delay_ms: 3000 }));
        // 기본 소리 묶음이 채워진다
        assert_eq!(d.prefs.keyboard_sound, Some(Some("cherry".into())));
        assert_eq!(d.prefs.tablet_sound, Some(Some("pen1".into())));
        // 설정 파일의 서버 주소 기본값
        assert_eq!(d.prefs.account.server_url, "https://cr.nanliburusu.com/");
    }

    #[test]
    fn startup_request_arguments() {
        let mut d = Drv::new(Host::new(json!({"serverUrl": "http://s/", "minimizeToTray": false, "sleepOnMinimize": null, "randomAlphaRows": false, "startWithSystem": true, "chatTrayNotify": false, "speakerDevice": "dev1", "keyboardSound": "topre", "mouseSound": "basic", "tabletSound": "pen1", "lastSeenVersion": "0.1.4"})));
        d.boot();
        assert!(d.fx.iter().any(|e| matches!(e, Effect::SetOutputDevice { name: Some(n), .. } if n == "dev1")));
        assert!(d.fx.iter().any(|e| matches!(e, Effect::SetMinimizeToTray { enabled: Some(false), .. })));
        // null 은 `!== false` 라서 켜짐
        assert!(d.fx.iter().any(|e| matches!(e, Effect::SetSleepOnMinimize { enabled: true, .. })));
        assert!(d.fx.iter().any(|e| matches!(e, Effect::SetRandomAlphaRows { enabled: false, .. })));
        assert!(d.fx.contains(&Effect::SetStartWithSystem { enabled: true }));
        assert!(d.fx.contains(&Effect::SetChatAlerts { tray: false, flash: true }));
        assert!(d.fx.iter().any(|e| matches!(e, Effect::PingServer { server_url, .. } if server_url == "http://s/")));
        // 소리 묶음이 모두 유효하고 버전도 같으면 저장은 한 번도 없다
        assert!(!d.names().contains(&"Persist".to_string()));
        // 장치 목록에 저장된 장치가 있으므로 그대로
        assert!(d.fx.contains(&Effect::SetAudioDevices(vec![OutputDevice { id: "dev1".into(), name: "스피커".into() }])));
    }

    #[test]
    fn saved_device_missing_from_list_is_prepended() {
        let mut host = Host::new(json!({"speakerDevice": "gone", "speakerDeviceName": "옛 장치", "lastSeenVersion": "0.1.4"}));
        host.devices = vec![];
        let mut d = Drv::new(host);
        d.boot();
        assert!(d.fx.contains(&Effect::SetAudioDevices(vec![OutputDevice { id: "gone".into(), name: "옛 장치".into() }])));
        let mut host = Host::new(json!({"speakerDevice": "gone2"}));
        host.devices = vec![];
        let mut d = Drv::new(host);
        d.boot();
        assert!(d.fx.contains(&Effect::SetAudioDevices(vec![OutputDevice { id: "gone2".into(), name: "현재 선택된 출력 장치".into() }])));
    }

    #[test]
    fn startup_with_saved_token() {
        let mut host = Host::new(json!({"token": "tok", "username": "alice", "nickname": "달", "lastSeenVersion": "0.1.4"}));
        host.me = Ok(json!({"username": "alice", "nickname": "달빛", "handle": "moon"}));
        let mut d = Drv::new(host);
        d.boot();
        let api = d.fx.iter().find(|e| matches!(e, Effect::Api { .. })).expect("api");
        assert!(matches!(api, Effect::Api { method: Method::Get, path, token: Some(t), body: None, .. } if path == "api/me" && t == "tok"));
        let n = d.names();
        assert_eq!(n[n.len() - 3..], ["Api", "Persist", "EnterHome"]);
        assert_eq!(d.fx.last(), Some(&Effect::EnterHome));
        assert_eq!(d.prefs.account.nickname, "달빛");
        assert_eq!(d.prefs.account.handle.as_deref(), Some("moon"));
        assert_eq!(d.st.first_view(), Some(&FirstView::Home));
        // 업데이트 확인과 상태 확인이 api/me 보다 먼저 시작된다
        let pos = |p: &str| d.names().iter().position(|n| n == p).expect(p);
        assert!(pos("CheckUpdate") < pos("Api") && pos("UpdateState") < pos("Api"));
    }

    #[test]
    fn saved_token_without_names_asks_nickname() {
        let mut host = Host::new(json!({"token": "tok", "lastSeenVersion": "0.1.4"}));
        host.me = Ok(json!({"username": "alice"}));
        let mut d = Drv::new(host);
        d.boot();
        assert_eq!(d.fx.last(), Some(&Effect::ShowPrompt { step: PromptStep::Nickname, error: String::new() }));
        assert_eq!(d.prefs.account.username.as_deref(), Some("alice"));
    }

    #[test]
    fn saved_token_expired_or_server_down() {
        let mut host = Host::new(json!({"token": "tok", "username": "a", "nickname": "n", "handle": "h", "seatReturns": [1], "resumeCode": "ABCDEF", "lastSeenVersion": "0.1.4"}));
        host.me = Err(ApiError("unauthorized".into()));
        let mut d = Drv::new(host);
        d.boot();
        let msg = "로그인이 만료되었어요. 다시 로그인해주세요.";
        assert_eq!(d.fx.last(), Some(&Effect::ShowPrompt { step: PromptStep::Username, error: msg.into() }));
        assert!(d.prefs.account.token.is_none() && d.prefs.account.username.is_none() && d.prefs.account.nickname.is_empty());
        assert!(d.prefs.account.seat_returns.is_empty() && d.prefs.account.resume_code.is_none());
        // http_401 도 만료
        let mut host = Host::new(json!({"token": "tok", "lastSeenVersion": "0.1.4"}));
        host.me = Err(ApiError("http_401".into()));
        let mut d = Drv::new(host);
        d.boot();
        assert!(matches!(d.fx.last(), Some(Effect::ShowPrompt { step: PromptStep::Username, .. })));
        // 네트워크 오류: 연결 끊김 팝업 (60ms 타이머와 직접 호출 둘 다)
        let mut host = Host::new(json!({"token": "tok", "lastSeenVersion": "0.1.4"}));
        host.me = Err(ApiError("connection refused".into()));
        let mut d = Drv::new(host);
        d.prefs.account.log_enabled = true;
        d.boot();
        assert_eq!(d.st.first_view(), Some(&FirstView::Offline));
        assert!(d.fx.contains(&Effect::StartTimer { id: TimerId::OfflineCheck, interval_ms: 60, repeat: false }));
        assert_eq!(d.fx.last(), Some(&Effect::ShowOffline));
        assert_eq!(d.prefs.account.token.as_deref(), Some("tok"));
        // 이미 offline 이면 타이머가 아무 일도 하지 않는다
        d.fx.clear();
        d.run(Input::Timer(TimerId::OfflineCheck));
        assert!(d.fx.is_empty());
        // 서버 오류 5xx 도 오프라인 취급
        let mut host = Host::new(json!({"token": "tok", "lastSeenVersion": "0.1.4"}));
        host.me = Err(ApiError("http_500".into()));
        let mut d = Drv::new(host);
        d.boot();
        assert_eq!(d.fx.last(), Some(&Effect::ShowOffline));
        // api/me 응답이 null 이면 JS 는 TypeError 로 같은 경로
        let mut host = Host::new(json!({"token": "tok", "lastSeenVersion": "0.1.4"}));
        host.me = Ok(Value::Null);
        let mut d = Drv::new(host);
        d.boot();
        assert_eq!(d.fx.last(), Some(&Effect::ShowOffline));
    }

    #[test]
    fn guest_with_nickname_goes_home_without_api() {
        let mut d = Drv::new(Host::new(json!({"isGuest": true, "nickname": "손님", "lastSeenVersion": "0.1.4"})));
        d.boot();
        assert!(!d.fx.iter().any(|e| matches!(e, Effect::Api { .. })));
        assert_eq!(d.fx.last(), Some(&Effect::EnterHome));
        // 게스트라도 별명이 없으면 ID 입력
        let mut d = Drv::new(Host::new(json!({"isGuest": true, "lastSeenVersion": "0.1.4"})));
        d.boot();
        assert!(matches!(d.fx.last(), Some(Effect::ShowPrompt { step: PromptStep::Username, .. })));
    }

    #[test]
    fn server_unreachable_then_retry() {
        let mut host = Host::new(json!({"lastSeenVersion": "0.1.4"}));
        host.reachable = false;
        let mut d = Drv::new(host);
        d.boot();
        assert_eq!(d.fx.last(), Some(&Effect::ShowOffline));
        assert!(!d.names().contains(&"CheckUpdate".to_string()));
        assert_eq!(d.st.first_view(), Some(&FirstView::Offline));
        // 재시도에서 닿으면 startFlow 를 다시 한다
        d.host.reachable = true;
        d.fx.clear();
        d.run(Input::StartFlow);
        assert_eq!(d.names(), ["PingServer", "CheckUpdate", "UpdateState", "ShowPrompt"]);
    }

    #[test]
    fn after_update_changelog_decision() {
        // 0.1.3 -> 0.1.4: 변경사항 팝업은 1번 항목(0.1.4)부터, lastSeenVersion 저장
        let mut d = Drv::new(Host::new(json!({"lastSeenVersion": "0.1.3", "nickname": "달"})));
        d.boot();
        assert_eq!(d.st.changelog_index(), Some(1));
        assert!(d.fx.contains(&Effect::OpenChangelog { index: 1 }));
        assert_eq!(d.prefs.last_seen_version.as_deref(), Some("0.1.4"));
        let n = d.names();
        let pos = |p: &str| n.iter().position(|x| x == p).expect(p);
        // 저장 -> 패치노트 -> 서버 확인
        assert!(pos("Persist") < pos("OpenChangelog") && pos("OpenChangelog") < pos("PingServer"));
        // 같은 버전이면 팝업도 저장도 없다
        let mut d = Drv::new(Host::new(json!({"lastSeenVersion": "0.1.4", "nickname": "달"})));
        d.boot();
        assert!(!d.names().contains(&"OpenChangelog".to_string()));
        // 기록이 없는 첫 실행은 계정이 있어야 "업데이트"로 본다
        let mut d = Drv::new(Host::new(json!({"token": "t"})));
        d.boot();
        assert_eq!(d.st.changelog_index(), Some(1));
        let mut d = Drv::new(Host::new(json!({"nickname": "   "})));
        d.boot();
        assert_eq!(d.st.changelog_index(), None);
        // 앱 버전을 못 읽으면 0.1.0
        let mut host = Host::new(json!({"lastSeenVersion": "0.1.3"}));
        host.version = Err("boom".into());
        let mut d = Drv::new(host);
        d.boot();
        assert_eq!(d.st.app_version(), "0.1.0");
        assert_eq!(d.prefs.last_seen_version.as_deref(), Some("0.1.0"));
        assert!(d.fx.contains(&Effect::Console("boom".into())));
    }

    #[test]
    fn dev_build_has_no_update_check() {
        let mut host = Host::new(json!({"lastSeenVersion": "0.1.4"}));
        host.build = Ok(Some(BuildInfo { hash: Some("abc123".into()) }));
        let mut d = Drv::new(host);
        d.boot();
        assert!(d.fx.contains(&Effect::MountDevBadge { hash: "abc123".into() }));
        assert!(!d.names().contains(&"CheckUpdate".to_string()));
        // update_state 는 개발 빌드에서도 본다
        assert!(d.names().contains(&"UpdateState".to_string()));
        // 백엔드가 보내는 update-info 이벤트는 개발 빌드에서도 적용된다 (JS 그대로)
        d.run(Input::UpdateInfo(Some(info("0.2.0", "aa"))));
        assert!(d.st.update_popup().is_some());
        // 빌드 정보 오류는 정식 빌드로 본다
        let mut host = Host::new(json!({"lastSeenVersion": "0.1.4"}));
        host.build = Err("x".into());
        let mut d = Drv::new(host);
        d.boot();
        assert_eq!(d.st.build_hash(), "");
        assert!(d.names().contains(&"CheckUpdate".to_string()));
    }

    #[test]
    fn update_available_progress_and_apply() {
        let mut host = Host::new(json!({"lastSeenVersion": "0.1.4"}));
        host.check = Ok(Some(info("0.2.0", "aa")));
        let mut d = Drv::new(host);
        d.boot();
        // 시작할 때 확인으로 팝업이 뜬다
        let p = d.st.update_popup().expect("popup");
        assert_eq!((p.text.as_str(), p.button), ("새로운 버전을 사용할 수 있어요.", Some("업데이트")));
        assert_eq!(d.st.update_status(), UpdateStatus::Idle);
        // 같은 정보가 다시 오면 팝업을 다시 그리지 않는다
        d.fx.clear();
        d.run(Input::UpdateInfo(Some(info("0.2.0", "aa"))));
        assert!(d.fx.is_empty());
        // 해시만 바뀌어도 갱신
        d.run(Input::UpdateInfo(Some(info("0.2.0", "bb"))));
        assert_eq!(d.fx, vec![Effect::RefreshUpdatePopup]);

        // 업데이트 시작: 구름 안이면 이어 들어갈 정보를 먼저 저장
        d.hold_updates = true;
        d.fx.clear();
        d.run(Input::StartUpdate { room_code: Some("ABCDEF".into()) });
        assert_eq!(d.prefs.account.resume_code.as_deref(), Some("ABCDEF"));
        assert_eq!(d.prefs.account.left_at, Some(NOW));
        assert_eq!(d.names(), ["Persist", "RefreshUpdatePopup", "CheckUpdate"]);
        assert_eq!(d.st.update_status(), UpdateStatus::Downloading);
        let p = d.st.update_popup().expect("popup");
        assert_eq!((p.text.as_str(), p.button), ("업데이트 받는 중... 0%", None));
        // 받는 중 버튼을 또 눌러도 무시, 새 info 이벤트도 무시
        assert!(d.st.handle(NOW, &mut d.prefs, Input::StartUpdate { room_code: None }).is_empty());
        assert!(d.st.handle(NOW, &mut d.prefs, Input::UpdateInfo(Some(info("0.3.0", "cc")))).is_empty());
        // 최신 정보 확인 -> apply_update 에 최신 정보를 넘긴다
        d.answer_held(Some(Ok(Some(info("0.2.1", "cc")))), None);
        let Some(Effect::ApplyUpdate { info: sent, .. }) = d.held.front().cloned() else { panic!("{:?}", d.held) };
        assert_eq!(sent.version, json!("0.2.1"));
        assert_eq!(sent.rest.get("url"), Some(&json!("https://x/u.exe")));
        // 진행률
        d.fx.clear();
        d.run(Input::UpdateProgress { received: 50.0, total: 200.0 });
        assert_eq!(d.st.update_popup().map(|p| p.text), Some("업데이트 받는 중... 25%".to_string()));
        assert_eq!(d.fx, vec![Effect::RefreshUpdatePopup]);
        d.run(Input::UpdateProgress { received: 999.0, total: 1000.0 });
        assert_eq!(d.st.update_progress(), 99);
        d.run(Input::UpdateProgress { received: 1000.0, total: 1000.0 });
        assert_eq!(d.st.update_popup().map(|p| p.text), Some("설치하고 다시 시작하는 중...".to_string()));
        d.run(Input::UpdateProgress { received: 5.0, total: 0.0 });
        assert_eq!(d.st.update_progress(), 0);
        // 적용 성공: 앱이 다시 시작되므로 팝업은 그대로
        d.fx.clear();
        d.answer_held(None, Some(Ok(())));
        assert!(d.fx.is_empty());
        assert_eq!(d.st.update_status(), UpdateStatus::Downloading);
    }

    #[test]
    fn update_hash_mismatch_retries_once_then_fails() {
        let mut host = Host::new(json!({"lastSeenVersion": "0.1.4"}));
        host.check = Ok(Some(info("0.2.0", "aa")));
        let mut d = Drv::new(host);
        d.boot();
        d.hold_updates = true;
        d.prefs.account.log_enabled = true;
        d.fx.clear();
        d.run(Input::StartUpdate { room_code: None });
        assert_eq!(d.names(), ["RefreshUpdatePopup", "CheckUpdate"]);
        d.answer_held(Some(Ok(Some(info("0.2.0", "aa")))), None);
        d.answer_held(None, Some(Err("sha256_mismatch".into())));
        // 두 번째 시도: 정보를 다시 읽고 다시 적용
        assert!(matches!(d.held.front(), Some(Effect::CheckUpdate { .. })));
        d.answer_held(Some(Ok(Some(info("0.2.0", "dd")))), None);
        assert_eq!(d.st.update_info().map(|i| i.sha256.clone()), Some(json!("dd")));
        d.fx.clear();
        d.answer_held(None, Some(Err("sha256_mismatch".into())));
        assert_eq!(d.st.update_status(), UpdateStatus::Error);
        assert!(d.fx.contains(&Effect::Log("update failed (attempt 2): sha256_mismatch".into())));
        assert!(d.fx.contains(&Effect::Toast("업데이트에 실패했습니다. (sha256_mismatch)".into())));
        let p = d.st.update_popup().expect("popup");
        assert_eq!((p.text.as_str(), p.button), ("업데이트에 실패했어요.", Some("다시 시도")));
        // 다른 오류는 재시도 없이 바로 실패
        d.run(Input::StartUpdate { room_code: None });
        d.answer_held(Some(Ok(Some(info("0.2.0", "aa")))), None);
        d.fx.clear();
        d.answer_held(None, Some(Err("disk_full".into())));
        assert!(d.held.is_empty());
        assert!(d.fx.contains(&Effect::Toast("업데이트에 실패했습니다. (disk_full)".into())));
    }

    #[test]
    fn update_already_latest_and_check_failure() {
        let mut host = Host::new(json!({"lastSeenVersion": "0.1.4"}));
        host.check = Ok(Some(info("0.2.0", "aa")));
        let mut d = Drv::new(host);
        d.boot();
        d.hold_updates = true;
        d.run(Input::StartUpdate { room_code: None });
        d.fx.clear();
        d.answer_held(Some(Ok(None)), None);
        assert_eq!(d.fx, vec![Effect::RefreshUpdatePopup, Effect::Toast("이미 최신 버전이에요.".into())]);
        assert!(d.st.update_popup().is_none());
        assert_eq!(d.st.update_status(), UpdateStatus::Idle);
        // 확인 실패(null)면 가진 정보로 그대로 적용을 시도한다
        d.hold_updates = false;
        d.run(Input::UpdateInfo(Some(info("0.2.0", "aa"))));
        d.hold_updates = true;
        d.run(Input::StartUpdate { room_code: None });
        d.fx.clear();
        d.answer_held(Some(Err("timeout".into())), None);
        assert!(matches!(d.held.front(), Some(Effect::ApplyUpdate { info, .. }) if info.sha256 == json!("aa")));
        // 정보가 없으면 업데이트 버튼은 아무 일도 하지 않는다
        let mut d = Drv::new(Host::new(json!({})));
        assert!(d.st.handle(NOW, &mut d.prefs, Input::StartUpdate { room_code: None }).is_empty());
    }

    #[test]
    fn startup_update_state_restores_popup() {
        // 앱을 켤 때 백엔드가 이미 받는 중
        let mut host = Host::new(json!({"lastSeenVersion": "0.1.4"}));
        host.state = Ok(Some(UpdateStateData { info: Some(info("0.2.0", "aa")), status: Some("downloading".into()), error: None }));
        let mut d = Drv::new(host);
        d.boot();
        assert_eq!(d.st.update_status(), UpdateStatus::Downloading);
        assert_eq!(d.st.update_popup().map(|p| p.text), Some("업데이트 받는 중... 0%".to_string()));
        // 받는 중에는 시작 때의 업데이트 확인 결과가 팝업을 덮지 않는다 (확인이 먼저 시작돼도)
        d.run(Input::UpdateInfo(Some(info("0.3.0", "zz"))));
        assert_eq!(d.st.update_info().map(|i| i.sha256.clone()), Some(json!("aa")));
        // 이전 업데이트가 실패한 채로 켜짐: 다시 시도 팝업, 사유가 있으면 토스트
        let mut host = Host::new(json!({"lastSeenVersion": "0.1.4"}));
        host.state = Ok(Some(UpdateStateData { info: Some(info("0.2.0", "aa")), status: Some("error".into()), error: Some("disk_full".into()) }));
        let mut d = Drv::new(host);
        d.boot();
        assert_eq!(d.st.update_status(), UpdateStatus::Error);
        assert!(d.fx.contains(&Effect::Toast("업데이트에 실패했습니다. (disk_full)".into())));
        // update_failed 는 알리지 않는다
        let mut d = Drv::new(Host::new(json!({"lastSeenVersion": "0.1.4"})));
        d.boot();
        d.fx.clear();
        d.run(Input::UpdateState(Some(UpdateStateData { info: Some(info("0.2.0", "aa")), status: None, error: Some("update_failed".into()) })));
        assert_eq!(d.fx, vec![Effect::RefreshUpdatePopup]);
        assert_eq!(d.st.update_popup().and_then(|p| p.button), Some("다시 시도"));
        // 정보가 없으면 무시
        d.fx.clear();
        d.run(Input::UpdateState(Some(UpdateStateData { info: None, status: Some("downloading".into()), error: None })));
        d.run(Input::UpdateState(None));
        assert!(d.fx.is_empty());
        // 상태 조회 실패는 삼킨다
        let mut host = Host::new(json!({"lastSeenVersion": "0.1.4"}));
        host.state = Err("x".into());
        let mut d = Drv::new(host);
        d.boot();
        assert!(d.st.update_popup().is_none());
    }

    #[test]
    fn resume_success_skips_start_flow() {
        let left = NOW - 1000;
        let mut d = Drv::new(Host::new(json!({"lastSeenVersion": "0.1.4", "resumeCode": "ABCDEF", "resumeKey": "k", "leftAt": left, "token": "t"})));
        d.boot();
        assert!(d.names().contains(&"ResumeSession".to_string()));
        assert!(!d.names().contains(&"PingServer".to_string()));
        assert_eq!(d.st.first_view(), Some(&FirstView::Session));
        // 실패하면 startFlow
        let mut host = Host::new(json!({"lastSeenVersion": "0.1.4", "resumeCode": "ABCDEF", "resumeKey": "k", "leftAt": left, "token": "t"}));
        host.resumed = false;
        host.me = Ok(json!({"nickname": "n"}));
        let mut d = Drv::new(host);
        d.boot();
        assert!(d.names().contains(&"PingServer".to_string()));
        assert_eq!(d.fx.last(), Some(&Effect::EnterHome));
        // 나간 지 5분이 지났으면 기록을 지우고 다시 들어가지 않는다
        let mut d = Drv::new(Host::new(json!({"lastSeenVersion": "0.1.4", "resumeCode": "ABCDEF", "resumeKey": "k", "leftAt": NOW - LEFT_GRACE_MS})));
        d.boot();
        assert!(!d.names().contains(&"ResumeSession".to_string()));
        assert!(d.prefs.account.resume_code.is_none());
        let n = d.names();
        assert!(n.iter().any(|x| x == "Persist"));
        // leftAt 이 없으면 다시 들어가지 않는다 (leftSeatValid 가 false)
        let mut d = Drv::new(Host::new(json!({"lastSeenVersion": "0.1.4", "resumeCode": "ABCDEF", "resumeKey": "k"})));
        d.boot();
        assert!(!d.names().contains(&"ResumeSession".to_string()));
        assert_eq!(d.prefs.account.resume_code.as_deref(), Some("ABCDEF"));
    }

    #[test]
    fn settings_migrations() {
        let settings = json!({
            "lastSeenVersion": "0.1.4",
            "publicNoticeSeen": true, "chatNoticeSeen": false, "pinTipSeen": 1,
            "mutedUsers": ["u1", 7], "userVolumes": {"u2": 50},
            "channelBalance": 50, "channelBalanceEnabled": false,
            "speakerDevice": "0123456789abcdef0123456789ABCDEF", "speakerDeviceName": "옛",
            "serverUrl": null, "keyboardSound": "gone", "mouseSound": null,
        });
        let mut d = Drv::new(Host::new(settings));
        d.boot();
        assert!(d.fx.contains(&Effect::MarkNoticeSeen(Notice::Public)));
        assert!(!d.fx.contains(&Effect::MarkNoticeSeen(Notice::Chat)));
        assert!(d.fx.contains(&Effect::MarkNoticeSeen(Notice::PinTip)));
        assert!(d.prefs.muted_users.is_none() && d.prefs.public_notice_seen.is_none());
        assert_eq!(d.prefs.user_volumes.get("u1"), Some(&json!(0)));
        assert_eq!(d.prefs.user_volumes.get("7"), Some(&json!(0)));
        assert_eq!(d.prefs.user_volumes.get("u2"), Some(&json!(50)));
        assert_eq!(d.prefs.channel_balance, json!(60));
        assert!(d.prefs.speaker_device.is_none() && d.prefs.speaker_device_name.is_none());
        assert_eq!(d.prefs.account.server_url, "https://cr.nanliburusu.com/");
        assert_eq!(d.prefs.keyboard_sound, Some(Some("cherry".into())));
        assert_eq!(d.prefs.mouse_sound, Some(Some("basic".into())));
        // 저장: 이전 설정 정리, 장치 해시, 소리 묶음 보정 순서
        let persists = d.names().iter().filter(|n| *n == "Persist").count();
        assert_eq!(persists, 3);
        // 밸런스 범위
        for (given, want) in [(json!(100), json!(90)), (json!(10), json!(55)), (json!("70"), json!(70)), (json!("x"), json!(60)), (json!(0), json!(60)), (json!(72.5), json!(72.5))] {
            let mut d = Drv::new(Host::new(json!({"lastSeenVersion": "0.1.4", "channelBalance": given})));
            d.boot();
            assert_eq!(d.prefs.channel_balance, want, "{given}");
        }
        // 50 이고 밸런스를 켠 상태면 그대로 50 -> 범위 밖이라 55
        let mut d = Drv::new(Host::new(json!({"lastSeenVersion": "0.1.4", "channelBalance": 50, "channelBalanceEnabled": true})));
        d.boot();
        assert_eq!(d.prefs.channel_balance, json!(55));
    }

    #[test]
    fn seat_records_are_pruned_and_legacy_resume_key_is_migrated() {
        let live = json!({"server": "https://cr.nanliburusu.com", "owner": "alice", "code": "ABCDEF", "key": "k1", "public": false, "leftAt": NOW - 10, "expiresAt": NOW + 1000});
        let dead = json!({"server": "https://cr.nanliburusu.com", "owner": "alice", "code": "GHJKLM", "key": "k2", "public": false, "leftAt": 1, "expiresAt": 2});
        let settings = json!({
            "lastSeenVersion": "0.1.4", "username": "alice", "seatReturns": [live, dead, "junk"],
            "resumeCode": "NPQRST", "resumeKey": "legacy", "leftAt": NOW - 500,
        });
        let mut d = Drv::new(Host::new(settings));
        d.boot();
        let seats = &d.prefs.account.seat_returns;
        assert_eq!(seats.len(), 2);
        assert!(seats.iter().any(|s| s["code"] == "ABCDEF"));
        let migrated = seats.iter().find(|s| s["code"] == "NPQRST").expect("migrated");
        assert_eq!((migrated["key"].as_str(), migrated["leftAt"].as_i64()), (Some("legacy"), Some(NOW - 500)));
        assert_eq!(migrated["expiresAt"].as_i64(), Some(NOW - 500 + LEFT_GRACE_MS));
        // 이미 같은 코드의 자리가 있으면 옮기지 않는다
        let settings = json!({
            "lastSeenVersion": "0.1.4", "username": "alice", "seatReturns": [live],
            "resumeCode": "ABCDEF", "resumeKey": "legacy", "leftAt": NOW - 500,
        });
        let mut d = Drv::new(Host::new(settings));
        d.boot();
        assert_eq!(d.prefs.account.seat_returns.len(), 1);
        assert_eq!(d.prefs.account.seat_returns[0]["key"], "k1");
    }

    #[test]
    fn load_failure_uses_defaults() {
        let mut host = Host::new(json!({}));
        host.settings = Err("read failed".into());
        let mut d = Drv::new(host);
        d.boot();
        assert!(d.fx.contains(&Effect::Console("read failed".into())));
        assert!(matches!(d.fx.last(), Some(Effect::ShowPrompt { step: PromptStep::Username, .. })));
        let mut host = Host::new(json!({}));
        host.settings = Ok(Value::Null);
        let mut d = Drv::new(host);
        d.boot();
        assert!(matches!(d.fx.last(), Some(Effect::ShowPrompt { step: PromptStep::Username, .. })));
    }

    #[test]
    fn stale_replies_are_ignored() {
        let mut d = Drv::new(Host::new(json!({})));
        for input in [
            Input::Done { request: 77, result: Ok(()) },
            Input::SettingsLoaded { request: 77, result: Ok(json!({})) },
            Input::PingFinished { request: 77, reachable: true },
            Input::ApiFinished { request: 77, result: Ok(json!({})) },
            Input::UpdateChecked { request: 77, result: Ok(None) },
            Input::UpdateApplied { request: 77, result: Ok(()) },
            Input::Resumed { request: 77, joined: true },
        ] {
            assert!(d.st.handle(NOW, &mut d.prefs, input).is_empty());
        }
        // 요청 번호는 맞지만 다른 단계의 답은 무시
        let fx = d.st.handle(NOW, &mut d.prefs, Input::Begin);
        let Effect::GetDiagnosticLogPath { request } = fx[0] else { panic!() };
        assert!(d.st.handle(NOW, &mut d.prefs, Input::PingFinished { request, reachable: true }).is_empty());
    }

    #[test]
    fn notices_keys_and_pin_tip() {
        assert_eq!([Notice::Public, Notice::Chat, Notice::PinTip].map(Notice::key), ["public", "chat", "pinTip"]);
        let mut n = Notices::from_keys(["chat", "bogus"]);
        assert!(n.seen(Notice::Chat) && !n.seen(Notice::Public) && !n.seen(Notice::PinTip));
        // 처음 답하면 기본값 고정 안내를 한 번 띄운다
        assert!(n.answered(Notice::Public));
        assert!(n.seen(Notice::Public) && n.seen(Notice::PinTip));
        // 이후에는 띄우지 않는다
        assert!(!n.answered(Notice::Chat));
    }

    #[test]
    fn prefs_json_defaults_and_keys() {
        let p: StartupPrefs = serde_json::from_value(json!({})).expect("defaults");
        assert_eq!(p, StartupPrefs::default());
        let v = serde_json::to_value(&p).expect("ser");
        let obj = v.as_object().expect("obj");
        for k in [
            "serverUrl", "token", "lastSeenVersion", "userVolumes", "channelBalance", "channelBalanceEnabled", "speakerDevice", "speakerDeviceName",
            "minimizeToTray", "startWithSystem", "sleepOnMinimize", "randomAlphaRows", "chatTrayNotify", "chatTaskbarFlash", "logEnabled", "seatReturns",
        ] {
            assert!(obj.contains_key(k), "{k}");
        }
        // 없는 키는 쓰지 않는다 (옛 키는 읽고 지운다)
        for k in ["mutedUsers", "publicNoticeSeen", "keyboardSound"] {
            assert!(!obj.contains_key(k), "{k}");
        }
        assert_eq!(obj["channelBalance"], json!(60));
        assert_eq!(obj["minimizeToTray"], json!(true));
        assert_eq!(obj["randomAlphaRows"], json!(true));
        assert_eq!(obj["logEnabled"], json!(false));
        assert_eq!(obj["startWithSystem"], json!(false));
        // null 은 소리 묶음 키가 있다는 뜻으로 보존된다
        let p: StartupPrefs = serde_json::from_value(json!({"keyboardSound": null, "randomAlphaRows": null})).expect("parse");
        assert_eq!(p.keyboard_sound, Some(None));
        assert!(!p.random_alpha_rows);
        assert_eq!(serde_json::to_value(&p).expect("ser")["keyboardSound"], Value::Null);
    }
}
