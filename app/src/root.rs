//! 창의 뿌리 화면. 호스트를 보고 입력 단계, 홈, 구름 중 하나를 그리고, 그 위의 층들(layers.rs)에 무엇을 열고 닫을지 시킨다.
use crate::assets;
use crate::changelog::{ChangelogDialog, ChangelogEvent};
use crate::emoji_picker::{EmojiPicker, PickerEvent};
use crate::home::{Home, HomeEvent};
use crate::host::{ChatSend, Host, HostEvent, Msg, Screen, SwitchClick};
use crate::layers::{Answer, Ask, Layer, Layers, Surface};
use crate::overlay::{DevBadge, DropletEvent, OfflineDroplet, UpdateEvent, UpdatePopup};
use crate::prompt::{PromptCard, PromptEvent};
use crate::session::chat::{ChatEvent, ChatPanel};
use crate::session::profile::{ProfileDialog, ProfileEvent};
use crate::session::{SessionEvent, SessionScreen};
use crate::settings::{SettingsEvent, SettingsPanel, SettingsTab, TabEvent};
use crate::shell;
use crate::theme::{Theme, ThemeId};
use crate::ui::style::Unit;
use crate::ui::modal::Modal;
use crate::ui::toast::{Toast, ToastSpec};
use cloudroom_logic::{account, session};
use gpui::*;
use std::time::Duration;

/// 설정과 시스템의 밝기에 맞는 테마.
fn current_theme(host: &Host, window: &Window) -> Theme {
    let dark = matches!(window.appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark);
    Theme::get(ThemeId::effective(host.settings(), dark))
}

/// 창 하나에 하나 있는 뿌리 화면.
pub struct Root {
    host: Entity<Host>,
    theme: Theme,
    home: Entity<Home>,
    prompt: Entity<PromptCard>,
    /// 구름 화면. 구름 밖에서도 만들어 두고 구름 상태만 따라가게 한다.
    session: Entity<SessionScreen>,
    /// 큰 화면 위에 얹는 모든 것: 설정, 확인 창, 프로필, 팝업, 알림.
    layers: Entity<Layers>,
    /// 알림. 늘 층에 얹혀 있다.
    toast: Entity<Toast>,
    /// 왼쪽 위의 업데이트 팝업. 늘 층에 얹혀 있고, 내용이 없으면 아무것도 그리지 않는다.
    update_popup: Entity<UpdatePopup>,
    /// 마지막으로 보던 설정 탭. 다시 열 때 그 탭에서 시작한다 (main.js의 settingsTab).
    settings_tab: SettingsTab,
    /// macOS 입력 모니터링 권한이 허용됐는지 1초마다 보는 일. 안내 창이 떠 있는 동안만 돈다.
    input_access_poll: Option<Task<()>>,
    /// 안내를 쓸지. 실행 파일만 켠다. 예제가 시스템의 권한 창을 띄우지 않게 기본은 꺼 둔다.
    input_access_enabled: bool,
    /// 홈이 처음 보일 때의 확인을 이미 했는지.
    input_access_checked: bool,
    /// 지난번에 구름 화면을 보이고 있었는지.
    in_session: bool,
    /// 저절로 사라지지 않는 대기 알림("구름 생성 응답을 기다리는 중..."). 다음 알림이 오거나 화면이 바뀌면 거둔다.
    waiting_notice: Option<String>,
}

