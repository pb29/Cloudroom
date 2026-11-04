use serde::{Deserialize, Serialize};
use std::{fs, io::Write, path::PathBuf, sync::{Mutex, atomic::{AtomicBool, AtomicU64, Ordering}}};
use futures_util::{SinkExt, StreamExt};
use tauri::{Emitter, Manager, State};
use tokio_tungstenite::{tungstenite::{client::IntoClientRequest, http::header::{AUTHORIZATION, SEC_WEBSOCKET_PROTOCOL}, Message}, MaybeTlsStream, WebSocketStream};

pub mod protocol;
mod input;
#[cfg(target_os = "macos")]
mod macos_input;
#[cfg(target_os = "macos")]
mod macos_window;
mod updater;
mod mixer;
mod audio;
mod soundcore;
mod cachefile;
// 서버와 주고받는 입력 프레임 형식. 접속할 때 cloudroom-v2(세기 없는 형식)와 cloudroom-v1(옛 형식)을 함께 제안하고, 서버가 고른 쪽을 따른다.
//  - v1: 보낼 때 [종류, 세기], 받을 때 [자리, 종류, 세기]
//  - v2: 보낼 때 [종류], 받을 때 [자리, 종류]
// 세기는 쓰이지 않는 값(항상 255)이다. 그 아래 소리·화면 코드는 계속 [자리, 종류, 세기]로 다루므로 연결 경계에서만 바꾼다.
static COMPACT_EVENTS: AtomicBool = AtomicBool::new(false);
const EVENT_VELOCITY: u8 = 255;

// 서버가 v2로 보낸 [자리, 종류]들을 [자리, 종류, 세기]로 펼친다. (끝에 남는 한 바이트는 버린다)
fn expand_compact_events(data: &[u8]) -> Vec<u8> {
    data.chunks_exact(2).flat_map(|event| [event[0], event[1], EVENT_VELOCITY]).collect()
}

// 보낼 입력 [종류, 세기]들을 현재 연결의 형식으로 바꾼다. v2면 종류만 남긴다.
fn wire_client_events(data: Vec<u8>) -> Vec<u8> {
    if COMPACT_EVENTS.load(Ordering::Relaxed) { data.chunks(2).map(|event| event[0]).collect() } else { data }
}

static MINIMIZE_TO_TRAY: AtomicBool = AtomicBool::new(true);
// macOS: "앱을 닫으면 메뉴 막대에서만 표시". 창을 닫아 숨길 때 Dock 아이콘도 함께 숨긴다. (메뉴 막대 아이콘이 켜져 있을 때만 의미가 있다)
static MENU_BAR_ONLY_ON_CLOSE: AtomicBool = AtomicBool::new(false);
// "최소화 시 절전 모드 사용" 설정. 켜져 있으면 트레이로 숨기거나 최소화할 때 WebView2 메모리 모드를 Low로 낮춘다.
// 설정의 "메시지 수신 시" 항목. 창이 숨겨진 동안에는 Rust가 직접 알려야 하므로 값을 Rust도 들고 있는다.
static CHAT_TRAY_NOTIFY: AtomicBool = AtomicBool::new(true);
static CHAT_TASKBAR_FLASH: AtomicBool = AtomicBool::new(true);
static SLEEP_ON_MINIMIZE: AtomicBool = AtomicBool::new(true);
// WebView2에 마지막으로 적용한 메모리 모드(true=Low). 값이 바뀔 때만 WebView2를 호출하기 위해 기억해 둔다.
static WEBVIEW_LOW: AtomicBool = AtomicBool::new(false);
// 창이 화면에 보이는 상태인지(최소화나 트레이로 숨겨지지 않았는지). 안 보이는 동안에는 화면 표시용 이벤트로 WebView를 깨우지 않는다.
static WINDOW_SHOWN: AtomicBool = AtomicBool::new(true);

pub(crate) fn window_shown() -> bool {
    // macOS는 "최소화 시 절전 모드 사용"이 꺼져 있으면 숨겨져 있어도 보이는 것처럼 계속 알린다.
    // (Windows는 이 옵션이 WebView2 메모리 모드만 정하고, 알림 보류는 항상 한다.)
    #[cfg(target_os = "macos")]
    if !SLEEP_ON_MINIMIZE.load(Ordering::Relaxed) {
        return true;
    }
    WINDOW_SHOWN.load(Ordering::Relaxed)
}

// 창이 최소화되었거나 숨겨진 동안 화면 갱신용으로만 쓰이는 서버 메시지를 모아 둔다.
// 창이 다시 보이면 받은 순서대로 한꺼번에 WebView에 전달한다.
static PENDING_MESSAGES: std::sync::Mutex<Vec<serde_json::Value>> = std::sync::Mutex::new(Vec::new());

// 참가자 목록(members), 채팅(chat), 재입장 티켓(ticket)은 보이지 않는 동안 늦게 처리해도 된다.
// 나머지(joined, resume, left, error 등)는 상태를 바꾸므로 바로 전달하되, 그 전에 모아 둔 것을 먼저 보내 순서를 지킨다.
fn deferrable_message(text: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(text).ok()
        .and_then(|value| value.get("t").and_then(serde_json::Value::as_str).map(|kind| matches!(kind, "members" | "chat" | "ticket")))
        .unwrap_or(false)
}

// 지금 들어와 있는 구름의 코드. 받은 채팅이 어느 구름의 것인지 알기 위해 "joined" 메시지에서 기억한다.
static CURRENT_ROOM: Mutex<String> = Mutex::new(String::new());

fn current_room() -> String {
    CURRENT_ROOM.lock().map(|room| room.clone()).unwrap_or_default()
}

// 예전 버전이 숨겨진 동안 받은 채팅과 티켓을 남기던 파일. 이제는 cachefile이 대신 기록하고, 이 파일이 남아 있으면 cachefile이 옮겨 담은 뒤 지운다.
fn pending_saved_path() -> Option<PathBuf> {
    cache_dir().map(|dir| dir.join("pending-messages.json"))
}

fn remember_room(text: &str) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else { return };
    if value.get("t").and_then(serde_json::Value::as_str) != Some("joined") { return; }
    if let (Some(code), Ok(mut room)) = (value.get("code").and_then(serde_json::Value::as_str), CURRENT_ROOM.lock()) {
        *room = code.to_owned();
    }
}

fn deliver_session_message(app: &tauri::AppHandle, payload: serde_json::Value, deferrable: bool) {
    let Ok(mut pending) = PENDING_MESSAGES.lock() else {
        let _ = app.emit("session-message", payload);
        return;
    };
    if deferrable && !window_shown() {
        if let Some(text) = payload.get("text").and_then(serde_json::Value::as_str) { cachefile::record_ticket(text); }
        pending.push(payload);
        return;
    }
    for old in pending.drain(..) { let _ = app.emit("session-message", old); }
    let _ = app.emit("session-message", payload);
}

pub(crate) fn flush_pending_messages<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if let Ok(mut pending) = PENDING_MESSAGES.lock() {
        for old in pending.drain(..) { let _ = app.emit("session-message", old); }
    }
    flush_unreachable(app);
    soundcore::sync_presence(app);
}

// 창이 숨겨진 동안 서버가 끊겼다는 알림도 WebView를 깨우지 않고 모아 둔다. 창이 보일 때 아직 끊겨 있으면 한 번만 알린다.
// (화면 쪽은 팝업과 1초 타이머를 돌리는 데 이 이벤트를 쓴다. 숨겨진 동안에는 아무도 보지 못한다.)
static UNREACHABLE_PENDING: AtomicBool = AtomicBool::new(false);
static UNREACHABLE_FAILURES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn flush_unreachable<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if UNREACHABLE_PENDING.swap(false, Ordering::Relaxed) {
        let failures = UNREACHABLE_FAILURES.load(Ordering::Relaxed);
        if failures >= 2 {
            let _ = app.emit("server-unreachable", serde_json::json!({ "failures": failures }));
        }
    }
}

fn clear_pending_messages() {
    if let Ok(mut pending) = PENDING_MESSAGES.lock() { pending.clear(); }
}
static DIAGNOSTIC_LOG_LOCK: Mutex<()> = Mutex::new(());
static LOGGING_ENABLED: AtomicBool = AtomicBool::new(false);
static INPUT_LOGGING_ENABLED: AtomicBool = AtomicBool::new(false);
// "키보드 문자열 무작위 입력" 설정. 꺼져 있으면 알파 키가 몇 번째 열인지 구분하지 않고 R1~R4 소리 중 하나를 무작위로 보낸다.
pub(crate) static RANDOM_ALPHA_ROWS: AtomicBool = AtomicBool::new(true);
const LOG_LIMIT_BYTES: u64 = 256 * 1024;

type SessionStream = WebSocketStream<MaybeTlsStream<tokio::net::TcpStream>>;
type SessionWriter = futures_util::stream::SplitSink<SessionStream, Message>;

#[derive(Default)]
struct SessionState {
    writer: tokio::sync::Mutex<Option<SessionWriter>>,
    generation: AtomicU64,
}

