//! 호스트가 백엔드에 시키는 일의 목록(`Backend`)과, 그것을 cloudroom-core로 하는 구현(`CoreBackend`).
//!
//! 호스트는 core를 직접 부르지 않고 이 목록만 쓴다. 그래서 테스트는 core 대신 받아 적는 구현을 끼울 수 있다.
//! 목록에는 logic의 타입만 나온다. core의 핸들, tokio 런타임, core와 logic 사이의 변환은 `CoreBackend` 안에 둔다.
use std::{future::Future, pin::Pin};

use cloudroom_core::{self as core, shim::{AppHandle, async_runtime}};
use cloudroom_logic::{account, room::RoomState, session, settings::Settings, sounds, startup};
use serde_json::Value;

use crate::assets;

/// 나중에 끝나는 호출의 답. 일은 호출한 때에 시작하고, 이 값을 버려도 멈추지 않는다.
pub type Reply<T> = Pin<Box<dyn Future<Output = Result<T, String>>>>;

/// 호스트가 백엔드에 시키는 일. 메인 스레드에서만 부른다.
pub trait Backend {
    // ----- 시계 -----

    /// 지금 시각(ms, 1970년부터).
    fn now_ms(&self) -> i64;
    /// 이 컴퓨터의 시간대가 UTC보다 몇 초 앞서는지.
    fn utc_offset_seconds(&self) -> i64;

    // ----- 앱 정보 -----

    fn app_version(&self) -> String;
    /// 빌드의 커밋 해시. 정식 빌드가 아니면 None.
    fn build_hash(&self) -> Option<String>;
    /// 빌드한 시각(초, 1970년부터). 정식 빌드가 아니거나 모르면 None.
    fn built_at(&self) -> Option<u64>;
    fn is_dev_build(&self) -> bool;

    // ----- 설정 파일과 로그 -----

    fn load_settings(&self) -> Result<Value, String>;
    fn save_settings(&self, settings: &Settings) -> Result<(), String>;
    /// 채팅 기록을 보관할 때 쓰는 주인(로그인한 계정)을 알린다.
    fn set_chat_owner(&self, owner: Option<String>);
    fn log_path(&self) -> Result<String, String>;
    fn write_log(&self, line: String);
    fn open_log_folder(&self) -> Result<(), String>;
    fn set_logging(&self, enabled: bool);
    fn set_input_logging(&self, enabled: bool);

    // ----- 서버 -----

    /// 구름에 연결한다. 답은 연결 전에 쌓인 서버 메시지.
    fn connect(&self, params: Box<session::ConnectParams>) -> Reply<Vec<String>>;
    fn disconnect(&self, leave: bool) -> Reply<()>;
    /// 연결된 구름에 글자 메시지를 보낸다.
    fn send_text(&self, text: String) -> Reply<()>;
    /// 서버에 닿는지. 알 수 없으면 Err.
    fn ping(&self, server_url: String) -> Reply<bool>;
    fn api(&self, server_url: String, method: account::Method, path: String, token: Option<String>, body: Option<Value>) -> Reply<Value>;

    // ----- 소리 -----

    fn list_output_devices(&self) -> Reply<Vec<startup::OutputDevice>>;
    /// 출력 장치를 바꾼다. 답은 그 장치로 소리가 나가는지.
    fn set_output_device(&self, name: Option<String>) -> Reply<bool>;
    /// 소리 하나를 낸다. 결과는 보지 않는다.
    fn play_sound(&self, url: String, gain: f32);
    fn set_sound_catalog(&self, catalog: &sounds::SoundCatalog);
    /// 소리 설정과 참가자의 소리 묶음, 음량, 자리를 알린다.
    fn set_sound_state(&self, audio: &sounds::AudioSettings, room: &RoomState);
    fn set_split_clicks(&self, kinds: Vec<u8>);
    fn set_random_alpha_rows(&self, enabled: bool);

    // ----- 시스템 -----

