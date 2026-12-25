//! Host 테스트가 함께 쓰는 것: 부른 일을 받아 적는 백엔드(`Recording`)와, 창 없이 호스트를 세우는 무대(`Stage`).
#![allow(dead_code)]
use std::{
    cell::RefCell,
    collections::VecDeque,
    rc::Rc,
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

use cloudroom_app::{
    host::{Backend, Host, HostEvent, Msg, Reply},
    notices::NoticeStore,
};
use cloudroom_core::shim::CoreEvent;
use cloudroom_logic::{account, room::RoomState, session, settings::Settings, sounds, startup};
use futures::channel::oneshot;
use gpui::{AppContext as _, BackgroundExecutor, Context, Entity, TestAppContext};
use serde_json::{Value, json};

/// 테스트의 시계가 시작하는 시각(ms). 2027년 어느 날.
pub const EPOCH_MS: i64 = 1_800_000_000_000;

/// 호스트가 백엔드에 시킨 일 하나. 확인에 쓰는 값만 적는다.
#[derive(Debug, Clone, PartialEq)]
pub enum Call {
    SaveSettings,
    WriteLog(String),
    OpenLogFolder,
    SetLogging(bool),
    SetInputLogging(bool),
    Connect { connection_id: u64, create: bool, code: Option<String> },
    Disconnect { leave: bool },
    SendText(String),
    Ping(String),
    Api { method: String, path: String },
    ListOutputDevices,
    SetOutputDevice(Vec<String>),
    PlaySound { url: String, gain: f32 },
    SetSoundCatalog,
    SetSoundState,
    SetSplitClicks(Vec<u8>),
    SetRandomAlphaRows(bool),
    SetSharePenMotion(bool),
    SetChatAlerts { tray: bool, flash: bool },
    FlashTaskbar(bool),
    ShowChatNotification { title: String, body: String },
    ClearChatNotifications,
    OpenUrl(String),
    SetWindowShown(bool),
    TrimMemory,
    RequestInputAccess(bool),
    EnsureChatIcons,
    CheckUpdate,
    ApplyUpdate,
}

/// 나중에 끝나는 호출 한 종류의 답. 정해 둔 답이 있으면 바로 주고, 없으면 테스트가 `answer`로 줄 때까지 기다리게 한다.
pub struct Slot<T> {
    auto: RefCell<Option<Result<T, String>>>,
    waiting: RefCell<VecDeque<oneshot::Sender<Result<T, String>>>>,
}

impl<T: Clone + 'static> Slot<T> {
    fn auto(value: Result<T, String>) -> Self {
        Self { auto: RefCell::new(Some(value)), waiting: RefCell::default() }
    }

    fn held() -> Self {
        Self { auto: RefCell::new(None), waiting: RefCell::default() }
    }

    /// 이제부터 오는 호출에는 이 답을 바로 준다.
    pub fn always(&self, value: Result<T, String>) {
        *self.auto.borrow_mut() = Some(value);
    }

    /// 이제부터 오는 호출은 `answer`를 기다린다.
    pub fn hold(&self) {
        *self.auto.borrow_mut() = None;
    }

    /// 답을 기다리는 호출 수.
    pub fn waiting(&self) -> usize {
        self.waiting.borrow().len()
    }

    /// 가장 먼저 온 호출에 답한다. 호스트가 이어서 일하게 하려면 뒤에 `Stage::settle`을 부른다.
    pub fn answer(&self, value: Result<T, String>) {
        let sender = self.waiting.borrow_mut().pop_front().expect("답을 기다리는 호출이 없다");
        let _ = sender.send(value);
    }

    fn reply(&self) -> Reply<T> {
        if let Some(value) = self.auto.borrow().clone() {
            return Box::pin(async move { value });
        }
        let (sender, receiver) = oneshot::channel();
        self.waiting.borrow_mut().push_back(sender);
        Box::pin(async move { receiver.await.unwrap_or_else(|_| Err("답이 오지 않았다".to_owned())) })
    }
}

