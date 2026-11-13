//! 로직(cloudroom-logic)의 리듀서와 백엔드(cloudroom-core)를 잇는 호스트.
//!
//! - core가 보내는 이벤트를 메인 스레드에서 받아 리듀서 입력으로 바꾼다.
//! - 리듀서가 돌려준 효과를 core 호출로 실행하고, 결과를 다시 입력으로 넣는다.
//! - 화면이 할 일(토스트, 팝업 닫기, 채팅 등)은 `HostEvent`로 내보낸다. 화면은 이 엔티티를 구독한다.
//!
//! 화면이 쓰는 길은 넷이다. 상태는 밖에서 고칠 수 없다.
//! - 그릴 값: `screen`, `session_model`, `settings_model`, `profile_view` (host/view.rs).
//! - 리듀서 입력: `send`.
//! - 호스트가 판단까지 하는 일: `toggle_switch`, `send_chat`, `edit_settings` 등.
//! - 알림: `HostEvent` (host/event.rs).
//!
//! 세 리듀서는 main.js의 같은 구간을 겹쳐 옮긴 곳이 있어, 흐름마다 주인을 하나로 정했다.
//! - 시작 순서와 업데이트: `startup`. (`session::Input::Start`는 쓰지 않는다)
//! - 입력 단계와 계정 대화상자: `account`.
//! - 연결, 연결 끊김 팝업과 재시도, 구름 안: `session`. 다른 둘의 `ShowOffline`과 `OfflineCheck` 타이머는 여기로 넘긴다.
use std::{collections::{HashMap, VecDeque}, rc::Rc, time::Duration};

use cloudroom_core::shim::{AppHandle, CoreEvent};
use cloudroom_logic::{account, chat::{self, ChatState}, chat_rules::{self, ChatLimiter, SendDecision, ServerBlockedAction}, fields::{self, PromptStep}, room::{self, Rand, RoomState, SwitchKind, ToggleAction, XorShift64}, session, settings::Settings, sounds, startup};
use gpui_kit::*;
use serde_json::Value;

use crate::{assets, notices::NoticeStore, session::chat as chat_view};

pub mod backend;
mod event;
mod view;
pub use backend::{Backend, CoreBackend, Reply};
pub use event::HostEvent;
pub use view::Screen;

/// 무작위 별명에 쓰는 형용사 목록.
const ADJECTIVES: &str = include_str!("../../client/resources/words/adjectives.txt");
/// 무작위 별명에 쓰는 동물 목록.
const ANIMALS: &str = include_str!("../../client/resources/words/animals.txt");

/// 리듀서 하나에 넣을 입력.
pub enum Msg {
    /// 시작 흐름.
    Startup(startup::Input),
    /// 계정 흐름.
    Account(account::Input),
    /// 구름 접속.
    Session(session::Input),
}

/// 채팅을 보내려 한 결과.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatSend {
    /// 공백뿐이라 아무 일도 없다.
    Empty,
    /// 보냈다. 입력 칸을 비운다.
    Sent,
    /// 너무 자주 보내 막혔다. 입력 칸은 두고 보내기 버튼을 흔든다.
    Blocked,
}

/// 공개 구름이나 채팅 스위치를 누른 결과.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchClick {
    /// 화면이 더 할 일은 없다. 바꿀 수 있으면 서버에 보냈고, 스위치는 서버가 알려 준 뒤에 넘어간다.
    Done,
    /// 지금은 바꿀 수 없다. 이 안내를 보여 주고 스위치를 흔든다.
    Blocked(&'static str),
    /// 처음 켜는 것이라 안내 창으로 묻는다. 답은 `Host::answer_notice`로 알린다.
    Ask(SwitchKind),
}

impl EventEmitter<HostEvent> for Host {}

/// 구름 복귀(resumeSession)를 요청한 쪽.
enum ResumeWaiter {
    Startup(u64),
    Account(u64),
}

/// 리듀서와 설정을 들고 효과를 실행한다.
pub struct Host {
    backend: Rc<dyn Backend>,
    /// 설정 전체. 리듀서가 고치고 `Persist` 효과로 저장한다.
    settings: Settings,
    /// 시작 순서와 업데이트 팝업.
    startup: startup::Startup,
    /// 입력 단계와 계정.
    account: account::Account,
    /// 구름 접속.
    session: session::Session,
    /// 소리 묶음 목록.
    catalog: sounds::SoundCatalog,
    /// 한 번만 보여 주는 안내의 기록.
    notices: NoticeStore,
    /// 설정 창에 보일 출력 장치.
    audio_devices: Vec<startup::OutputDevice>,
    /// 자리비움 상태 (presence 이벤트).
    sleeping: bool,
    /// 구름 안의 상태: 참가자, 자리 배치, 사용자 음량. 값은 구름 접속 리듀서에서 옮겨 온다.
    room: RoomState,
    /// 열려 있는 프로필 창의 내용.
    profile: Option<room::ProfileData>,
    /// 개발 빌드에서 세는 최근 입력 횟수.
    recent_inputs: room::RecentInputs,
    /// 이 구름의 채팅 기록.
    chat: ChatState,
    /// 채팅 전송 제한과 "진정하세요" 말풍선의 상태.
    limiter: ChatLimiter,
    /// 채팅 기록이 바뀔 때마다 올리는 번호. 화면이 다시 그릴지 정할 때 본다.
    chat_rev: u64,
    /// core에 마지막으로 알린 채팅 기록의 주인. 아직 알리지 않았으면 None.
    chat_owner_sent: Option<Option<String>>,
    /// 그릴 모양으로 바꿔 둔 채팅 줄과 그때의 (번호, 24시간제, 날짜).
    chat_lines: Option<((u64, bool, i64), Rc<Vec<chat_view::Line>>)>,
    /// 창에 포커스가 있는지와 창이 보이는지. 둘 다 참이어야 채팅을 읽은 것으로 친다 (isClientActive).
    window_active: bool,
    window_visible: bool,
    /// 숨긴 뒤 메모리를 돌려주는 타이머를 구분하는 번호. 보이거나 다시 숨길 때마다 올라가 낡은 타이머를 무효로 만든다.
    trim_gen: u64,
    /// room.members로 옮겨 둔 리듀서의 참가자 목록.
    mirrored: Vec<session::Member>,
    rng: XorShift64,
    /// 내 말하는 중 표시를 마지막으로 켠 시각(ms).
    last_input_flash: i64,
    split_clicks: sounds::SplitClicksSync,
    queue: VecDeque<Msg>,
    pumping: bool,
    timers: HashMap<String, Task<()>>,
    resume_waiters: VecDeque<ResumeWaiter>,
    was_joined: bool,
    window: Option<AnyWindowHandle>,
    _tasks: Vec<Task<()>>,
}

/// JSON에서 문자열 필드를 꺼낸다.
/// 창이 숨겨진 뒤 메모리를 돌려주기까지 기다리는 시간. 환경변수 CLOUDROOM_TRIM_DELAY_MS로 바꿔 측정할 수 있다.
/// 숨겨 둔 동안 메모리를 다시 돌려주는 간격.
const TRIM_REPEAT: Duration = Duration::from_secs(120);
/// 보이는 동안의 첫 정리까지와 그 뒤의 간격.
const TRIM_VISIBLE_FIRST: Duration = Duration::from_secs(60);
const TRIM_VISIBLE_REPEAT: Duration = Duration::from_secs(600);

fn trim_delay() -> Duration {
    let ms = std::env::var("CLOUDROOM_TRIM_DELAY_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(30_000);
    Duration::from_millis(ms)
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_owned)
}