#[cfg(windows)]
unsafe extern "system" fn constrain_live_resize(
    hwnd: windows_sys::Win32::Foundation::HWND,
    message: u32,
    wparam: windows_sys::Win32::Foundation::WPARAM,
    lparam: windows_sys::Win32::Foundation::LPARAM,
    _subclass_id: usize,
    _reference_data: usize,
) -> windows_sys::Win32::Foundation::LRESULT {
    if message == 0x00FF { // WM_INPUT
        unsafe { input::handle_raw_input(lparam); }
    }
    use windows_sys::Win32::{
        Foundation::RECT,
        UI::{
            Shell::{DefSubclassProc, RemoveWindowSubclass},
            WindowsAndMessaging::{
                WM_NCDESTROY, WM_SIZING, WMSZ_BOTTOM, WMSZ_BOTTOMLEFT, WMSZ_BOTTOMRIGHT,
                WMSZ_LEFT, WMSZ_RIGHT, WMSZ_TOP, WMSZ_TOPLEFT, WMSZ_TOPRIGHT,
            },
        },
    };

    if message == WM_NCDESTROY {
        let _ = unsafe { RemoveWindowSubclass(hwnd, Some(constrain_live_resize), 1) };
        return unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
    }
    if message != WM_SIZING || lparam == 0 {
        return unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
    }

    const MIN_ASPECT: f64 = 930.0 / 810.0;
    // Keep the design canvas visible through the settings panel's lower edge
    // (y=641), including the version label at y=624.
    const MAX_ASPECT: f64 = 951.0 / 641.0;
    let rect = unsafe { &mut *(lparam as *mut RECT) };
    let width = (rect.right - rect.left).max(1) as f64;
    let height = (rect.bottom - rect.top).max(1) as f64;
    let ratio = width / height;
    if (MIN_ASPECT..=MAX_ASPECT).contains(&ratio) {
        return unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
    }

    let edge = wparam as u32;
    let horizontal_edge = matches!(edge, WMSZ_LEFT | WMSZ_RIGHT);
    let vertical_edge = matches!(edge, WMSZ_TOP | WMSZ_BOTTOM);
    let corner = matches!(edge, WMSZ_TOPLEFT | WMSZ_TOPRIGHT | WMSZ_BOTTOMLEFT | WMSZ_BOTTOMRIGHT);

    if horizontal_edge || (corner && ratio < MIN_ASPECT) {
        let bounded_width = if ratio < MIN_ASPECT {
            (height * MIN_ASPECT).ceil() as i32
        } else {
            (height * MAX_ASPECT).floor() as i32
        };
        if matches!(edge, WMSZ_LEFT | WMSZ_TOPLEFT | WMSZ_BOTTOMLEFT) {
            rect.left = rect.right - bounded_width;
        } else {
            rect.right = rect.left + bounded_width;
        }
    } else if vertical_edge || corner {
        let bounded_height = if ratio < MIN_ASPECT {
            (width / MIN_ASPECT).floor() as i32
        } else {
            (width / MAX_ASPECT).ceil() as i32
        };
        if matches!(edge, WMSZ_TOP | WMSZ_TOPLEFT | WMSZ_TOPRIGHT) {
            rect.top = rect.bottom - bounded_height;
        } else {
            rect.bottom = rect.top + bounded_height;
        }
    }
    1
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Preferences {
    server_url: String,
    username: Option<String>,
    token: Option<String>,
    is_guest: bool,
    nickname: String,
    handle: Option<String>,
    emoji: String,
    theme: String,
    system_theme: bool,
    light_theme: String,
    dark_theme: String,
    volume: u8,
    speaker_device: Option<String>,
    speaker_device_name: Option<String>,
    keyboard_volume: u8,
    mouse_volume: u8,
    tablet_volume: u8,
    keyboard_sound: String,
    mouse_sound: String,
    tablet_sound: String,
    listen_self: bool,
    minimize_to_tray: bool,
    menu_bar_only_on_close: bool,
    sleep_on_minimize: bool,
    idle_minutes: u32,
    use_24h: bool,
    random_alpha_rows: bool,
    left_at: Option<i64>,
    last_seen_version: Option<String>,
    notification_sounds: std::collections::HashMap<String, bool>,
    resume_code: Option<String>,
    resume_key: Option<String>,
    seat_returns: Vec<SeatReturn>,
    user_volumes: std::collections::HashMap<String, u8>,
    others_use_my_sounds: bool,
    spatial_audio: bool,
    channel_balance_enabled: bool,
    channel_balance: u8,
    window_width: u32,
    window_height: u32,
    log_enabled: bool,
    input_log_enabled: bool,
    muted_users: Vec<String>,
    room_ticket: Option<RoomTicket>,
    // 계정이 없는 사용자(게스트)를 서버가 알아보는 값. 서버가 서명해서 발급하므로 고쳐도 다른 게스트로 위장할 수 없다.
    gid: Option<String>,
    // 예전 버전이 settings.json에 저장하던 1회성 안내 기록. 이제는 webview 저장소에 두므로, 옛 값(true)만 한 번 프런트엔드로
    // 넘겨 옮기고 다시 저장할 때 파일에서 사라지게 한다. 충분히 지난 뒤 지워도 된다.
    #[serde(skip_serializing_if = "is_false")]
    public_notice_seen: bool,
    #[serde(skip_serializing_if = "is_false")]
    chat_notice_seen: bool,
    #[serde(skip_serializing_if = "is_false")]
    pin_tip_seen: bool,
    pin_public: bool,
    pin_chat: bool,
    chat_tray_notify: bool,
    chat_taskbar_flash: bool,
    start_with_system: bool,
    // 채팅 메시지 크기(%).
    chat_scale: u32,
    // 다른 참가자 소리를 모두 끈다.
    mute_others: bool,
    // 자리비움 상태일 때 모든 사운드를 음소거한다.
    mute_on_idle: bool,
    // 음소거 중에는 알림 소리도 끈다.
    mute_notifications_on_mute: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RoomTicket {
    code: String,
    token: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SeatReturn {
    server: String,
    owner: String,
    code: String,
    key: String,
    public: bool,
    left_at: i64,
    expires_at: i64,
}

impl Default for Preferences {
    fn default() -> Self {
        Self {
            server_url: "https://cr.nanliburusu.com/".into(), username: None, token: None,
            is_guest: false, nickname: String::new(), handle: None, emoji: "1f4a7".into(), theme: "cloudroom".into(), system_theme: false, light_theme: "cloudroom".into(), dark_theme: "darkcloud".into(), volume: 50,
            speaker_device: None, speaker_device_name: None,
            keyboard_volume: 50, mouse_volume: 80, tablet_volume: 80,
            keyboard_sound: "plastic".into(), mouse_sound: "plastic".into(), tablet_sound: "paper".into(),
            listen_self: false, minimize_to_tray: true, menu_bar_only_on_close: false, sleep_on_minimize: true, idle_minutes: 30, use_24h: false, random_alpha_rows: true, left_at: None, last_seen_version: None, notification_sounds: std::collections::HashMap::new(), resume_code: None, resume_key: None, user_volumes: std::collections::HashMap::new(), others_use_my_sounds: false, spatial_audio: true,
            seat_returns: Vec::new(), channel_balance_enabled: true, channel_balance: 60, window_width: 951, window_height: 692, log_enabled: false, input_log_enabled: false,
            muted_users: Vec::new(), room_ticket: None, gid: None,
            public_notice_seen: false, chat_notice_seen: false, pin_tip_seen: false, pin_public: false, pin_chat: false, chat_tray_notify: true, chat_taskbar_flash: true, start_with_system: false,
            chat_scale: 100,
            mute_others: false,
            mute_on_idle: false,
            mute_notifications_on_mute: false,
        }
    }
}

#[cfg(test)]
mod seat_return_preferences_tests {
    use super::*;

    #[test]
    fn existing_preferences_without_return_history_still_load() {
        let preferences: Preferences = serde_json::from_str(r#"{"isGuest":true,"nickname":"Guest"}"#).unwrap();
        assert!(preferences.is_guest);
        assert!(preferences.seat_returns.is_empty());
    }

    #[test]
    fn return_keys_survive_preferences_serialization() {
        let json = r#"{"isGuest":true,"seatReturns":[{"server":"http://localhost:8080","owner":"guest","code":"ABCDEF","key":"return-key","public":true,"leftAt":1000,"expiresAt":181000}]}"#;
        let preferences: Preferences = serde_json::from_str(json).unwrap();
        let saved = serde_json::to_string(&preferences).unwrap();
        let restored: Preferences = serde_json::from_str(&saved).unwrap();
        assert_eq!(restored.seat_returns.len(), 1);
        assert_eq!(restored.seat_returns[0].key, "return-key");
        assert_eq!(restored.seat_returns[0].expires_at, 181000);
        assert!(restored.seat_returns[0].public);
    }
}

fn settings_path() -> Result<PathBuf, String> {
    directories::BaseDirs::new()
        .map(|dirs| dirs.data_local_dir().join("Cloudroom").join("settings.json"))
        .ok_or_else(|| "설정 폴더를 찾지 못했습니다.".to_owned())
}

fn legacy_settings_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(dirs) = directories::ProjectDirs::from("", "Cloudroom", "Cloudroom") {
        paths.push(dirs.config_dir().join("settings.json"));
    }
    if let Some(dirs) = directories::BaseDirs::new() {
        paths.push(dirs.data_dir().join("Cloudroom").join("Cloudroom").join("settings.json"));
    }
    paths
}

fn migrate_settings_file(new_path: &std::path::Path, legacy: &[PathBuf]) {
    if new_path.exists() { return; }
    let Some(old_path) = legacy.iter().find(|path| path.is_file()) else { return; };
    if let Some(parent) = new_path.parent() {
        if fs::create_dir_all(parent).is_err() { return; }
    }
    let copied = fs::copy(old_path, new_path).ok();
    let old_len = fs::metadata(old_path).map(|meta| meta.len()).ok();
    let new_len = fs::metadata(new_path).map(|meta| meta.len()).ok();
    if copied.is_none() || old_len.is_none() || old_len != new_len {
        let _ = fs::remove_file(new_path);
        return;
    }
    let _ = fs::remove_file(old_path);
    let mut dir = old_path.parent();
    while let Some(current) = dir {
        if current.file_name().map_or(true, |name| !name.eq_ignore_ascii_case("config") && !name.eq_ignore_ascii_case("Cloudroom")) { break; }
        if fs::remove_dir(current).is_err() { break; }
        dir = current.parent();
    }
}

fn migrate_settings_location() {
    let Ok(new_path) = settings_path() else { return; };
    migrate_settings_file(&new_path, &legacy_settings_paths());
}

fn log_directory() -> Result<PathBuf, String> {
    directories::BaseDirs::new()
        .map(|dirs| dirs.data_local_dir().join("Cloudroom").join("logs"))
        .ok_or_else(|| "로그 폴더를 찾지 못했습니다.".to_owned())
}

fn diagnostic_log_path() -> Result<PathBuf, String> {
    log_directory().map(|directory| directory.join("cloudroom.log"))
}

pub(crate) fn input_log(message: impl AsRef<str>) {
    if !INPUT_LOGGING_ENABLED.load(Ordering::Relaxed) { return; }
    diagnostic_log(message);
}

pub(crate) fn diagnostic_log(message: impl AsRef<str>) {
    if !LOGGING_ENABLED.load(Ordering::Relaxed) { return; }
    let Ok(path) = diagnostic_log_path() else { return; };
    let Some(parent) = path.parent() else { return; };
    let Ok(_guard) = DIAGNOSTIC_LOG_LOCK.lock() else { return; };
    if !LOGGING_ENABLED.load(Ordering::Relaxed) { return; }
    if fs::create_dir_all(parent).is_err() { return; }
    let timestamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f").to_string();
    let text: String = message.as_ref().chars().take(4096).collect();
    let line = format!("{timestamp} {text}\n");
    let current = fs::metadata(&path).map(|metadata| metadata.len()).unwrap_or(0);
    if current + line.len() as u64 > LOG_LIMIT_BYTES {
        match fs::read(&path) {
            Ok(bytes) => {
                let from = bytes.len().saturating_sub((LOG_LIMIT_BYTES / 2) as usize);
                let start = bytes[from..].iter().position(|byte| *byte == b'\n').map(|index| from + index + 1).unwrap_or(bytes.len());
                let _ = fs::write(&path, &bytes[start..]);
            }
            Err(_) => { let _ = fs::remove_file(&path); }
        }
    }
    if let Ok(mut file) = fs::OpenOptions::new().create(true).append(true).open(path) {
        let _ = file.write_all(line.as_bytes());
    }
}

#[tauri::command]
fn list_output_devices() -> Vec<audio::DeviceInfo> {
    audio::list_devices()
}

#[tauri::command]
async fn set_output_device(engine: State<'_, audio::AudioEngine>, name: Option<String>) -> Result<bool, String> {
    Ok(engine.set_device(name.filter(|value| !value.is_empty())))
}

pub(crate) fn load_sound_bytes(app: &tauri::AppHandle, url: &str) -> Result<Vec<u8>, String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    if let Some(rest) = url.strip_prefix("data:") {
        let (_, payload) = rest.split_once(',').ok_or_else(|| "invalid_data_url".to_owned())?;
        return STANDARD.decode(payload.trim()).map_err(|e| e.to_string());
    }
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let resolver = app.asset_resolver();
    for candidate in [path.to_owned(), path.trim_start_matches('/').to_owned()] {
        if let Some(asset) = resolver.get(candidate) {
            return Ok(asset.bytes.to_vec());
        }
    }
    Err("asset_not_found".into())
}

#[tauri::command]
async fn play_sound(app: tauri::AppHandle, engine: State<'_, audio::AudioEngine>, url: String, gain: f32, left: Option<f32>, right: Option<f32>, azimuth: Option<f32>, depth: Option<f32>, spread: Option<f32>, eq: Option<bool>) -> Result<(), String> {
    let placement = mixer::Placement {
        left: left.unwrap_or(1.0),
        right: right.unwrap_or(1.0),
        azimuth: azimuth.unwrap_or(0.0),
        depth: depth.unwrap_or(0.0),
        spread: spread.unwrap_or(0.0),
        eq: eq.unwrap_or(false),
    };
    engine.play(&url, gain, placement, || load_sound_bytes(&app, &url))
}

// 구름 안 목록과 채팅이 들어갈 자리가 필요하므로 화면(JS)이 계산한 최소 창 크기를 적용한다.
// 지금 창이 그보다 작으면 최소 크기까지 키운다. (논리 픽셀)
#[tauri::command]
fn set_min_window_size(app: tauri::AppHandle, width: f64, height: f64) {
    let Some(window) = app.get_webview_window("main") else { return };
    let _ = window.set_min_size(Some(tauri::LogicalSize::new(width, height)));
    if let (Ok(size), Ok(scale)) = (window.inner_size(), window.scale_factor()) {
        let current = size.to_logical::<f64>(scale);
        if current.width < width || current.height < height {
            let _ = window.set_size(tauri::LogicalSize::new(current.width.max(width), current.height.max(height)));
        }
    }
}

#[tauri::command]
fn set_random_alpha_rows(enabled: bool) {
    RANDOM_ALPHA_ROWS.store(enabled, Ordering::Relaxed);
}

#[tauri::command]
fn set_input_logging(enabled: bool) {
    INPUT_LOGGING_ENABLED.store(enabled, Ordering::Relaxed);
}

#[tauri::command]
fn set_logging(enabled: bool) {
    let Ok(_guard) = DIAGNOSTIC_LOG_LOCK.lock() else { return; };
    LOGGING_ENABLED.store(enabled, Ordering::Relaxed);
    if !enabled {
        if let Ok(path) = diagnostic_log_path() { let _ = fs::remove_file(path); }
    }
}

#[tauri::command]
fn open_log_folder() -> Result<(), String> {
    let directory = log_directory()?;
    fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    #[cfg(windows)]
    let program = "explorer";
    #[cfg(target_os = "macos")]
    let program = "open";
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let program = "xdg-open";
    std::process::Command::new(program).arg(&directory).spawn().map(|_| ()).map_err(|e| e.to_string())
}

#[tauri::command]
fn open_external_url(url: String) -> Result<(), String> {
    if url.len() > 2048 || !url.starts_with("https://") || url.len() <= 8 { return Err("invalid url".into()); }
    if url.chars().any(|c| !c.is_ascii_graphic() || matches!(c, '"' | '<' | '>' | '^' | '`' | '{' | '}' | '|' | '\\')) { return Err("invalid url".into()); }
    #[cfg(windows)]
    let mut command = { let mut command = std::process::Command::new("rundll32"); command.arg("url.dll,FileProtocolHandler"); command };
    #[cfg(target_os = "macos")]
    let mut command = std::process::Command::new("open");
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let mut command = std::process::Command::new("xdg-open");
    command.arg(&url).spawn().map(|_| ()).map_err(|e| e.to_string())
}

// reqwest 오류의 Display는 원인(DNS·TLS·프록시 등)을 숨기므로 source 체인을 모두 이어 붙인다.
fn describe_request_error(error: &reqwest::Error) -> String {
    let kind = if error.is_timeout() { "timeout" } else if error.is_connect() { "connect" } else if error.is_request() { "request" } else if error.is_decode() { "decode" } else { "other" };
    let mut text = format!("[{kind}] {error}");
    let mut source = std::error::Error::source(error);
    while let Some(cause) = source {
        text.push_str(&format!(" <- {cause}"));
        source = cause.source();
    }
    text
}

// 헬스 체크가 실패하기 시작하면 DNS와 TCP 연결을 따로 시험해 어느 단계에서 막히는지 남긴다.
async fn log_network_probe(url: &reqwest::Url) {
    let Some(host) = url.host_str() else { return; };
    let port = url.port_or_known_default().unwrap_or(443);
    let started = std::time::Instant::now();
    let lookup = tokio::time::timeout(std::time::Duration::from_secs(5), tokio::net::lookup_host((host, port))).await;
    let addresses: Vec<std::net::SocketAddr> = match lookup {
        Ok(Ok(addresses)) => addresses.collect(),
        Ok(Err(error)) => { diagnostic_log(format!("network: dns lookup failed for {host}: {error} ({}ms)", started.elapsed().as_millis())); return; }
        Err(_) => { diagnostic_log(format!("network: dns lookup timed out for {host} ({}ms)", started.elapsed().as_millis())); return; }
    };
    diagnostic_log(format!("network: dns {host} -> {addresses:?} ({}ms)", started.elapsed().as_millis()));
    for address in addresses.iter().take(4) {
        let started = std::time::Instant::now();
        let result = match tokio::time::timeout(std::time::Duration::from_secs(5), tokio::net::TcpStream::connect(address)).await {
            Ok(Ok(_)) => "ok".to_owned(),
            Ok(Err(error)) => format!("failed: {error}"),
            Err(_) => "timed out".to_owned(),
        };
        diagnostic_log(format!("network: tcp connect {address} {result} ({}ms)", started.elapsed().as_millis()));
    }
    let proxies: Vec<String> = ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy", "NO_PROXY", "no_proxy"].iter()
        .filter_map(|key| std::env::var(key).ok().map(|value| format!("{key}={value}"))).collect();
    if !proxies.is_empty() { diagnostic_log(format!("network: proxy env {}", proxies.join(" "))); }
}

static PING_FAILING: AtomicBool = AtomicBool::new(false);

#[tauri::command]
async fn ping_server(server_url: String) -> bool {
    ping(&server_url).await
}

async fn ping(server_url: &str) -> bool {
    let url = match updater::base_url(server_url).and_then(|base| base.join("health").map_err(|e| e.to_string())) {
        Ok(url) => url,
        Err(error) => { diagnostic_log(format!("network: invalid server url {server_url:?}: {error}")); return false; }
    };
    let client = match reqwest::Client::builder().timeout(std::time::Duration::from_secs(5)).build() {
        Ok(client) => client,
        Err(error) => { diagnostic_log(format!("network: http client build failed: {}", describe_request_error(&error))); return false; }
    };
    let started = std::time::Instant::now();
    let failure = match client.get(url.clone()).send().await {
        Ok(response) if response.status().is_success() => None,
        Ok(response) => Some(format!("http {}", response.status())),
        Err(error) => Some(describe_request_error(&error)),
    };
    let elapsed = started.elapsed().as_millis();
    match failure {
        None => {
            if PING_FAILING.swap(false, Ordering::Relaxed) { diagnostic_log(format!("network: health check recovered ({elapsed}ms)")); }
            true
        }
        Some(reason) => {
            diagnostic_log(format!("network: health check {url} failed after {elapsed}ms: {reason}"));
            if !PING_FAILING.swap(true, Ordering::Relaxed) { log_network_probe(&url).await; }
            false
        }
    }
}

#[tauri::command]
fn write_diagnostic_log(message: String) {
    diagnostic_log(message);
}

#[tauri::command]
fn get_diagnostic_log_path() -> Result<String, String> {
    diagnostic_log_path().map(|path| path.to_string_lossy().into_owned())
}

// 구름에 있는 동안 저절로 바뀌는 값(재입장 키, 입장권, 복귀 정보)은 settings.json이 아니라 session.json에 둔다.
// 사용자가 바꾸는 설정 파일이 자주 다시 쓰이지 않게 하려는 것이다. 화면(JS)에서는 하나의 설정으로 보인다.
const SESSION_KEYS: [&str; 5] = ["resumeCode", "resumeKey", "roomTicket", "leftAt", "seatReturns"];

fn session_path() -> Result<PathBuf, String> {
    settings_path().map(|path| path.with_file_name("session.json"))
}

// 설정과 세션 값을 하나로 합친다. session.json이 있으면 그 값이 우선하고, 없으면(예전 버전) settings.json에 있던 값을 그대로 쓴다.
fn merge_session(settings: serde_json::Value, session: Option<serde_json::Value>) -> serde_json::Value {
    let mut merged = settings;
    if let (Some(target), Some(serde_json::Value::Object(session))) = (merged.as_object_mut(), session) {
        for key in SESSION_KEYS {
            if let Some(value) = session.get(key) { target.insert(key.to_owned(), value.clone()); }
        }
    }
    merged
}

// 저장할 설정을 settings.json에 쓸 것과 session.json에 쓸 것으로 나눈다.
fn split_session(all: serde_json::Value) -> (serde_json::Value, serde_json::Value) {
    let mut settings = all;
    let mut session = serde_json::Map::new();
    if let Some(object) = settings.as_object_mut() {
        for key in SESSION_KEYS {
            if let Some(value) = object.remove(key) { session.insert(key.to_owned(), value); }
        }
    }
    (settings, serde_json::Value::Object(session))
}

// 내용이 같으면 다시 쓰지 않는다. 쓸 때는 임시 파일에 쓴 뒤 바꿔치기해서 도중에 꺼져도 파일이 깨지지 않게 한다.
fn write_if_changed(path: &std::path::Path, text: &str) -> Result<(), String> {
    if fs::read_to_string(path).map(|current| current == text).unwrap_or(false) { return Ok(()); }
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, text).map_err(|e| e.to_string())?;
    fs::rename(&temp, path).map_err(|e| e.to_string())
}

#[tauri::command]
fn load_settings() -> Preferences {
    let read = |path: Result<PathBuf, String>| path.ok().and_then(|path| fs::read_to_string(path).ok()).and_then(|json| serde_json::from_str::<serde_json::Value>(&json).ok());
    let Some(settings) = read(settings_path()) else { return Preferences::default() };
    serde_json::from_value(merge_session(settings, Some(cachefile::session_values()))).unwrap_or_default()
}

#[tauri::command]
fn save_settings(settings: Preferences) -> Result<(), String> {
    let path = settings_path()?;
    let parent = path.parent().ok_or_else(|| "설정 폴더 경로가 올바르지 않습니다.".to_owned())?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let (settings_value, session_value) = split_session(serde_json::to_value(&settings).map_err(|e| e.to_string())?);
    write_if_changed(&path, &serde_json::to_string_pretty(&settings_value).map_err(|e| e.to_string())?)?;
    cachefile::set_session_values(session_value)
}

#[tauri::command]
async fn api_request(
    server_url: String,
    method: String,
    path: String,
    token: Option<String>,
    body: Option<serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let address = server_url.trim();
    let address = if address.contains("://") {
        address.to_owned()
    } else if address.starts_with("localhost") || address.starts_with("127.0.0.1") || address.starts_with("[::1]") {
        format!("http://{address}")
    } else {
        format!("https://{address}")
    };
    let mut base = reqwest::Url::parse(&address).map_err(|_| "invalid_server_url".to_owned())?;
    if !matches!(base.scheme(), "http" | "https") {
        return Err("invalid_server_url".into());
    }
    if !base.path().ends_with('/') {
        base.set_path(&format!("{}/", base.path()));
    }
    if !path.starts_with("api/") {
        return Err("invalid_api_path".into());
    }
    let url = base.join(&path).map_err(|_| "invalid_api_path".to_owned())?;
    let method = reqwest::Method::from_bytes(method.as_bytes()).map_err(|_| "invalid_method".to_owned())?;
    let client = reqwest::Client::builder().timeout(std::time::Duration::from_secs(10)).build().map_err(|e| e.to_string())?;
    let mut request = client.request(method, url);
    if let Some(token) = token.filter(|value| !value.is_empty()) {
        request = request.bearer_auth(token);
    }
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send().await.map_err(|error| {
        diagnostic_log(format!("network: api {path} failed: {}", describe_request_error(&error)));
        error.to_string()
    })?;
    let status = response.status();
    let value = response.json::<serde_json::Value>().await.unwrap_or(serde_json::Value::Null);
    if !status.is_success() {
        let code = value.get("error").and_then(|v| v.as_str()).map(str::to_owned).unwrap_or_else(|| format!("http_{}", status.as_u16()));
        let extra = ["attempts", "max", "retryAfter"].iter().filter_map(|key| value.get(*key).map(|v| (key.to_string(), v.clone()))).collect::<serde_json::Map<_, _>>();
        return Err(if extra.is_empty() { code } else { format!("{code}|{}", serde_json::Value::Object(extra)) });
    }
    Ok(value)
}

#[tauri::command]
async fn connect_session(
    app: tauri::AppHandle,
    session: State<'_, SessionState>,
    server_url: String,
    nickname: String,
    token: Option<String>,
    key_sound: String,
    mouse_sound: String,
    pen_sound: String,
    create: bool,
    code: Option<String>,
    random: Option<bool>,
    emoji: Option<String>,
    resume_key: Option<String>,
    ticket: Option<String>,
    gid: Option<String>,
    public: Option<bool>,
    chat: Option<bool>,
    connection_id: u64,
) -> Result<Vec<String>, String> {
    let generation = {
        let mut guard = session.writer.lock().await;
        let generation = session.generation.fetch_add(1, Ordering::Relaxed) + 1;
        if let Some(mut previous) = guard.take() {
            let _ = previous.send(Message::Close(None)).await;
        }
        generation
    };
    let mut address = reqwest::Url::parse(&if server_url.contains("://") { server_url.clone() } else { format!("https://{server_url}") })
        .map_err(|_| "invalid_server_url".to_owned())?;
    let socket_scheme = match address.scheme() {
        "https" => "wss",
        "http" => "ws",
        _ => return Err("invalid_server_url".into()),
    };
    address.set_scheme(socket_scheme).map_err(|_| "invalid_server_url".to_owned())?;
    let base_path = address.path().trim_end_matches('/');
    address.set_path(&format!("{base_path}/ws"));
    address.set_query(None);
    address.query_pairs_mut().append_pair("nick", &nickname);

    let mut request = address.as_str().into_client_request().map_err(|e| e.to_string())?;
    if let Some(token) = token.filter(|value| !value.is_empty()) {
        let value = format!("Bearer {token}");
        request.headers_mut().insert(AUTHORIZATION, value.parse().map_err(|_| "invalid_token".to_owned())?);
    }
    // 두 형식을 함께 제안한다. 옛 서버는 v1만 알아서 v1을 고르고, 새 서버는 v2를 고른다. (제안했는데 하나도 고르지 않으면 연결이 실패하므로 v1도 함께 넣는다)
    request.headers_mut().insert(SEC_WEBSOCKET_PROTOCOL, "cloudroom-v2, cloudroom-v1".parse().map_err(|_| "invalid_protocol".to_owned())?);

    let (stream, response) = tokio::time::timeout(std::time::Duration::from_secs(15), tokio_tungstenite::connect_async_with_config(request, None, true))
        .await.map_err(|_| "websocket_timeout".to_owned())?
        .map_err(|e| match e {
            tokio_tungstenite::tungstenite::Error::Http(response) => format!("websocket_http_{}", response.status().as_u16()),
            other => format!("websocket_connect: {other}"),
        })?;
    // 서버가 고른 형식. v2를 골랐으면 입력 프레임에서 세기를 빼고 주고받는다.
    let compact = response.headers().get(SEC_WEBSOCKET_PROTOCOL).is_some_and(|protocol| protocol.as_bytes() == b"cloudroom-v2");
    let (mut writer, mut reader) = stream.split();
    // 이모지(자리비움 여부)와 소리 팩은 Rust의 상태로 정한다. 화면이 넘긴 값은 아직 Rust에 상태가 없을 때만 쓴다.
    let sounds = soundcore::current_sounds_message().unwrap_or_else(|| serde_json::json!({"t":"sounds", "key":key_sound, "mouse":mouse_sound, "pen":pen_sound, "emoji":emoji}).to_string());
    writer.send(Message::Text(sounds.into())).await.map_err(|e| format!("websocket_send: {e}"))?;
    let control = if let Some(key) = resume_key.filter(|value| !value.is_empty()) { serde_json::json!({"t":"resume", "code":code, "key":key, "ticket":ticket, "gid":gid}) } else if random.unwrap_or(false) { serde_json::json!({"t":"join_random", "gid":gid}) } else if create { serde_json::json!({"t":"create", "public":public.unwrap_or(false), "chat":chat.unwrap_or(false), "gid":gid}) } else { serde_json::json!({"t":"join", "code":code, "gid":gid}) };
    writer.send(Message::Text(control.to_string().into())).await.map_err(|e| format!("websocket_send: {e}"))?;
    // Return the joined response and its new return key together. The UI must not
    // allow leaving before the key that owns the newly occupied seat is known.
    let initial_messages = tokio::time::timeout(std::time::Duration::from_secs(15), async {
        let mut messages = Vec::new();
        let mut awaiting_resume = false;
        loop {
            match reader.next().await {
                Some(Ok(Message::Text(text))) => {
                    let kind = serde_json::from_str::<serde_json::Value>(&text).ok()
                        .and_then(|value| value.get("t").and_then(serde_json::Value::as_str).map(str::to_owned));
                    if messages.is_empty() { awaiting_resume = kind.as_deref() == Some("joined"); }
                    messages.push(text.to_string());
                    if !awaiting_resume || kind.as_deref() == Some("resume") { return Ok(messages); }
                }
                Some(Ok(Message::Close(frame))) => {
                    let reason = frame.map(|close| format!("{} ({})", close.reason, close.code)).unwrap_or_else(|| "closed".into());
                    return Err(format!("websocket_closed_before_join: {reason}"));
                }
                Some(Err(error)) => return Err(format!("websocket_receive: {error}")),
                None => return Err("websocket_closed_before_join".to_owned()),
                _ => {}
            }
        }
    })
    .await
    .map_err(|_| "websocket_join_timeout".to_owned())??;
    // 입장 응답(joined)은 여기서 먼저 읽히므로 읽기 루프를 거치지 않는다. 숨겨진 동안 받은 채팅을 저장할 때 쓸 구름 코드를 여기서 기억한다.
    for text in &initial_messages { remember_room(text); }
    let initial_messages: Vec<String> = initial_messages.iter().map(|text| cachefile::attach_history(text)).collect();
    {
        let mut guard = session.writer.lock().await;
        if session.generation.load(Ordering::Relaxed) != generation {
            let _ = writer.send(Message::Close(None)).await;
            return Err("session_cancelled".into());
        }
        *guard = Some(writer);
        COMPACT_EVENTS.store(compact, Ordering::Relaxed);
        clear_pending_messages();
    }

    let app_for_reader = app.clone();
    tauri::async_runtime::spawn(async move {
        let mut close_reason = "closed".to_owned();
        while let Some(frame) = reader.next().await {
            if app_for_reader.state::<SessionState>().generation.load(Ordering::Relaxed) != generation { break; }
            match frame {
                Ok(Message::Text(text)) => {
                    // 채팅 알림음과 입장 알림음은 Rust가 바로 재생하고, JS에는 화면 갱신용으로만 알린다.
                    let notified = soundcore::on_session_text(&app_for_reader, text.as_str());
                    remember_room(text.as_str());
                    cachefile::record_chat(&current_room(), text.as_str());
                    let deferrable = deferrable_message(text.as_str());
                    let toasted = alert_hidden_chat(&app_for_reader, text.as_str());
                    deliver_session_message(&app_for_reader, serde_json::json!({"connectionId":connection_id, "text":text.to_string(), "notified":notified, "toasted":toasted}), deferrable);
                }
                Ok(Message::Binary(data)) => {
                    let data = if compact { expand_compact_events(&data) } else { data.to_vec() };
                    // 다른 참가자의 입력 소리는 Rust가 바로 재생하고, JS에는 화면 표시용으로만 알린다.
                    let played = soundcore::on_session_binary(&app_for_reader, &data);
                    // 소리를 Rust가 이미 재생했고 창이 보이지 않으면, 화면 표시용 이벤트로 WebView를 깨울 필요가 없다.
                    if played && !window_shown() { continue; }
                    let _ = app_for_reader.emit("session-binary", serde_json::json!({"connectionId":connection_id, "data":data, "played":played}));
                }
                Ok(Message::Close(frame)) => {
                    close_reason = frame.map(|close| format!("{} ({})", close.reason, close.code)).unwrap_or_else(|| "closed".into());
                    diagnostic_log(format!("session socket: server close frame: {close_reason}"));
                    break;
                }
                Err(error) => {
                    close_reason = format!("{error}");
                    diagnostic_log(format!("session socket: read error: {close_reason}"));
                    break;
                }
                _ => {}
            }
        }
        let state = app_for_reader.state::<SessionState>();
        let mut guard = state.writer.lock().await;
        if state.generation.load(Ordering::Relaxed) == generation {
            soundcore::reset_session();
            cachefile::mark_left(&current_room());
            flush_pending_messages(&app_for_reader);
            diagnostic_log(format!("session socket closed: {close_reason}"));
            let _ = app_for_reader.emit("session-closed", serde_json::json!({"connectionId":connection_id, "reason":close_reason}));
            *guard = None;
        }
    });
    let app_for_ping = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(20)).await;
            let state = app_for_ping.state::<SessionState>();
            if state.generation.load(Ordering::Relaxed) != generation { break; }
            let mut guard = state.writer.lock().await;
            if state.generation.load(Ordering::Relaxed) != generation { break; }
            let Some(writer) = guard.as_mut() else { break; };
            if let Err(error) = writer.send(Message::Ping(Vec::<u8>::new().into())).await {
                diagnostic_log(format!("session socket: keepalive ping failed: {error}"));
                break;
            }
        }
    });
    let _ = response;
    diagnostic_log("session socket connected");
    Ok(initial_messages)
}

