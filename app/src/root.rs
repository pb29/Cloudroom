//! 창의 뿌리 화면. 호스트를 보고 입력 단계, 홈, 구름 중 하나를 그리고, 토스트와 확인 창을 그 위에 얹는다.
use crate::assets;
use crate::changelog::{ChangelogDialog, ChangelogEvent};
use crate::emoji_picker::{EmojiPicker, PickerEvent};
use crate::home::{Home, HomeEvent};
use crate::host::{ChatSend, Host, HostEvent, Msg};
use crate::overlay::{DevBadge, UpdateEvent, UpdatePopup};
use crate::prompt::{PromptCard, PromptEvent};
use crate::session::chat::ChatEvent;
use crate::session::profile::{self, ProfileDialog, ProfileEvent};
use crate::session::{self as cloud_screen, SessionEvent, SessionScreen};
use crate::settings::{Model, SettingsEvent, SettingsPanel, SettingsTab, TabEvent};
use crate::theme::{Theme, ThemeId};
use crate::ui::button::{Button, ButtonSpec, Face, Unit};
use crate::ui::icon;
use crate::ui::modal::{Modal, ModalButton, ModalEvent, ModalSpec};
use crate::ui::toast::{Toast, ToastSpec};
use cloudroom_logic::{account, fields, room::{self, Rand, SwitchKind, ToggleAction, XorShift64}, session, startup};
use gpui_kit::*;
use std::{cell::Cell, rc::Rc, time::Duration};

/// 무작위 별명에 쓰는 형용사 목록.
const ADJECTIVES: &str = include_str!("../../client/resources/words/adjectives.txt");
/// 무작위 별명에 쓰는 동물 목록.
const ANIMALS: &str = include_str!("../../client/resources/words/animals.txt");

/// 지금 시각(ms).
fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// 설정과 시스템의 밝기에 맞는 테마.
fn current_theme(host: &Host, window: &Window) -> Theme {
    let dark = matches!(window.appearance(), WindowAppearance::Dark | WindowAppearance::VibrantDark);
    Theme::get(ThemeId::effective(&host.settings, dark))
}

/// 창 하나에 하나 있는 뿌리 화면.
pub struct Root {
    host: Entity<Host>,
    theme: Theme,
    home: Entity<Home>,
    prompt: Entity<PromptCard>,
    /// 구름 화면. 구름 밖에서도 만들어 두고 구름 상태만 따라가게 한다.
    session: Entity<SessionScreen>,
    toast: Entity<Toast>,
    /// 왼쪽 위의 업데이트 팝업. 내용이 없으면 아무것도 그리지 않는다.
    update_popup: Entity<UpdatePopup>,
    /// 개발 빌드 표시. 개발 빌드에서만 있다.
    dev_badge: Option<Entity<DevBadge>>,
    /// 열려 있는 설정 화면.
    settings: Option<Entity<SettingsPanel>>,
    /// 마지막으로 보던 설정 탭. 다시 열 때 그 탭에서 시작한다 (main.js의 settingsTab).
    settings_tab: SettingsTab,
    /// 열려 있는 변경사항 창.
    changelog: Option<Entity<ChangelogDialog>>,
    /// 게스트로 쓸지 묻는 확인 창.
    guest_confirm: Option<Entity<Modal>>,
    /// 계정 확인 창 (로그아웃, 구름에서 떠나야 하는 변경).
    account_dialog: Option<Entity<Modal>>,
    /// 설정 초기화를 묻는 확인 창.
    reset_confirm: Option<Entity<Modal>>,
    /// 구름에서 떠날지 묻는 확인 창.
    leave_confirm: Option<Entity<Modal>>,
    /// macOS 입력 모니터링 권한 안내 창과, 허용됐는지 1초마다 보는 일.
    input_access: Option<Entity<Modal>>,
    input_access_poll: Option<Task<()>>,
    /// 안내를 쓸지. 실행 파일만 켠다. 예제가 시스템의 권한 창을 띄우지 않게 기본은 꺼 둔다.
    input_access_enabled: bool,
    /// 홈이 처음 보일 때의 확인을 이미 했는지.
    input_access_checked: bool,
    /// 공개 구름이나 채팅을 처음 켤 때의 안내 창.
    notice: Option<(SwitchKind, Entity<Modal>)>,
    /// 기본값 고정 안내 창.
    pin_tip: Option<Entity<Modal>>,
    /// 이전 구름으로 돌아갈지 묻는 창.
    return_dialog: Option<Entity<Modal>>,
    /// 연결 끊김 창. 버튼이 없고 닫을 수 없다.
    offline: Option<Entity<Modal>>,
    /// 연결 끊김 창 위에서도 눌리는 설정 물방울 (css L242).
    offline_droplet: Entity<Button>,
    /// 참가자 프로필 창과, 내 프로필에서 연 이모지 고르는 창.
    profile: Option<Entity<ProfileDialog>>,
    profile_picker: Option<Entity<EmojiPicker>>,
    /// 지난번에 구름 화면을 보이고 있었는지.
    in_session: bool,
    /// 저절로 사라지지 않는 대기 알림("구름 생성 응답을 기다리는 중..."). 다음 알림이 오거나 화면이 바뀌면 거둔다.
    waiting_notice: Option<String>,
    look: Rc<Cell<Theme>>,
    rng: XorShift64,
}