impl Root {
    /// 화면들을 만들고 호스트를 구독한다.
    pub fn new(host: Entity<Host>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let theme = current_theme(host.read(cx), window);
        let nickname = host.read(cx).settings().display_name();
        let home = cx.new(|cx| Home::new(theme, nickname, window, cx));
        let prompt = cx.new(|cx| PromptCard::new(theme, window, cx));
        let model = host.update(cx, |host, _| host.session_model(theme));
        let session = cx.new(|cx| SessionScreen::new(model, window, cx));
        // 늘 떠 있는 것들도 층에 얹는다. 무엇이 위에 오는지는 층의 순서가 정한다.
        let layers = cx.new(|_| Layers::new(theme));
        let (toast, update_popup, droplet) = layers.update(cx, |layers, cx| {
            (
                layers.open(Layer::Toast, window, cx, |_, _| Toast::new(theme)),
                layers.open(Layer::UpdatePopup, window, cx, |_, _| UpdatePopup::new(theme)),
                layers.open(Layer::OfflineDroplet, window, cx, |_, cx| OfflineDroplet::new(theme, cx)),
            )
        });
        cx.subscribe(&update_popup, |this, _, _: &UpdateEvent, cx| this.host.update(cx, |host, cx| host.start_update(cx))).detach();
        cx.subscribe_in(&droplet, window, |this, _, _: &DropletEvent, window, cx| this.open_settings(window, cx)).detach();
        cx.subscribe_in(&layers, window, |this, _, answer: &Answer, window, cx| this.on_answer(*answer, window, cx)).detach();
        cx.subscribe_in(&session, window, |this, _, event: &SessionEvent, window, cx| this.on_session_event(event, window, cx)).detach();
        cx.observe_in(&host, window, |this, _, window, cx| this.sync(window, cx)).detach();
        // 채팅을 읽었는지는 창에 포커스가 있을 때만 따진다.
        host.update(cx, |host, _| host.set_window_active(window.is_window_active()));
        cx.observe_window_activation(window, |this, window, cx| {
            let active = window.is_window_active();
            this.host.update(cx, |host, _| host.set_window_active(active));
        })
        .detach();
        // 시스템 연동 테마는 시스템의 밝기가 바뀔 때도 다시 고른다.
        cx.observe_window_appearance(window, |this, window, cx| this.sync(window, cx)).detach();
        cx.subscribe_in(&host, window, |this, _, event: &HostEvent, window, cx| this.on_host_event(event, window, cx)).detach();
        cx.subscribe_in(&prompt, window, |this, _, event: &PromptEvent, _, cx| this.on_prompt_event(event, cx)).detach();
        // 홈의 버튼은 구름 접속 리듀서로 간다 (bindHome, main.js L1835).
        cx.subscribe_in(&home, window, |this, _, event: &HomeEvent, window, cx| match event {
            HomeEvent::OpenSettings => this.open_settings(window, cx),
            HomeEvent::Create => this.send(Msg::Session(session::Input::Enter { intent: session::Intent::Create, code: None }), cx),
            HomeEvent::Join(text) => this.send(Msg::Session(session::Input::JoinClicked { text: text.clone() }), cx),
            HomeEvent::Find => this.send(Msg::Session(session::Input::FindClicked), cx),
        })
        .detach();
        let mut this = Self {
            host, theme, home, prompt, session, layers, toast, update_popup, settings_tab: SettingsTab::default(),
            input_access_poll: None, input_access_enabled: false, input_access_checked: false, in_session: false, waiting_notice: None,
        };
        this.sync(window, cx);
        this
    }

    /// 구름 화면. 예제에서 다뤄 볼 때 쓴다.
    pub fn session(&self) -> &Entity<SessionScreen> {
        &self.session
    }

    /// 홈 화면. 예제에서 버튼을 누른 것처럼 사건을 낼 때 쓴다.
    pub fn home(&self) -> &Entity<Home> {
        &self.home
    }

    /// 구름 화면 위에 지금 떠 있는 확인 창 (떠나기, 처음 켤 때의 안내, 기본값 고정 안내 순서로 찾는다). 예제에서 버튼을 누를 때 쓴다.
    pub fn session_dialog(&self, cx: &App) -> Option<Entity<Modal>> {
        let layers = self.layers.read(cx);
        [Layer::Leave, Layer::PublicNotice, Layer::ChatNotice, Layer::PinTip].into_iter().find_map(|layer| layers.get(layer))
    }

    /// 입력 단계 카드. 예제와 시험에서 글자를 넣어 볼 때 쓴다.
    pub fn prompt(&self) -> &Entity<PromptCard> {
        &self.prompt
    }

    /// 업데이트 팝업. 예제에서 다뤄 볼 때 쓴다.
    pub fn update_popup(&self) -> &Entity<UpdatePopup> {
        &self.update_popup
    }

    /// 열려 있는 설정 화면. 예제에서 탭을 다뤄 볼 때 쓴다.
    pub fn settings(&self, cx: &App) -> Option<Entity<SettingsPanel>> {
        self.layers.read(cx).get(Layer::Settings)
    }