#[tauri::command]
async fn send_session_text(session: State<'_, SessionState>, text: String) -> Result<(), String> {
    let mut guard = session.writer.lock().await;
    let writer = guard.as_mut().ok_or_else(|| "session_not_connected".to_owned())?;
    writer.send(Message::Text(text.into())).await.map_err(|e| format!("websocket_send: {e}"))
}

#[tauri::command]
async fn send_session_binary(session: State<'_, SessionState>, data: Vec<u8>) -> Result<(), String> {
    let mut guard = session.writer.lock().await;
    let writer = guard.as_mut().ok_or_else(|| "session_not_connected".to_owned())?;
    writer.send(Message::Binary(wire_client_events(data).into())).await.map_err(|e| format!("websocket_send: {e}"))
}

// Rust가 직접 서버로 보내는 텍스트 메시지. 연결되어 있지 않으면 조용히 무시한다.
pub(crate) async fn send_text(app: &tauri::AppHandle, text: String) {
    let session = app.state::<SessionState>();
    let mut guard = session.writer.lock().await;
    if let Some(writer) = guard.as_mut() {
        let _ = writer.send(Message::Text(text.into())).await;
    }
}

// Rust가 직접 서버로 보내는 입력 이벤트. 연결되어 있지 않으면 조용히 무시한다.
pub(crate) async fn send_binary(app: &tauri::AppHandle, data: Vec<u8>) {
    let session = app.state::<SessionState>();
    let mut guard = session.writer.lock().await;
    if let Some(writer) = guard.as_mut() {
        let _ = writer.send(Message::Binary(wire_client_events(data).into())).await;
    }
}