impl Root {
    /// 화면들을 만들고 호스트를 구독한다.
    pub fn new(host: Entity<Host>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let theme = current_theme(host.read(cx), window);
        let nickname = host.read(cx).settings.display_name();
        let home = cx.new(|cx| Home::new(theme, nickname, window, cx));
        let prompt = cx.new(|cx| PromptCard::new(theme, window, cx));
        let toast = cx.new(|_| Toast::new(theme));
        let update_popup = cx.new(|_| UpdatePopup::new(theme));
        cx.subscribe(&update_popup, |this, _, _: &UpdateEvent, cx| this.start_update(cx)).detach();
        let model = host.update(cx, |host, _| cloud_screen::Model::from_host(host, theme, now_ms()));
        let session = cx.new(|cx| SessionScreen::new(model, window, cx));
        let look = Rc::new(Cell::new(theme));
        let (l, me) = (look.clone(), cx.weak_entity());
        let offline_droplet = cx.new(|_| {
            Button::new(ButtonSpec::centered(35.0, 49.0, 1.08, 140, Unit::Fixed), Rc::new(move |f: &Face, _, _| icon::droplet(f.u, l.get().droplet, None).into_any_element())).on_click(move |window, cx| {
                let _ = me.update(cx, |this, cx| this.open_settings(window, cx));
            })
        });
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
            host, theme, home, prompt, session, toast, update_popup, dev_badge: None, settings: None, settings_tab: SettingsTab::default(), changelog: None, guest_confirm: None, account_dialog: None, reset_confirm: None,
            leave_confirm: None, input_access: None, input_access_poll: None, input_access_enabled: false, input_access_checked: false, notice: None, pin_tip: None, return_dialog: None, offline: None, offline_droplet, profile: None, profile_picker: None, in_session: false, waiting_notice: None, look,
            rng: XorShift64(now_ms() as u64),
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
    pub fn session_dialog(&self) -> Option<&Entity<Modal>> {
        self.leave_confirm.as_ref().or(self.notice.as_ref().map(|(_, modal)| modal)).or(self.pin_tip.as_ref())
    }

    /// 입력 단계 카드. 예제와 시험에서 글자를 넣어 볼 때 쓴다.
    pub fn prompt(&self) -> &Entity<PromptCard> {
        &self.prompt
    }

    /// 호스트 상태를 화면들에 옮긴다.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = now_ms();
        let (theme, nickname, view, confirm, dialog) = {
            let host = self.host.read(cx);
            (current_theme(host, window), host.settings.display_name(), host.account.prompt_view(now), host.account.guest_confirm_view(), host.account.dialog_view())
        };
        if theme.id != self.theme.id {
            self.theme = theme;
            self.prompt.update(cx, |p, cx| p.set_theme(theme, cx));
            self.toast.update(cx, |t, cx| t.set_theme(theme, cx));
            if let Some(badge) = &self.dev_badge {
                badge.update(cx, |b, cx| b.set_theme(theme, cx));
            }
            if let Some(changelog) = &self.changelog {
                changelog.update(cx, |c, cx| c.set_theme(theme, cx));
            }
            let notice = self.notice.as_ref().map(|(_, modal)| modal);
            for modal in [&self.guest_confirm, &self.account_dialog, &self.reset_confirm, &self.leave_confirm, &self.input_access, &self.pin_tip, &self.return_dialog, &self.offline].into_iter().flatten().chain(notice) {
                modal.update(cx, |m, cx| m.set_theme(theme, cx));
            }
            self.look.set(theme);
            self.offline_droplet.update(cx, |_, cx| cx.notify());
        }
        self.sync_session(theme, now, window, cx);
        self.sync_overlays(window, cx);
        // 홈이 처음 보일 때 입력 모니터링 권한을 한 번 확인한다. 다른 창이 떠 있으면 다음으로 미룬다 (checkInputAccess, main.js L543).
        if self.input_access_enabled
            && !self.input_access_checked
            && self.host.read(cx).view() == account::View::Home
            && self.changelog.is_none()
            && self.return_dialog.is_none()
            && self.settings.is_none()
        {
            self.input_access_checked = true;
            self.prompt_input_access(window, cx);
        }
        // 설정 창은 테마뿐 아니라 설정 값도 따라간다.
        if let Some(settings) = &self.settings {
            let model = Model::from_host(self.host.read(cx), theme);
            settings.update(cx, |s, cx| s.set_model(model, cx));
        }
        // 돌아갈 구름이 있으면 홈의 찾기 버튼이 강조된다 (homeMarkup, main.js L484).
        let returning = self.host.update(cx, |host, _| cloudroom_logic::seat_returns::latest_return_seat(&mut host.settings, now).is_some());
        self.home.update(cx, |home, cx| {
            home.set_look(theme, nickname, cx);
            home.set_returning(returning, cx);
        });
        if let Some(view) = view {
            self.prompt.update(cx, |p, cx| p.set_view(view, window, cx));
            // 입력 단계로 넘어가면 설정은 닫힌다 (main.js L612).
            self.close_settings(cx);
        }
        match (confirm, self.guest_confirm.is_some()) {
            (Some(confirm), false) => self.open_guest_confirm(confirm, window, cx),
            (None, true) => self.guest_confirm = None,
            _ => {}
        }
        match (dialog, self.account_dialog.is_some()) {
            (Some(dialog), false) => {
                let modal = self.confirm_modal(dialog.text, dialog.confirm, dialog.cancel, false, window, cx);
                cx.subscribe(&modal, |this, _, event: &ModalEvent, cx| {
                    let confirmed = matches!(event, ModalEvent::Chosen(id) if id.as_ref() == "ok");
                    this.send(Msg::Account(if confirmed { account::Input::DialogConfirm } else { account::Input::DialogCancel }), cx);
                })
                .detach();
                self.account_dialog = Some(modal);
            }
            (None, true) => self.account_dialog = None,
            _ => {}
        }
        cx.notify();
    }