    fn set_chat_alerts(&self, tray: bool, flash: bool);
    fn flash_taskbar(&self, on: bool);
    fn show_chat_notification(&self, title: String, body: String, emoji: String);
    fn clear_chat_notifications(&self);
    fn open_url(&self, url: &str) -> Result<(), String>;
    fn set_window_shown(&self, shown: bool);
    /// 창이 한동안 숨겨져 있어 쓰지 않는 메모리를 시스템에 돌려준다.
    fn trim_memory(&self);
    /// macOS 입력 모니터링 권한을 요청한다. 답은 권한이 있는지.
    /// macOS 입력 모니터링 권한이 지금 있는지. 다른 운영체제에서는 늘 참이다.
    fn input_access(&self) -> bool;
    fn request_input_access(&self, open_settings: bool) -> Reply<bool>;
    /// 채팅 알림에 붙일 이모지 그림을 만들어 둔다. 오래 걸리므로 화면 스레드 밖에서 한다.
    fn ensure_chat_icons(&self);

    // ----- 업데이트 -----

    fn check_update(&self, server_url: String) -> Reply<Option<startup::UpdateInfo>>;
    fn update_state(&self) -> Result<Option<startup::UpdateStateData>, String>;
    fn apply_update(&self, info: startup::UpdateInfo) -> Reply<()>;
}

/// cloudroom-core로 일하는 구현.
pub struct CoreBackend {
    core: AppHandle,
}

impl CoreBackend {
    /// `core::start`가 돌려준 핸들로 만든다.
    pub fn new(core: AppHandle) -> Self {
        Self { core }
    }

    fn session(&self) -> std::sync::Arc<core::SessionState> {
        self.core.state::<core::SessionState>()
    }

    fn engine(&self) -> std::sync::Arc<core::audio::AudioEngine> {
        self.core.state::<core::audio::AudioEngine>()
    }
}

/// core의 런타임에서 바로 돌리기 시작하고, 끝나면 답을 준다.
fn spawn<T: Send + 'static>(future: impl Future<Output = Result<T, String>> + Send + 'static) -> Reply<T> {
    let handle = async_runtime::spawn(future);
    Box::pin(async move { handle.await.map_err(|e| e.to_string()).and_then(|inner| inner) })
}