#[tauri::command]
async fn disconnect_session(session: State<'_, SessionState>, leave: Option<bool>) -> Result<(), String> {
    let mut guard = session.writer.lock().await;
    session.generation.fetch_add(1, Ordering::Relaxed);
    if let Some(mut writer) = guard.take() {
        cachefile::mark_left(&current_room());
        if leave.unwrap_or(false) {
            let _ = writer.send(Message::Text("{\"t\":\"leave\"}".into())).await;
        }
        writer.send(Message::Close(None)).await.map_err(|e| format!("websocket_send: {e}"))?;
    }
    Ok(())
}

#[tauri::command]
fn app_version() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct BuildInfo {
    hash: String,
    commit_time: Option<u64>,
    built_at: Option<u64>,
}

// 개발 빌드(npm run build:dev)에서만 있는 git 해시, 커밋 시각, 빌드 시각(초). 정식 빌드에서는 None이다.
#[tauri::command]
fn app_build() -> Option<BuildInfo> {
    let hash = option_env!("CLOUDROOM_BUILD_HASH")?.to_owned();
    let seconds = |value: Option<&str>| value.and_then(|text| text.parse().ok());
    Some(BuildInfo { hash, commit_time: seconds(option_env!("CLOUDROOM_BUILD_COMMIT_TIME")), built_at: seconds(option_env!("CLOUDROOM_BUILD_TIME")) })
}