    /// 구름 화면과 그 위의 창들을 호스트 상태에 맞춘다.
    fn sync_session(&mut self, theme: Theme, now: i64, window: &mut Window, cx: &mut Context<Self>) {
        let (model, in_session, offline, profile, emoji) = self.host.update(cx, |host, _| {
            let in_session = host.view() == account::View::Session;
            let profile = if in_session { profile::view_from_host(host, now) } else { None };
            (cloud_screen::Model::from_host(host, theme, now), in_session, host.session.is_offline(), profile, host.settings.emoji.clone())
        });
        let controls = self.settings.is_none();
        self.session.update(cx, |s, cx| {
            s.set_model(model, cx);
            s.set_controls(controls, cx);
        });
        if in_session != self.in_session {
            self.in_session = in_session;
            if in_session {
                // 구름에 들어오면 Esc가 팝업을 닫을 수 있게 키보드를 넘긴다.
                self.session.update(cx, |s, cx| s.focus(window, cx));
            } else {
                // 구름 밖에서는 구름의 확인 창이 남지 않는다 (render, main.js L443).
                self.leave_confirm = None;
                self.notice = None;
            }
        }
        // 프로필 창은 호스트가 프로필을 들고 있는 동안만 떠 있다. 1초마다 숫자가 새로 온다.
        match (profile, &self.profile) {
            (Some(view), Some(dialog)) => dialog.update(cx, |d, cx| d.set_view(theme, view, cx)),
            (Some(view), None) => {
                let dialog = cx.new(|cx| ProfileDialog::new(theme, view, cx));
                cx.subscribe(&dialog, |this, _, event: &ProfileEvent, cx| match event {
                    ProfileEvent::Close => this.host.update(cx, |host, cx| host.close_profile(cx)),
                    ProfileEvent::PickEmoji => this.open_profile_picker(cx),
                })
                .detach();
                self.profile = Some(dialog);
            }
            (None, Some(_)) => {
                self.profile = None;
                self.profile_picker = None;
            }
            (None, None) => {}
        }
        if let Some(picker) = &self.profile_picker {
            picker.update(cx, |p, cx| p.set_look(theme, emoji, cx));
        }
        // 연결 끊김 창. 설정이 열려 있는 동안에는 그리지 않는다 (main.js L425).
        match (offline, self.offline.is_some()) {
            (true, false) => {
                let spec = ModalSpec { message: "서버와 연결이 끊겼습니다.\n재연결 시도 중".into(), buttons: Vec::new(), dismiss_on_backdrop: false, dismiss_on_escape: false, wide: false, animate: true, theme };
                self.offline = Some(cx.new(|cx| Modal::new(spec, window, cx)));
            }
            (false, true) => self.offline = None,
            _ => {}
        }
    }

    /// 업데이트 팝업과 개발 빌드 표시를 시작 흐름의 상태에 맞춘다 (refreshUpdatePopup, mountDevBadge).
    fn sync_overlays(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (view, hash) = {
            let startup = &self.host.read(cx).startup;
            (startup.update_popup(), startup.build_hash().to_owned())
        };
        let theme = self.theme;
        self.update_popup.update(cx, |p, cx| p.set(theme, view, window, cx));
        if self.dev_badge.is_none() && !hash.is_empty() {
            let built_at = cloudroom_core::app_build().and_then(|b| b.built_at);
            self.dev_badge = Some(cx.new(|_| DevBadge::new(theme, &hash, built_at)));
        }
    }

    /// 업데이트를 받기 시작한다. 구름 안이면 다시 켠 뒤 돌아오도록 코드를 함께 넘긴다 (startUpdate, main.js L2941).
    fn start_update(&mut self, cx: &mut Context<Self>) {
        let room_code = {
            let session = &self.host.read(cx).session;
            (session.is_joined() && !session.room_code().is_empty()).then(|| session.room_code().to_owned())
        };
        self.send(Msg::Startup(startup::Input::StartUpdate { room_code }), cx);
    }

