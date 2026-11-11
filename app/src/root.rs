//! 창의 뿌리 화면. 호스트를 보고 입력 단계와 홈 중 하나를 그리고, 토스트와 확인 창을 그 위에 얹는다.
use crate::home::{Home, HomeEvent};
use crate::host::{Host, HostEvent, Msg};
use crate::prompt::{PromptCard, PromptEvent};
use crate::settings::{SettingsEvent, SettingsPanel, SettingsTab};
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
    /// 게스트로 쓸지 묻는 확인 창.
    guest_confirm: Option<Entity<Modal>>,
    rng: XorShift64,
}

impl Root {
    /// 화면들을 만들고 호스트를 구독한다.
    pub fn new(host: Entity<Host>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let theme = Theme::get(ThemeId::from_setting(&host.read(cx).settings.theme));
        let nickname = host.read(cx).settings.display_name();
        let home = cx.new(|cx| Home::new(theme, nickname, window, cx));
        let prompt = cx.new(|cx| PromptCard::new(theme, window, cx));
        let toast = cx.new(|_| Toast::new(theme));
        cx.observe_in(&host, window, |this, _, window, cx| this.sync(window, cx)).detach();
        cx.subscribe_in(&host, window, |this, _, event: &HostEvent, window, cx| this.on_host_event(event, window, cx)).detach();
        cx.subscribe_in(&prompt, window, |this, _, event: &PromptEvent, _, cx| this.on_prompt_event(event, cx)).detach();
        // 구름을 띄우고 찾는 동작은 구름 화면이 생길 때까지 리듀서로 보내지 않는다. 보이지 않는 구름에 갇히기 때문이다.
        cx.subscribe_in(&home, window, |this, _, event: &HomeEvent, window, cx| {
            if *event == HomeEvent::OpenSettings {
                this.open_settings(window, cx);
            }
        })
        .detach();
        let mut this = Self { host, theme, home, prompt, toast, settings: None, settings_tab: SettingsTab::default(), guest_confirm: None, rng: XorShift64(now_ms() as u64) };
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
        let (theme, nickname, view, confirm) = {
            let host = self.host.read(cx);
            (Theme::get(ThemeId::from_setting(&host.settings.theme)), host.settings.display_name(), host.account.prompt_view(now), host.account.guest_confirm_view())
        };
        if theme.id != self.theme.id {
            self.theme = theme;
            self.prompt.update(cx, |p, cx| p.set_theme(theme, cx));
            self.toast.update(cx, |t, cx| t.set_theme(theme, cx));
            if let Some(settings) = &self.settings {
                settings.update(cx, |s, cx| s.set_theme(theme, cx));
            }
            if let Some(modal) = &self.guest_confirm {
                modal.update(cx, |m, cx| m.set_theme(theme, cx));
            }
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
        cx.notify();
    }

    /// 설정 화면을 연다. 탭 내용은 아직 없어서 틀만 보인다.
    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            return;
        }
        let (theme, tab) = (self.theme, self.settings_tab);
        let panel = cx.new(|cx| SettingsPanel::new(theme, tab, window, cx));
        cx.subscribe(&panel, |this, _, event: &SettingsEvent, cx| match event {
            SettingsEvent::Close => this.close_settings(cx),
            // 변경사항 창이 생기면 연다.
            SettingsEvent::OpenChangelog => {}
        })
        .detach();
        self.settings = Some(panel);
        cx.notify();
    }

    fn close_settings(&mut self, cx: &mut Context<Self>) {
        if let Some(panel) = self.settings.take() {
            self.settings_tab = panel.read(cx).tab();
            cx.notify();
        }
    }

    fn open_guest_confirm(&mut self, view: account::ModalView, window: &mut Window, cx: &mut Context<Self>) {
        let spec = ModalSpec {
            message: view.text.into(),
            buttons: vec![ModalButton::confirm(view.confirm, "ok"), ModalButton::cancel(view.cancel, "cancel")],
            dismiss_on_backdrop: false,
            dismiss_on_escape: false,
            wide: false,
            animate: true,
            theme: self.theme,
        };
        let modal = cx.new(|cx| Modal::new(spec, window, cx));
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
            HostEvent::Startup(startup::Effect::Toast(text)) | HostEvent::Session(session::Effect::Toast(text)) => {
                let spec = ToastSpec::text(text.clone());
                self.toast.update(cx, |t, cx| t.show(spec, cx));
            }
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
        div().size_full().relative().child(screen).children(self.settings.clone()).children(self.guest_confirm.clone()).child(self.toast.clone())
    }
}