// 창 아이콘은 기본으로 큰 그림 하나를 줄여서 쓰기 때문에 작업 관리자 같은 곳의 작은 아이콘이 뭉개진다.
// 실행 파일에 들어 있는 아이콘에서 시스템이 쓰는 작은/큰 크기의 그림을 직접 꺼내 창에 지정한다.
#[cfg(windows)]
fn set_window_icons(hwnd: windows_sys::Win32::Foundation::HWND) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::{Shell::ExtractIconExW, WindowsAndMessaging::SendMessageW};
    const WM_SETICON: u32 = 0x0080;
    let Ok(exe) = std::env::current_exe() else { return };
    let path: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
    let (mut large, mut small) = (std::ptr::null_mut(), std::ptr::null_mut());
    unsafe {
        ExtractIconExW(path.as_ptr(), 0, &mut large, &mut small, 1);
        if !small.is_null() { SendMessageW(hwnd, WM_SETICON, 0, small as isize); }
        if !large.is_null() { SendMessageW(hwnd, WM_SETICON, 1, large as isize); }
    }
}

// 개발 빌드(npm run build:dev)는 업데이트 확인과 자동 업데이트를 하지 않는다.
fn is_dev_build() -> bool {
    option_env!("CLOUDROOM_BUILD_HASH").is_some()
}

#[tauri::command]
async fn check_update(server_url: String) -> Result<Option<updater::UpdateInfo>, String> {
    if is_dev_build() { return Ok(None); }
    updater::check(&server_url, env!("CARGO_PKG_VERSION")).await
}

// 화면(JS)이 업데이트 팝업을 그리는 데 쓰는 상태. 시작할 때 Rust가 정하고, 화면은 준비되면 읽어 가거나 이벤트로 받는다.
//   status: "downloading"(받는 중) 또는 "error"(실패, 다시 시도 가능)
static UPDATE_STATE: std::sync::Mutex<Option<serde_json::Value>> = std::sync::Mutex::new(None);

fn emit_update_state(app: &tauri::AppHandle, status: &str, info: &updater::UpdateInfo, error: Option<&str>) {
    let state = serde_json::json!({ "status": status, "info": info, "error": error });
    if let Ok(mut guard) = UPDATE_STATE.lock() { *guard = Some(state.clone()); }
    let _ = app.emit("update-state", state);
}

#[tauri::command]
fn update_state() -> Option<serde_json::Value> {
    UPDATE_STATE.lock().ok().and_then(|guard| guard.clone())
}

// 앱을 켤 때: 서버에 더 높은 버전이 있으면 자동으로 받아 설치한다. (정식 빌드만)
// 설치 프로그램이 업데이트에 실패해 이전 버전을 다시 켠 경우(--update-failed)에는 자동으로 하지 않고, 재시도 팝업만 띄운다.
// 받는 데 실패해도 이전 버전이 계속 실행 중이므로 같은 팝업을 띄운다.
async fn startup_update(app: &tauri::AppHandle) -> Option<updater::UpdateInfo> {
    if is_dev_build() { return None; }
    let server_url = load_settings().server_url;
    let info = match updater::check(&server_url, env!("CARGO_PKG_VERSION")).await {
        Ok(info) => info?,
        Err(error) => { diagnostic_log(format!("startup update check failed: {error}")); return None; }
    };
    if std::env::args().any(|argument| argument == "--update-failed") {
        diagnostic_log(format!("previous update failed; waiting for retry: {}", info.version));
        emit_update_state(app, "error", &info, Some("update_failed"));
        return Some(info);
    }
    diagnostic_log(format!("startup update: {}", info.version));
    emit_update_state(app, "downloading", &info, None);
    if let Err(error) = download_and_install(app, &info).await {
        emit_update_state(app, "error", &info, Some(&error));
    }
    Some(info)
}

#[tauri::command]
async fn apply_update(app: tauri::AppHandle, info: updater::UpdateInfo) -> Result<(), String> {
    download_and_install(&app, &info).await
}

async fn download_and_install(app: &tauri::AppHandle, info: &updater::UpdateInfo) -> Result<(), String> {
    let staging = updater::staging_path(&info.url)?;
    let emitter = app.clone();
    let downloaded = updater::download(info, &staging, move |received, total| {
        let _ = emitter.emit("update-progress", serde_json::json!({ "received": received, "total": total }));
    })
    .await;
    if let Err(error) = downloaded {
        let _ = fs::remove_file(&staging);
        diagnostic_log(format!("update download failed: {error}"));
        return Err(error);
    }
    if let Err(error) = updater::run_installer(&staging) {
        diagnostic_log(format!("update installer failed: {error}"));
        return Err(error);
    }
    diagnostic_log(format!("update installer started: {}", info.version));
    app.exit(0);
    Ok(())
}

// macOS Input Monitoring: without it the global hook only hears mouse and modifier keys.
#[tauri::command]
fn input_access() -> bool {
    #[cfg(target_os = "macos")]
    return macos_input::has_input_access();
    #[cfg(not(target_os = "macos"))]
    true
}

// 설정 창의 "개발자 도구" 버튼. 빌드 해시가 보이는 개발용 빌드에서만 버튼이 나온다.
#[tauri::command]
fn open_devtools(window: tauri::WebviewWindow) {
    // 빌드 해시가 없는 정식 배포 빌드에서는 호출돼도 열지 않는다.
    if app_build().is_some() {
        window.open_devtools();
    }
}

// macOS가 입력 모니터링 답을 아직 기록하지 않았을 때만 시스템 프롬프트를 띄울 수 있다.
// 한 번 답한 뒤에는 요청해도 아무 일도 없으므로, 그때는 시스템 설정의 입력 모니터링 화면을 직접 연다.
// 허용 직후에는 입력 감지 스레드가 알아서 이어받는다. 반환값은 요청 뒤 권한 상태다.
#[tauri::command]
async fn request_input_access(app: tauri::AppHandle, open_settings: bool) -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    {
        if macos_input::has_input_access() {
            return Ok(true);
        }
        if macos_input::can_prompt_input_access() {
            // The system prompt is only shown when requested from the main thread.
            let (tx, rx) = std::sync::mpsc::channel();
            app.run_on_main_thread(move || { let _ = tx.send(macos_input::request_input_access()); }).map_err(|e| e.to_string())?;
            let granted = tauri::async_runtime::spawn_blocking(move || rx.recv().unwrap_or(false)).await.unwrap_or(false);
            diagnostic_log(format!("macOS Input Monitoring prompt requested; granted={granted}"));
            return Ok(granted);
        }
        if open_settings {
            diagnostic_log("macOS Input Monitoring already answered; opening System Settings");
            std::process::Command::new("open")
                .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_ListenEvent")
                .spawn()
                .map_err(|e| e.to_string())?;
        }
        Ok(false)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (app, open_settings);
        Ok(true)
    }
}

#[tauri::command]
fn set_minimize_to_tray(app: tauri::AppHandle, enabled: bool) {
    MINIMIZE_TO_TRAY.store(enabled, Ordering::Relaxed);
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || set_tray_visible(&handle, enabled));
}

// 채팅 알림 아이콘(이모지 PNG)은 화면(JS)이 한 번 만들어 저장해 두고, Rust는 이모지 ID로 그 파일을 찾아 쓴다.
// 그래서 WebView가 잠들어 있어도 알림에 보낸 사람의 아바타를 붙일 수 있다.
// 다시 만들 수 있는 파일(알림 아이콘)은 앱 폴더 바로 아래가 아니라 cache 폴더에 둔다. 지워도 앱이 다시 만든다.
fn cache_dir() -> Option<PathBuf> {
    directories::BaseDirs::new().map(|dirs| dirs.data_local_dir().join("Cloudroom").join("cache"))
}

// 예전 버전이 앱 폴더 바로 아래에 만들던 알림 아이콘을 지우고, 채팅 임시 파일은 cache로 옮긴다.
fn remove_legacy_cache_files() {
    let Some(dir) = directories::BaseDirs::new().map(|dirs| dirs.data_local_dir().join("Cloudroom")) else { return };
    // 알림 아이콘은 다시 만들지 않도록 새 위치(cache\emoji_profile)로 옮긴다. 새 위치에 이미 있으면 예전 것을 지운다.
    if let Some(target) = chat_icon_dir() {
        for old in [dir.join("chat-icons"), dir.join("cache").join("chat-icons")] {
            if !old.is_dir() { continue; }
            if !target.exists() {
                if let Some(parent) = target.parent() { let _ = std::fs::create_dir_all(parent); }
                if std::fs::rename(&old, &target).is_ok() { continue; }
            }
            let _ = std::fs::remove_dir_all(&old);
        }
    }
    let _ = std::fs::remove_file(dir.join("toast-icon.png"));
    // 숨겨진 동안 받은 채팅 파일은 지우지 않고 cache 폴더로 옮긴다. (새 위치에 이미 있으면 새 것을 둔다)
    let legacy = dir.join("pending-messages.json");
    if legacy.is_file() {
        match pending_saved_path() {
            Some(target) if !target.exists() => {
                if let Some(parent) = target.parent() { let _ = std::fs::create_dir_all(parent); }
                if std::fs::rename(&legacy, &target).is_err() { let _ = std::fs::remove_file(&legacy); }
            }
            _ => { let _ = std::fs::remove_file(&legacy); }
        }
    }
}