impl Backend for CoreBackend {
    fn now_ms(&self) -> i64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
    }

    fn utc_offset_seconds(&self) -> i64 {
        core::local_utc_offset_seconds()
    }

    fn app_version(&self) -> String {
        core::app_version()
    }

    fn build_hash(&self) -> Option<String> {
        core::app_build().map(|build| build.hash)
    }

    fn built_at(&self) -> Option<u64> {
        core::app_build().and_then(|build| build.built_at)
    }

    fn is_dev_build(&self) -> bool {
        core::is_dev_build()
    }

    fn load_settings(&self) -> Result<Value, String> {
        serde_json::to_value(core::load_settings()).map_err(|e| e.to_string())
    }

    fn save_settings(&self, settings: &Settings) -> Result<(), String> {
        core::save_settings(settings.clone())
    }

    fn set_chat_owner(&self, owner: Option<String>) {
        core::cachefile::set_owner(owner);
    }

    fn log_path(&self) -> Result<String, String> {
        core::get_diagnostic_log_path()
    }

    fn write_log(&self, line: String) {
        core::write_diagnostic_log(line);
    }

    fn open_log_folder(&self) -> Result<(), String> {
        core::open_log_folder()
    }

    fn set_logging(&self, enabled: bool) {
        core::set_logging(enabled);
    }

    fn set_input_logging(&self, enabled: bool) {
        core::set_input_logging(enabled);
    }

    fn connect(&self, params: Box<session::ConnectParams>) -> Reply<Vec<String>> {
        let p = *params;
        spawn(core::connect_session(
            self.core.clone(), self.session(), p.server_url, p.nickname, p.token, p.key_sound, p.mouse_sound, p.pen_sound, p.create, p.code,
            Some(p.random), Some(p.emoji), p.resume_key, p.ticket, p.gid, Some(p.public), Some(p.chat), p.connection_id,
        ))
    }

    fn disconnect(&self, leave: bool) -> Reply<()> {
        spawn(core::disconnect_session(self.session(), Some(leave)))
    }

    fn send_text(&self, text: String) -> Reply<()> {
        spawn(core::send_session_text(self.session(), text))
    }

    fn ping(&self, server_url: String) -> Reply<bool> {
        spawn(async move { Ok(core::ping_server(server_url).await) })
    }

    fn api(&self, server_url: String, method: account::Method, path: String, token: Option<String>, body: Option<Value>) -> Reply<Value> {
        spawn(core::api_request(server_url, method.as_str().to_owned(), path, token, body))
    }

    fn list_output_devices(&self) -> Reply<Vec<startup::OutputDevice>> {
        spawn(async { Ok(core::list_output_devices().into_iter().map(|d| startup::OutputDevice { id: d.id, name: d.name }).collect()) })
    }

    fn set_output_device(&self, name: Option<String>) -> Reply<bool> {
        spawn(core::set_output_device(self.engine(), name))
    }

    fn play_sound(&self, url: String, gain: f32) {
        async_runtime::spawn(core::play_sound(self.core.clone(), self.engine(), url, gain, None, None, None, None, None, None));
    }

    fn set_sound_catalog(&self, catalog: &sounds::SoundCatalog) {
        match assets::core_catalog(catalog) {
            Ok(catalog) => core::soundcore::set_sound_catalog(catalog),
            Err(error) => eprintln!("sound catalog: {error}"),
        }
    }

    fn set_sound_state(&self, audio: &sounds::AudioSettings, room: &RoomState) {
        match assets::core_sound_state(audio, room) {
            Ok(state) => core::soundcore::set_sound_state(self.core.clone(), state),
            Err(error) => eprintln!("sound state: {error}"),
        }
    }

    fn set_split_clicks(&self, kinds: Vec<u8>) {
        core::set_split_clicks(kinds);
    }

    fn set_random_alpha_rows(&self, enabled: bool) {
        core::set_random_alpha_rows(enabled);
    }

    fn set_chat_alerts(&self, tray: bool, flash: bool) {
        core::set_chat_alerts(tray, flash);
    }

    fn flash_taskbar(&self, on: bool) {
        core::flash_taskbar(self.core.clone(), on);
    }

    fn show_chat_notification(&self, title: String, body: String, emoji: String) {
        core::show_chat_notification(self.core.clone(), title, body, Some(emoji));
    }

    fn clear_chat_notifications(&self) {
        core::clear_chat_notifications();
    }

    fn open_url(&self, url: &str) -> Result<(), String> {
        core::open_external_url(url.to_owned())
    }

    fn set_window_shown(&self, shown: bool) {
        core::set_window_shown(&self.core, shown);
    }

    fn trim_memory(&self) {
        core::trim_working_set();
    }

    fn input_access(&self) -> bool {
        core::input_access()
    }

    fn request_input_access(&self, open_settings: bool) -> Reply<bool> {
        spawn(core::request_input_access(self.core.clone(), open_settings))
    }

    fn ensure_chat_icons(&self) {
        async_runtime::spawn_blocking(|| {
            crate::chat_icons::ensure();
        });
    }

    fn check_update(&self, server_url: String) -> Reply<Option<startup::UpdateInfo>> {
        spawn(async move {
            match core::check_update(server_url).await? {
                // core와 logic의 업데이트 정보는 모양이 같아 JSON으로 옮긴다.
                Some(info) => serde_json::to_value(info).and_then(serde_json::from_value).map(Some).map_err(|e| e.to_string()),
                None => Ok(None),
            }
        })
    }

    fn update_state(&self) -> Result<Option<startup::UpdateStateData>, String> {
        match core::update_state() {
            Some(state) => serde_json::from_value(state).map(Some).map_err(|e| e.to_string()),
            None => Ok(None),
        }
    }

    fn apply_update(&self, info: startup::UpdateInfo) -> Reply<()> {
        match serde_json::to_value(&info).and_then(serde_json::from_value::<core::updater::UpdateInfo>) {
            Ok(info) => spawn(core::apply_update(self.core.clone(), info)),
            Err(error) => Box::pin(async move { Err(error.to_string()) }),
        }
    }
}
