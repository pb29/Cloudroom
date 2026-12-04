use std::{fs, io::Write, path::PathBuf, sync::{Mutex, atomic::{AtomicBool, AtomicU64, Ordering}}};
use futures_util::{SinkExt, StreamExt};
use crate::shim::{Emitter, AppHandle};
use tokio_tungstenite::{tungstenite::{client::IntoClientRequest, http::header::{AUTHORIZATION, SEC_WEBSOCKET_PROTOCOL}, Message}, MaybeTlsStream, WebSocketStream};

pub mod protocol;
pub mod shim;
pub mod input;
#[cfg(target_os = "macos")]
mod macos_input;
#[cfg(target_os = "macos")]
pub mod macos_window;
pub mod updater;
#[cfg(any(windows, target_os = "macos"))]
pub mod velopack_update;
#[cfg(windows)]
pub mod shortcuts;
pub mod mixer;
pub mod audio;
pub mod soundcore;
pub mod cachefile;
pub mod secrets;
// 서버와 주고받는 입력 프레임 형식. 접속할 때 cloudroom-v2(세기 없는 형식)와 cloudroom-v1(옛 형식)을 함께 제안하고, 서버가 고른 쪽을 따른다.
//  - v1: 보낼 때 [종류, 세기], 받을 때 [자리, 종류, 세기]
//  - v2: 보낼 때 [종류], 받을 때 [자리, 종류]
// 세기는 쓰이지 않는 값(항상 255)이다. 그 아래 소리·화면 코드는 계속 [자리, 종류, 세기]로 다루므로 연결 경계에서만 바꾼다.
static COMPACT_EVENTS: AtomicBool = AtomicBool::new(false);
const EVENT_VELOCITY: u8 = 255;

// 서버가 v2로 보낸 [자리, 종류]들을 [자리, 종류, 세기]로 펼친다. (끝에 남는 한 바이트는 버린다)
pub fn expand_compact_events(data: &[u8]) -> Vec<u8> {
    data.chunks_exact(2).flat_map(|event| [event[0], event[1], EVENT_VELOCITY]).collect()
}

// 보낼 입력 [종류, 세기]들을 현재 연결의 형식으로 바꾼다. v2면 종류만 남긴다.
pub fn wire_client_events(data: Vec<u8>) -> Vec<u8> {
    if COMPACT_EVENTS.load(Ordering::Relaxed) { data.chunks(2).map(|event| event[0]).collect() } else { data }
}

static MINIMIZE_TO_TRAY: AtomicBool = AtomicBool::new(true);
// macOS: "앱을 닫으면 메뉴 막대에서만 표시". 창을 닫아 숨길 때 Dock 아이콘도 함께 숨긴다. (메뉴 막대 아이콘이 켜져 있을 때만 의미가 있다)
static MENU_BAR_ONLY_ON_CLOSE: AtomicBool = AtomicBool::new(false);
// 설정의 "메시지 수신 시" 항목. 창이 숨겨진 동안에는 Rust가 직접 알려야 하므로 값을 Rust도 들고 있는다.
static CHAT_TRAY_NOTIFY: AtomicBool = AtomicBool::new(true);
static CHAT_TASKBAR_FLASH: AtomicBool = AtomicBool::new(true);
// 창이 화면에 보이는 상태인지(최소화나 트레이로 숨겨지지 않았는지). 안 보이는 동안에는 화면 표시용 이벤트로 화면을 깨우지 않는다.
static WINDOW_SHOWN: AtomicBool = AtomicBool::new(true);

pub(crate) fn window_shown() -> bool {
    WINDOW_SHOWN.load(Ordering::Relaxed)
}

/// "시스템 트레이에 최소화" 설정값. `core::start`가 설정 파일을 읽고 저장하므로, UI는 창을 열기 전에 읽을 수 있다.
pub fn minimize_to_tray() -> bool {
    MINIMIZE_TO_TRAY.load(Ordering::Relaxed)
}

// 지금 들어와 있는 구름의 코드. 받은 채팅이 어느 구름의 것인지 알기 위해 "joined" 메시지에서 기억한다.
static CURRENT_ROOM: Mutex<String> = Mutex::new(String::new());

pub fn current_room() -> String {
    CURRENT_ROOM.lock().map(|room| room.clone()).unwrap_or_default()
}

// 예전 버전이 숨겨진 동안 받은 채팅과 티켓을 남기던 파일. 이제는 cachefile이 대신 기록하고, 이 파일이 남아 있으면 cachefile이 옮겨 담은 뒤 지운다.
pub fn pending_saved_path() -> Option<PathBuf> {
    cache_dir().map(|dir| dir.join("pending-messages.json"))
}

pub fn remember_room(text: &str) {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else { return };
    if value.get("t").and_then(serde_json::Value::as_str) != Some("joined") { return; }
    if let (Some(code), Ok(mut room)) = (value.get("code").and_then(serde_json::Value::as_str), CURRENT_ROOM.lock()) {
        *room = code.to_owned();
    }
}