/// 부른 일을 받아 적고, 정해 둔 답을 주는 백엔드.
pub struct Recording {
    executor: BackgroundExecutor,
    started: Instant,
    calls: RefCell<Vec<Call>>,
    /// 저장하라고 받은 설정들. 마지막 것이 지금 파일에 있을 내용이다.
    pub saved: RefCell<Vec<Settings>>,
    /// core에 알린 채팅 기록의 주인들. 바뀔 때만 알리므로 같은 값이 연달아 오지 않는다.
    pub chat_owners: RefCell<Vec<Option<String>>>,
    /// `load_settings`가 돌려줄 내용.
    pub stored: RefCell<Result<Value, String>>,
    /// `open_url`과 `open_log_folder`가 실패하게 한다.
    pub fail_open: RefCell<bool>,
    pub connects: Slot<Vec<String>>,
    pub disconnects: Slot<()>,
    pub texts: Slot<()>,
    pub pings: Slot<bool>,
    pub apis: Slot<Value>,
    pub devices: Slot<Vec<startup::OutputDevice>>,
    pub output_device: Slot<bool>,
    pub input_access: Slot<bool>,
    pub update_checks: Slot<Option<startup::UpdateInfo>>,
    pub update_applies: Slot<()>,
}

impl Recording {
    /// 연결과 끊기, API는 테스트가 답할 때까지 기다린다. 나머지는 바로 성공한다.
    pub fn new(executor: BackgroundExecutor, stored: Value) -> Self {
        Self {
            started: executor.now(),
            executor,
            calls: RefCell::default(),
            saved: RefCell::default(),
            chat_owners: RefCell::default(),
            stored: RefCell::new(Ok(stored)),
            fail_open: RefCell::new(false),
            connects: Slot::held(),
            disconnects: Slot::held(),
            texts: Slot::auto(Ok(())),
            pings: Slot::auto(Ok(true)),
            apis: Slot::held(),
            devices: Slot::auto(Ok(Vec::new())),
            output_device: Slot::auto(Ok(true)),
            input_access: Slot::auto(Ok(true)),
            update_checks: Slot::auto(Ok(None)),
            update_applies: Slot::auto(Ok(())),
        }
    }

    fn note(&self, call: Call) {
        self.calls.borrow_mut().push(call);
    }

    /// 지금까지 받아 적은 일.
    pub fn calls(&self) -> Vec<Call> {
        self.calls.borrow().clone()
    }

    /// 받아 적은 일을 꺼내고 비운다. 다음 확인은 이 뒤의 일만 본다.
    pub fn take(&self) -> Vec<Call> {
        std::mem::take(&mut *self.calls.borrow_mut())
    }

    /// 조건에 맞는 일의 수.
    pub fn count(&self, f: impl Fn(&Call) -> bool) -> usize {
        self.calls.borrow().iter().filter(|call| f(call)).count()
    }

    /// 서버로 보낸 글자 메시지들.
    pub fn sent(&self) -> Vec<Value> {
        self.calls.borrow().iter().filter_map(|call| if let Call::SendText(text) = call { serde_json::from_str(text).ok() } else { None }).collect()
    }

    fn open(&self) -> Result<(), String> {
        if *self.fail_open.borrow() { Err("열 수 없다".to_owned()) } else { Ok(()) }
    }
}

impl Backend for Recording {
    fn now_ms(&self) -> i64 {
        EPOCH_MS + self.executor.now().duration_since(self.started).as_millis() as i64
    }

    fn utc_offset_seconds(&self) -> i64 {
        0
    }

    fn app_version(&self) -> String {
        "0.0.0-test".to_owned()
    }

    fn build_hash(&self) -> Option<String> {
        None
    }

    fn built_at(&self) -> Option<u64> {
        None
    }

    fn is_dev_build(&self) -> bool {
        false
    }

    fn load_settings(&self) -> Result<Value, String> {
        self.stored.borrow().clone()
    }

    fn save_settings(&self, settings: &Settings) -> Result<(), String> {
        self.note(Call::SaveSettings);
        self.saved.borrow_mut().push(settings.clone());
        Ok(())
    }

    fn set_chat_owner(&self, owner: Option<String>) {
        self.chat_owners.borrow_mut().push(owner);
    }

    fn log_path(&self) -> Result<String, String> {
        Ok("test.log".to_owned())
    }

    fn write_log(&self, line: String) {
        self.note(Call::WriteLog(line));
    }

    fn open_log_folder(&self) -> Result<(), String> {
        self.note(Call::OpenLogFolder);
        self.open()
    }

    fn set_logging(&self, enabled: bool) {
        self.note(Call::SetLogging(enabled));
    }

    fn set_input_logging(&self, enabled: bool) {
        self.note(Call::SetInputLogging(enabled));
    }