    /// 업데이트 팝업. 예제에서 다뤄 볼 때 쓴다.
    pub fn update_popup(&self) -> &Entity<UpdatePopup> {
        &self.update_popup
    }

    /// 내 프로필에서 이모지 고르는 창을 연다. 고르면 설정에 저장하고 닫는다 (main.js L1524, L1756).
    fn open_profile_picker(&mut self, cx: &mut Context<Self>) {
        if self.profile_picker.is_some() {
            return;
        }
        let (theme, emoji) = (self.theme, self.host.read(cx).settings.emoji.clone());
        let picker = cx.new(|cx| EmojiPicker::new(theme, emoji, Unit::Fixed, cx));
        cx.subscribe(&picker, |this, _, event: &PickerEvent, cx| {
            if let PickerEvent::Chosen(id) = event {
                let id = id.clone();
                this.host.update(cx, |host, cx| host.edit_settings(&move |s| s.emoji = id.clone(), true, cx));
            }
            this.profile_picker = None;
            cx.notify();
        })
        .detach();
        self.profile_picker = Some(picker);
        cx.notify();
    }

    /// 구름 화면에서 생긴 일을 호스트에 넘기거나 확인 창을 띄운다 (bindSession, main.js L1991).
    fn on_session_event(&mut self, event: &SessionEvent, window: &mut Window, cx: &mut Context<Self>) {
        match *event {
            SessionEvent::Chat(ref event) => self.on_chat_event(event, window, cx),
            SessionEvent::OpenSettings => self.open_settings(window, cx),
            SessionEvent::Leave => self.open_leave_confirm(window, cx),
            SessionEvent::ToggleMuteOthers => self.host.update(cx, |host, cx| host.toggle_mute_others(cx)),
            SessionEvent::Volume { value, save } => self.host.update(cx, |host, cx| host.edit_settings(&move |s| s.volume = value, save, cx)),
            SessionEvent::ToggleSwitch(kind) => {
                let action = {
                    let host = self.host.read(cx);
                    let book = host.notice_book();
                    match kind {
                        SwitchKind::Public => host.room.public_toggle_click(host.settings.pin_public, &book),
                        SwitchKind::Chat => host.room.chat_toggle_click(host.settings.pin_chat, &book, now_ms()),
                    }
                };
                match action {
                    ToggleAction::Ignore => {}
                    ToggleAction::Blocked(message) => self.session.update(cx, |s, cx| s.block_switch(kind, message, cx)),
                    ToggleAction::OpenNotice(kind) => self.open_notice(kind, window, cx),
                    ToggleAction::SetPublic(on) => self.host.update(cx, |host, cx| host.set_room_public(on, cx)),
                    ToggleAction::SetChat(on) => self.host.update(cx, |host, cx| host.set_room_chat(on, cx)),
                }
            }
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
            ChatEvent::Send(text) => {
                let chat = self.session.read(cx).chat().clone();
                match self.host.update(cx, |host, cx| host.send_chat(text, cx)) {
                    ChatSend::Empty => {}
                    ChatSend::Sent => chat.update(cx, |c, cx| c.set_input("", window, cx)),
                    ChatSend::Blocked => chat.update(cx, |c, cx| c.shake(cx)),
                }
            }
            ChatEvent::Seen => self.host.update(cx, |host, cx| host.chat_seen(cx)),
            ChatEvent::Older => self.host.update(cx, |host, cx| host.chat_show_older(cx)),
            ChatEvent::OpenLink(url) => self.host.update(cx, |host, cx| host.open_link(url, cx)),
        }
    }

    fn chat_panel(&self, cx: &App) -> Entity<crate::session::chat::ChatPanel> {
        self.session.read(cx).chat().clone()
    }