fn chat_icon_dir() -> Option<PathBuf> {
    cache_dir().map(|dir| dir.join("emoji_profile"))
}

fn chat_icon_valid(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn chat_icon_path(emoji: &str) -> Option<PathBuf> {
    if !chat_icon_valid(emoji) { return None; }
    chat_icon_dir().map(|dir| dir.join(format!("{emoji}.png"))).filter(|path| path.is_file())
}

// 아직 저장되지 않은 이모지 ID만 돌려준다.
#[tauri::command]
fn missing_chat_icons(ids: Vec<String>) -> Vec<String> {
    ids.into_iter().filter(|id| chat_icon_valid(id) && chat_icon_path(id).is_none()).collect()
}

#[tauri::command]
fn save_chat_icon(id: String, png: Vec<u8>) {
    if !chat_icon_valid(&id) || png.is_empty() || png.len() > 1 << 20 { return; }
    let Some(dir) = chat_icon_dir() else { return };
    if fs::create_dir_all(&dir).is_ok() {
        let _ = fs::write(dir.join(format!("{id}.png")), png);
    }
}

// 채팅 알림을 알림 센터에 띄운다.
fn notify_chat(app: &tauri::AppHandle, title: &str, body: &str, emoji: &str) {
    let icon = chat_icon_path(emoji);
    #[cfg(windows)]
    {
        let _ = app;
        show_windows_toast(title, body, icon);
    }
    #[cfg(target_os = "macos")]
    show_mac_notification(app, title, body, icon);
    #[cfg(not(any(windows, target_os = "macos")))]
    show_plugin_notification(app, title, body, icon);
}

#[tauri::command]
fn show_chat_notification(app: tauri::AppHandle, title: String, body: String, emoji: Option<String>) {
    notify_chat(&app, &title, &body, emoji.as_deref().unwrap_or(""));
}

// 창이 보이지 않아 WebView가 채팅을 받지 못하는 동안, Rust가 직접 알림을 띄우고 작업표시줄을 점멸한다.
// 처리했으면 true. (이후 창이 보일 때 화면이 같은 알림을 또 띄우지 않도록 알려 준다)
fn alert_hidden_chat(app: &tauri::AppHandle, text: &str) -> bool {
    if window_shown() { return false; }
    let Some((nick, body, emoji)) = soundcore::chat_alert(text) else { return false };
    if CHAT_TRAY_NOTIFY.load(Ordering::Relaxed) {
        notify_chat(app, &nick, &body, &emoji);
    }
    #[cfg(not(target_os = "macos"))]
    if CHAT_TASKBAR_FLASH.load(Ordering::Relaxed) {
        flash_taskbar(app.clone(), true);
    }
    true
}

#[tauri::command]
fn set_chat_alerts(tray: bool, flash: bool) {
    CHAT_TRAY_NOTIFY.store(tray, Ordering::Relaxed);
    CHAT_TASKBAR_FLASH.store(flash, Ordering::Relaxed);
}


#[cfg(windows)]
const TOAST_APP_ID: &str = "com.cloudroom.desktop";

// 알림에 앱 이름과 아이콘이 나오려면 AppUserModelID가 등록되어 있어야 한다. 등록하지 않으면 PowerShell로 표시된다.
// 설치 여부와 상관없이 되도록 HKCU에 직접 등록한다.
#[cfg(windows)]
fn register_toast_app_id() {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW};
    let wide = |text: &std::ffi::OsStr| text.encode_wide().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let Some(dir) = cache_dir() else { return };
    let icon = dir.join("toast-icon.png");
    let up_to_date = std::fs::read(&icon).map(|bytes| bytes == TRAY_ICON_PNG).unwrap_or(false);
    if !up_to_date && (std::fs::create_dir_all(&dir).is_err() || std::fs::write(&icon, TRAY_ICON_PNG).is_err()) {
        return;
    }
    let key = wide(std::ffi::OsStr::new(&format!(r"Software\Classes\AppUserModelId\{TOAST_APP_ID}")));
    for (name, value) in [("DisplayName", std::ffi::OsString::from("Cloudroom")), ("IconUri", icon.into_os_string())] {
        let name = wide(std::ffi::OsStr::new(name));
        let value = wide(&value);
        unsafe {
            RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr(), REG_SZ, value.as_ptr().cast(), (value.len() * 2) as u32);
        }
    }
}

#[cfg(windows)]
fn show_windows_toast(title: &str, body: &str, icon: Option<PathBuf>) {
    use tauri_winrt_notification::{IconCrop, Toast};
    register_toast_app_id();
    let mut toast = Toast::new(TOAST_APP_ID).title(title).text1(body);
    if let Some(path) = icon {
        toast = toast.icon(&path, IconCrop::Square, "");
    }
    if let Err(error) = toast.show() {
        diagnostic_log(format!("chat notification failed: {error}"));
    }
}

// macOS는 알림 플러그인이 알림 이미지를 지원하지 않아 notify-rust를 직접 쓴다. 이미지는 알림 오른쪽에 표시된다.
#[cfg(target_os = "macos")]
fn show_mac_notification(app: &tauri::AppHandle, title: &str, body: &str, icon: Option<PathBuf>) {
    let _ = notify_rust::set_application(if tauri::is_dev() { "com.apple.Terminal" } else { app.config().identifier.as_str() });
    let mut notification = notify_rust::Notification::new();
    notification.summary(title).body(body);
    if let Some(path) = icon {
        notification.image_path(&path.to_string_lossy());
    }
    if let Err(error) = notification.show() {
        diagnostic_log(format!("chat notification failed: {error}"));
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn show_plugin_notification(app: &tauri::AppHandle, title: &str, body: &str, icon: Option<PathBuf>) {
    use tauri_plugin_notification::NotificationExt;
    let mut notification = app.notification().builder().title(title).body(body);
    if let Some(path) = icon {
        notification = notification.icon(path.to_string_lossy().into_owned());
    }
    if let Err(error) = notification.show() {
        diagnostic_log(format!("chat notification failed: {error}"));
    }
}

// 알림 센터에 남은 채팅 알림을 모두 지운다. 읽지 않은 메시지를 다 읽었을 때 부른다.
#[tauri::command]
fn clear_chat_notifications() {
    #[cfg(target_os = "macos")]
    macos_window::remove_delivered_notifications();
    #[cfg(windows)]
    {
        use windows::{UI::Notifications::ToastNotificationManager, core::HSTRING};
        if let Err(error) = ToastNotificationManager::History().and_then(|history| history.ClearWithId(&HSTRING::from(TOAST_APP_ID))) {
            diagnostic_log(format!("clear chat notifications failed: {error}"));
        }
    }
}

// 시스템(로그인)과 함께 시작. 이때는 "--minimized"로 실행되어 최소화된 채로 시작한다.
#[tauri::command]
fn set_start_with_system(app: tauri::AppHandle, enabled: bool) -> Result<(), String> {
    use tauri_plugin_autostart::ManagerExt;
    let launcher = app.autolaunch();
    let result = if enabled { launcher.enable() } else { launcher.disable() };
    result.map_err(|error| {
        diagnostic_log(format!("start with system failed: {error}"));
        error.to_string()
    })
}

// 시스템과 함께 자동 실행했을 때: 트레이(메뉴 막대)가 있으면 숨기고, 없으면 작업표시줄로 최소화한다.
fn start_minimized<R: tauri::Runtime>(app: &tauri::AppHandle<R>, to_tray: bool) {
    let Some(window) = app.get_webview_window("main") else { return };
    if to_tray || cfg!(target_os = "macos") {
        let _ = window.hide();
    } else {
        let _ = window.minimize();
    }
    WINDOW_SHOWN.store(false, Ordering::Relaxed);
    // macOS: "앱을 닫으면 메뉴 막대에서만 표시"를 켰을 때만 Dock 아이콘도 숨긴다. (닫기 동작과 같은 규칙)
    if MENU_BAR_ONLY_ON_CLOSE.load(Ordering::Relaxed) && to_tray {
        set_dock_visible(app, false);
    }
    if SLEEP_ON_MINIMIZE.load(Ordering::Relaxed) {
        apply_webview_memory(app, true);
    }
}

// 작업표시줄(Dock) 아이콘을 깜박인다. 창이 앞으로 오면 시스템이 알아서 멈추고, 끄면 바로 멈춘다.
#[tauri::command]
fn flash_taskbar(app: tauri::AppHandle, on: bool) {
    if let Some(window) = app.get_webview_window("main") {
        // Windows: 창 제목 표시줄은 건드리지 않고 작업표시줄 버튼만 점멸한다(창이 앞으로 오면 멈춘다).
        #[cfg(windows)]
        if let Ok(hwnd) = window.hwnd() {
            use windows_sys::Win32::UI::WindowsAndMessaging::{FlashWindowEx, FLASHWINFO, FLASHW_STOP, FLASHW_TIMERNOFG, FLASHW_TRAY};
            let info = FLASHWINFO { cbSize: std::mem::size_of::<FLASHWINFO>() as u32, hwnd: hwnd.0 as _, dwFlags: if on { FLASHW_TRAY | FLASHW_TIMERNOFG } else { FLASHW_STOP }, uCount: u32::MAX, dwTimeout: 0 };
            unsafe { FlashWindowEx(&info) };
            return;
        }
        let kind = if on { Some(tauri::UserAttentionType::Critical) } else { None };
        let _ = window.request_user_attention(kind);
    }
}

#[tauri::command]
fn set_split_clicks(kinds: Vec<u8>) {
    input::set_split_clicks(kinds);
}

#[tauri::command]
fn set_menu_bar_only_on_close(app: tauri::AppHandle, enabled: bool) {
    MENU_BAR_ONLY_ON_CLOSE.store(enabled, Ordering::Relaxed);
    // 이미 Dock에서 숨겨진 상태라면(창이 숨겨진 동안은 설정 창을 열 수 없으므로 드문 경우) 보이는 창과 맞춘다.
    if !enabled {
        set_dock_visible(&app, true);
    }
}

// macOS에서 Dock 아이콘(과 앱 메뉴)을 보이거나 숨긴다. 다른 플랫폼에서는 아무 일도 하지 않는다.
#[cfg(target_os = "macos")]
fn set_dock_visible<R: tauri::Runtime>(app: &tauri::AppHandle<R>, visible: bool) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let policy = if visible { tauri::ActivationPolicy::Regular } else { tauri::ActivationPolicy::Accessory };
        let _ = handle.set_activation_policy(policy);
    });
}

#[cfg(not(target_os = "macos"))]
fn set_dock_visible<R: tauri::Runtime>(_app: &tauri::AppHandle<R>, _visible: bool) {}

const TRAY_ID: &str = "main";

