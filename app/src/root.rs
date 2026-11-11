//! 창의 뿌리 화면. 호스트를 보고 입력 단계와 홈 중 하나를 그리고, 토스트와 확인 창을 그 위에 얹는다.
use crate::assets;
use crate::changelog::{ChangelogDialog, ChangelogEvent};
use crate::home::{Home, HomeEvent};
use crate::host::{Host, HostEvent, Msg};
use crate::prompt::{PromptCard, PromptEvent};
use crate::settings::{Model, SettingsEvent, SettingsPanel, SettingsTab, TabEvent};
use crate::theme::{Theme, ThemeId};
use crate::ui::modal::{Modal, ModalButton, ModalEvent, ModalSpec};
use crate::ui::toast::{Toast, ToastSpec};
use cloudroom_logic::{account, fields, room::{Rand, XorShift64}, session, startup};
use gpui_kit::*;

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
    toast: Entity<Toast>,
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
        cx.observe_in(&host, window, |this, _, window, cx| this.sync(window, cx)).detach();
        // 시스템 연동 테마는 시스템의 밝기가 바뀔 때도 다시 고른다.
        cx.observe_window_appearance(window, |this, window, cx| this.sync(window, cx)).detach();
        cx.subscribe_in(&host, window, |this, _, event: &HostEvent, window, cx| this.on_host_event(event, window, cx)).detach();
        cx.subscribe_in(&prompt, window, |this, _, event: &PromptEvent, _, cx| this.on_prompt_event(event, cx)).detach();
        // 구름을 띄우고 찾는 동작은 구름 화면이 생길 때까지 리듀서로 보내지 않는다. 보이지 않는 구름에 갇히기 때문이다.
        cx.subscribe_in(&home, window, |this, _, event: &HomeEvent, window, cx| {
            if *event == HomeEvent::OpenSettings {
                this.open_settings(window, cx);
            }
        })
        .detach();
        let mut this = Self { host, theme, home, prompt, toast, settings: None, settings_tab: SettingsTab::default(), changelog: None, guest_confirm: None, account_dialog: None, reset_confirm: None, rng: XorShift64(now_ms() as u64) };
        this.sync(window, cx);
        this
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
            if let Some(changelog) = &self.changelog {
                changelog.update(cx, |c, cx| c.set_theme(theme, cx));
            }
            for modal in [&self.guest_confirm, &self.account_dialog, &self.reset_confirm].into_iter().flatten() {
                modal.update(cx, |m, cx| m.set_theme(theme, cx));
            }
        }
        // 설정 창은 테마뿐 아니라 설정 값도 따라간다.
        if let Some(settings) = &self.settings {
            let model = Model::from_host(self.host.read(cx), theme);
            settings.update(cx, |s, cx| s.set_model(model, cx));
        }
        self.home.update(cx, |home, cx| home.set_look(theme, nickname, cx));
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

    /// 확인과 취소 버튼이 있는 창을 만든다. 누른 버튼은 "ok" 또는 "cancel"로 나온다.
    fn confirm_modal(&mut self, text: &str, confirm: &str, cancel: &str, dismiss_on_escape: bool, window: &mut Window, cx: &mut Context<Self>) -> Entity<Modal> {
        let spec = ModalSpec {
            message: text.to_owned().into(),
            buttons: vec![ModalButton::confirm(confirm, "ok"), ModalButton::cancel(cancel, "cancel")],
            dismiss_on_backdrop: false,
            dismiss_on_escape,
            wide: false,
            animate: true,
            theme: self.theme,
        };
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
            // 업데이트한 뒤 처음 켰을 때 지금 버전의 변경사항을 보여 준다 (main.js L3232).
            HostEvent::Startup(startup::Effect::OpenChangelog { index }) => self.open_changelog(*index, window, cx),
            // 나머지는 해당 화면이 생기면 받는다.
            _ => {}
        }
    }
}

impl Render for Root {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // 구름 화면이 아직 없어서 구름 안에서도 홈을 보여 준다.
        let screen = match self.host.read(cx).view() {
            account::View::Prompt => self.prompt.clone().into_any_element(),
            account::View::Home | account::View::Session => self.home.clone().into_any_element(),
        };
        div().size_full().relative().child(screen).children(self.settings.clone()).children(self.changelog.clone()).children(self.guest_confirm.clone()).children(self.account_dialog.clone()).children(self.reset_confirm.clone()).child(self.toast.clone())
    }
}