/// 서버 메시지를 화면으로 보낸다. 창이 숨겨져 있어도 바로 보낸다. 화면은 숨겨진 창을 그리지 않으므로 미룰 이유가 없고,
/// 미뤄 두었다가 창이 보일 때 한꺼번에 내보내면 채팅이 몰려서 나타난다. (미루는 쪽이 메모리를 아끼지도 않았다)
pub fn deliver_session_message(app: &crate::shim::AppHandle, payload: serde_json::Value) {
    let _ = app.emit("session-message", payload);
}

/// 쓰지 않는 메모리 페이지를 시스템에 돌려준다 (Windows의 작업 집합 비우기). 값은 지우지 않고, 다시 쓰면 메모리에서 되돌아온다.
/// 창이 한동안 숨겨져 있을 때 작업 관리자의 메모리를 줄이려고 부른다. 다른 운영체제에서는 하는 일이 없다.
pub fn trim_working_set() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::{ProcessStatus::EmptyWorkingSet, Threading::GetCurrentProcess};
        EmptyWorkingSet(GetCurrentProcess());
    }
}

/// 창이 다시 보일 때 숨겨진 동안 못 알린 것을 알린다.
pub(crate) fn flush_pending_messages(app: &AppHandle) {
    flush_unreachable(app);
    soundcore::sync_presence(app);
}

// 창이 숨겨진 동안 서버가 끊겼다는 알림은 모아 둔다. 창이 보일 때 아직 끊겨 있으면 한 번만 알린다.
// (화면 쪽은 팝업과 1초 타이머를 돌리는 데 이 이벤트를 쓴다. 숨겨진 동안에는 아무도 보지 못한다.)
static UNREACHABLE_PENDING: AtomicBool = AtomicBool::new(false);
static UNREACHABLE_FAILURES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

pub fn flush_unreachable(app: &AppHandle) {
    if UNREACHABLE_PENDING.swap(false, Ordering::Relaxed) {
        let failures = UNREACHABLE_FAILURES.load(Ordering::Relaxed);
        if failures >= 2 {
            let _ = app.emit("server-unreachable", serde_json::json!({ "failures": failures }));
        }
    }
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
pub struct SessionState {
    writer: tokio::sync::Mutex<Option<SessionWriter>>,
    generation: AtomicU64,
}

// 설정 구조는 로직 크레이트와 함께 쓴다. settings.json의 키 이름은 예전 그대로다.
pub use cloudroom_logic::seat_returns::SeatReturn;
pub use cloudroom_logic::settings::{RoomTicket, Settings as Preferences};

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

/// 점검용으로 앱 폴더를 바꿔 주는 환경 변수. Windows의 폴더 조회는 HOME을 보지 않으므로 따로 둔다.
pub const DATA_DIR_ENV: &str = "CLOUDROOM_HOME";

fn data_dir_override() -> Option<PathBuf> {
    std::env::var_os(DATA_DIR_ENV).filter(|value| !value.is_empty()).map(PathBuf::from)
}

/// 설정, 로그, 캐시가 놓이는 앱 폴더. 설치 프로그램(Velopack)이 관리하는 설치 폴더(`Cloudroom`)와 따로 둔다.
/// 설치와 업데이트, 제거가 이 폴더를 건드리지 않게 하기 위해서이다.
fn app_data_dir() -> Option<PathBuf> {
    data_dir_override().or_else(|| directories::BaseDirs::new().map(|dirs| dirs.data_local_dir().join(DATA_DIR_NAME)))
}

const DATA_DIR_NAME: &str = "CloudroomData";

/// 예전 버전이 설정, 로그, 캐시를 두던 곳. (설치 폴더 바로 아래)
fn install_dir_with_old_data() -> Option<PathBuf> {
    if data_dir_override().is_some() { return None; }
    directories::BaseDirs::new().map(|dirs| dirs.data_local_dir().join("Cloudroom"))
}

/// 설치 폴더에 속하는 파일. 사용자 데이터가 아니므로 옮기지 않는다.
fn is_install_entry(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(lower.as_str(), "cloudroom.exe" | "uninstall.exe" | "update.exe" | "cloudroom.zip" | "current" | "packages")
        || lower.ends_with(".new") || lower.ends_with(".bak") || lower.ends_with(".migrate")
}

/// `from`의 사용자 데이터를 `to`로 옮긴다. `to`에 같은 이름이 있으면 폴더는 안쪽까지 합치고,
/// 파일은 더 나중에 고친 쪽을 쓰고 오래된 쪽은 `.old`로 남긴다.
fn move_user_data(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let name = entry.file_name();
        if from == to || is_install_entry(&name.to_string_lossy()) { continue; }
        move_user_entry(&entry.path(), &to.join(&name))?;
    }
    Ok(())
}

fn move_user_entry(source: &std::path::Path, dest: &std::path::Path) -> std::io::Result<()> {
    if !dest.exists() {
        fs::rename(source, dest)?;
    } else if source.is_dir() && dest.is_dir() {
        for entry in fs::read_dir(source)? {
            let entry = entry?;
            move_user_entry(&entry.path(), &dest.join(entry.file_name()))?;
        }
        let _ = fs::remove_dir(source);
    } else if source.is_file() && dest.is_file() {
        let modified = |path: &std::path::Path| fs::metadata(path).and_then(|meta| meta.modified()).unwrap_or(std::time::UNIX_EPOCH);
        let mut old_name = dest.as_os_str().to_owned();
        old_name.push(".old");
        let old_path = PathBuf::from(old_name);
        let _ = fs::remove_file(&old_path);
        if modified(source) > modified(dest) {
            fs::rename(dest, &old_path)?;
            fs::rename(source, dest)?;
        } else {
            fs::rename(source, &old_path)?;
        }
    }
    Ok(())
}