    fn connect(&self, params: Box<session::ConnectParams>) -> Reply<Vec<String>> {
        self.note(Call::Connect { connection_id: params.connection_id, create: params.create, code: params.code.clone() });
        self.connects.reply()
    }

    fn disconnect(&self, leave: bool) -> Reply<()> {
        self.note(Call::Disconnect { leave });
        self.disconnects.reply()
    }

    fn send_text(&self, text: String) -> Reply<()> {
        self.note(Call::SendText(text));
        self.texts.reply()
    }

    fn ping(&self, server_url: String) -> Reply<bool> {
        self.note(Call::Ping(server_url));
        self.pings.reply()
    }

    fn api(&self, _server_url: String, method: account::Method, path: String, _token: Option<String>, _body: Option<Value>) -> Reply<Value> {
        self.note(Call::Api { method: method.as_str().to_owned(), path });
        self.apis.reply()
    }

    fn list_output_devices(&self) -> Reply<Vec<startup::OutputDevice>> {
        self.note(Call::ListOutputDevices);
        self.devices.reply()
    }

    fn set_output_device(&self, order: Vec<String>) -> Reply<bool> {
        self.note(Call::SetOutputDevice(order));
        self.output_device.reply()
    }

    fn play_sound(&self, url: String, gain: f32) {
        self.note(Call::PlaySound { url, gain });
    }

    fn set_sound_catalog(&self, _catalog: &sounds::SoundCatalog) {
        self.note(Call::SetSoundCatalog);
    }

    fn set_sound_state(&self, _audio: &sounds::AudioSettings, _room: &RoomState) {
        self.note(Call::SetSoundState);
    }

    fn set_split_clicks(&self, kinds: Vec<u8>) {
        self.note(Call::SetSplitClicks(kinds));
    }

    fn set_random_alpha_rows(&self, enabled: bool) {
        self.note(Call::SetRandomAlphaRows(enabled));
    }

    fn set_share_pen_motion(&self, enabled: bool) {
        self.note(Call::SetSharePenMotion(enabled));
    }

    fn set_chat_alerts(&self, tray: bool, flash: bool) {
        self.note(Call::SetChatAlerts { tray, flash });
    }

    fn flash_taskbar(&self, on: bool) {
        self.note(Call::FlashTaskbar(on));
    }

    fn show_chat_notification(&self, title: String, body: String, _emoji: String) {
        self.note(Call::ShowChatNotification { title, body });
    }

    fn clear_chat_notifications(&self) {
        self.note(Call::ClearChatNotifications);
    }

    fn open_url(&self, url: &str) -> Result<(), String> {
        self.note(Call::OpenUrl(url.to_owned()));
        self.open()
    }

    fn set_window_shown(&self, shown: bool) {
        self.note(Call::SetWindowShown(shown));
    }

    fn trim_memory(&self) {
        self.note(Call::TrimMemory);
    }

    fn input_access(&self) -> bool {
        true
    }

    fn request_input_access(&self, open_settings: bool) -> Reply<bool> {
        self.note(Call::RequestInputAccess(open_settings));
        self.input_access.reply()
    }

    fn ensure_chat_icons(&self) {
        self.note(Call::EnsureChatIcons);
    }

    fn check_update(&self, _server_url: String) -> Reply<Option<startup::UpdateInfo>> {
        self.note(Call::CheckUpdate);
        self.update_checks.reply()
    }

    fn update_state(&self) -> Result<Option<startup::UpdateStateData>, String> {
        Ok(None)
    }

    fn apply_update(&self, _info: startup::UpdateInfo) -> Reply<()> {
        self.note(Call::ApplyUpdate);
        self.update_applies.reply()
    }
}

/// 손님으로 바로 홈에 들어가는 설정.
pub fn guest() -> Value {
    json!({ "serverUrl": "http://test.invalid", "isGuest": true, "nickname": "수줍은 수달" })
}

/// 서버의 입장 완료 메시지. 참가자는 n명이고 나는 0번 자리다.
pub fn joined(code: &str, n: usize) -> String {
    let members: Vec<Value> = (0..n).map(|i| json!({ "slot": i, "cid": format!("c{i}"), "nick": format!("n{i}") })).collect();
    json!({ "t": "joined", "code": code, "me": 0, "host": 0, "members": members, "public": false, "chat": true }).to_string()
}

/// 서버가 주는 자리 키 메시지.
pub fn resume(code: &str, key: &str) -> String {
    json!({ "t": "resume", "code": code, "key": key }).to_string()
}