// "시스템 트레이에 최소화"(macOS는 "메뉴 막대에서 보기")를 켠 동안에만 트레이 아이콘을 둔다.
fn set_tray_visible<R: tauri::Runtime>(app: &tauri::AppHandle<R>, visible: bool) {
    if !visible {
        let _ = app.remove_tray_by_id(TRAY_ID);
        return;
    }
    if app.tray_by_id(TRAY_ID).is_some() {
        return;
    }
    if let Err(error) = build_tray(app) {
        diagnostic_log(format!("tray icon failed: {error}"));
    }
}

// 트레이 아이콘. macOS 메뉴 막대에는 흰색 구름 모양(투명 배경)을 템플릿 이미지로 쓴다. 높이 18pt로 줄여 보이므로 높이 36px(@2x)가 알맞다.
#[cfg(target_os = "macos")]
const TRAY_ICON_PNG: &[u8] = include_bytes!("../../assets/cloud_menubar.png");
#[cfg(not(target_os = "macos"))]
const TRAY_ICON_PNG: &[u8] = include_bytes!("../../assets/icon/cloudroom-icon.png");

fn build_tray<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Result<(), Box<dyn std::error::Error>> {
    let exit = tauri::menu::MenuItem::with_id(app, "exit", "Cloudroom 종료", true, None::<&str>)?;
    let menu = tauri::menu::Menu::with_items(app, &[&exit])?;
    let decoder = png::Decoder::new(std::io::Cursor::new(TRAY_ICON_PNG));
    let mut reader = decoder.read_info()?;
    let buffer_size = reader.output_buffer_size().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "icon PNG is too large"))?;
    let mut rgba = vec![0; buffer_size];
    let frame = reader.next_frame(&mut rgba)?;
    if frame.color_type != png::ColorType::Rgba {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "tray icon must be RGBA PNG").into());
    }
    rgba.truncate(frame.buffer_size());
    let icon = tauri::image::Image::new_owned(rgba, frame.width, frame.height);
    tauri::tray::TrayIconBuilder::with_id(TRAY_ID)
        .icon(icon)
        .tooltip("Cloudroom")
        .icon_as_template(cfg!(target_os = "macos"))
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| {
            if event.id().as_ref() == "exit" {
                app.exit(0);
            }
        })
        .on_tray_icon_event(|tray, event| {
            if let tauri::tray::TrayIconEvent::Click { button: tauri::tray::MouseButton::Left, .. } = event {
                show_main_window(tray.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

#[tauri::command]
fn set_sleep_on_minimize(app: tauri::AppHandle, enabled: bool) {
    SLEEP_ON_MINIMIZE.store(enabled, Ordering::Relaxed);
    if !enabled {
        // 옵션을 끄는 순간 Low 상태로 남아 있지 않도록 되돌린다.
        apply_webview_memory(&app, false);
    }
}

// 창이 트레이로 숨겨진 동안 WebView2가 쓰는 메모리를 줄인다(low=true).
// 창을 다시 보이기 전에 Normal로 되돌린다(low=false). 페이지와 자바스크립트는 멈추지 않는다.
// WebView2 런타임이 이 기능(ICoreWebView2_19)을 지원하지 않으면 조용히 건너뛴다.
#[cfg(windows)]
fn set_webview_memory_low<R: tauri::Runtime>(app: &tauri::AppHandle<R>, low: bool) {
    let Some(window) = app.get_webview_window("main") else { return };
    let _ = window.with_webview(move |webview| {
        use webview2_com::Microsoft::Web::WebView2::Win32::{
            COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL, ICoreWebView2_19,
        };
        use windows_core::Interface;
        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else { return };
            let Ok(core19) = core.cast::<ICoreWebView2_19>() else { return };
            let level = if low { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW } else { COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL };
            let _ = core19.SetMemoryUsageTargetLevel(level);
        }
    });
}

#[cfg(not(windows))]
fn set_webview_memory_low<R: tauri::Runtime>(_app: &tauri::AppHandle<R>, _low: bool) {}

// WebView2 프로세스가 끝나거나 바뀌면 화면이 흰색으로 남을 수 있다. (예: WebView2 런타임 자동 업데이트, 브라우저/렌더러 프로세스 종료)
// 원인을 로그로 남기고, 렌더러가 끝나면 화면을 다시 불러오고, 브라우저 프로세스가 끝나면 앱을 다시 실행한다.
#[cfg(windows)]
fn watch_webview_failures(app: &tauri::AppHandle) {
    let Some(window) = app.get_webview_window("main") else { return };
    let handle = app.clone();
    let _ = window.with_webview(move |webview| {
        use webview2_com::Microsoft::Web::WebView2::Win32::COREWEBVIEW2_PROCESS_FAILED_KIND;
        unsafe {
            let Ok(core) = webview.controller().CoreWebView2() else { return };
            let handler = webview2_com::ProcessFailedEventHandler::create(Box::new(move |sender, args| {
                let mut kind = COREWEBVIEW2_PROCESS_FAILED_KIND::default();
                if let Some(args) = args { let _ = args.ProcessFailedKind(&mut kind); }
                diagnostic_log(format!("webview process failed: kind={}", kind.0));
                match kind.0 {
                    // 브라우저 프로세스가 끝났다: 화면을 되살릴 수 없으므로 앱을 다시 실행한다.
                    0 => relaunch_app(&handle),
                    // 렌더러가 끝났다: 화면을 다시 불러온다.
                    1 | 3 => { if let Some(sender) = sender { let _ = sender.Reload(); } }
                    _ => {}
                }
                Ok(())
            }));
            let mut token = std::mem::zeroed();
            let _ = core.add_ProcessFailed(&handler, &mut token);
        }
    });
}

static APP_STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

// 새 인스턴스는 이전 인스턴스가 끝날 때까지 잠깐 기다린 뒤 시작한다. (단일 인스턴스 검사에 걸리지 않도록)
#[cfg(windows)]
fn relaunch_app(app: &tauri::AppHandle) {
    // 다시 실행한 지 얼마 안 되어 또 실패하면 무한히 반복하지 않는다.
    let started = *APP_STARTED.get_or_init(std::time::Instant::now);
    if std::env::args().any(|argument| argument == "--relaunch") && started.elapsed() < std::time::Duration::from_secs(30) {
        diagnostic_log("webview browser process failed again right after relaunch; not relaunching");
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        let _ = std::process::Command::new(exe).arg("--relaunch").spawn();
    }
    app.exit(0);
}

// 지금 상태와 다를 때만 WebView2 메모리 모드를 바꾼다.
// 창 크기를 조절하는 동안에는 Resized 이벤트가 계속 오기 때문에 매번 호출하지 않도록 상태를 기억한다.
fn apply_webview_memory<R: tauri::Runtime>(app: &tauri::AppHandle<R>, low: bool) {
    if WEBVIEW_LOW.swap(low, Ordering::Relaxed) != low {
        set_webview_memory_low(app, low);
    }
}

// 창이 최소화되면 Low, 보이는 상태로 돌아오면 Normal로 맞춘다.
// 트레이로 숨겨진 창(보이지 않는 창)은 건드리지 않는다. 그 상태는 CloseRequested와 show_main_window가 관리한다.
fn sync_memory_level<R: tauri::Runtime>(window: &tauri::Window<R>) {
    let app = window.app_handle();
    // macOS는 창 delegate 알림(macos_window::observe_visibility)이 보임 여부를 정하므로 여기서는 건드리지 않는다.
    #[cfg(not(target_os = "macos"))]
    {
        let shown = !window.is_minimized().unwrap_or(false) && window.is_visible().unwrap_or(true);
        WINDOW_SHOWN.store(shown, Ordering::Relaxed);
        if shown { flush_pending_messages(app); }
    }
    if window.is_minimized().unwrap_or(false) {
        if SLEEP_ON_MINIMIZE.load(Ordering::Relaxed) {
            apply_webview_memory(app, true);
        }
    } else if window.is_visible().unwrap_or(true) {
        apply_webview_memory(app, false);
    }
}

// 숨겨졌거나 최소화된 창을 다시 보인다. 보이기 전에 메모리 모드를 Normal로 되돌린다.
fn show_main_window<R: tauri::Runtime>(app: &tauri::AppHandle<R>) {
    if let Some(window) = app.get_webview_window("main") {
        WINDOW_SHOWN.store(true, Ordering::Relaxed);
        flush_pending_messages(app);
        apply_webview_memory(app, false);
        // 메뉴 막대에서만 표시 중이었다면 Dock 아이콘을 먼저 되살린 뒤 창을 앞으로 가져온다.
        set_dock_visible(app, true);
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

// 서버 연결 확인(10초마다)과 업데이트 확인(3시간마다)은 Rust가 하고, 알릴 일이 생겼을 때만 WebView에 이벤트를 보낸다.
//  - server-unreachable: 서버가 연속 2번 이상 응답하지 않을 때(그 뒤로 30초마다 다시 알림)
//  - update-info: 새 업데이트가 있거나 업데이트 정보가 바뀌었을 때
async fn background_checks(app: tauri::AppHandle) {
    let mut failures = 0u32;
    let mut ticks = 0u64;
    let mut announced: Option<updater::UpdateInfo> = startup_update(&app).await;
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
        ticks += 1;
        // 서버 주소는 화면(JS)이 시작할 때 알려 준다.
        let Some(server_url) = soundcore::server_url() else { continue };
        if ping(&server_url).await {
            failures = 0;
            UNREACHABLE_FAILURES.store(0, Ordering::Relaxed);
            UNREACHABLE_PENDING.store(false, Ordering::Relaxed);
        } else {
            failures += 1;
            UNREACHABLE_FAILURES.store(failures, Ordering::Relaxed);
            if failures >= 2 && (failures - 2) % 3 == 0 {
                if window_shown() {
                    let _ = app.emit("server-unreachable", serde_json::json!({ "failures": failures }));
                } else {
                    // 보이지 않는 동안에는 WebView를 깨우지 않는다. 창이 보일 때 flush_pending_messages가 알린다.
                    UNREACHABLE_PENDING.store(true, Ordering::Relaxed);
                }
            }
        }
        // 업데이트 확인은 3시간(10초 x 1080)마다. 개발 빌드는 확인하지 않는다.
        if ticks % 1080 == 0 && !is_dev_build() {
            match updater::check(&server_url, env!("CARGO_PKG_VERSION")).await {
                Ok(Some(info)) => {
                    let changed = announced.as_ref().is_none_or(|old| old.version != info.version || old.sha256 != info.sha256 || old.url != info.url);
                    if changed {
                        let _ = app.emit("update-info", &info);
                        announced = Some(info);
                    }
                }
                Ok(None) => {}
                Err(error) => diagnostic_log(format!("update check failed: {error}")),
            }
        }
    }
}

pub fn run() {
    let _ = APP_STARTED.set(std::time::Instant::now());
    // 앱이 스스로 다시 실행한 경우, 이전 인스턴스가 끝날 때까지 기다린다.
    if std::env::args().any(|argument| argument == "--relaunch") {
        std::thread::sleep(std::time::Duration::from_millis(1500));
    }
    migrate_settings_location();
    remove_legacy_cache_files();

    updater::startup_housekeeping();
    let startup_settings = load_settings();
    LOGGING_ENABLED.store(startup_settings.log_enabled, Ordering::Relaxed);
    INPUT_LOGGING_ENABLED.store(startup_settings.input_log_enabled, Ordering::Relaxed);
    SLEEP_ON_MINIMIZE.store(startup_settings.sleep_on_minimize, Ordering::Relaxed);
    CHAT_TRAY_NOTIFY.store(startup_settings.chat_tray_notify, Ordering::Relaxed);
    CHAT_TASKBAR_FLASH.store(startup_settings.chat_taskbar_flash, Ordering::Relaxed);
    let startup_tray = startup_settings.minimize_to_tray;
    MINIMIZE_TO_TRAY.store(startup_tray, Ordering::Relaxed);
    MENU_BAR_ONLY_ON_CLOSE.store(startup_settings.menu_bar_only_on_close, Ordering::Relaxed);
    RANDOM_ALPHA_ROWS.store(startup_settings.random_alpha_rows, Ordering::Relaxed);
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            show_main_window(app);
        }))
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec!["--minimized"])))
        .manage(SessionState::default())
        .manage(audio::AudioEngine::new())
        .invoke_handler(tauri::generate_handler![soundcore::set_sound_catalog, soundcore::set_sound_state, load_settings, save_settings, api_request, set_minimize_to_tray, cachefile::clear_chat_cache, cachefile::import_chat_cache, show_chat_notification, missing_chat_icons, save_chat_icon, set_chat_alerts, clear_chat_notifications, set_start_with_system, flash_taskbar, set_split_clicks, set_menu_bar_only_on_close, set_sleep_on_minimize, set_random_alpha_rows, set_min_window_size, set_logging, set_input_logging, list_output_devices, set_output_device, play_sound, open_log_folder, open_external_url, ping_server, app_version, app_build, check_update, apply_update, update_state, connect_session, send_session_text, send_session_binary, disconnect_session, write_diagnostic_log, get_diagnostic_log_path, input_access, request_input_access, open_devtools])
        .setup(move |app| {
            diagnostic_log(format!("application started; diagnostic log: {}", diagnostic_log_path().unwrap_or_default().display()));
            input::start(app.handle().clone());
            tauri::async_runtime::spawn(background_checks(app.handle().clone()));
            #[cfg(target_os = "macos")]
            if let Some(window) = app.get_webview_window("main") {
                if let Ok(ns_window) = window.ns_window() {
                    macos_window::restrict(ns_window);
                    // macOS에서는 창이 보이는지를 창 delegate의 최소화/가림 알림으로 정한다. (Resized/Focused로는 최소화, Cmd+H, 가림을 알 수 없다)
                    let visibility_app = app.handle().clone();
                    macos_window::observe_visibility(ns_window, move |shown| {
                        WINDOW_SHOWN.store(shown, Ordering::Relaxed);
                        if shown { flush_pending_messages(&visibility_app); }
                    });
                }
            }
            #[cfg(windows)]
            if let Some(window) = app.get_webview_window("main") {
                if let Ok(hwnd) = window.hwnd() {
                    set_window_icons(hwnd.0 as windows_sys::Win32::Foundation::HWND);
                    watch_webview_failures(app.handle());
                    use windows_sys::Win32::UI::Shell::SetWindowSubclass;
                    let _ = unsafe {
                        SetWindowSubclass(
                            hwnd.0 as windows_sys::Win32::Foundation::HWND,
                            Some(constrain_live_resize),
                            1,
                            0,
                        )
                    };
                    unsafe {
                        input::register_raw_input(
                            hwnd.0 as windows_sys::Win32::Foundation::HWND,
                            app.handle().clone(),
                        );
                    }
                }
            }
            set_tray_visible(app.handle(), startup_tray);
            if std::env::args().any(|argument| argument == "--minimized") {
                start_minimized(app.handle(), startup_tray);
            }
            Ok(())
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                // macOS는 창을 닫아도 앱이 종료되지 않는 것이 표준이므로 항상 창만 숨긴다. (종료는 Cmd+Q나 메뉴 막대 아이콘의 종료)
                // Windows는 "시스템 트레이에 최소화"가 켜져 있을 때만 숨기고, 꺼져 있으면 종료한다.
                if cfg!(target_os = "macos") || MINIMIZE_TO_TRAY.load(Ordering::Relaxed) {
                    api.prevent_close();
                    let _ = window.hide();
                    WINDOW_SHOWN.store(false, Ordering::Relaxed);
                    // Dock 아이콘까지 숨기면 메뉴 막대 아이콘이 다시 여는 유일한 수단이므로, 아이콘이 켜져 있을 때만 숨긴다.
                    if MENU_BAR_ONLY_ON_CLOSE.load(Ordering::Relaxed) && MINIMIZE_TO_TRAY.load(Ordering::Relaxed) {
                        set_dock_visible(window.app_handle(), false);
                    }
                    if SLEEP_ON_MINIMIZE.load(Ordering::Relaxed) {
                        apply_webview_memory(window.app_handle(), true);
                    }
                }
            }
            // Windows에서는 최소화할 때도 Resized가 온다. 복원할 때는 Focused(true)도 함께 확인한다.
            tauri::WindowEvent::Resized(_) | tauri::WindowEvent::Focused(true) => sync_memory_level(window),
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("Cloudroom을 시작하지 못했습니다.")
        .run(|_app, _event| {
            // macOS에서 트레이로 숨긴 뒤 Dock 아이콘을 누르면 Reopen이 온다. 숨겨진 창을 다시 보인다.
            #[cfg(target_os = "macos")]
            if let tauri::RunEvent::Reopen { .. } = _event {
                show_main_window(_app);
            }
        });
}