    /// 지금 떠 있는 입력 모니터링 안내 창. 예제에서 쓴다.
    pub fn input_access_dialog(&self, cx: &App) -> Option<Entity<Modal>> {
        self.layers.read(cx).get(Layer::InputAccess)
    }

    fn is_open(&self, layer: Layer, cx: &App) -> bool {
        self.layers.read(cx).is_open(layer)
    }

    fn close(&mut self, layer: Layer, window: &mut Window, cx: &mut Context<Self>) {
        self.layers.update(cx, |layers, cx| layers.close(layer, window, cx));
    }

    fn open<V: Surface + 'static>(&mut self, layer: Layer, window: &mut Window, cx: &mut Context<Self>, build: impl FnOnce(&mut Window, &mut Context<V>) -> V) -> Entity<V> {
        self.layers.update(cx, |layers, cx| layers.open(layer, window, cx, build))
    }

    fn toast(&mut self, spec: ToastSpec, cx: &mut Context<Self>) {
        self.toast.update(cx, |t, cx| t.show(spec, cx));
    }

    fn ask(&mut self, ask: Ask, window: &mut Window, cx: &mut Context<Self>) {
        self.layers.update(cx, |layers, cx| layers.ask(ask, window, cx));
    }

    fn send(&mut self, msg: Msg, cx: &mut Context<Self>) {
        self.host.update(cx, |host, cx| host.send(msg, cx));
    }

    /// 호스트 상태를 화면들에 옮긴다.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::font::apply(self.host.read(cx).settings().font.as_deref());
        let theme = current_theme(self.host.read(cx), window);
        let screen = self.host.update(cx, |host, _| host.screen());
        if theme.id != self.theme.id {
            self.theme = theme;
            self.prompt.update(cx, |p, cx| p.set_theme(theme, cx));
            self.layers.update(cx, |layers, cx| layers.set_theme(theme, cx));
        }
        self.sync_session(theme, &screen, window, cx);
        self.sync_overlays(&screen, window, cx);
        // 홈이 처음 보일 때 입력 모니터링 권한을 한 번 확인한다. 다른 창이 떠 있으면 다음으로 미룬다 (checkInputAccess, main.js L543).
        if self.input_access_enabled
            && !self.input_access_checked
            && screen.view == account::View::Home
            && ![Layer::Changelog, Layer::Return, Layer::Settings].into_iter().any(|layer| self.is_open(layer, cx))
        {
            self.input_access_checked = true;
            self.prompt_input_access(window, cx);
        }
        // 설정 창은 테마뿐 아니라 설정 값도 따라간다.
        if let Some(settings) = self.settings(cx) {
            let model = self.host.read(cx).settings_model(theme);
            settings.update(cx, |s, cx| s.set_model(model, cx));
        }
        let prompt_visible = screen.view == account::View::Prompt;
        let Screen { nickname, prompt: view, guest_confirm: confirm, account_dialog: dialog, returning, .. } = screen;
        self.home.update(cx, |home, cx| {
            home.set_look(theme, nickname, cx);
            home.set_returning(returning, cx);
        });
        if let Some(view) = view {
            self.prompt.update(cx, |p, cx| p.set_view(view, window, cx));
            // 입력 화면이 실제로 보일 때만 설정이 닫힌다 (main.js L612). 입력 상태가 남아 있어도 다른 화면이면 닫지 않는다.
            if prompt_visible { self.close_settings(window, cx); }
        }
        // 게스트 확인과 계정 확인은 계정 흐름이 들고 있는 동안만 떠 있다.
        self.layers.update(cx, |layers, cx| {
            layers.ask_while(Layer::Guest, confirm.map(Ask::Guest), window, cx);
            layers.ask_while(Layer::Account, dialog.map(Ask::Account), window, cx);
        });
        cx.notify();
    }

    /// 구름 화면과 그 위의 창들을 호스트 상태에 맞춘다.
    fn sync_session(&mut self, theme: Theme, screen: &Screen, window: &mut Window, cx: &mut Context<Self>) {
        let (model, profile) = self.host.update(cx, |host, _| (host.session_model(theme), host.profile_view()));
        let (in_session, offline, emoji) = (screen.view == account::View::Session, screen.offline, screen.emoji.clone());
        let controls = !self.is_open(Layer::Settings, cx);
        self.session.update(cx, |s, cx| {
            s.set_model(model, cx);
            s.set_controls(controls, cx);
        });
        if in_session != self.in_session {
            self.in_session = in_session;
            // 구름 안에서는 층이 키보드를 놓으면 구름 화면이 받는다. 구름 밖에서는 구름의 확인 창이 남지 않는다 (render, main.js L443).
            let rest = in_session.then(|| self.session.read(cx).focus_handle());
            let free = self.layers.update(cx, |layers, cx| {
                layers.set_rest(rest);
                if !in_session {
                    layers.close_session_layers(window, cx);
                }
                !layers.holds_keys()
            });
            // 구름에 들어오면 Esc가 팝업을 닫을 수 있게 키보드를 넘긴다. 떠 있는 창이 쥐고 있으면 그 창이 닫힐 때 넘어온다.
            if in_session && free {
                self.session.update(cx, |s, cx| s.focus(window, cx));
            }
        }
        // 프로필 창은 호스트가 프로필을 들고 있는 동안만 떠 있다. 1초마다 숫자가 새로 온다.
        let dialog = self.layers.read(cx).get::<ProfileDialog>(Layer::Profile);
        match (profile, dialog) {
            (Some(view), Some(dialog)) => dialog.update(cx, |d, cx| d.set_view(theme, view, cx)),
            (Some(view), None) => {
                let dialog = self.open(Layer::Profile, window, cx, |_, cx| ProfileDialog::new(theme, view, cx));
                cx.subscribe_in(&dialog, window, |this, _, event: &ProfileEvent, window, cx| match event {
                    ProfileEvent::Close => this.host.update(cx, |host, cx| host.close_profile(cx)),
                    ProfileEvent::PickEmoji => this.open_profile_picker(window, cx),
                })
                .detach();
            }
            // 이모지 고르는 창은 프로필 창에 딸려 있어 함께 닫힌다.
            (None, Some(_)) => self.close(Layer::Profile, window, cx),
            (None, None) => {}
        }
        if let Some(picker) = self.layers.read(cx).get::<EmojiPicker>(Layer::ProfilePicker) {
            picker.update(cx, |p, cx| p.set_look(theme, emoji, cx));
        }
        // 연결 끊김 창. 설정이 열려 있는 동안 그리지 않는 것은 층이 안다 (main.js L425).
        self.layers.update(cx, |layers, cx| layers.ask_while(Layer::Offline, offline.then_some(Ask::Offline), window, cx));
    }

    /// 업데이트 팝업과 개발 빌드 표시를 시작 흐름의 상태에 맞춘다 (refreshUpdatePopup, mountDevBadge).
    fn sync_overlays(&mut self, screen: &Screen, window: &mut Window, cx: &mut Context<Self>) {
        let (theme, view) = (self.theme, screen.update_popup.clone());
        self.update_popup.update(cx, |p, cx| p.set(theme, view, window, cx));
        if !screen.build_hash.is_empty() && !self.is_open(Layer::DevBadge, cx) {
            self.open(Layer::DevBadge, window, cx, |_, _| DevBadge::new(theme, &screen.build_hash, screen.built_at));
        }
    }

    /// 내 프로필에서 이모지 고르는 창을 연다. 고르면 설정에 저장하고 닫는다 (main.js L1524, L1756).
    fn open_profile_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_open(Layer::ProfilePicker, cx) {
            return;
        }
        let (theme, emoji) = (self.theme, self.host.read(cx).settings().emoji().to_owned());
        let picker = self.open(Layer::ProfilePicker, window, cx, |_, cx| EmojiPicker::new(theme, emoji, Unit::Fixed, cx));
        cx.subscribe_in(&picker, window, |this, _, event: &PickerEvent, window, cx| {
            if let PickerEvent::Chosen(id) = event {
                let id = id.clone();
                this.host.update(cx, |host, cx| host.edit_settings(&move |s| s.set_emoji(id.clone()), true, cx));
            }
            this.close(Layer::ProfilePicker, window, cx);
        })
        .detach();
    }

    /// 구름 화면에서 생긴 일을 호스트에 넘기거나 확인 창을 띄운다 (bindSession, main.js L1991).
    fn on_session_event(&mut self, event: &SessionEvent, window: &mut Window, cx: &mut Context<Self>) {
        match *event {
            SessionEvent::Chat(ref event) => self.on_chat_event(event, window, cx),
            SessionEvent::OpenSettings => self.open_settings(window, cx),
            SessionEvent::Leave => self.open_leave_confirm(window, cx),
            SessionEvent::ToggleMuteOthers => self.host.update(cx, |host, cx| host.toggle_mute_others(cx)),
            SessionEvent::Volume { value, save } => self.host.update(cx, |host, cx| host.edit_settings(&move |s| s.volume = value, save, cx)),
            // 눌러도 되는지는 호스트가 정한다. 처음 켤 때는 안내로 묻는다 (main.js L1287-1326).
            SessionEvent::ToggleSwitch(kind) => match self.host.update(cx, |host, cx| host.toggle_switch(kind, cx)) {
                SwitchClick::Done => {}
                SwitchClick::Blocked(message) => self.session.update(cx, |s, cx| s.block_switch(kind, message, cx)),
                SwitchClick::Ask(kind) => self.ask(Ask::Notice(kind), window, cx),
            },
            SessionEvent::TogglePin(kind) => self.host.update(cx, |host, cx| host.toggle_pin(kind, cx)),
            SessionEvent::Profile(slot) => self.host.update(cx, |host, cx| host.request_profile(slot, cx)),
            SessionEvent::UserVolume { slot, value, save } => self.host.update(cx, |host, cx| host.set_user_volume(slot, value, save, cx)),
            SessionEvent::ToggleUserMute(slot) => self.host.update(cx, |host, cx| host.toggle_user_mute(slot, cx)),
        }
    }

    /// 채팅에서 생긴 일을 호스트에 넘긴다 (main.js L2021-2057).
    fn on_chat_event(&mut self, event: &ChatEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            ChatEvent::Draft(text) => self.host.update(cx, |host, cx| host.set_chat_draft(text.clone(), cx)),
            ChatEvent::Send(text) => match self.host.update(cx, |host, cx| host.send_chat(text, cx)) {
                ChatSend::Empty => {}
                ChatSend::Sent => self.chat_panel(cx).update(cx, |c, cx| c.set_input("", window, cx)),
                ChatSend::Blocked => self.chat_panel(cx).update(cx, |c, cx| c.shake(cx)),
            },
            ChatEvent::Seen => self.host.update(cx, |host, cx| host.chat_seen(cx)),
            ChatEvent::Older => self.host.update(cx, |host, cx| host.chat_show_older(cx)),
            ChatEvent::OpenLink(url) => self.host.update(cx, |host, cx| host.open_link(url, cx)),
        }
    }

    fn chat_panel(&self, cx: &App) -> Entity<ChatPanel> {
        self.session.read(cx).chat().clone()
    }

    /// 확인 창에 돌아온 답을 호스트에 넘긴다. 창을 닫고 키보드를 돌려주는 일은 층들이 이미 했다.
    fn on_answer(&mut self, answer: Answer, window: &mut Window, cx: &mut Context<Self>) {
        match answer {
            Answer::Guest(yes) => self.send(Msg::Account(if yes { account::Input::GuestConfirmed } else { account::Input::GuestCancelled }), cx),
            Answer::Account(yes) => self.send(Msg::Account(if yes { account::Input::DialogConfirm } else { account::Input::DialogCancel }), cx),
            Answer::Reset(true) => self.host.update(cx, |host, cx| host.reset_settings(cx)),
            Answer::Leave(yes) => self.send(Msg::Session(if yes { session::Input::Leave { keep_seat: true } } else { session::Input::LeaveDialogChanged(false) }), cx),
            // [시스템 설정]: 그사이 허용됐으면 닫기만 하고, 아니면 시스템 설정을 연다. [나중에]: 닫는다.
            Answer::InputAccess(open_settings) => {
                if open_settings && !self.host.read(cx).input_access() {
                    self.host.update(cx, |host, cx| host.request_input_access(true, cx));
                } else {
                    self.close_input_access(window, cx);
                }
            }
            // 둘 중 처음 답한 뒤에 기본값 고정 안내를 한 번 보여 준다 (noticeAnswered, main.js L1328).
            Answer::Notice(kind, yes) => {
                if self.host.update(cx, |host, cx| host.answer_notice(kind, yes, cx)) {
                    self.ask(Ask::PinTip, window, cx);
                }
            }
            Answer::Reset(false) | Answer::PinTip => {}
            // [다시 시작]: 설정한 권한에 맞게 앱을 다시 켠다. 성공했으면 이미 끝냈다.
            Answer::AdminRestart(yes) => {
                if yes && let Err(error) = shell::relaunch_for_admin(self.host.read(cx).settings().run_as_admin, cx) {
                    self.host.read(cx).log(format!("admin relaunch failed: {error}"));
                    self.toast(ToastSpec::text("다시 시작하지 못했어요."), cx);
                }
            }
            Answer::Return(choice) => self.send(Msg::Session(session::Input::ReturnDialog(choice)), cx),
        }
    }

    /// 구름에서 떠날지 묻는다. 호스트이고 남는 사람이 있으면 위임한다는 말이 붙는다 (leaveDialogMarkup, main.js L1567).
    fn open_leave_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_open(Layer::Leave, cx) {
            return;
        }
        self.session.update(cx, |s, cx| s.close_panels(true, false, cx));
        let dialog = self.host.read(cx).leave_dialog();
        self.ask(Ask::Leave(dialog), window, cx);
        // 떠나기 창이 열려 있는 동안 참가자가 바뀌면 리듀서가 화면을 통째로 다시 그리게 한다.
        self.send(Msg::Session(session::Input::LeaveDialogChanged(true)), cx);
    }

    /// macOS 입력 모니터링과 Linux 입력 장치 권한 안내를 켠다. 켜면 홈이 처음 보일 때와 구름에 들어갈 때마다 권한을 확인한다.
    pub fn enable_input_access_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input_access_enabled = cfg!(any(target_os = "macos", target_os = "linux"));
        self.sync(window, cx);
    }

    /// 권한이 없으면 안내 창을 띄우고 시스템에 요청한다. 입장은 막지 않는다 (promptInputAccess, main.js L516).
    fn prompt_input_access(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.input_access_enabled || self.is_open(Layer::InputAccess, cx) || self.host.read(cx).input_access() {
            return;
        }
        self.host.read(cx).log("input access: not granted; showing popup".to_owned());
        self.open_input_access_dialog(window, cx);
        // 아직 답한 적이 없으면 시스템 창이 함께 뜬다. 이미 답했으면 [시스템 설정]을 눌러 간다.
        self.host.update(cx, |host, cx| host.request_input_access(false, cx));
        // Linux는 허용하면 요청의 결과(HostEvent::InputAccess)로 닫힌다.
        if cfg!(target_os = "linux") {
            return;
        }
        // 시스템 설정에서 허용하면 창이 저절로 닫힌다.
        self.input_access_poll = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let open = this.update_in(cx, |this, window, cx| {
                    if this.is_open(Layer::InputAccess, cx) && this.host.read(cx).input_access() {
                        this.close_input_access(window, cx);
                    }
                    this.is_open(Layer::InputAccess, cx)
                });
                if !open.unwrap_or(false) {
                    break;
                }
            }
        }));
    }

    /// 입력 모니터링 안내 창. 배경이나 키보드로는 닫히지 않고 버튼으로만 닫힌다 (inputAccessMarkup, main.js L550).
    pub fn open_input_access_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ask(Ask::InputAccess, window, cx);
    }

    fn close_input_access(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input_access_poll = None;
        self.close(Layer::InputAccess, window, cx);
    }

    /// 설정 화면을 연다.
    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_open(Layer::Settings, cx) {
            return;
        }
        let (model, tab) = (self.host.read(cx).settings_model(self.theme), self.settings_tab);
        let panel = self.open(Layer::Settings, window, cx, |window, cx| SettingsPanel::new(model, tab, window, cx));
        cx.subscribe_in(&panel, window, |this, _, event: &SettingsEvent, window, cx| match event {
            SettingsEvent::Close => this.close_settings(window, cx),
            // 설정에서 열면 최신 버전부터 보여 준다 (main.js L2686).
            SettingsEvent::OpenChangelog => this.open_changelog(0, window, cx),
            SettingsEvent::Tab(event) => this.on_tab_event(event, window, cx),
        })
        .detach();
        // 설정이 열려 있는 동안 구름 화면의 모서리 버튼은 그리지 않는다 (main.js L424).
        self.session.update(cx, |s, cx| s.set_controls(false, cx));
    }

    /// 설정 화면을 닫는다. 그 위에 떠 있던 초기화 확인 창도 함께 닫힌다.
    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(panel) = self.settings(cx) {
            self.settings_tab = panel.read(cx).tab();
            self.close(Layer::Settings, window, cx);
            self.session.update(cx, |s, cx| s.set_controls(true, cx));
        }
    }

    /// 설정 탭에서 생긴 일을 호스트와 계정 흐름에 넘긴다.
    fn on_tab_event(&mut self, event: &TabEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            TabEvent::Edit { apply, save } => self.host.update(cx, |host, cx| host.edit_settings(apply.as_ref(), *save, cx)),
            TabEvent::RefreshDevices => self.host.update(cx, |host, cx| host.refresh_devices(cx)),
            TabEvent::PreviewNotification(id) => self.host.update(cx, |host, _| host.preview_notification(id)),
            TabEvent::OpenLogs => self.host.update(cx, |host, cx| host.open_log_folder(cx)),
            TabEvent::Reset => self.ask(Ask::Reset, window, cx),
            // 이모지 고르는 창은 설정 화면이 스스로 연다.
            TabEvent::PickEmoji => {}
            TabEvent::ChangeNickname => self.send(Msg::Account(account::Input::ChangeNickname), cx),
            TabEvent::ChangeHandle => self.send(Msg::Account(account::Input::ChangeHandle), cx),
            TabEvent::Logout => self.send(Msg::Account(account::Input::Logout), cx),
        }
    }

    /// 변경사항 창을 index 번째 버전에서 연다. 닫히면 키보드는 아래 층(설정)이나 원래 있던 곳으로 돌아간다.
    pub fn open_changelog(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_open(Layer::Changelog, cx) {
            return;
        }
        let theme = self.theme;
        let dialog = self.open(Layer::Changelog, window, cx, |window, cx| ChangelogDialog::new(theme, assets::changelog(), index, window, cx));
        cx.subscribe_in(&dialog, window, |this, _, _: &ChangelogEvent, window, cx| this.close(Layer::Changelog, window, cx)).detach();
    }

    /// 기다리던 알림을 거둔다.
    fn clear_waiting_notice(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.waiting_notice.take() {
            self.toast.update(cx, |t, cx| t.hide_text(&text, cx));
        }
    }

    fn on_prompt_event(&mut self, event: &PromptEvent, cx: &mut Context<Self>) {
        use account::Input as I;
        let input = match event {
            PromptEvent::Typed(text) => I::Typed(text.clone()),
            PromptEvent::Enter => I::Enter,
            PromptEvent::Submit => I::Submit,
            PromptEvent::Back => I::Back,
            PromptEvent::Link => I::LinkClicked,
            // "무작위 설정": 별명은 호스트가 뽑는다.
            PromptEvent::Extra => return self.host.update(cx, |host, cx| host.random_nickname(cx)),
            PromptEvent::Extra2 => I::UseHandleAsNickname,
            PromptEvent::ToggleEye => I::TogglePasswordVisible,
        };
        self.send(Msg::Account(input), cx);
    }

    fn on_host_event(&mut self, event: &HostEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            HostEvent::FocusInput => self.prompt.update(cx, |p, cx| p.focus_input(window, cx)),
            HostEvent::CloseSettings => self.close_settings(window, cx),
            // 설정에서 연 입력 단계를 취소하면 계정 탭으로 돌아온다 (main.js L670).
            HostEvent::OpenSettingsAccountTab => {
                self.settings_tab = SettingsTab::Account;
                self.open_settings(window, cx);
            }
            HostEvent::Toast(text) => self.toast(ToastSpec::text(text.clone()), cx),
            // 구름 연결과 참가의 알림. 홈에서 찾기나 참가 버튼을 눌렀으면 그 버튼 위에, 아니면 토스트로 띄운다 (notify, main.js L1903).
            HostEvent::Notify { text, duration_ms, anchor } => {
                self.clear_waiting_notice(cx);
                if let Some(anchor) = anchor.filter(|_| self.host.read(cx).view() == account::View::Home) {
                    let (text, duration) = (text.clone(), *duration_ms);
                    self.home.update(cx, |home, cx| home.notice(anchor, text, duration, cx));
                    return;
                }
                self.home.update(cx, |home, cx| home.clear_notice(cx));
                if *duration_ms == 0 {
                    self.waiting_notice = Some(text.clone());
                }
                self.toast(ToastSpec::text(text.clone()).duration(Duration::from_millis(u64::from(*duration_ms))), cx);
            }
            // 옛 화면은 통째로 다시 그릴 때 알림도 지웠다. 여기서는 기다리던 알림만 거둔다.
            HostEvent::ViewChanged => {
                self.clear_waiting_notice(cx);
                self.home.update(cx, |home, cx| home.clear_notice(cx));
            }
            HostEvent::Spoke(slot, kind) => self.session.update(cx, |s, cx| s.spoke(*slot, *kind, cx)),
            HostEvent::ChatReceived { mine, inactive } => {
                let (mine, inactive) = (*mine, *inactive);
                self.chat_panel(cx).update(cx, |c, cx| c.received(mine, inactive, cx));
            }
            HostEvent::ChatRestored { draft } => self.chat_panel(cx).update(cx, |c, cx| c.restored(draft, window, cx)),
            HostEvent::ChatBlocked { restore } => self.chat_panel(cx).update(cx, |c, cx| c.blocked(restore, window, cx)),
            HostEvent::ChatSendFailed(text) => self.chat_panel(cx).update(cx, |c, cx| c.set_input(text, window, cx)),
            // 구름에 들어갈 때마다 입력 모니터링 권한을 확인한다 (main.js L2206).
            HostEvent::PromptInputAccess => self.prompt_input_access(window, cx),
            HostEvent::InputAccess { result, from_button } => match result {
                Ok(true) => self.close_input_access(window, cx),
                Ok(false) => {}
                Err(error) => {
                    self.host.read(cx).log(format!("input access: request failed: {error}"));
                    if *from_button {
                        self.toast(ToastSpec::text("권한을 요청하지 못했어요."), cx);
                    }
                }
            },
            HostEvent::ClosePanels(panels) => {
                self.session.update(cx, |s, cx| s.close_panels(panels.options, panels.mute_popup, cx));
                let closing = [(panels.leave_dialog, Layer::Leave), (panels.chat_dialog, Layer::ChatNotice), (panels.public_dialog, Layer::PublicNotice)];
                for (_, layer) in closing.into_iter().filter(|(close, _)| *close) {
                    self.close(layer, window, cx);
                }
            }
            HostEvent::CloseMemberMenu => self.session.update(cx, |s, cx| s.close_menu(cx)),
            HostEvent::ClearSpeaking => self.session.update(cx, |s, cx| s.clear_speaking(cx)),
            HostEvent::ReturnDialog(true) => self.ask(Ask::Return, window, cx),
            HostEvent::ReturnDialog(false) => self.close(Layer::Return, window, cx),
            HostEvent::AdminPrompt { elevated_now } => self.ask(Ask::AdminRestart(*elevated_now), window, cx),
            // 팝업의 글자와 버튼이 바뀌었다. 개발 빌드 표시도 여기서 처음 붙는다.
            HostEvent::OverlaysChanged => {
                let screen = self.host.update(cx, |host, _| host.screen());
                self.sync_overlays(&screen, window, cx);
            }
            // 업데이트한 뒤 처음 켰을 때 지금 버전의 변경사항을 보여 준다 (main.js L3232).
            HostEvent::OpenChangelog { index } => self.open_changelog(*index, window, cx),
        }
    }
}

impl Render for Root {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let screen = match self.host.read(cx).view() {
            account::View::Prompt => self.prompt.clone().into_any_element(),
            account::View::Home => self.home.clone().into_any_element(),
            account::View::Session => self.session.clone().into_any_element(),
        };
        let root = div()
            .size_full()
            .relative()
            // 키보드를 듣지 않는 층(내 프로필에서 연 이모지 고르는 창)은 Esc를 여기서 받아 닫는다 (main.js L2193).
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    this.layers.update(cx, |layers, cx| layers.escape(window, cx));
                }
            }))
            .child(screen)
            // 그 위의 것은 모두 층이고, 순서는 `Layer`가 정한다.
            .child(self.layers.clone())
            // 맨 위의 제목 표시줄 (Windows, Linux).
            .child(crate::chrome::bar(&self.theme));
        #[cfg(target_os = "linux")]
        let root = root.children(crate::chrome::resize_edges(_window));
        root
    }
}