/// 창 없이 세운 호스트와 그 주변.
pub struct Stage {
    pub cx: TestAppContext,
    pub host: Entity<Host>,
    pub backend: Rc<Recording>,
    /// core 이벤트를 넣는 쪽.
    pub events: tokio::sync::mpsc::UnboundedSender<CoreEvent>,
    seen: Rc<RefCell<Vec<HostEvent>>>,
}

impl Stage {
    /// 호스트를 만든다. 아직 시작하지는 않는다.
    pub fn new(stored: Value) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let cx = TestAppContext::single();
        let backend = Rc::new(Recording::new(cx.executor(), stored));
        let (events, receiver) = tokio::sync::mpsc::unbounded_channel();
        // 안내 기록은 테스트마다 다른 임시 파일에 둔다.
        let notices = std::env::temp_dir().join(format!("cloudroom-host-test-{}-{}.json", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
        let _ = std::fs::remove_file(&notices);
        let for_host: Rc<dyn Backend> = backend.clone();
        let host = cx.update(|cx| cx.new(|cx| Host::new(for_host, receiver, sounds::SoundCatalog::default(), NoticeStore::load(notices), cx)));
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = seen.clone();
        cx.update(|cx| cx.subscribe(&host, move |_, event: &HostEvent, _| sink.borrow_mut().push(event.clone())).detach());
        Self { cx, host, backend, events, seen }
    }

    /// 호스트를 만들고 시작 순서를 끝까지 돌린다.
    pub fn started(stored: Value) -> Self {
        let stage = Self::new(stored);
        stage.host(|host, cx| host.begin(cx));
        stage.settle();
        stage
    }

    /// 손님으로 시작해 구름을 만들고 들어간 상태. 받아 적은 일과 화면 이벤트는 비워 둔다.
    pub fn in_room(code: &str) -> Self {
        let stage = Self::started(guest());
        stage.send(Msg::Session(session::Input::Enter { intent: session::Intent::Create, code: None }));
        stage.backend.connects.answer(Ok(vec![joined(code, 2), resume(code, "key1")]));
        stage.settle();
        assert!(stage.read(|host| host.session().is_joined()), "구름에 들어가지 못했다");
        stage.backend.take();
        stage.events();
        stage
    }

    /// 호스트를 고친다.
    pub fn host<R>(&self, f: impl FnOnce(&mut Host, &mut Context<Host>) -> R) -> R {
        self.cx.update(|cx| self.host.update(cx, f))
    }

    /// 호스트를 읽는다.
    pub fn read<R>(&self, f: impl FnOnce(&Host) -> R) -> R {
        self.cx.update(|cx| f(self.host.read(cx)))
    }

    /// 입력 하나를 넣고 이어지는 일을 끝까지 돌린다.
    pub fn send(&self, msg: Msg) {
        self.host(|host, cx| host.send(msg, cx));
        self.settle();
    }

    /// 지금 할 수 있는 일을 모두 한다. 타이머는 시계를 돌려야 울린다.
    pub fn settle(&self) {
        self.cx.run_until_parked();
    }

    /// 시계를 돌린다. 타이머와 `now_ms`가 함께 간다.
    pub fn advance(&self, ms: u64) {
        self.cx.executor().advance_clock(Duration::from_millis(ms));
        self.cx.run_until_parked();
    }

    /// core 이벤트 하나를 보낸다.
    pub fn core_event(&self, name: &str, payload: Value) {
        self.events.send(CoreEvent { name: name.to_owned(), payload }).expect("호스트가 이벤트를 받지 않는다");
        self.settle();
    }

    /// 지금 연결로 서버 메시지가 온 것처럼 한다.
    pub fn server(&self, message: Value) {
        let connection_id = self.read(|host| host.session().attempt_id());
        self.core_event("session-message", json!({ "connectionId": connection_id, "text": message.to_string() }));
    }

    /// 지금까지 나온 화면 이벤트를 꺼내고 비운다.
    pub fn events(&self) -> Vec<HostEvent> {
        std::mem::take(&mut *self.seen.borrow_mut())
    }

    /// 지금까지 나온 토스트 글.
    pub fn toasts(&self) -> Vec<String> {
        self.seen
            .borrow()
            .iter()
            .filter_map(|event| match event {
                HostEvent::Toast(text) => Some(text.clone()),
                _ => None,
            })
            .collect()
    }
}