/// 구름 쪽 화면 이름을 계정 쪽 이름으로 바꾼다.
fn account_view(view: session::View) -> account::View {
    match view {
        session::View::Home => account::View::Home,
        session::View::Prompt => account::View::Prompt,
        session::View::Session => account::View::Session,
    }
}

impl Host {
    /// core를 켠 뒤 한 번 만든다. `events`는 `core::start`가 돌려준 수신기다.
    pub fn with_core(core: AppHandle, events: tokio::sync::mpsc::UnboundedReceiver<CoreEvent>, cx: &mut Context<Self>) -> Self {
        let catalog = assets::load_sound_catalog(&core.resources_dir());
        let notices = NoticeStore::load(NoticeStore::default_path().unwrap_or_default());
        let mut host = Self::new(Rc::new(CoreBackend::new(core)), events, catalog, notices, cx);
        // core가 메인 스레드에서 해야 하는 일(macOS 권한 요청 등)을 받아 실행한다.
        let (main_tx, mut main_rx) = tokio::sync::mpsc::unbounded_channel::<Box<dyn FnOnce() + Send>>();
        cloudroom_core::shim::set_main_thread_dispatcher(move |job| {
            let _ = main_tx.send(job);
        });
        host._tasks.push(cx.spawn(async move |_, _| {
            while let Some(job) = main_rx.recv().await {
                job();
            }
        }));
        host
    }

    /// 백엔드와 이벤트 통로, 소리 목록, 안내 기록을 받아 만든다. 테스트는 받아 적는 백엔드를 준다.
    pub fn new(backend: Rc<dyn Backend>, mut events: tokio::sync::mpsc::UnboundedReceiver<CoreEvent>, catalog: sounds::SoundCatalog, notices: NoticeStore, cx: &mut Context<Self>) -> Self {
        let startup = startup::Startup::new(assets::changelog(), assets::startup_catalog(&catalog));
        // core 이벤트를 메인 스레드로 옮긴다.
        let drain = cx.spawn(async move |this, cx| {
            while let Some(event) = events.recv().await {
                if this.update(cx, |host, cx| host.on_core_event(event, cx)).is_err() {
                    break;
                }
            }
        });
        let seed = backend.now_ms() as u64 | 1;
        Self {
            backend,
            settings: Settings::default(),
            startup,
            account: account::Account::new(),
            session: session::Session::new(cfg!(target_os = "macos")),
            catalog,
            notices,
            audio_devices: Vec::new(),
            sleeping: false,
            room: RoomState::new(),
            profile: None,
            recent_inputs: room::RecentInputs::default(),
            chat: ChatState::new(),
            limiter: ChatLimiter::new(),
            chat_rev: 0,
            chat_owner_sent: None,
            chat_lines: None,
            window_active: false,
            window_visible: true,
            trim_gen: 0,
            mirrored: Vec::new(),
            rng: XorShift64(seed),
            last_input_flash: 0,
            split_clicks: sounds::SplitClicksSync::default(),
            queue: VecDeque::new(),
            pumping: false,
            timers: HashMap::new(),
            resume_waiters: VecDeque::new(),
            was_joined: false,
            window: None,
            _tasks: vec![drain],
        }
    }

    /// 시작 순서를 돌리기 시작한다 (initialize).
    pub fn begin(&mut self, cx: &mut Context<Self>) {
        self.send(Msg::Startup(startup::Input::Begin), cx);
    }

    /// 창을 붙인다. 창이 가려지거나 다시 보일 때 core에 알리고, 작업표시줄 깜빡임에 이 창을 쓴다.
    pub fn attach_window(host: &Entity<Self>, window: &mut Window, cx: &mut App) {
        host.update(cx, |host, _| host.window = Some(window.window_handle()));
        let weak = host.downgrade();
        window
            .observe_window_visibility(move |visibility, _, cx| {
                let _ = weak.update(cx, |host, cx| {
                    host.window_visible = visibility.is_visible();
                    host.backend.set_window_shown(host.window_visible);
                    host.schedule_trim(cx);
                });
            })
            .detach();
    }

    /// macOS 입력 모니터링 권한이 지금 있는지.
    pub fn input_access(&self) -> bool {
        self.backend.input_access()
    }

    /// 진단 로그에 한 줄 적는다. 화면이 겪은 일을 남길 때 쓴다.
    pub fn log(&self, line: String) {
        self.backend.write_log(line);
    }

    /// macOS 입력 모니터링 권한을 요청한다. 아직 답한 적이 없으면 시스템 창이 뜨고,
    /// 이미 답했으면 `open_settings`일 때 시스템 설정의 해당 화면을 연다. 결과는 `HostEvent::InputAccess`로 온다.
    pub fn request_input_access(&mut self, open_settings: bool, cx: &mut Context<Self>) {
        self.after(cx, self.backend.request_input_access(open_settings), move |_, result, cx| {
            cx.emit(HostEvent::InputAccess { result, from_button: open_settings });
        });
    }