/// 설치 폴더 아래에 남은 예전 데이터(settings.json, cache, logs)를 새 데이터 폴더로 옮긴다.
pub fn migrate_data_dir() {
    let (Some(old), Some(new)) = (install_dir_with_old_data(), app_data_dir()) else { return };
    if !old.is_dir() { return; }
    if let Err(error) = move_user_data(&old, &new) {
        diagnostic_log(format!("could not move app data from {} to {}: {error}", old.display(), new.display()));
    }
}

pub fn settings_path() -> Result<PathBuf, String> {
    app_data_dir().map(|dir| dir.join("settings.json")).ok_or_else(|| "설정 폴더를 찾지 못했습니다.".to_owned())
}

pub fn legacy_settings_paths() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    // 폴더를 바꿔 돌릴 때는 실제 사용자의 옛 설정을 끌어오지 않는다.
    if data_dir_override().is_some() { return paths; }
    if let Some(dirs) = directories::ProjectDirs::from("", "Cloudroom", "Cloudroom") {
        paths.push(dirs.config_dir().join("settings.json"));
    }
    if let Some(dirs) = directories::BaseDirs::new() {
        paths.push(dirs.data_dir().join("Cloudroom").join("Cloudroom").join("settings.json"));
    }
    paths
}

pub fn migrate_settings_file(new_path: &std::path::Path, legacy: &[PathBuf]) {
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

pub fn migrate_settings_location() {
    let Ok(new_path) = settings_path() else { return; };
    migrate_settings_file(&new_path, &legacy_settings_paths());
}

pub fn log_directory() -> Result<PathBuf, String> {
    app_data_dir().map(|dir| dir.join("logs")).ok_or_else(|| "로그 폴더를 찾지 못했습니다.".to_owned())
}

pub fn diagnostic_log_path() -> Result<PathBuf, String> {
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

pub fn list_output_devices() -> Vec<audio::DeviceInfo> {
    audio::list_devices()
}

pub async fn set_output_device(engine: std::sync::Arc<audio::AudioEngine>, name: Option<String>) -> Result<bool, String> {
    Ok(engine.set_device(name.filter(|value| !value.is_empty())))
}

pub(crate) fn load_sound_bytes(app: &crate::shim::AppHandle, url: &str) -> Result<Vec<u8>, String> {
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

pub async fn play_sound(app: crate::shim::AppHandle, engine: std::sync::Arc<audio::AudioEngine>, url: String, gain: f32, left: Option<f32>, right: Option<f32>, azimuth: Option<f32>, depth: Option<f32>, spread: Option<f32>, eq: Option<bool>) -> Result<(), String> {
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
pub fn set_random_alpha_rows(enabled: bool) {
    RANDOM_ALPHA_ROWS.store(enabled, Ordering::Relaxed);
}

pub fn set_input_logging(enabled: bool) {
    INPUT_LOGGING_ENABLED.store(enabled, Ordering::Relaxed);
}

pub fn set_logging(enabled: bool) {
    let Ok(_guard) = DIAGNOSTIC_LOG_LOCK.lock() else { return; };
    LOGGING_ENABLED.store(enabled, Ordering::Relaxed);
    if !enabled {
        if let Ok(path) = diagnostic_log_path() { let _ = fs::remove_file(path); }
    }
}

pub fn open_log_folder() -> Result<(), String> {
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

pub fn open_external_url(url: String) -> Result<(), String> {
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
pub fn describe_request_error(error: &reqwest::Error) -> String {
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
pub async fn log_network_probe(url: &reqwest::Url) {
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

pub async fn ping_server(server_url: String) -> bool {
    ping(&server_url).await
}

pub async fn ping(server_url: &str) -> bool {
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

pub fn write_diagnostic_log(message: String) {
    diagnostic_log(message);
}

pub fn get_diagnostic_log_path() -> Result<String, String> {
    diagnostic_log_path().map(|path| path.to_string_lossy().into_owned())
}

// 구름에 있는 동안 저절로 바뀌는 값(재입장 키, 입장권, 복귀 정보)은 settings.json이 아니라 session.json에 둔다.
// 사용자가 바꾸는 설정 파일이 자주 다시 쓰이지 않게 하려는 것이다. 화면(JS)에서는 하나의 설정으로 보인다.
const SESSION_KEYS: [&str; 6] = ["resumeCode", "resumeKey", "roomTicket", "statsTicket", "leftAt", "seatReturns"];

pub fn session_path() -> Result<PathBuf, String> {
    settings_path().map(|path| path.with_file_name("session.json"))
}

// 설정과 세션 값을 하나로 합친다. session.json이 있으면 그 값이 우선하고, 없으면(예전 버전) settings.json에 있던 값을 그대로 쓴다.
pub fn merge_session(settings: serde_json::Value, session: Option<serde_json::Value>) -> serde_json::Value {
    let mut merged = settings;
    if let (Some(target), Some(serde_json::Value::Object(session))) = (merged.as_object_mut(), session) {
        for key in SESSION_KEYS {
            if let Some(value) = session.get(key) { target.insert(key.to_owned(), value.clone()); }
        }
    }
    merged
}

// 저장할 설정을 settings.json에 쓸 것과 session.json에 쓸 것으로 나눈다.
pub fn split_session(all: serde_json::Value) -> (serde_json::Value, serde_json::Value) {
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
pub fn write_if_changed(path: &std::path::Path, text: &str) -> Result<(), String> {
    if fs::read_to_string(path).map(|current| current == text).unwrap_or(false) { return Ok(()); }
    let temp = path.with_extension("json.tmp");
    fs::write(&temp, text).map_err(|e| e.to_string())?;
    fs::rename(&temp, path).map_err(|e| e.to_string())
}

/// 게스트 이모지를 따로 두기 전의 파일은 게스트가 고른 이모지가 emoji에 들어 있다. 게스트면 그것을 게스트용으로 이어받는다.
/// 계정으로 쓰던 파일은 emoji가 계정용이므로 게스트용은 기본값으로 둔다.
fn inherit_guest_emoji(file_had_guest_emoji: bool, prefs: &mut Preferences) {
    if !file_had_guest_emoji && prefs.is_guest {
        prefs.emoji_guest = prefs.emoji.clone();
    }
}

#[cfg(test)]
mod guest_emoji_tests {
    use super::*;

    #[test]
    fn an_old_guest_file_keeps_its_emoji_as_the_guest_emoji() {
        let mut prefs = Preferences { is_guest: true, emoji: "1f9a6".into(), ..Preferences::default() };
        inherit_guest_emoji(false, &mut prefs);
        assert_eq!((prefs.emoji.as_str(), prefs.emoji_guest.as_str()), ("1f9a6", "1f9a6"));
    }

    #[test]
    fn an_account_file_or_an_already_split_file_is_left_alone() {
        let mut account = Preferences { is_guest: false, emoji: "1f9a6".into(), ..Preferences::default() };
        inherit_guest_emoji(false, &mut account);
        assert_eq!(account.emoji_guest, "1f4a7");
        let mut split = Preferences { is_guest: true, emoji: "1f9a6".into(), emoji_guest: "1f43b".into(), ..Preferences::default() };
        inherit_guest_emoji(true, &mut split);
        assert_eq!(split.emoji_guest, "1f43b");
    }
}

pub fn load_settings() -> Preferences {
    let read = |path: Result<PathBuf, String>| path.ok().and_then(|path| fs::read_to_string(path).ok()).and_then(|json| serde_json::from_str::<serde_json::Value>(&json).ok());
    let Some(settings) = read(settings_path()) else { return Preferences::default() };
    // 게스트 이모지를 따로 두기 전의 파일은 게스트가 고른 이모지가 emoji에 들어 있다. 게스트용으로 이어받는다.
    let had_guest_emoji = settings.get("emojiGuest").is_some();
    // 형식이 틀린 키만 기본값으로 두고 나머지는 살린다.
    let mut prefs = Preferences::from_json(merge_session(settings, Some(cachefile::session_values()))).0;
    inherit_guest_emoji(had_guest_emoji, &mut prefs);
    // 로그인 토큰은 운영체제 보안 저장소에 둔다. 이전 버전이 설정 파일에 남긴 토큰은 저장소로 옮기고 파일에서는 지운다.
    let (token, move_out_of_file) = secrets::load(prefs.token.take(), prefs.username.as_deref());
    prefs.token = token;
    if move_out_of_file {
        if let Err(error) = save_settings(prefs.clone()) {
            diagnostic_log(format!("secrets: could not rewrite settings.json without the token: {error}"));
        }
    }
    prefs
}

pub fn save_settings(settings: Preferences) -> Result<(), String> {
    let path = settings_path()?;
    let parent = path.parent().ok_or_else(|| "설정 폴더 경로가 올바르지 않습니다.".to_owned())?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    // 토큰은 보안 저장소에 넣고 파일에는 쓰지 않는다. 저장소를 쓸 수 없을 때만 파일에 둔다.
    let mut for_file = settings;
    if !secrets::save(for_file.token.as_deref()) {
        for_file.token = None;
    }
    let (mut settings_value, session_value) = split_session(serde_json::to_value(&for_file).map_err(|e| e.to_string())?);
    // 토큰을 파일에 쓰지 않을 때는 `"token": null`도 남기지 않고 항목 자체를 뺀다.
    if for_file.token.is_none() {
        if let Some(object) = settings_value.as_object_mut() { object.remove("token"); }
    }
    write_if_changed(&path, &serde_json::to_string_pretty(&settings_value).map_err(|e| e.to_string())?)?;
    cachefile::set_session_values(session_value)
}

pub async fn api_request(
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

pub async fn connect_session(
    app: crate::shim::AppHandle,
    session: std::sync::Arc<SessionState>,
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
    let control = if let Some(key) = resume_key.filter(|value| !value.is_empty()) { serde_json::json!({"t":"resume", "code":code, "key":key, "ticket":ticket, "gid":gid}) } else if random.unwrap_or(false) { serde_json::json!({"t":"join_random", "gid":gid}) } else if create { serde_json::json!({"t":"create", "public":public.unwrap_or(false), "chat":chat.unwrap_or(false), "gid":gid}) } else { serde_json::json!({"t":"join", "code":code, "gid":gid, "ticket":ticket}) };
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
    }

    let app_for_reader = app.clone();
    crate::shim::async_runtime::spawn(async move {
        let mut close_reason = "closed".to_owned();
        while let Some(frame) = reader.next().await {
            if app_for_reader.state::<SessionState>().generation.load(Ordering::Relaxed) != generation { break; }
            match frame {
                Ok(Message::Text(text)) => {
                    // 채팅 알림음과 입장 알림음은 Rust가 바로 재생하고, JS에는 화면 갱신용으로만 알린다.
                    let notified = soundcore::on_session_text(&app_for_reader, text.as_str());
                    remember_room(text.as_str());
                    cachefile::record_chat(&current_room(), text.as_str());
                    let toasted = alert_hidden_chat(&app_for_reader, text.as_str());
                    deliver_session_message(&app_for_reader, serde_json::json!({"connectionId":connection_id, "text":text.to_string(), "notified":notified, "toasted":toasted}));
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
    crate::shim::async_runtime::spawn(async move {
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

pub async fn send_session_text(session: std::sync::Arc<SessionState>, text: String) -> Result<(), String> {
    let mut guard = session.writer.lock().await;
    let writer = guard.as_mut().ok_or_else(|| "session_not_connected".to_owned())?;
    writer.send(Message::Text(text.into())).await.map_err(|e| format!("websocket_send: {e}"))
}

pub async fn send_session_binary(session: std::sync::Arc<SessionState>, data: Vec<u8>) -> Result<(), String> {
    let mut guard = session.writer.lock().await;
    let writer = guard.as_mut().ok_or_else(|| "session_not_connected".to_owned())?;
    writer.send(Message::Binary(wire_client_events(data).into())).await.map_err(|e| format!("websocket_send: {e}"))
}

// Rust가 직접 서버로 보내는 텍스트 메시지. 연결되어 있지 않으면 조용히 무시한다.
pub(crate) async fn send_text(app: &crate::shim::AppHandle, text: String) {
    let session = app.state::<SessionState>();
    let mut guard = session.writer.lock().await;
    if let Some(writer) = guard.as_mut() {
        let _ = writer.send(Message::Text(text.into())).await;
    }
}

// Rust가 직접 서버로 보내는 입력 이벤트. 연결되어 있지 않으면 조용히 무시한다.
pub(crate) async fn send_binary(app: &crate::shim::AppHandle, data: Vec<u8>) {
    let session = app.state::<SessionState>();
    let mut guard = session.writer.lock().await;
    if let Some(writer) = guard.as_mut() {
        let _ = writer.send(Message::Binary(wire_client_events(data).into())).await;
    }
}

pub async fn disconnect_session(session: std::sync::Arc<SessionState>, leave: Option<bool>) -> Result<(), String> {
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

pub fn app_version() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildInfo {
    pub hash: String,
    pub commit_time: Option<u64>,
    pub built_at: Option<u64>,
}

// 개발 빌드(npm run build:dev)에서만 있는 git 해시, 커밋 시각, 빌드 시각(초). 정식 빌드에서는 None이다.
pub fn app_build() -> Option<BuildInfo> {
    let hash = option_env!("CLOUDROOM_BUILD_HASH")?.to_owned();
    let seconds = |value: Option<&str>| value.and_then(|text| text.parse().ok());
    Some(BuildInfo { hash, commit_time: seconds(option_env!("CLOUDROOM_BUILD_COMMIT_TIME")), built_at: seconds(option_env!("CLOUDROOM_BUILD_TIME")) })
}


// 개발 빌드(npm run build:dev)는 업데이트 확인과 자동 업데이트를 하지 않는다.
pub fn is_dev_build() -> bool {
    option_env!("CLOUDROOM_BUILD_HASH").is_some()
}

pub async fn check_update(server_url: String) -> Result<Option<updater::UpdateInfo>, String> {
    if is_dev_build() { return Ok(None); }
    find_update(&server_url).await
}

// 새 버전이 있는지 확인한다. Velopack으로 설치된 앱(Windows, macOS)은 Velopack 피드를, 그 밖에는 서버의 version 파일을 본다.
async fn find_update(server_url: &str) -> Result<Option<updater::UpdateInfo>, String> {
    #[cfg(any(windows, target_os = "macos"))]
    if let Some(result) = velopack_update::check(server_url).await { return result; }
    updater::check(server_url, env!("CARGO_PKG_VERSION")).await
}

// 화면(JS)이 업데이트 팝업을 그리는 데 쓰는 상태. 시작할 때 Rust가 정하고, 화면은 준비되면 읽어 가거나 이벤트로 받는다.
//   status: "downloading"(받는 중) 또는 "error"(실패, 다시 시도 가능)
static UPDATE_STATE: std::sync::Mutex<Option<serde_json::Value>> = std::sync::Mutex::new(None);

pub fn emit_update_state(app: &crate::shim::AppHandle, status: &str, info: &updater::UpdateInfo, error: Option<&str>) {
    let state = serde_json::json!({ "status": status, "info": info, "error": error });
    if let Ok(mut guard) = UPDATE_STATE.lock() { *guard = Some(state.clone()); }
    let _ = app.emit("update-state", state);
}

pub fn update_state() -> Option<serde_json::Value> {
    UPDATE_STATE.lock().ok().and_then(|guard| guard.clone())
}

// 앱을 켤 때: 서버에 더 높은 버전이 있으면 자동으로 받아 설치한다. (정식 빌드만)
// 설치 프로그램이 업데이트에 실패해 이전 버전을 다시 켠 경우(--update-failed)에는 자동으로 하지 않고, 재시도 팝업만 띄운다.
// 받는 데 실패해도 이전 버전이 계속 실행 중이므로 같은 팝업을 띄운다.
pub async fn startup_update(app: &crate::shim::AppHandle) -> Option<updater::UpdateInfo> {
    if is_dev_build() { return None; }
    let server_url = load_settings().server_url;
    let info = match find_update(&server_url).await {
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

pub async fn apply_update(app: crate::shim::AppHandle, info: updater::UpdateInfo) -> Result<(), String> {
    download_and_install(&app, &info).await
}

pub async fn download_and_install(app: &crate::shim::AppHandle, info: &updater::UpdateInfo) -> Result<(), String> {
    // Velopack 업데이트: 변경분을 받고 재시작하면서 적용한다. 성공하면 이 프로세스는 여기서 끝난다.
    #[cfg(any(windows, target_os = "macos"))]
    if velopack_update::is_velopack_update(info) {
        let emitter = app.clone();
        let result = velopack_update::download_and_restart(&load_settings().server_url, info, move |received, total| {
            let _ = emitter.emit("update-progress", serde_json::json!({ "received": received, "total": total }));
        })
        .await;
        if let Err(error) = &result { diagnostic_log(format!("velopack update failed: {error}")); }
        return result;
    }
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
pub fn input_access() -> bool {
    #[cfg(target_os = "macos")]
    return macos_input::has_input_access();
    #[cfg(not(target_os = "macos"))]
    true
}

// macOS가 입력 모니터링 답을 아직 기록하지 않았을 때만 시스템 프롬프트를 띄울 수 있다.
// 한 번 답한 뒤에는 요청해도 아무 일도 없으므로, 그때는 시스템 설정의 입력 모니터링 화면을 직접 연다.
// 허용 직후에는 입력 감지 스레드가 알아서 이어받는다. 반환값은 요청 뒤 권한 상태다.
pub async fn request_input_access(app: crate::shim::AppHandle, open_settings: bool) -> Result<bool, String> {
    #[cfg(target_os = "macos")]
    {
        if macos_input::has_input_access() {
            return Ok(true);
        }
        if macos_input::can_prompt_input_access() {
            // The system prompt is only shown when requested from the main thread.
            let (tx, rx) = std::sync::mpsc::channel();
            app.run_on_main_thread(move || { let _ = tx.send(macos_input::request_input_access()); }).map_err(|e| e.to_string())?;
            let granted = crate::shim::async_runtime::spawn_blocking(move || rx.recv().unwrap_or(false)).await.unwrap_or(false);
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
// 채팅 알림 아이콘(이모지 PNG)은 화면(JS)이 한 번 만들어 저장해 두고, Rust는 이모지 ID로 그 파일을 찾아 쓴다.
// 그래서 WebView가 잠들어 있어도 알림에 보낸 사람의 아바타를 붙일 수 있다.
// 다시 만들 수 있는 파일(알림 아이콘)은 앱 폴더 바로 아래가 아니라 cache 폴더에 둔다. 지워도 앱이 다시 만든다.
pub fn cache_dir() -> Option<PathBuf> {
    app_data_dir().map(|dir| dir.join("cache"))
}

// 예전 버전이 앱 폴더 바로 아래에 만들던 알림 아이콘을 지우고, 채팅 임시 파일은 cache로 옮긴다.
pub fn remove_legacy_cache_files() {
    let Some(dir) = app_data_dir() else { return };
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

pub fn chat_icon_dir() -> Option<PathBuf> {
    cache_dir().map(|dir| dir.join("emoji_profile"))
}

pub fn chat_icon_valid(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn chat_icon_path(emoji: &str) -> Option<PathBuf> {
    if !chat_icon_valid(emoji) { return None; }
    chat_icon_dir().map(|dir| dir.join(format!("{emoji}.png"))).filter(|path| path.is_file())
}

// 아직 저장되지 않은 이모지 ID만 돌려준다.
pub fn missing_chat_icons(ids: Vec<String>) -> Vec<String> {
    ids.into_iter().filter(|id| chat_icon_valid(id) && chat_icon_path(id).is_none()).collect()
}

pub fn save_chat_icon(id: String, png: Vec<u8>) {
    if !chat_icon_valid(&id) || png.is_empty() || png.len() > 1 << 20 { return; }
    let Some(dir) = chat_icon_dir() else { return };
    if fs::create_dir_all(&dir).is_ok() {
        let _ = fs::write(dir.join(format!("{id}.png")), png);
    }
}

// 채팅 알림을 알림 센터에 띄운다.
pub fn notify_chat(app: &crate::shim::AppHandle, title: &str, body: &str, emoji: &str) {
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

pub fn show_chat_notification(app: crate::shim::AppHandle, title: String, body: String, emoji: Option<String>) {
    notify_chat(&app, &title, &body, emoji.as_deref().unwrap_or(""));
}

// 창이 보이지 않아 WebView가 채팅을 받지 못하는 동안, Rust가 직접 알림을 띄우고 작업표시줄을 점멸한다.
// 처리했으면 true. (이후 창이 보일 때 화면이 같은 알림을 또 띄우지 않도록 알려 준다)
pub fn alert_hidden_chat(app: &crate::shim::AppHandle, text: &str) -> bool {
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

pub fn set_chat_alerts(tray: bool, flash: bool) {
    CHAT_TRAY_NOTIFY.store(tray, Ordering::Relaxed);
    CHAT_TASKBAR_FLASH.store(flash, Ordering::Relaxed);
}


#[cfg(windows)]
const TOAST_APP_ID: &str = "com.cloudroom.desktop";

// 알림에 앱 이름과 아이콘이 나오려면 AppUserModelID가 등록되어 있어야 한다. 등록하지 않으면 PowerShell로 표시된다.
// 설치 여부와 상관없이 되도록 HKCU에 직접 등록한다.
#[cfg(windows)]
pub fn register_toast_app_id() {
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
pub fn show_windows_toast(title: &str, body: &str, icon: Option<PathBuf>) {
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
pub fn show_mac_notification(_app: &crate::shim::AppHandle, title: &str, body: &str, icon: Option<PathBuf>) {
    let _ = notify_rust::set_application("com.cloudroom.desktop");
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
pub fn show_plugin_notification(_app: &crate::shim::AppHandle, title: &str, _body: &str, _icon: Option<PathBuf>) {
    diagnostic_log(format!("chat notification unsupported on this platform: {title}"));
}

// 알림 센터에 남은 채팅 알림을 모두 지운다. 읽지 않은 메시지를 다 읽었을 때 부른다.
pub fn clear_chat_notifications() {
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
pub fn set_split_clicks(kinds: Vec<u8>) {
    input::set_split_clicks(kinds);
}
// 서버 연결 확인(10초마다)과 업데이트 확인(6시간마다)은 Rust가 하고, 알릴 일이 생겼을 때만 WebView에 이벤트를 보낸다.
//  - server-unreachable: 서버가 연속 2번 이상 응답하지 않을 때(그 뒤로 30초마다 다시 알림)
//  - update-info: 새 업데이트가 있거나 업데이트 정보가 바뀌었을 때
pub async fn background_checks(app: crate::shim::AppHandle) {
    let mut failures = 0u32;
    let mut ticks = 0u64;
    let mut announced: Option<updater::UpdateInfo> = startup_update(&app).await;
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
        ticks += 1;
        // 나간 지 36시간이 지난 구름의 채팅 기록은 앱이 켜져 있는 동안 30분마다 확인해서 지운다. (10초마다 한 칸)
        if ticks % (cachefile::EXPIRE_INTERVAL_MS / 10_000) == 0 { cachefile::expire_chat_logs(); }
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
        // 업데이트 확인은 6시간(10초 x 2160)마다. 개발 빌드는 확인하지 않는다.
        if ticks % UPDATE_CHECK_TICKS == 0 && !is_dev_build() {
            match find_update(&server_url).await {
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


#[cfg(windows)]
const TRAY_ICON_PNG: &[u8] = include_bytes!("../../assets/icon/cloudroom-icon.png");

// 작업표시줄 점멸은 창을 가진 UI가 처리한다.
pub fn flash_taskbar(app: AppHandle, on: bool) {
    let _ = app.emit("flash-taskbar", serde_json::json!({ "on": on }));
}

/// 업데이트 확인 주기. 10초마다 한 칸이므로 2160칸은 6시간이다.
const UPDATE_CHECK_TICKS: u64 = 2160;

static APP_STARTED: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// TLS 암호 구현을 aws-lc-rs로 정한다. 의존하는 크레이트가 aws-lc-rs와 ring을 함께 켜면 rustls가 자동으로 고르지 못해
/// 서버에 연결하는 순간 패닉이 나므로, 연결하기 전에 한 번 직접 정해 둔다. 이미 정해져 있으면 그대로 둔다.
pub fn install_crypto_provider() {
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
}

/// 백엔드를 켠다. 화면 프레임워크와 무관하며, UI는 돌려받은 수신기로 이벤트(session-message, global-input 등)를 받는다.
pub fn start(resources: PathBuf) -> (AppHandle, tokio::sync::mpsc::UnboundedReceiver<shim::CoreEvent>) {
    install_crypto_provider();
    let _ = APP_STARTED.set(std::time::Instant::now());
    wait_for_relaunch();
    migrate_data_dir();
    migrate_settings_location();
    remove_legacy_cache_files();
    updater::startup_housekeeping();
    let startup = load_settings();
    LOGGING_ENABLED.store(startup.log_enabled, Ordering::Relaxed);
    INPUT_LOGGING_ENABLED.store(startup.input_log_enabled, Ordering::Relaxed);
    CHAT_TRAY_NOTIFY.store(startup.chat_tray_notify, Ordering::Relaxed);
    CHAT_TASKBAR_FLASH.store(startup.chat_taskbar_flash, Ordering::Relaxed);
    MINIMIZE_TO_TRAY.store(startup.minimize_to_tray, Ordering::Relaxed);
    MENU_BAR_ONLY_ON_CLOSE.store(startup.menu_bar_only_on_close, Ordering::Relaxed);
    RANDOM_ALPHA_ROWS.store(startup.random_alpha_rows, Ordering::Relaxed);
    let (app, receiver) = shim::init(resources);
    app.manage(SessionState::default());
    app.manage(audio::AudioEngine::new());
    diagnostic_log(format!("application started; diagnostic log: {}", diagnostic_log_path().unwrap_or_default().display()));
    input::start(app.clone());
    shim::async_runtime::spawn(background_checks(app.clone()));
    (app, receiver)
}

/// 앱이 스스로 다시 실행한 경우(--relaunch), 이전 인스턴스가 끝날 때까지 한 번만 기다린다.
pub fn wait_for_relaunch() {
    static WAITED: std::sync::Once = std::sync::Once::new();
    WAITED.call_once(|| {
        if std::env::args().any(|argument| argument == "--relaunch") {
            std::thread::sleep(std::time::Duration::from_millis(1500));
        }
    });
}

/// 창이 화면에 보이는지 UI가 알려 준다. 숨겨진 동안에는 화면용 메시지를 모아 둔다.
pub fn set_window_shown(app: &AppHandle, shown: bool) {
    WINDOW_SHOWN.store(shown, Ordering::Relaxed);
    if shown { flush_pending_messages(app); }
}

/// 시스템 시작(--minimized)으로 켜졌는지. 창은 UI가 숨기거나 최소화하고, 숨겼다면 `set_window_shown(app, false)`도 불러야 한다.
pub fn started_minimized() -> bool {
    static MINIMIZED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *MINIMIZED.get_or_init(|| std::env::args().any(|argument| argument == "--minimized"))
}

/// 로컬 시간대의 UTC 오프셋(초).
pub fn local_utc_offset_seconds() -> i64 {
    chrono::Local::now().offset().local_minus_utc() as i64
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

    // velopack이 rustls의 ring 기능을 켜도, 시작할 때 구현을 정해 두면 HTTPS 클라이언트를 만들 때 패닉이 나지 않는다.
    #[test]
    fn an_https_client_can_be_built_once_the_crypto_provider_is_installed() {
        install_crypto_provider();
        assert!(rustls::crypto::CryptoProvider::get_default().is_some());
        reqwest::Client::builder().build().expect("https client");
        // 두 번 불러도 괜찮다.
        install_crypto_provider();
    }

    #[test]
    fn user_data_leaves_the_install_folder_and_the_app_files_stay() {
        let root = temp("data-split");
        let (install, data) = (root.join("Cloudroom"), root.join("CloudroomData"));
        fs::create_dir_all(install.join("cache").join("emoji_profile")).unwrap();
        fs::create_dir_all(install.join("current")).unwrap();
        fs::write(install.join("cache").join("emoji_profile").join("a.png"), "png").unwrap();
        fs::write(install.join("settings.json"), "{}").unwrap();
        fs::write(install.join("Update.exe"), "u").unwrap();
        fs::write(install.join("current").join("cloudroom.exe"), "app").unwrap();
        // 새 폴더에 이미 있는 파일은 덮어쓰지 않고, 폴더는 합친다.
        fs::create_dir_all(data.join("cache").join("emoji_profile")).unwrap();
        fs::write(data.join("cache").join("emoji_profile").join("b.png"), "b").unwrap();
        move_user_data(&install, &data).unwrap();
        assert_eq!(fs::read_to_string(data.join("settings.json")).unwrap(), "{}");
        assert!(data.join("cache").join("emoji_profile").join("a.png").exists());
        assert!(data.join("cache").join("emoji_profile").join("b.png").exists());
        assert!(install.join("Update.exe").exists() && install.join("current").join("cloudroom.exe").exists());
        assert!(!install.join("settings.json").exists());
        assert!(!data.join("Update.exe").exists() && !data.join("current").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn when_both_folders_have_settings_the_newer_one_wins_and_the_other_is_kept_as_old() {
        let root = temp("data-newer");
        let (install, data) = (root.join("Cloudroom"), root.join("CloudroomData"));
        fs::create_dir_all(&install).unwrap();
        fs::create_dir_all(&data).unwrap();
        fs::write(install.join("settings.json"), "live").unwrap();
        fs::write(data.join("settings.json"), "stale").unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        fs::File::options().write(true).open(data.join("settings.json")).unwrap().set_modified(old).unwrap();
        move_user_data(&install, &data).unwrap();
        assert_eq!(fs::read_to_string(data.join("settings.json")).unwrap(), "live");
        assert_eq!(fs::read_to_string(data.join("settings.json.old")).unwrap(), "stale");
        let _ = fs::remove_dir_all(&root);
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