#[cfg(test)]
mod legacy_notice_tests {
    use super::*;

    #[test]
    fn notice_flags_are_not_written_unless_set_by_an_old_file() {
        let fresh = serde_json::to_value(Preferences::default()).unwrap();
        assert!(fresh.get("chatNoticeSeen").is_none() && fresh.get("publicNoticeSeen").is_none() && fresh.get("pinTipSeen").is_none());
        let old: Preferences = serde_json::from_str(r#"{"chatNoticeSeen":true}"#).unwrap();
        let value = serde_json::to_value(&old).unwrap();
        assert_eq!(value.get("chatNoticeSeen"), Some(&serde_json::Value::Bool(true)));
        assert!(value.get("publicNoticeSeen").is_none());
    }
}

#[cfg(test)]
mod migrate_tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cloudroom-migrate-{}-{}", name, std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn copies_legacy_config_file_and_cleans_empty_dirs() {
        let root = temp("a");
        let legacy = root.join("Roaming").join("Cloudroom").join("Cloudroom").join("config").join("settings.json");
        fs::create_dir_all(legacy.parent().unwrap()).unwrap();
        fs::write(&legacy, "{\"nickname\":\"x\"}").unwrap();
        let new_path = root.join("Local").join("Cloudroom").join("settings.json");
        migrate_settings_file(&new_path, &[legacy.clone()]);
        assert_eq!(fs::read_to_string(&new_path).unwrap(), "{\"nickname\":\"x\"}");
        assert!(!legacy.exists());
        assert!(!root.join("Roaming").join("Cloudroom").exists());
        assert!(root.join("Roaming").exists());
    }

    #[test]
    fn keeps_other_files_and_existing_new_settings() {
        let root = temp("b");
        let legacy = root.join("Roaming").join("Cloudroom").join("Cloudroom").join("config").join("settings.json");
        fs::create_dir_all(legacy.parent().unwrap()).unwrap();
        fs::write(&legacy, "old").unwrap();
        fs::write(legacy.parent().unwrap().join("other.txt"), "keep").unwrap();
        let new_path = root.join("Local").join("Cloudroom").join("settings.json");
        fs::create_dir_all(new_path.parent().unwrap()).unwrap();
        fs::write(&new_path, "new").unwrap();
        migrate_settings_file(&new_path, &[legacy.clone()]);
        assert_eq!(fs::read_to_string(&new_path).unwrap(), "new");
        assert!(legacy.exists());
        let root2 = temp("c");
        let legacy2 = root2.join("Roaming").join("Cloudroom").join("Cloudroom").join("config").join("settings.json");
        fs::create_dir_all(legacy2.parent().unwrap()).unwrap();
        fs::write(&legacy2, "old").unwrap();
        fs::write(legacy2.parent().unwrap().join("other.txt"), "keep").unwrap();
        let new2 = root2.join("Local").join("Cloudroom").join("settings.json");
        migrate_settings_file(&new2, &[legacy2.clone()]);
        assert_eq!(fs::read_to_string(&new2).unwrap(), "old");
        assert!(legacy2.parent().unwrap().join("other.txt").exists());
    }
}

#[cfg(test)]
mod event_format_tests {
    use super::*;

    #[test]
    fn compact_frames_expand_to_the_three_byte_form_the_rest_of_the_app_uses() {
        assert_eq!(expand_compact_events(&[3, 16, 5, 40]), vec![3, 16, 255, 5, 40, 255]);
        assert_eq!(expand_compact_events(&[3, 16, 9]), vec![3, 16, 255], "끝에 남는 한 바이트는 버린다");
        assert!(expand_compact_events(&[]).is_empty());
    }

    #[test]
    fn outgoing_events_drop_the_velocity_only_on_compact_connections() {
        // 이 테스트가 전역 값을 바꾸므로 같은 값을 쓰는 다른 테스트가 없어야 한다.
        COMPACT_EVENTS.store(false, Ordering::Relaxed);
        assert_eq!(wire_client_events(vec![16, 255]), vec![16, 255]);
        COMPACT_EVENTS.store(true, Ordering::Relaxed);
        assert_eq!(wire_client_events(vec![16, 255, 40, 255]), vec![16, 40]);
        COMPACT_EVENTS.store(false, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod deferral_tests {
    use super::*;

    #[test]
    fn only_display_messages_are_deferred() {
        for kind in ["members", "chat", "ticket"] {
            assert!(deferrable_message(&format!("{{\"t\":\"{kind}\"}}")), "{kind}");
        }
        for kind in ["joined", "resume", "left", "error", "profile", "chat_blocked", "other"] {
            assert!(!deferrable_message(&format!("{{\"t\":\"{kind}\"}}")), "{kind}");
        }
        assert!(!deferrable_message("not json"));
        assert!(!deferrable_message("{}"));
    }
}

#[cfg(test)]
mod session_split_tests {
    use super::*;

    #[test]
    fn session_values_move_to_their_own_file_and_merge_back() {
        let mut all = serde_json::to_value(Preferences::default()).unwrap();
        all["resumeCode"] = "ABCDEF".into();
        all["resumeKey"] = "key".into();
        all["roomTicket"] = serde_json::json!({ "code": "ABCDEF", "token": "t" });
        all["volume"] = 33.into();
        let (settings, session) = split_session(all.clone());
        for key in SESSION_KEYS { assert!(settings.get(key).is_none() && session.get(key).is_some(), "{key}"); }
        assert_eq!(settings["volume"], 33);
        assert_eq!(merge_session(settings, Some(session)), all);
    }

    #[test]
    fn old_settings_file_keeps_its_session_values_until_a_session_file_exists() {
        let mut old = serde_json::to_value(Preferences::default()).unwrap();
        old["resumeKey"] = "old-key".into();
        assert_eq!(merge_session(old.clone(), None)["resumeKey"], "old-key");
        let session = serde_json::json!({ "resumeKey": "new-key" });
        assert_eq!(merge_session(old, Some(session))["resumeKey"], "new-key");
    }
}