    /// 창을 숨기거나 다시 보였다고 플랫폼 셸이 알린다. 숨긴 동안에는 화면용 메시지를 미룬다.
    pub fn set_window_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.window_visible = visible;
        self.backend.set_window_shown(visible);
        self.schedule_trim(cx);
    }

    /// 쓰지 않는 메모리를 시스템에 돌려준다. 보이든 숨겨졌든 상태가 바뀌면 이 일정을 새로 짠다.
    /// - 숨겨진 동안: TRIM_DELAY 뒤에 한 번, 그 뒤 2분마다. 채팅, 소리, 타이머가 메모리를 다시 쓰기 때문이다.
    /// - 보이는 동안: 켜고 1분 뒤에 한 번, 그 뒤 10분마다. 시작할 때 한 번 쓰고 다시 쓰지 않는 쪽(글꼴 조회, 그림 해석 따위)이
    ///   작업 관리자의 메모리를 부풀리는데, 되돌려 줘도 쓰는 쪽은 곧 필요한 만큼만 다시 가져온다.
    fn schedule_trim(&mut self, cx: &mut Context<Self>) {
        self.trim_gen += 1;
        let generation = self.trim_gen;
        let visible = self.window_visible;
        let (first, repeat) = if visible { (TRIM_VISIBLE_FIRST, TRIM_VISIBLE_REPEAT) } else { (trim_delay(), TRIM_REPEAT) };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(first).await;
            loop {
                let current = this.update(cx, |host, _| {
                    let current = host.trim_gen == generation;
                    if current {
                        host.backend.trim_memory();
                    }
                    current
                });
                if !current.unwrap_or(false) {
                    break;
                }
                cx.background_executor().timer(repeat).await;
            }
        })
        .detach();
    }

    // ----- 상태 읽기. 셸과 시험, 예제가 쓴다. 화면은 host/view.rs의 값을 쓴다. -----

    /// 설정 전체.
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// 구름 안의 상태.
    pub fn room(&self) -> &RoomState {
        &self.room
    }

    /// 계정 흐름.
    pub fn account(&self) -> &account::Account {
        &self.account
    }

    /// 구름 접속.
    pub fn session(&self) -> &session::Session {
        &self.session
    }

    /// 이 구름의 채팅 기록.
    pub fn chat(&self) -> &ChatState {
        &self.chat
    }

    /// 열려 있는 프로필 창의 내용.
    pub fn profile(&self) -> Option<&room::ProfileData> {
        self.profile.as_ref()
    }

    /// 지금 보여 줄 큰 화면. 구름 안이면 구름, 아니면 계정 흐름이 정한 화면.
    pub fn view(&self) -> account::View {
        // 구름 안에서 설정의 별명·사용자명 변경을 누르면 계정 흐름의 입력 화면이 구름보다 앞서야 한다.
        // (그렇지 않으면 입력 화면이 가려진 채 설정만 계속 닫힌다)
        if self.account.view() == account::View::Prompt {
            account::View::Prompt
        } else if self.session.view() == session::View::Session {
            account::View::Session
        } else if self.startup.first_view().is_none() && account::seat_resumable(self.now_ms(), &self.settings) {
            // 켜자마자: 나갔던 자리로 돌아갈 수 있으면 복귀가 끝나기 전에도 홈 대신 구름 화면을 보인다.
            account::View::Session
        } else {
            self.account.view()
        }
    }

    /// 입력 하나를 넣고, 이어지는 입력이 없을 때까지 처리한 뒤 화면에 알린다.
    pub fn send(&mut self, msg: Msg, cx: &mut Context<Self>) {
        if self.pump(msg, cx) {
            cx.notify();
        }
    }

    /// 입력을 처리하되 화면에는 알리지 않는다. 이미 처리 중이면 줄만 세우고 false를 돌려준다.
    fn pump(&mut self, msg: Msg, cx: &mut Context<Self>) -> bool {
        self.queue.push_back(msg);
        if self.pumping {
            return false;
        }
        self.pumping = true;
        while let Some(msg) = self.queue.pop_front() {
            self.dispatch(msg, cx);
        }
        self.pumping = false;
        // 음소거는 구름 안에서만 유효하다. 구름 밖이면 푼다 (render, main.js L407).
        if self.settings.mute_others && self.view() != account::View::Session {
            self.settings.mute_others = false;
            self.persist();
        }
        true
    }

    /// 지금 시각(ms). 리듀서는 시계를 직접 읽지 않는다.
    fn now_ms(&self) -> i64 {
        self.backend.now_ms()
    }

    fn dispatch(&mut self, msg: Msg, cx: &mut Context<Self>) {
        let now = self.now_ms();
        match msg {
            Msg::Startup(input) => {
                let effects = self.startup.handle(now, &mut self.settings, input);
                self.sync_chat_owner();
                for effect in effects {
                    self.run_startup(effect, cx);
                }
            }
            Msg::Account(input) => {
                let effects = self.account.handle(now, &mut self.settings, input);
                self.sync_chat_owner();
                for effect in effects {
                    self.run_account(effect, cx);
                }
            }
            Msg::Session(input) => {
                let effects = self.session.handle(now, &mut self.settings, input);
                // 효과가 자리 배치와 소리 상태를 맞추기 전에 구름 상태를 옮겨 둔다.
                self.mirror_room();
                for effect in effects {
                    self.run_session(effect, cx);
                }
                // 구름에 들어오거나 나간 것을 계정 흐름에 알린다.
                let joined = self.session.is_joined();
                if joined != self.was_joined {
                    self.was_joined = joined;
                    self.queue.push_back(Msg::Account(account::Input::SessionJoined(joined)));
                }
            }
        }
    }

    /// 로그인한 계정이 바뀌었으면 core에 알린다. 채팅 기록을 계정별로 나눠 보관하는 데 쓴다.
    /// 효과(구름 접속, 구름 떠나기)를 실행하기 전에 부르므로, 접속 응답이 오기 전에 주인이 정해진다.
    fn sync_chat_owner(&mut self) {
        let owner = self.settings.chat_owner();
        if self.chat_owner_sent.as_ref() != Some(&owner) {
            self.backend.set_chat_owner(owner.clone());
            self.chat_owner_sent = Some(owner);
        }
    }

    // ----- 실행 도우미 -----

    /// 백엔드의 답을 기다렸다가 결과를 입력으로 넣는다.
    fn call<T: 'static>(&self, cx: &mut Context<Self>, reply: Reply<T>, done: impl FnOnce(Result<T, String>) -> Option<Msg> + 'static) {
        self.after(cx, reply, move |host, result, cx| {
            if let Some(msg) = done(result) {
                host.send(msg, cx);
            }
        });
    }

    /// 백엔드의 답을 기다렸다가 호스트에서 할 일을 한다.
    fn after<T: 'static>(&self, cx: &mut Context<Self>, reply: Reply<T>, then: impl FnOnce(&mut Self, Result<T, String>, &mut Context<Self>) + 'static) {
        cx.spawn(async move |this, cx| {
            let result = reply.await;
            let _ = this.update(cx, |host, cx| then(host, result, cx));
        })
        .detach();
    }

    /// 소리 하나를 낸다. 음량이 0이면 내지 않는다.
    fn play(&self, url: String, gain: f32) {
        if gain > 0.0 {
            self.backend.play_sound(url, gain);
        }
    }

    /// 스피커 음량(0~1).
    fn speaker_gain(&self) -> f32 {
        (f32::from(self.settings.volume) / 100.0).clamp(0.0, 1.0)
    }

    /// 타이머를 건다. 같은 이름이 있으면 바꾼다.
    fn start_timer(&mut self, key: String, every: Duration, repeat: bool, cx: &mut Context<Self>, fire: impl Fn() -> Msg + 'static) {
        self.start_job(key, every, repeat, cx, move |host, cx| host.send(fire(), cx));
    }

    /// 정해진 시간 뒤에(또는 그 간격으로) 호스트에서 할 일을 건다. 같은 이름이 있으면 바꾼다.
    fn start_job(&mut self, key: String, every: Duration, repeat: bool, cx: &mut Context<Self>, job: impl Fn(&mut Self, &mut Context<Self>) + 'static) {
        let name = key.clone();
        let task = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(every).await;
                let alive = this.update(cx, |host, cx| {
                    if !repeat {
                        host.timers.remove(&name);
                    }
                    job(host, cx);
                });
                if alive.is_err() || !repeat {
                    break;
                }
            }
        });
        self.timers.insert(key, task);
    }

    /// 설정을 저장하고 소리 상태를 다시 맞춘다 (persist, main.js L3045). 저장 오류는 JS처럼 콘솔에만 남긴다.
    fn persist(&mut self) {
        if let Err(error) = self.backend.save_settings(&self.settings) {
            eprintln!("{error}");
        }
        self.sync_split_clicks();
        self.sync_sound_state();
    }

    /// 누르고 뗄 때 소리가 나뉘는 입력 목록을 core에 알린다 (syncSplitClicks).
    fn sync_split_clicks(&mut self) {
        let audio = assets::audio_settings(&self.settings);
        if let Some(args) = self.split_clicks.sync(&self.catalog, &audio) {
            self.backend.set_split_clicks(args.kinds.iter().filter_map(|&kind| u8::try_from(kind).ok()).collect());
        }
    }

    /// 소리 상태를 core에 알린다 (syncSoundState). 참가자의 소리 묶음, 음량, 자리도 함께 간다.
    fn sync_sound_state(&mut self) {
        let audio = assets::audio_settings(&self.settings);
        self.backend.set_sound_state(&audio, &self.room);
    }

    // ----- 구름 안 -----

    /// 구름 접속 리듀서의 값을 구름 상태로 옮긴다. 자리 배치와 이번 구름의 음량은 구름 상태가 주인이다.
    fn mirror_room(&mut self) {
        let (s, r) = (&self.session, &mut self.room);
        r.joined = s.is_joined();
        if r.code != s.room_code() {
            r.code = s.room_code().to_owned();
        }
        (r.my_slot, r.host, r.public, r.chat, r.chat_lock_at) = (s.my_slot(), s.room_host(), s.room_public(), s.room_chat(), s.chat_lock_at());
        if s.members() != self.mirrored.as_slice() {
            self.mirrored = s.members().to_vec();
            // 자리 번호가 없는 참가자는 화면에 둘 곳이 없어 뺀다.
            r.members = self.mirrored.iter().filter_map(|m| serde_json::to_value(m).ok().and_then(|v| serde_json::from_value(v).ok())).collect();
        }
        // 내 이모지는 서버 값이 아니라 지금 설정과 자리비움 상태를 따른다 (refreshMembers, main.js L1772).
        r.apply_my_emoji(self.sleeping, Some(self.settings.emoji()));
        let saved = &self.settings.user_volumes;
        if saved.len() != r.volumes.persistent.len() || saved.iter().any(|(uid, v)| r.volumes.persistent.get(uid) != Some(&f64::from(*v))) {
            r.volumes.persistent = saved.iter().map(|(uid, v)| (uid.clone(), f64::from(*v))).collect();
        }
    }

    /// 화면에 토스트를 띄운다.
    pub fn toast(&self, text: &str, cx: &mut Context<Self>) {
        cx.emit(HostEvent::Toast(text.to_owned()));
    }

    /// 구름 서버에 글자 메시지를 보낸다. 보내지 못하면 fail을 토스트로 알린다.
    fn send_room_text(&self, text: String, fail: Option<&'static str>, cx: &mut Context<Self>) {
        self.after(cx, self.backend.send_text(text), move |host, result, cx| {
            if let (Err(_), Some(text)) = (result, fail) {
                host.toast(text, cx);
            }
        });
    }

    /// 공개 구름이나 채팅 스위치를 눌렀다. 바꿔도 되는지 정하고, 되면 서버에 보낸다 (main.js L2058, L2096).
    pub fn toggle_switch(&mut self, kind: SwitchKind, cx: &mut Context<Self>) -> SwitchClick {
        let pins = (self.settings.pin_public, self.settings.pin_chat);
        match self.room.toggle_click(kind, pins, &self.notice_book(), self.now_ms()) {
            ToggleAction::Ignore => SwitchClick::Done,
            ToggleAction::Blocked(message) => SwitchClick::Blocked(message),
            ToggleAction::OpenNotice(kind) => SwitchClick::Ask(kind),
            ToggleAction::SetPublic(on) => {
                self.set_room_public(on, cx);
                SwitchClick::Done
            }
            ToggleAction::SetChat(on) => {
                self.set_room_chat(on, cx);
                SwitchClick::Done
            }
        }
    }

    /// 처음 켤 때의 안내에 답했다. 켜기로 했으면 서버에 보내고, 다시 묻지 않게 적어 둔다 (main.js L1287-1326).
    /// 기본값 고정 안내를 지금 보여 줘야 하면 true (noticeAnswered, main.js L1328).
    pub fn answer_notice(&mut self, kind: SwitchKind, confirmed: bool, cx: &mut Context<Self>) -> bool {
        match (confirmed, kind) {
            (true, SwitchKind::Chat) => self.set_room_chat(true, cx),
            (true, SwitchKind::Public) => self.set_room_public(true, cx),
            _ => {}
        }
        self.notices.answered(if kind == SwitchKind::Chat { startup::Notice::Chat } else { startup::Notice::Public })
    }

    /// 떠나기 확인 창의 문구.
    pub fn leave_dialog(&self) -> room::LeaveDialog {
        self.room.leave_dialog()
    }

    /// 공개 구름을 켜거나 끈다 (setRoomPublic, main.js L1341). 스위치는 서버가 알려 준 뒤에 넘어간다.
    fn set_room_public(&mut self, on: bool, cx: &mut Context<Self>) {
        self.send_room_text(room::visibility_message(on), Some(room::TOAST_PUBLIC_FAILED), cx);
    }

    /// 채팅을 켜거나 끈다 (sendChatEnabled, main.js L1308).
    fn set_room_chat(&mut self, on: bool, cx: &mut Context<Self>) {
        let fail = if on { room::TOAST_CHAT_ENABLE_FAILED } else { room::TOAST_CHAT_DISABLE_FAILED };
        self.send_room_text(room::chat_enabled_message(on).to_owned(), Some(fail), cx);
    }

    /// 한 번만 보여 주는 안내의 기록을 구름 로직이 읽는 모양으로 만든다.
    fn notice_book(&self) -> room::NoticeBook {
        let mut book = room::NoticeBook::default();
        for notice in [startup::Notice::Public, startup::Notice::Chat, startup::Notice::PinTip] {
            if self.notices.seen(notice) {
                book.mark(notice.key());
            }
        }
        book
    }

    /// 스위치를 우클릭해 기본값 고정을 켜거나 끈다 (togglePin, main.js L1380).
    pub fn toggle_pin(&mut self, kind: room::SwitchKind, cx: &mut Context<Self>) {
        let (pinned, flag) = match kind {
            room::SwitchKind::Public => (self.settings.pin_public, self.room.public),
            room::SwitchKind::Chat => (self.settings.pin_chat, self.room.chat),
        };
        let Some(next) = room::toggle_pin(pinned, flag) else { return };
        match kind {
            room::SwitchKind::Public => self.settings.pin_public = next,
            room::SwitchKind::Chat => self.settings.pin_chat = next,
        }
        self.persist();
        cx.notify();
    }

    /// 다른 사용자의 입력 소리를 모두 끄거나 켠다. 내 소리와 알림음은 그대로다 (toggleMuteOthers, main.js L904).
    pub fn toggle_mute_others(&mut self, cx: &mut Context<Self>) {
        self.settings.mute_others = !self.settings.mute_others;
        self.persist();
        // 안내음은 음소거나 알림음 설정과 상관없이 스피커 음량으로 낸다 (playSystemSound, main.js L2427).
        let id = if self.settings.mute_others { "mute" } else { "unmute" };
        if let Some(url) = self.catalog.system_sound_url(id).map(str::to_owned) {
            self.play(url, self.speaker_gain());
        }
        cx.notify();
    }

    /// 참가자 한 명의 음량(0~100)을 바꾼다. save가 거짓이면 슬라이더를 끄는 중이라 저장하지 않는다 (setUserVolume, main.js L800).
    pub fn set_user_volume(&mut self, slot: i64, value: f64, save: bool, cx: &mut Context<Self>) {
        let Some(member) = self.room.member(slot).cloned() else { return };
        let change = self.room.volumes.set(&member, value, self.room.my_slot);
        if change.persistent_changed {
            self.settings.user_volumes = self.room.volumes.persistent.iter().map(|(uid, v)| (uid.clone(), *v as u8)).collect();
        } else {
            // 계정이 없는 참가자의 음량은 이번 구름에서만 기억한다. 입장음 판단에 쓰이므로 리듀서에도 알린다.
            let key = member.key_id();
            let volume = self.room.volumes.session.get(&key).copied();
            self.pump(Msg::Session(session::Input::SessionVolume { key, volume }), cx);
        }
        if save { self.persist() } else { self.sync_sound_state() }
        cx.notify();
    }

    /// 참가자 메뉴의 음소거 단추: 음소거 중이면 100, 아니면 0으로 바꾸고 저장한다 (main.js L2151).
    pub fn toggle_user_mute(&mut self, slot: i64, cx: &mut Context<Self>) {
        let muted = self.room.is_muted(self.room.member(slot));
        self.set_user_volume(slot, if muted { 100.0 } else { 0.0 }, true, cx);
    }

    /// 프로필을 서버에 요청한다. 내 프로필도 같다. 4초 안에 답이 없으면 알린다 (requestProfile, main.js L2109).
    pub fn request_profile(&mut self, slot: i64, cx: &mut Context<Self>) {
        self.start_job("profile:timeout".to_owned(), Duration::from_millis(u64::from(room::PROFILE_TIMEOUT_MS)), false, cx, |host, cx| {
            host.toast(room::TOAST_PROFILE_FAILED, cx);
        });
        self.after(cx, self.backend.send_text(room::profile_request_message(slot)), |host, result, cx| {
            if result.is_err() && host.timers.remove("profile:timeout").is_some() {
                host.toast(room::TOAST_PROFILE_FAILED, cx);
            }
        });
    }

    /// 프로필 창을 닫는다.
    pub fn close_profile(&mut self, cx: &mut Context<Self>) {
        self.clear_profile();
        cx.notify();
    }

    fn clear_profile(&mut self) {
        self.profile = None;
        self.timers.remove("profile:timeout");
        self.timers.remove("profile:refresh");
    }

    /// 서버가 보낸 프로필을 받는다. 같은 사람의 창이 열려 있으면 숫자만 바뀐다 (main.js L2303).
    fn on_profile(&mut self, message: Value, view: session::View, cx: &mut Context<Self>) {
        self.timers.remove("profile:timeout");
        let Ok(data) = serde_json::from_value::<room::ProfileData>(message) else { return };
        let arrival = room::profile_arrival(self.profile.as_ref().map(|p| p.slot), data.slot, self.profile.is_some());
        self.profile = Some(data);
        if arrival == room::ProfileArrival::ShowDialog && view == session::View::Session {
            // 창이 열려 있는 동안 1초마다 다시 물어 머문 시간과 입력 횟수를 새로 받는다 (startProfileRefresh, main.js L1504).
            self.start_job("profile:refresh".to_owned(), Duration::from_millis(u64::from(room::PROFILE_REFRESH_MS)), true, cx, |host, cx| {
                if let Some(slot) = host.profile.as_ref().map(|p| p.slot) {
                    host.send_room_text(room::profile_request_message(slot), None, cx);
                }
            });
        }
    }

    /// 입력 소리 묶음을 받아 말하는 중 표시를 켠다 (receiveSoundEvents, main.js L2508).
    // 소리는 core가 받자마자 낸다. core가 내지 못한 경우(played가 거짓)에 화면 쪽에서 대신 내는 길은 아직 없다.
    fn on_sound_events(&mut self, data: &[u8], cx: &mut Context<Self>) {
        let (now, dev) = (self.now_ms(), self.backend.is_dev_build());
        for event in data.chunks_exact(3) {
            let slot = i64::from(event[0]);
            self.recent_inputs.record(slot, now, dev);
            if !self.room.is_muted(self.room.member(slot)) {
                cx.emit(HostEvent::Spoke(slot));
            }
        }
    }

    // ----- 채팅 -----

    /// 창에 포커스가 생기거나 없어졌다.
    pub fn set_window_active(&mut self, active: bool) {
        self.window_active = active;
    }

    /// 창이 보이고 포커스가 있는지 (isClientActive, main.js L1086).
    fn client_active(&self) -> bool {
        self.window_active && self.window_visible
    }

    /// 쿨다운이 끝날 때와 말풍선이 사라질 때 화면을 다시 그리게 한다 (noteChatBlocked, main.js L1961).
    fn arm_chat_timers(&mut self, ms: i64, cx: &mut Context<Self>) {
        let after = |ms: i64| Duration::from_millis(ms.max(0) as u64 + 5);
        self.start_job("chat:cooldown".to_owned(), after(ms - chat_rules::COOLDOWN_SLACK_MS), false, cx, |_, cx| cx.notify());
        self.start_job("chat:calm".to_owned(), after(ms + chat_rules::CALM_LINGER_MS), false, cx, |_, cx| cx.notify());
    }

    /// 채팅을 보낸다 (sendChat, main.js L2031). 로컬 제한에 걸려도 서버에는 보낸다 (옛 동작 그대로, 찾은 것 1.2).
    pub fn send_chat(&mut self, raw: &str, cx: &mut Context<Self>) -> ChatSend {
        let message = |text: &str| serde_json::json!({ "t": "chat", "text": text }).to_string();
        let now = self.now_ms();
        match self.limiter.try_send(now, raw) {
            SendDecision::Empty => ChatSend::Empty,
            SendDecision::Blocked(text) => {
                self.send_room_text(message(text), None, cx);
                self.arm_chat_timers(chat_rules::CHAT_COOLDOWN_MS, cx);
                cx.notify();
                ChatSend::Blocked
            }
            SendDecision::Send(text) => {
                let text = text.to_owned();
                self.after(cx, self.backend.send_text(message(&text)), move |host, result, cx| {
                    if result.is_err() {
                        host.set_chat_draft(text.clone(), cx);
                        host.toast("메시지를 보내지 못했어요.", cx);
                        cx.emit(HostEvent::ChatSendFailed(text));
                    }
                });
                self.set_chat_draft(String::new(), cx);
                ChatSend::Sent
            }
        }
    }

    /// 입력 칸의 글을 기억한다. 같은 구름에 다시 연결되면 되살린다. 글자마다 불리므로 화면에는 알리지 않는다.
    pub fn set_chat_draft(&mut self, text: String, cx: &mut Context<Self>) {
        self.pump(Msg::Session(session::Input::ChatDraftChanged(text)), cx);
    }

    /// 사용자가 채팅의 맨 아래를 보고 있다. 창이 활성이면 읽지 않음 표시를 지운다 (chatSeen, main.js L1107).
    pub fn chat_seen(&mut self, cx: &mut Context<Self>) {
        let Some(clear) = self.chat.seen(self.client_active(), true, cfg!(target_os = "macos")) else { return };
        if clear.flash_off {
            self.backend.flash_taskbar(false);
        }
        if clear.clear_notifications {
            self.backend.clear_chat_notifications();
        }
        self.chat_rev += 1;
        cx.notify();
    }

    /// 이전 채팅을 100개 더 그린다 (showOlderChat, main.js L1005).
    pub fn chat_show_older(&mut self, cx: &mut Context<Self>) {
        if self.chat.show_older() {
            self.chat_rev += 1;
            cx.notify();
        }
    }

    /// 채팅의 링크를 기본 브라우저로 연다 (main.js L1260).
    pub fn open_link(&self, url: &str, cx: &mut Context<Self>) {
        if self.backend.open_url(url).is_err() {
            self.toast("링크를 열지 못했어요.", cx);
        }
    }

    /// 구름 접속 리듀서가 넘긴 채팅 일을 한다.
    fn on_chat(&mut self, effect: session::ChatEffect, cx: &mut Context<Self>) {
        use session::ChatEffect as C;
        let now = self.now_ms();
        match effect {
            C::ResetCooldown => {
                self.limiter.reset();
                self.timers.remove("chat:cooldown");
                self.timers.remove("chat:calm");
            }
            C::Restore { history, .. } => {
                self.chat.restore(history.as_ref());
                self.chat_rev += 1;
                cx.emit(HostEvent::ChatRestored { draft: self.session.chat_draft().to_owned() });
            }
            C::Receive { message, notified, toasted } => {
                let Ok(message) = serde_json::from_value::<chat::IncomingChat>(message) else { return };
                let ctx = chat::ReceiveCtx {
                    now_ms: now,
                    client_active: self.client_active(),
                    notified,
                    toasted,
                    is_mac: cfg!(target_os = "macos"),
                    tray_notify: self.settings.chat_tray_notify,
                    taskbar_flash: self.settings.chat_taskbar_flash,
                    list_visible: self.view() == account::View::Session && self.room.chat,
                };
                let outcome = self.chat.receive(&self.room, &message, &ctx);
                if !outcome.appended {
                    return;
                }
                self.chat_rev += 1;
                if outcome.play_chat_sound {
                    self.play_notification("cloud_chat");
                }
                if outcome.flash_taskbar {
                    self.backend.flash_taskbar(true);
                }
                if let Some(n) = outcome.notification {
                    self.backend.show_chat_notification(n.title, n.body, n.emoji);
                }
                cx.emit(HostEvent::ChatReceived { mine: outcome.mine, inactive: outcome.inactive });
            }
            C::Blocked { message } => {
                let ms = chat_rules::server_block_ms(message.get("ms").and_then(Value::as_f64).unwrap_or(f64::NAN));
                let action = self.limiter.on_server_blocked(now, ms);
                self.arm_chat_timers(ms, cx);
                if action == ServerBlockedAction::ShakeAndRestore {
                    cx.emit(HostEvent::ChatBlocked { restore: self.limiter.last_text().to_owned() });
                }
            }
            C::ClearLog => {
                self.chat.clear();
                self.chat_rev += 1;
            }
        }
    }

    // ----- 설정 창 -----

    /// 설정 창에서 값을 고친다. save가 거짓이면 슬라이더를 끄는 중이라 소리만 맞추고 저장은 하지 않는다 (main.js L2760, L2774).
    pub fn edit_settings(&mut self, apply: &dyn Fn(&mut Settings), save: bool, cx: &mut Context<Self>) {
        let before = self.settings.clone();
        apply(&mut self.settings);
        self.apply_setting_changes(&before, cx);
        self.mirror_room();
        // 열려 있는 내 프로필의 이모지도 따라 바꾼다 (main.js L1759).
        if let Some(profile) = self.profile.as_mut().filter(|p| p.slot == self.room.my_slot) {
            profile.emoji = Some(self.settings.emoji().to_owned());
        }
        if save { self.persist() } else { self.sync_sound_state() }
        cx.notify();
    }

    /// 설정 창의 모든 값을 기본값으로 되돌린다 (resetAllSettings, main.js L3110).
    pub fn reset_settings(&mut self, cx: &mut Context<Self>) {
        let before = self.settings.clone();
        let pack = |category| self.catalog.default_pack(category);
        self.settings.reset_preferences(pack(sounds::Category::Key), pack(sounds::Category::Mouse), pack(sounds::Category::Pen));
        self.apply_setting_changes(&before, cx);
        self.mirror_room();
        self.persist();
        cx.notify();
    }

    /// 바뀐 값 가운데 백엔드가 바로 알아야 하는 것을 알린다 (main.js L2781-2812).
    // 시스템 시작, 트레이, 메뉴 막대는 플랫폼 셸(shell.rs)이 설정을 보고 스스로 맞춘다.
    fn apply_setting_changes(&mut self, before: &Settings, cx: &mut Context<Self>) {
        let now = &self.settings;
        if now.log_enabled != before.log_enabled {
            self.backend.set_logging(now.log_enabled);
        }
        if now.input_log_enabled != before.input_log_enabled {
            self.backend.set_input_logging(now.input_log_enabled);
        }
        if now.random_alpha_rows != before.random_alpha_rows {
            self.backend.set_random_alpha_rows(now.random_alpha_rows);
        }
        if (now.chat_tray_notify, now.chat_taskbar_flash) != (before.chat_tray_notify, before.chat_taskbar_flash) {
            self.backend.set_chat_alerts(now.chat_tray_notify, now.chat_taskbar_flash);
        }
        if now.speaker_device != before.speaker_device {
            // applyAudioOutput (main.js L3123): 장치를 바꾸지 못하면 알린다.
            self.after(cx, self.backend.set_output_device(now.speaker_device.clone()), |_, result, cx| {
                if !matches!(result, Ok(true)) {
                    cx.emit(HostEvent::Toast("선택한 출력 장치로 소리를 내보내지 못했습니다.".to_owned()));
                }
            });
        }
    }

    /// 출력 장치 목록을 새로 읽는다 (loadAudioDevices, main.js L3082). 저장된 장치가 목록에 없으면 맨 앞에 끼워 넣는다.
    pub fn refresh_devices(&mut self, cx: &mut Context<Self>) {
        self.after(cx, self.backend.list_output_devices(), |host, result, cx| {
            let Ok(mut devices) = result else { return };
            if let Some(id) = host.settings.speaker_device.clone().filter(|id| !id.is_empty() && !devices.iter().any(|d| &d.id == id)) {
                let name = host.settings.speaker_device_name.clone().filter(|n| !n.is_empty()).unwrap_or_else(|| "현재 선택된 출력 장치".to_owned());
                devices.insert(0, startup::OutputDevice { id, name });
            }
            if devices != host.audio_devices {
                host.audio_devices = devices;
                cx.notify();
            }
        });
    }

    /// 알림음을 미리 듣는다. 음소거와 알림음별 끄기를 따지지 않고 스피커 음량으로 낸다 (playNotification의 force).
    pub fn preview_notification(&self, id: &str, _cx: &mut Context<Self>) {
        if let Some(url) = self.catalog.notification_url(id).map(str::to_owned) {
            self.play(url, self.speaker_gain());
        }
    }

    /// 로그 폴더를 연다. 열지 못하면 알린다 (main.js L2821).
    pub fn open_log_folder(&self, cx: &mut Context<Self>) {
        if let Err(error) = self.backend.open_log_folder() {
            cx.emit(HostEvent::Toast(format!("로그 폴더를 열지 못했습니다. ({error})")));
        }
    }

    // ----- 시작과 계정 -----

    /// 업데이트를 받기 시작한다. 구름 안이면 다시 켠 뒤 돌아오도록 코드를 함께 넘긴다 (startUpdate, main.js L2941).
    pub fn start_update(&mut self, cx: &mut Context<Self>) {
        let s = &self.session;
        let room_code = (s.is_joined() && !s.room_code().is_empty()).then(|| s.room_code().to_owned());
        self.send(Msg::Startup(startup::Input::StartUpdate { room_code }), cx);
    }

    /// 입력 단계의 "무작위 설정": 지금 입력값과 다른 별명을 뽑아 넣는다.
    pub fn random_nickname(&mut self, cx: &mut Context<Self>) {
        let (adjectives, animals) = (fields::parse_word_list(ADJECTIVES), fields::parse_word_list(ANIMALS));
        let rng = &mut self.rng;
        let Some(pick) = fields::random_nickname(&adjectives, &animals, self.account.input_value(), &mut |n| rng.below(n)) else { return };
        self.send(Msg::Account(account::Input::RandomNickname { pick }), cx);
    }

    /// 서버 API를 부른다.
    fn api(&self, cx: &mut Context<Self>, server_url: String, method: account::Method, path: String, token: Option<String>, body: Option<Value>, done: impl FnOnce(Result<Value, String>) -> Option<Msg> + 'static) {
        self.call(cx, self.backend.api(server_url, method, path, token, body), done);
    }

    /// 구름 복귀를 시작하고, 결과를 받을 쪽을 적어 둔다.
    fn resume(&mut self, waiter: ResumeWaiter) {
        self.resume_waiters.push_back(waiter);
        self.queue.push_back(Msg::Session(session::Input::Resume));
    }

    /// 연결 끊김 팝업 상태를 시작·계정 흐름에 알린다.
    fn offline_changed(&mut self, offline: bool) {
        self.queue.push_back(Msg::Startup(startup::Input::OfflineChanged(offline)));
        self.queue.push_back(Msg::Account(account::Input::OfflineChanged(offline)));
    }

    /// 알림음을 재생한다 (playNotification, main.js L2411).
    fn play_notification(&self, id: &str) {
        let s = &self.settings;
        if (s.mute_on_idle && self.sleeping) || (s.mute_others && s.mute_notifications_on_mute) || s.notification_sounds.get(id) == Some(&false) {
            return;
        }
        if let Some(url) = self.catalog.notification_url(id).map(str::to_owned) {
            self.play(url, self.speaker_gain());
        }
    }

    // ----- 시작 흐름의 효과 -----

    fn run_startup(&mut self, effect: startup::Effect, cx: &mut Context<Self>) {
        use startup::{Effect as E, Input as I};
        let done = |request: u64| Msg::Startup(I::Done { request, result: Ok(()) });
        if let Some(event) = event::of_startup(&effect) {
            cx.emit(event);
        }
        match effect {
            E::GetDiagnosticLogPath { request } => {
                let result = self.backend.log_path();
                self.queue.push_back(Msg::Startup(I::LogPath { request, result }));
            }
            // 이벤트는 처음부터 한 통로로 받고 있다.
            E::InstallEventListeners { request } | E::ListenUpdateProgress { request } => self.queue.push_back(done(request)),
            E::AppVersion { request } => self.queue.push_back(Msg::Startup(I::VersionKnown { request, result: Ok(self.backend.app_version()) })),
            E::AppBuild { request } => {
                let build = self.backend.build_hash().map(|hash| startup::BuildInfo { hash: Some(hash) });
                self.queue.push_back(Msg::Startup(I::BuildKnown { request, result: Ok(build) }));
            }
            E::LoadSettings { request } => {
                let result = self.backend.load_settings();
                self.queue.push_back(Msg::Startup(I::SettingsLoaded { request, result }));
            }
            E::MarkNoticeSeen(notice) => self.notices.mark(notice),
            E::Persist { request } => {
                self.persist();
                if let Some(request) = request {
                    self.queue.push_back(done(request));
                }
            }
            E::SendSoundCatalog => {
                self.backend.set_sound_catalog(&self.catalog);
                self.sync_sound_state();
            }
            E::ListOutputDevices { request } => {
                self.call(cx, self.backend.list_output_devices(), move |result| Some(Msg::Startup(I::DevicesListed { request, result })));
            }
            E::SetAudioDevices(devices) => self.audio_devices = devices,
            E::SetOutputDevice { request, name } => {
                self.call(cx, self.backend.set_output_device(name), move |result| Some(Msg::Startup(I::Done { request, result: result.map(|_| ()) })));
            }
            E::SetRandomAlphaRows { request, enabled } => {
                self.backend.set_random_alpha_rows(enabled);
                self.queue.push_back(done(request));
            }
            E::SetChatAlerts { tray, flash } => self.backend.set_chat_alerts(tray, flash),
            E::SyncSplitClicks => self.sync_split_clicks(),
            E::ResumeSession { request } => self.resume(ResumeWaiter::Startup(request)),
            E::PingServer { request, server_url } => {
                self.call(cx, self.backend.ping(server_url), move |result| Some(Msg::Startup(I::PingFinished { request, reachable: result.unwrap_or(false) })));
            }
            E::CheckUpdate { request, server_url } => {
                self.call(cx, self.backend.check_update(server_url), move |result| Some(Msg::Startup(I::UpdateChecked { request, result })));
            }
            E::UpdateState { request } => {
                let result = self.backend.update_state();
                self.queue.push_back(Msg::Startup(I::UpdateStateFetched { request, result }));
            }
            E::ApplyUpdate { request, info } => {
                self.call(cx, self.backend.apply_update(info), move |result| Some(Msg::Startup(I::UpdateApplied { request, result })));
            }
            E::Api { request, server_url, method, path, token, body } => {
                self.api(cx, server_url, method, path, token, body, move |result| {
                    Some(Msg::Startup(I::ApiFinished { request, result: result.map_err(account::ApiError) }))
                });
            }
            E::EnterHome => self.queue.push_back(Msg::Account(account::Input::EnterHome)),
            E::ShowPrompt { step, error } => self.show_prompt(step, error),
            E::ShowOffline => self.queue.push_back(Msg::Session(session::Input::ShowOffline)),
            E::StartTimer { id, interval_ms, repeat } => {
                self.start_timer(format!("startup:{id:?}"), Duration::from_millis(interval_ms), repeat, cx, move || Msg::Startup(I::Timer(id)));
            }
            // 알림에 붙일 이모지 그림을 조금 뒤에, 화면을 막지 않는 스레드에서 만들어 둔다.
            E::EnsureChatIcons { delay_ms } => {
                let (executor, backend) = (cx.background_executor().clone(), self.backend.clone());
                cx.spawn(async move |_, _| {
                    executor.timer(Duration::from_millis(delay_ms)).await;
                    backend.ensure_chat_icons();
                })
                .detach();
            }
            E::Log(line) => self.backend.write_log(line),
            E::Console(line) => eprintln!("{line}"),
            // 트레이와 시스템 시작은 플랫폼 셸(shell.rs)이 설정을 보고 맞춘다. 여기서는 끝났다고만 답한다.
            E::SetMinimizeToTray { request, .. } => self.queue.push_back(done(request)),
            // 나머지는 화면에만 알리거나 할 일이 없다 (host/event.rs).
            _ => {}
        }
    }

    /// 입력 단계를 연다 (showPrompt). 계정 흐름이 화면을 맡는다.
    fn show_prompt(&mut self, step: PromptStep, error: String) {
        self.queue.push_back(Msg::Account(account::Input::Show { step, value: String::new(), error, cancelable: false }));
    }

    // ----- 계정 흐름의 효과 -----

    fn run_account(&mut self, effect: account::Effect, cx: &mut Context<Self>) {
        use account::{Effect as E, Input as I};
        if let Some(event) = event::of_account(&effect) {
            cx.emit(event);
        }
        match effect {
            E::Api { request, server_url, method, path, token, body } => {
                self.api(cx, server_url, method, path, token, body, move |result| {
                    Some(Msg::Account(I::ApiFinished { request, result: result.map_err(account::ApiError) }))
                });
            }
            E::Persist { request } => {
                self.persist();
                if let Some(request) = request {
                    self.queue.push_back(Msg::Account(I::PersistFinished { request }));
                }
            }
            E::StartTimer { id, interval_ms, repeat } => {
                self.start_timer(format!("account:{id:?}"), Duration::from_millis(interval_ms), repeat, cx, move || Msg::Account(I::Timer(id)));
            }
            E::CancelTimer(id) => {
                self.timers.remove(&format!("account:{id:?}"));
            }
            E::SendNick => {
                // sendNick (main.js L1787): 구름 안일 때만 바뀐 별명을 알린다.
                if self.session.is_joined() {
                    let message = serde_json::json!({ "t": "nick", "nick": self.settings.display_name() }).to_string();
                    self.send_room_text(message, None, cx);
                }
            }
            E::LeaveSession => self.queue.push_back(Msg::Session(session::Input::Leave { keep_seat: false })),
            E::ShowOffline => self.queue.push_back(Msg::Session(session::Input::ShowOffline)),
            E::ResumeSession { request } => self.resume(ResumeWaiter::Account(request)),
            E::Log(line) => self.backend.write_log(line),
            E::ConsoleError(line) => eprintln!("{line}"),
            // 나머지는 화면에만 알리거나 할 일이 없다 (host/event.rs).
            _ => {}
        }
    }

    // ----- 구름 접속의 효과 -----

    fn run_session(&mut self, effect: session::Effect, cx: &mut Context<Self>) {
        use session::{Effect as E, Input as I};
        if let Some(event) = event::of_session(&effect) {
            cx.emit(event);
        }
        match effect {
            E::Connect(params) => {
                let attempt = params.connection_id;
                self.call(cx, self.backend.connect(params), move |result| Some(Msg::Session(I::ConnectFinished { attempt, result })));
            }
            E::Disconnect { leave } => {
                self.call(cx, self.backend.disconnect(leave), |result| Some(Msg::Session(I::DisconnectFinished { result })));
            }
            E::CheckReachable { check, server_url } => {
                self.call(cx, self.backend.ping(server_url), move |result| Some(Msg::Session(I::Reachable { check, ok: result.unwrap_or(false) })));
            }
            E::Persist => self.persist(),
            E::StartTimer { id, after_ms } => {
                let fire = id.clone();
                self.start_timer(format!("session:{id:?}"), Duration::from_millis(after_ms), false, cx, move || Msg::Session(I::Timer(fire.clone())));
            }
            E::CancelTimer(id) => {
                self.timers.remove(&format!("session:{id:?}"));
            }
            E::PlayNotification(id) => self.play_notification(id),
            E::Log(line) => self.backend.write_log(line),
            E::ConsoleError(line) => eprintln!("{line}"),
            E::ShowOffline { .. } => self.offline_changed(true),
            E::ClearOffline => self.offline_changed(false),
            E::CheckForUpdate => self.queue.push_back(Msg::Startup(startup::Input::CheckForUpdate)),
            E::FetchMe => {
                let (server_url, token) = (self.settings.server_url.clone(), self.settings.token.clone());
                self.api(cx, server_url, account::Method::Get, "api/me".to_owned(), token, None, |result| {
                    let me = result.map(|v| session::Me { username: text(&v, "username"), nickname: text(&v, "nickname"), handle: text(&v, "handle") });
                    Some(Msg::Session(I::MeFetched(me)))
                });
            }
            E::ShowPrompt { step, error } => {
                let step = match step {
                    session::PromptStep::Username => PromptStep::Username,
                    session::PromptStep::Nickname => PromptStep::Nickname,
                };
                self.show_prompt(step, error.unwrap_or_default());
            }
            E::ResumeFinished { joined } => match self.resume_waiters.pop_front() {
                Some(ResumeWaiter::Startup(request)) => self.queue.push_back(Msg::Startup(startup::Input::Resumed { request, joined })),
                Some(ResumeWaiter::Account(request)) => self.queue.push_back(Msg::Account(account::Input::Resumed { request, joined })),
                None => {}
            },
            E::View(session::ViewEffect::Changed(view)) => self.queue.push_back(Msg::Account(account::Input::ViewChanged(account_view(view)))),
            E::Profile(session::ProfileEffect::Message { message, view }) => self.on_profile(message, view, cx),
            E::Profile(session::ProfileEffect::Clear) => self.clear_profile(),
            E::Audio(session::AudioEffect::ResetSeats) => {
                // 새로 들어온 구름이다. 자리와 이번 구름의 음량을 비운다 (main.js L2271, L2277).
                self.room.seats.clear();
                self.room.volumes.session.clear();
            }
            E::Audio(session::AudioEffect::SyncSeats) => {
                self.room.sync_seats(&mut self.rng);
                self.sync_sound_state();
            }
            E::Audio(session::AudioEffect::SyncSoundState) => self.sync_sound_state(),
            E::Audio(session::AudioEffect::Receive { data, .. }) => self.on_sound_events(&data, cx),
            // 구름을 완전히 떠났다. 들어옴 애니메이션의 기억까지 비운다.
            E::View(session::ViewEffect::ClearShownMembers) => self.room.leave(),
            E::Chat(effect) => self.on_chat(effect, cx),
            // 나머지는 화면에만 알리거나 할 일이 없다 (host/event.rs).
            _ => {}
        }
    }

    // ----- core 이벤트 -----

    fn on_core_event(&mut self, event: CoreEvent, cx: &mut Context<Self>) {
        let p = &event.payload;
        let connection_id = p.get("connectionId").and_then(Value::as_u64).unwrap_or(0);
        let flag = |key: &str| p.get(key).and_then(Value::as_bool).unwrap_or(false);
        let msg = match event.name.as_str() {
            "session-message" => Msg::Session(session::Input::ServerMessage {
                connection_id,
                raw: text(p, "text").unwrap_or_default(),
                notified: flag("notified"),
                toasted: flag("toasted"),
            }),
            "session-binary" => {
                let data = p.get("data").and_then(|v| serde_json::from_value::<Vec<u8>>(v.clone()).ok()).unwrap_or_default();
                // 입력 소리는 자주 온다. 말하는 중 표시만 바뀌므로 화면 전체에는 알리지 않는다.
                self.pump(Msg::Session(session::Input::ServerBinary { connection_id, data, played: flag("played") }), cx);
                return;
            }
            "global-input" => {
                // 소리와 서버 전송은 core가 했다. 구름 안이면 내 말하는 중 표시를 켠다 (main.js L2646).
                let now = self.now_ms();
                if self.session.is_joined() && now - self.last_input_flash >= 100 {
                    self.last_input_flash = now;
                    cx.emit(HostEvent::Spoke(self.room.my_slot));
                }
                return;
            }
            "session-closed" => Msg::Session(session::Input::Closed { connection_id, reason: text(p, "reason").unwrap_or_default() }),
            "server-unreachable" => Msg::Session(session::Input::ServerUnreachable),
            "update-info" => Msg::Startup(startup::Input::UpdateInfo(serde_json::from_value(p.clone()).ok())),
            "update-state" => Msg::Startup(startup::Input::UpdateState(serde_json::from_value(p.clone()).ok())),
            "update-progress" => {
                let number = |key: &str| p.get(key).and_then(Value::as_f64).unwrap_or(0.0);
                Msg::Startup(startup::Input::UpdateProgress { received: number("received"), total: number("total") })
            }
            "presence" => {
                self.sleeping = flag("sleeping");
                Msg::Session(session::Input::SleepingChanged(self.sleeping))
            }
            "exit" => {
                cx.quit();
                return;
            }
            "flash-taskbar" => {
                // Windows는 작업표시줄 버튼을 직접 깜빡이고 멈춘다. 그 밖에는 끄는 호출이 없어 켤 때만 주의를 끈다.
                let on = flag("on");
                if let Some(window) = self.window {
                    let _ = window.update(cx, |_, window, _| {
                        if !crate::shell::flash_taskbar(window, on) && on {
                            window.request_attention();
                        }
                    });
                }
                return;
            }
            // 그 밖의 core 이벤트는 쓰는 곳이 없다.
            _ => return,
        };
        self.send(msg, cx);
    }
}