    /// 구름 화면에 키보드를 돌려준다. 위에 떴던 확인 창이 닫힌 뒤에 부른다.
    fn refocus_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.in_session {
            self.session.update(cx, |s, cx| s.focus(window, cx));
        }
    }

    /// 구름에서 떠날지 묻는다. 호스트이고 남는 사람이 있으면 위임한다는 말이 붙는다 (leaveDialogMarkup, main.js L1567).
    fn open_leave_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.leave_confirm.is_some() {
            return;
        }
        self.session.update(cx, |s, cx| s.close_panels(true, false, cx));
        let dialog = self.host.read(cx).room.leave_dialog();
        let modal = self.modal(dialog.message, vec![ModalButton::confirm("떠나기", "ok"), ModalButton::cancel("취소", "cancel")], dialog.wide, false, false, window, cx);
        cx.subscribe_in(&modal, window, |this, _, event: &ModalEvent, window, cx| {
            this.leave_confirm = None;
            let input = if matches!(event, ModalEvent::Chosen(id) if id.as_ref() == "ok") { session::Input::Leave { keep_seat: true } } else { session::Input::LeaveDialogChanged(false) };
            this.send(Msg::Session(input), cx);
            this.refocus_session(window, cx);
            cx.notify();
        })
        .detach();
        self.leave_confirm = Some(modal);
        // 떠나기 창이 열려 있는 동안 참가자가 바뀌면 리듀서가 화면을 통째로 다시 그리게 한다.
        self.send(Msg::Session(session::Input::LeaveDialogChanged(true)), cx);
    }

    /// 공개 구름이나 채팅을 처음 켤 때의 안내를 띄운다. 답하면 다시 묻지 않는다 (main.js L1287-1326).
    fn open_notice(&mut self, kind: SwitchKind, window: &mut Window, cx: &mut Context<Self>) {
        let (message, confirm, wide) = match kind {
            SwitchKind::Chat => (room::CHAT_DIALOG_MESSAGE, "활성화", true),
            SwitchKind::Public => (room::PUBLIC_DIALOG_MESSAGE, "전환", false),
        };
        let modal = self.modal(message, vec![ModalButton::confirm(confirm, "ok"), ModalButton::cancel("취소", "cancel")], wide, false, false, window, cx);
        cx.subscribe_in(&modal, window, move |this, _, event: &ModalEvent, window, cx| {
            this.notice = None;
            let confirmed = matches!(event, ModalEvent::Chosen(id) if id.as_ref() == "ok");
            let show_pin_tip = this.host.update(cx, |host, cx| {
                match (confirmed, kind) {
                    (true, SwitchKind::Chat) => host.set_room_chat(true, cx),
                    (true, SwitchKind::Public) => host.set_room_public(true, cx),
                    _ => {}
                }
                host.notices.answered(if kind == SwitchKind::Chat { startup::Notice::Chat } else { startup::Notice::Public })
            });
            // 둘 중 처음 답한 뒤에 기본값 고정 안내를 한 번 보여 준다 (noticeAnswered, main.js L1328).
            if show_pin_tip {
                let tip = this.modal(room::PIN_TIP_DIALOG_MESSAGE, vec![ModalButton::confirm("확인", "ok")], false, false, false, window, cx);
                cx.subscribe_in(&tip, window, |this, _, _: &ModalEvent, window, cx| {
                    this.pin_tip = None;
                    this.refocus_session(window, cx);
                    cx.notify();
                })
                .detach();
                this.pin_tip = Some(tip);
            } else {
                this.refocus_session(window, cx);
            }
            cx.notify();
        })
        .detach();
        self.notice = Some((kind, modal));
        cx.notify();
    }

    /// macOS 입력 모니터링 안내를 켠다. 켜면 홈이 처음 보일 때와 구름에 들어갈 때마다 권한을 확인한다.
    pub fn enable_input_access_prompt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input_access_enabled = cfg!(target_os = "macos");
        self.sync(window, cx);
    }

    /// 권한이 없으면 안내 창을 띄우고 시스템에 요청한다. 입장은 막지 않는다 (promptInputAccess, main.js L516).
    fn prompt_input_access(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.input_access_enabled || self.input_access.is_some() || cloudroom_core::input_access() {
            return;
        }
        cloudroom_core::write_diagnostic_log("input access: macOS Input Monitoring not granted; showing popup".to_owned());
        self.open_input_access_dialog(window, cx);
        // 아직 답한 적이 없으면 시스템 창이 함께 뜬다. 이미 답했으면 [시스템 설정]을 눌러 간다.
        self.host.update(cx, |host, cx| host.request_input_access(false, cx));
        // 시스템 설정에서 허용하면 창이 저절로 닫힌다.
        self.input_access_poll = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let open = this.update(cx, |this, cx| {
                    if this.input_access.is_some() && cloudroom_core::input_access() {
                        this.close_input_access(cx);
                    }
                    this.input_access.is_some()
                });
                if !open.unwrap_or(false) {
                    break;
                }
            }
        }));
    }

    /// 입력 모니터링 안내 창. 배경이나 키보드로는 닫히지 않고 버튼으로만 닫힌다 (inputAccessMarkup, main.js L550).
    pub fn open_input_access_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let message = "입력 모니터링 권한 허용이 필요합니다. 권한을 허용했으나\n이 팝업이 계속 표시된다면\n목록에서 Cloudroom을 제거한 뒤 다시 추가해주세요.";
        let modal = self.modal(message, vec![ModalButton::confirm("시스템 설정", "ok"), ModalButton::cancel("나중에", "later")], false, false, false, window, cx);
        cx.subscribe(&modal, |this, _, event: &ModalEvent, cx| match event {
            // 그사이 허용됐으면 닫기만 하고, 아니면 시스템 설정을 연다.
            ModalEvent::Chosen(id) if id.as_ref() == "ok" => {
                if cloudroom_core::input_access() {
                    this.close_input_access(cx);
                } else {
                    this.host.update(cx, |host, cx| host.request_input_access(true, cx));
                }
            }
            _ => this.close_input_access(cx),
        })
        .detach();
        self.input_access = Some(modal);
        cx.notify();
    }

    /// 지금 떠 있는 입력 모니터링 안내 창. 예제에서 쓴다.
    pub fn input_access_dialog(&self) -> Option<&Entity<Modal>> {
        self.input_access.as_ref()
    }

    fn close_input_access(&mut self, cx: &mut Context<Self>) {
        self.input_access_poll = None;
        if self.input_access.take().is_some() {
            cx.notify();
        }
    }

    /// 이전에 있던 구름으로 돌아갈지 묻는다. 창 밖을 누르면 닫힌다 (returnDialogMarkup, main.js L492).
    fn open_return_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let modal = self.modal("이전에 참가했던 구름으로 돌아갈까요?", vec![ModalButton::confirm("돌아가기", "ok"), ModalButton::cancel("무작위 참가", "random")], false, true, false, window, cx);
        cx.subscribe(&modal, |this, _, event: &ModalEvent, cx| {
            this.return_dialog = None;
            let choice = match event {
                ModalEvent::Chosen(id) if id.as_ref() == "ok" => session::ReturnChoice::Confirm,
                ModalEvent::Chosen(_) => session::ReturnChoice::Random,
                ModalEvent::Dismissed => session::ReturnChoice::Dismiss,
            };
            this.send(Msg::Session(session::Input::ReturnDialog(choice)), cx);
        })
        .detach();
        self.return_dialog = Some(modal);
        cx.notify();
    }

    /// 확인과 취소 버튼이 있는 창을 만든다. 누른 버튼은 "ok" 또는 "cancel"로 나온다.
    fn confirm_modal(&mut self, text: &str, confirm: &str, cancel: &str, dismiss_on_escape: bool, window: &mut Window, cx: &mut Context<Self>) -> Entity<Modal> {
        self.modal(text, vec![ModalButton::confirm(confirm, "ok"), ModalButton::cancel(cancel, "cancel")], false, false, dismiss_on_escape, window, cx)
    }

    /// 메시지와 버튼으로 창을 만든다.
    #[allow(clippy::too_many_arguments)]
    fn modal(&mut self, text: &str, buttons: Vec<ModalButton>, wide: bool, dismiss_on_backdrop: bool, dismiss_on_escape: bool, window: &mut Window, cx: &mut Context<Self>) -> Entity<Modal> {
        let spec = ModalSpec { message: text.to_owned().into(), buttons, dismiss_on_backdrop, dismiss_on_escape, wide, animate: true, theme: self.theme };
        cx.new(|cx| Modal::new(spec, window, cx))
    }

    /// 열려 있는 설정 화면. 예제에서 탭을 다뤄 볼 때 쓴다.
    pub fn settings(&self) -> Option<&Entity<SettingsPanel>> {
        self.settings.as_ref()
    }

    /// 설정 화면을 연다.
    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            return;
        }
        let (model, tab) = (Model::from_host(self.host.read(cx), self.theme), self.settings_tab);
        let panel = cx.new(|cx| SettingsPanel::new(model, tab, window, cx));
        cx.subscribe_in(&panel, window, |this, _, event: &SettingsEvent, window, cx| match event {
            SettingsEvent::Close => this.close_settings(cx),
            // 설정에서 열면 최신 버전부터 보여 준다 (main.js L2686).
            SettingsEvent::OpenChangelog => this.open_changelog(0, window, cx),
            SettingsEvent::Tab(event) => this.on_tab_event(event, window, cx),
        })
        .detach();
        self.settings = Some(panel);
        // 설정이 열려 있는 동안 구름 화면의 모서리 버튼은 그리지 않는다 (main.js L424).
        self.session.update(cx, |s, cx| s.set_controls(false, cx));
        cx.notify();
    }

    /// 설정 탭에서 생긴 일을 호스트와 계정 흐름에 넘긴다.
    fn on_tab_event(&mut self, event: &TabEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            TabEvent::Edit { apply, save } => self.host.update(cx, |host, cx| host.edit_settings(apply.as_ref(), *save, cx)),
            TabEvent::RefreshDevices => self.host.update(cx, |host, cx| host.refresh_devices(cx)),
            TabEvent::PreviewNotification(id) => self.host.update(cx, |host, cx| host.preview_notification(id, cx)),
            TabEvent::OpenLogs => self.host.update(cx, |host, cx| host.open_log_folder(cx)),
            TabEvent::Reset => {
                // Esc로도 닫힌다 (main.js L2195).
                let modal = self.confirm_modal("설정에서 변경한 모든 값을\n초기화 할까요?", "초기화", "취소", true, window, cx);
                cx.subscribe_in(&modal, window, |this, _, event: &ModalEvent, window, cx| {
                    this.reset_confirm = None;
                    if matches!(event, ModalEvent::Chosen(id) if id.as_ref() == "ok") {
                        this.host.update(cx, |host, cx| host.reset_settings(cx));
                    }
                    if let Some(panel) = &this.settings {
                        panel.update(cx, |panel, cx| panel.focus(window, cx));
                    }
                    cx.notify();
                })
                .detach();
                self.reset_confirm = Some(modal);
                cx.notify();
            }
            // 이모지 고르는 창은 설정 화면이 스스로 연다.
            TabEvent::PickEmoji => {}
            TabEvent::ChangeNickname => self.send(Msg::Account(account::Input::ChangeNickname), cx),
            TabEvent::ChangeHandle => self.send(Msg::Account(account::Input::ChangeHandle), cx),
            TabEvent::Logout => self.send(Msg::Account(account::Input::Logout), cx),
        }
    }

    /// 열려 있는 변경사항 창. 예제에서 다뤄 볼 때 쓴다.
    pub fn changelog(&self) -> Option<&Entity<ChangelogDialog>> {
        self.changelog.as_ref()
    }

    /// 변경사항 창을 index 번째 버전에서 연다.
    pub fn open_changelog(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.changelog.is_some() {
            return;
        }
        let theme = self.theme;
        let dialog = cx.new(|cx| ChangelogDialog::new(theme, assets::changelog(), index, window, cx));
        cx.subscribe_in(&dialog, window, |this, _, _: &ChangelogEvent, window, cx| {
            this.changelog = None;
            // 설정에서 열었으면 Esc가 다시 설정을 닫게 한다.
            if let Some(panel) = &this.settings {
                panel.update(cx, |panel, cx| panel.focus(window, cx));
            }
            cx.notify();
        })
        .detach();
        self.changelog = Some(dialog);
        cx.notify();
    }

    fn close_settings(&mut self, cx: &mut Context<Self>) {
        if let Some(panel) = self.settings.take() {
            self.settings_tab = panel.read(cx).tab();
            self.session.update(cx, |s, cx| s.set_controls(true, cx));
            cx.notify();
        }
    }

    fn open_guest_confirm(&mut self, view: account::ModalView, window: &mut Window, cx: &mut Context<Self>) {
        let modal = self.confirm_modal(view.text, view.confirm, view.cancel, false, window, cx);
        cx.subscribe(&modal, |this, _, event: &ModalEvent, cx| {
            let input = match event {
                ModalEvent::Chosen(id) if id.as_ref() == "ok" => account::Input::GuestConfirmed,
                _ => account::Input::GuestCancelled,
            };
            this.send(Msg::Account(input), cx);
        })
        .detach();
        self.guest_confirm = Some(modal);
    }

    /// 기다리던 알림을 거둔다.
    fn clear_waiting_notice(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = self.waiting_notice.take() {
            self.toast.update(cx, |t, cx| t.hide_text(&text, cx));
        }
    }

    fn send(&mut self, msg: Msg, cx: &mut Context<Self>) {
        self.host.update(cx, |host, cx| host.send(msg, cx));
    }

    fn on_prompt_event(&mut self, event: &PromptEvent, cx: &mut Context<Self>) {
        use account::Input as I;
        let input = match event {
            PromptEvent::Typed(text) => I::Typed(text.clone()),
            PromptEvent::Enter => I::Enter,
            PromptEvent::Submit => I::Submit,
            PromptEvent::Back => I::Back,
            PromptEvent::Link => I::LinkClicked,
            PromptEvent::Extra => {
                // "무작위 설정": 지금 입력값과 다른 별명을 뽑는다.
                let current = self.host.read(cx).account.input_value().to_string();
                let (adjectives, animals) = (fields::parse_word_list(ADJECTIVES), fields::parse_word_list(ANIMALS));
                let rng = &mut self.rng;
                let Some(pick) = fields::random_nickname(&adjectives, &animals, &current, &mut |n| rng.below(n)) else { return };
                I::RandomNickname { pick }
            }
            PromptEvent::Extra2 => I::UseHandleAsNickname,
            PromptEvent::ToggleEye => I::TogglePasswordVisible,
        };
        self.send(Msg::Account(input), cx);
    }

    fn on_host_event(&mut self, event: &HostEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            HostEvent::Account(account::Effect::FocusInput) => self.prompt.update(cx, |p, cx| p.focus_input(window, cx)),
            HostEvent::Account(account::Effect::CloseSettings) => self.close_settings(cx),
            // 설정에서 연 입력 단계를 취소하면 계정 탭으로 돌아온다 (main.js L670).
            HostEvent::Account(account::Effect::OpenSettingsAccountTab) => {
                self.settings_tab = SettingsTab::Account;
                self.open_settings(window, cx);
            }
            HostEvent::Startup(startup::Effect::Toast(text)) | HostEvent::Session(session::Effect::Toast(text)) => {
                let spec = ToastSpec::text(text.clone());
                self.toast.update(cx, |t, cx| t.show(spec, cx));
            }
            // 구름 연결과 참가의 알림. 홈에서 찾기나 참가 버튼을 눌렀으면 그 버튼 위에, 아니면 토스트로 띄운다 (notify, main.js L1903).
            HostEvent::Session(session::Effect::Notify { text, duration_ms, anchor }) => {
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
                let spec = ToastSpec::text(text.clone()).duration(Duration::from_millis(u64::from(*duration_ms)));
                self.toast.update(cx, |t, cx| t.show(spec, cx));
            }
            // 옛 화면은 통째로 다시 그릴 때 알림도 지웠다. 여기서는 기다리던 알림만 거둔다.
            HostEvent::Session(session::Effect::View(session::ViewEffect::Changed(_))) => {
                self.clear_waiting_notice(cx);
                self.home.update(cx, |home, cx| home.clear_notice(cx));
            }
            HostEvent::Spoke(slot) => self.session.update(cx, |s, cx| s.spoke(*slot, cx)),
            HostEvent::ChatReceived { mine, inactive } => {
                let (mine, inactive) = (*mine, *inactive);
                self.chat_panel(cx).update(cx, |c, cx| c.received(mine, inactive, cx));
            }
            HostEvent::ChatRestored { draft } => self.chat_panel(cx).update(cx, |c, cx| c.restored(draft, window, cx)),
            HostEvent::ChatBlocked { restore } => self.chat_panel(cx).update(cx, |c, cx| c.blocked(restore, window, cx)),
            HostEvent::ChatSendFailed(text) => self.chat_panel(cx).update(cx, |c, cx| c.set_input(text, window, cx)),
            // 구름에 들어갈 때마다 입력 모니터링 권한을 확인한다 (main.js L2206).
            HostEvent::Session(session::Effect::PromptInputAccess) => self.prompt_input_access(window, cx),
            HostEvent::InputAccess { result, from_button } => match result {
                Ok(true) => self.close_input_access(cx),
                Ok(false) => {}
                Err(error) => {
                    cloudroom_core::write_diagnostic_log(format!("input access: request failed: {error}"));
                    if *from_button {
                        self.toast.update(cx, |t, cx| t.show(ToastSpec::text("권한을 요청하지 못했어요."), cx));
                    }
                }
            },
            HostEvent::Session(session::Effect::View(effect)) => match effect {
                session::ViewEffect::ClosePanels(panels) => {
                    self.session.update(cx, |s, cx| s.close_panels(panels.options, panels.mute_popup, cx));
                    if panels.leave_dialog {
                        self.leave_confirm = None;
                    }
                    if self.notice.as_ref().is_some_and(|(kind, _)| if *kind == SwitchKind::Chat { panels.chat_dialog } else { panels.public_dialog }) {
                        self.notice = None;
                    }
                    cx.notify();
                }
                session::ViewEffect::CloseMemberMenu => self.session.update(cx, |s, cx| s.close_menu(cx)),
                session::ViewEffect::ClearSpeaking => self.session.update(cx, |s, cx| s.clear_speaking(cx)),
                session::ViewEffect::ReturnDialog(true) => self.open_return_dialog(window, cx),
                session::ViewEffect::ReturnDialog(false) => {
                    self.return_dialog = None;
                    cx.notify();
                }
                _ => {}
            },
            // 팝업의 글자와 버튼이 바뀌었다. 개발 빌드 표시도 여기서 처음 붙는다.
            HostEvent::Startup(startup::Effect::RefreshUpdatePopup | startup::Effect::MountDevBadge { .. }) => {
                self.sync_overlays(window, cx);
                cx.notify();
            }
            // 업데이트한 뒤 처음 켰을 때 지금 버전의 변경사항을 보여 준다 (main.js L3232).
            HostEvent::Startup(startup::Effect::OpenChangelog { index }) => self.open_changelog(*index, window, cx),
            // 나머지는 해당 화면이 생기면 받는다.
            _ => {}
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
        // 연결 끊김 창 위에는 설정 물방울만 남아 눌린다.
        let offline = self.offline.clone().filter(|_| self.settings.is_none());
        let offline_droplet = offline.is_some().then(|| div().absolute().right(px(18.0)).top(px(16.0)).child(self.offline_droplet.clone()));
        div()
            .size_full()
            .relative()
            // 내 프로필에서 연 이모지 고르는 창은 Esc로 닫힌다 (main.js L2193).
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if event.keystroke.key == "escape" && this.profile_picker.take().is_some() {
                    cx.notify();
                }
            }))
            .child(screen)
            .children(self.settings.clone())
            // 업데이트 팝업은 설정 위, 확인 창 아래에 있다 (css z-index 35).
            .child(self.update_popup.clone())
            .children(self.changelog.clone())
            .children(offline)
            .children(offline_droplet)
            .children(self.guest_confirm.clone())
            .children(self.account_dialog.clone())
            .children(self.reset_confirm.clone())
            .children(self.leave_confirm.clone())
            .children(self.input_access.clone())
            .children(self.notice.as_ref().map(|(_, modal)| modal.clone()))
            .children(self.pin_tip.clone())
            .children(self.return_dialog.clone())
            .children(self.profile.clone())
            .children(self.profile_picker.clone())
            // 개발 빌드 표시는 모든 것 위에 있다 (css z-index 1000).
            .children(self.dev_badge.clone())
            .child(self.toast.clone())
    }
}
