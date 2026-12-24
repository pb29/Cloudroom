//! 화면 위에 얹는 층들: 설정, 확인 창, 프로필, 알림 같은 것.
//! 무엇이 위에 오는지, 무엇이 무엇과 함께 닫히는지, 닫힌 뒤 키보드가 어디로 가는지, 테마를 어떻게 옮기는지를 여기서 정한다.
//! 뿌리 화면은 층을 열고 닫으라고 시키고, 확인 창의 답을 `Answer`로 받는다.
use crate::changelog::ChangelogDialog;
use crate::emoji_picker::EmojiPicker;
use crate::overlay::{DevBadge, OfflineDroplet, UpdatePopup};
use crate::session::profile::ProfileDialog;
use crate::settings::SettingsPanel;
use crate::theme::Theme;
use crate::ui::modal::{Modal, ModalButton, ModalEvent, ModalSpec};
use crate::ui::style::Layout;
use crate::ui::toast::Toast;
use cloudroom_logic::{account, room, room::SwitchKind, session::ReturnChoice};
use gpui::*;
use std::collections::BTreeMap;

/// 층 하나. 적은 순서가 아래에서 위로 쌓이는 순서다 (style.css의 z-index를 따랐다).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Layer {
    /// 설정 화면 (css z-index 4, 무대 안).
    Settings,
    /// 연결 끊김 창. 버튼이 없고 닫을 수 없다 (z-index 23).
    Offline,
    /// 연결 끊김 창 위에서도 눌리는 설정 물방울 (z-index 24).
    OfflineDroplet,
    /// 왼쪽 위의 업데이트 팝업 (z-index 35).
    UpdatePopup,
    /// 변경사항 창. 여기부터 확인 창이다 (z-index 40).
    Changelog,
    /// 게스트로 쓸지 묻는 창.
    Guest,
    /// 계정 확인 창 (로그아웃, 구름에서 떠나야 하는 변경).
    Account,
    /// 설정 초기화를 묻는 창.
    Reset,
    /// 구름에서 떠날지 묻는 창.
    Leave,
    /// macOS 입력 모니터링 권한 안내 창.
    InputAccess,
    /// 공개 구름을 처음 켤 때의 안내 창.
    PublicNotice,
    /// 채팅을 처음 켤 때의 안내 창.
    ChatNotice,
    /// 기본값 고정 안내 창.
    PinTip,
    /// 관리자 권한 바꾼 뒤 재시작할지 묻는 창(Windows).
    AdminRestart,
    /// 이전 구름으로 돌아갈지 묻는 창.
    Return,
    /// 참가자 프로필 창.
    Profile,
    /// 내 프로필에서 연 이모지 고르는 창 (z-index 46).
    ProfilePicker,
    /// 개발 빌드 표시 (z-index 1000).
    DevBadge,
    /// 알림. 모든 것 위에 있다.
    Toast,
}

impl Layer {
    /// 처음 켤 때의 안내 창의 층.
    pub fn notice(kind: SwitchKind) -> Self {
        if kind == SwitchKind::Chat { Layer::ChatNotice } else { Layer::PublicNotice }
    }

    /// 열리면 키보드를 가져가는 층인지.
    pub fn takes_keys(self) -> bool {
        self == Layer::Settings || self == Layer::Offline || (Layer::Changelog..=Layer::Return).contains(&self)
    }

    /// 이 층이 딸린 층. 그 층이 닫히면 함께 닫힌다.
    pub fn owner(self) -> Option<Layer> {
        match self {
            Layer::ProfilePicker => Some(Layer::Profile),
            Layer::Reset => Some(Layer::Settings),
            _ => None,
        }
    }

    /// 구름 안에서만 뜨는 층인지. 구름 밖으로 나가면 닫힌다 (render, main.js L443).
    pub fn session_only(self) -> bool {
        matches!(self, Layer::Leave | Layer::PublicNotice | Layer::ChatNotice | Layer::PinTip)
    }

    /// 스스로 키보드를 듣지 않아서, Esc를 받으면 층들이 대신 닫아 주는 층인지 (main.js L2193).
    pub fn closes_on_escape(self) -> bool {
        self == Layer::ProfilePicker
    }
}

/// 열려 있는 층들. 순서와 규칙만 안다. 화면이 무엇인지는 모른다.
pub struct Stack<T> {
    open: BTreeMap<Layer, T>,
}

impl<T> Default for Stack<T> {
    fn default() -> Self {
        Self { open: BTreeMap::new() }
    }
}

impl<T> Stack<T> {
    /// 층이 열려 있는지. 가려져 그리지 않는 층도 열려 있는 것으로 친다.
    pub fn is_open(&self, layer: Layer) -> bool {
        self.open.contains_key(&layer)
    }

    /// 열려 있는 층의 내용.
    pub fn get(&self, layer: Layer) -> Option<&T> {
        self.open.get(&layer)
    }

    /// 층을 연다. 이미 열려 있었으면 바꾸고 옛것을 돌려준다.
    pub fn open(&mut self, layer: Layer, item: T) -> Option<T> {
        self.open.insert(layer, item)
    }

    /// 층과 그 층에 딸린 층을 닫고, 닫은 것을 아래부터 돌려준다.
    pub fn close(&mut self, layer: Layer) -> Vec<(Layer, T)> {
        let mut closing = vec![layer];
        // 딸린 층의 딸린 층까지 찾는다.
        while let Some(next) = self.open.keys().copied().find(|l| !closing.contains(l) && l.owner().is_some_and(|owner| closing.contains(&owner))) {
            closing.push(next);
        }
        closing.sort();
        closing.into_iter().filter_map(|l| self.open.remove(&l).map(|item| (l, item))).collect()
    }

    /// 열려 있지만 지금은 그리지 않는 층인지.
    /// 연결 끊김 창은 설정이 열려 있는 동안 그리지 않고 (main.js L425), 그 위의 물방울은 연결 끊김 창이 보일 때만 그린다.
    pub fn hidden(&self, layer: Layer) -> bool {
        match layer {
            Layer::Offline => self.is_open(Layer::Settings),
            Layer::OfflineDroplet => !self.is_open(Layer::Offline) || self.is_open(Layer::Settings),
            _ => false,
        }
    }

    /// 그릴 층들. 아래부터 위로.
    pub fn visible(&self) -> impl Iterator<Item = (Layer, &T)> {
        self.open.iter().filter(|(layer, _)| !self.hidden(**layer)).map(|(layer, item)| (*layer, item))
    }

    /// 키보드를 쥐어야 하는 층: 보이는 층 가운데 키보드를 가져가는 가장 위의 층.
    pub fn holder(&self) -> Option<Layer> {
        self.visible().map(|(layer, _)| layer).filter(|layer| layer.takes_keys()).last()
    }

    /// Esc로 닫을 층: 층들이 대신 닫아 주는 층 가운데 가장 위의 것.
    pub fn escapable(&self) -> Option<Layer> {
        self.visible().map(|(layer, _)| layer).filter(|layer| layer.closes_on_escape()).last()
    }

    /// 구름 안에서만 뜨는 층들 가운데 열려 있는 것.
    pub fn session_layers(&self) -> Vec<Layer> {
        self.open.keys().copied().filter(|layer| layer.session_only()).collect()
    }
}

/// 확인 창으로 묻는 것.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// 게스트로 쓸지. 문구는 계정 흐름이 준다.
    Guest(account::ModalView),
    /// 계정을 바꾸는 일을 할지 (로그아웃 등).
    Account(account::ModalView),
    /// 설정을 초기화할지. Esc로도 닫힌다 (main.js L2195).
    Reset,
    /// 구름에서 떠날지. 호스트이고 남는 사람이 있으면 위임한다는 말이 붙는다.
    Leave(room::LeaveDialog),
    /// macOS 입력 모니터링 권한을 허용하라는 안내 (inputAccessMarkup, main.js L550).
    InputAccess,
    /// 공개 구름이나 채팅을 처음 켤 때의 안내 (main.js L1287-1326).
    Notice(SwitchKind),
    /// 기본값 고정 안내.
    PinTip,
    /// 관리자 권한 설정을 바꾼 뒤 다시 시작할지. 참이면 지금 관리자로 돈다.
    AdminRestart(bool),
    /// 이전 구름으로 돌아갈지. 창 밖을 누르면 닫힌다 (returnDialogMarkup, main.js L492).
    Return,
    /// 연결이 끊겼다는 알림. 버튼이 없어 답도 없다.
    Offline,
}

/// 확인 창에 돌아온 답.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// 게스트로 쓸지.
    Guest(bool),
    /// 계정을 바꾸는 일을 할지.
    Account(bool),
    /// 설정을 초기화할지.
    Reset(bool),
    /// 구름에서 떠날지.
    Leave(bool),
    /// 입력 모니터링 안내. 참이면 [시스템 설정], 거짓이면 [나중에].
    InputAccess(bool),
    /// 처음 켤 때의 안내. 참이면 켠다.
    Notice(SwitchKind, bool),
    /// 기본값 고정 안내를 읽었다.
    PinTip,
    /// 관리자 권한을 맞게 다시 시작할지.
    AdminRestart(bool),
    /// 이전 구름으로 돌아갈지.
    Return(ReturnChoice),
}

/// 강조 버튼의 id. 누르면 "그렇다"는 답이 된다.
const YES: &str = "ok";

impl Ask {
    /// 이 물음이 뜨는 층.
    pub fn layer(&self) -> Layer {
        match self {
            Ask::Guest(_) => Layer::Guest,
            Ask::Account(_) => Layer::Account,
            Ask::Reset => Layer::Reset,
            Ask::Leave(_) => Layer::Leave,
            Ask::InputAccess => Layer::InputAccess,
            Ask::Notice(kind) => Layer::notice(*kind),
            Ask::PinTip => Layer::PinTip,
            Ask::AdminRestart(_) => Layer::AdminRestart,
            Ask::Return => Layer::Return,
            Ask::Offline => Layer::Offline,
        }
    }

    /// 확인 창의 문구와 버튼, 닫는 방법.
    fn spec(&self, theme: Theme) -> ModalSpec {
        let bare = |message: &'static str, buttons| ModalSpec { message: message.into(), buttons, dismiss_on_backdrop: false, dismiss_on_escape: false, wide: false, animate: true, theme };
        let card = |message, yes: &str, no: Option<(&str, &str)>| {
            bare(message, std::iter::once(ModalButton::confirm(yes, YES)).chain(no.map(|(label, id)| ModalButton::cancel(label, id))).collect())
        };
        let (no, later) = (Some(("취소", "cancel")), Some(("나중에", "later")));
        match self {
            Ask::Guest(view) | Ask::Account(view) => card(view.text, view.confirm, Some((view.cancel, "cancel"))),
            Ask::Reset => ModalSpec { dismiss_on_escape: true, ..card("설정에서 변경한 모든 값을\n초기화 할까요?", "초기화", no) },
            Ask::Leave(dialog) => ModalSpec { wide: dialog.wide, ..card(dialog.message, "떠나기", no) },
            Ask::InputAccess if cfg!(target_os = "linux") => card("키보드와 마우스 소리를 내려면\n입력 장치 권한 허용이 필요합니다.\n허용하면 이 계정의 모든 앱이\n키보드와 마우스 입력을\n읽을 수 있게 됩니다.", "허용", later),
            Ask::InputAccess => card("입력 모니터링 권한 허용이 필요합니다. 권한을 허용했으나\n이 팝업이 계속 표시된다면\n목록에서 Cloudroom을 제거한 뒤 다시 추가해주세요.", "시스템 설정", later),
            Ask::Notice(SwitchKind::Chat) => ModalSpec { wide: true, ..card(room::CHAT_DIALOG_MESSAGE, "활성화", no) },
            Ask::Notice(SwitchKind::Public) => card(room::PUBLIC_DIALOG_MESSAGE, "전환", no),
            Ask::PinTip => card(room::PIN_TIP_DIALOG_MESSAGE, "확인", None),
            Ask::AdminRestart(false) => card("관리자 권한으로 켜져있지 않습니다.\n앱을 다시 시작할까요?", "다시 시작", later),
            Ask::AdminRestart(true) => card("관리자 권한으로 켜져있습니다.\n앱을 다시 시작할까요?", "다시 시작", later),
            Ask::Return => ModalSpec { dismiss_on_backdrop: true, ..card("이전에 참가했던 구름으로 돌아갈까요?", "돌아가기", Some(("무작위 참가", "random"))) },
            Ask::Offline => bare("서버와 연결이 끊겼습니다.\n재연결 시도 중", Vec::new()),
        }
    }

    /// 창에서 생긴 일을 답으로 바꾼다. 강조 버튼만 "그렇다"이고, 다른 버튼과 닫기는 "아니다"이다.
    pub fn answer(&self, event: &ModalEvent) -> Option<Answer> {
        let yes = matches!(event, ModalEvent::Chosen(id) if id.as_ref() == YES);
        Some(match self {
            Ask::Guest(_) => Answer::Guest(yes),
            Ask::Account(_) => Answer::Account(yes),
            Ask::Reset => Answer::Reset(yes),
            Ask::Leave(_) => Answer::Leave(yes),
            Ask::InputAccess => Answer::InputAccess(yes),
            Ask::Notice(kind) => Answer::Notice(*kind, yes),
            Ask::PinTip => Answer::PinTip,
            Ask::AdminRestart(_) => Answer::AdminRestart(yes),
            Ask::Return => Answer::Return(match event {
                ModalEvent::Chosen(_) if yes => ReturnChoice::Confirm,
                ModalEvent::Chosen(_) => ReturnChoice::Random,
                ModalEvent::Dismissed => ReturnChoice::Dismiss,
            }),
            Ask::Offline => return None,
        })
    }

    /// 답하면 창이 바로 닫히는지. 아닌 것은 물은 쪽이 닫는다:
    /// 게스트와 계정 창은 계정 흐름이 거둘 때까지, 입력 모니터링 안내는 권한이 생기거나 [나중에]를 누를 때까지 떠 있다.
    pub fn closes_on_answer(&self) -> bool {
        !matches!(self, Ask::Guest(_) | Ask::Account(_) | Ask::InputAccess | Ask::Offline)
    }
}

/// 층으로 얹을 수 있는 화면. 테마를 어떻게 받고 키보드를 어디로 받는지를 화면마다 한 번 적는다.
pub trait Surface: Render + Sized {
    /// 테마가 바뀌었다. 모델이나 다른 길로 테마를 받는 화면은 아무것도 하지 않는다.
    fn retheme(&mut self, _theme: Theme, _cx: &mut Context<Self>) {}

    /// 키보드를 받는 곳. 키보드를 쓰지 않는 화면은 없다.
    fn keys(&self) -> Option<FocusHandle> {
        None
    }
}

impl Surface for Modal {
    fn retheme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.set_theme(theme, cx);
    }
    fn keys(&self) -> Option<FocusHandle> {
        Some(self.focus_handle())
    }
}

impl Surface for ChangelogDialog {
    fn retheme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.set_theme(theme, cx);
    }
    fn keys(&self) -> Option<FocusHandle> {
        Some(self.focus_handle())
    }
}

/// 설정 화면은 모델로 테마를 받는다.
impl Surface for SettingsPanel {
    fn keys(&self) -> Option<FocusHandle> {
        Some(self.focus_handle())
    }
}

// 아래 셋은 내용과 함께 테마를 받는다.
impl Surface for ProfileDialog {}
impl Surface for EmojiPicker {}
impl Surface for UpdatePopup {}

impl Surface for OfflineDroplet {
    fn retheme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.set_theme(theme, cx);
    }
}

impl Surface for DevBadge {
    fn retheme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.set_theme(theme, cx);
    }
}

impl Surface for Toast {
    fn retheme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.set_theme(theme, cx);
    }
}

/// 열려 있는 층 하나.
struct Entry {
    view: AnyView,
    keys: Option<FocusHandle>,
    /// 층의 테마를 바꾸는 콜백.
    retheme: Box<dyn Fn(Theme, &mut App)>,
    /// 확인 창의 답을 듣는 구독. 층이 닫히면 함께 끊긴다.
    _answers: Option<Subscription>,
}

/// 화면 위의 층들. 뿌리 화면이 큰 화면 바로 위에 한 번 그린다.
pub struct Layers {
    stack: Stack<Entry>,
    theme: Theme,
    /// 층이 키보드를 가져가기 전에 키보드가 있던 곳. 층이 모두 키보드를 놓으면 돌려준다.
    before: Option<FocusHandle>,
    /// 돌려줄 곳을 모를 때 키보드를 받는 곳 (구름 화면).
    rest: Option<FocusHandle>,
}

impl EventEmitter<Answer> for Layers {}

impl Layers {
    /// 빈 층들.
    pub fn new(theme: Theme) -> Self {
        Self { stack: Stack::default(), theme, before: None, rest: None }
    }

    /// 열려 있는 모든 층에 새 테마를 옮긴다.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        for entry in self.stack.open.values() {
            (entry.retheme)(theme, cx);
        }
        cx.notify();
    }

    /// 층 아래의 큰 화면이 바뀌었다. 층이 키보드를 놓으면 `rest`가 받는다. 전에 기억한 곳은 이제 없는 화면이라 잊는다.
    pub fn set_rest(&mut self, rest: Option<FocusHandle>) {
        self.rest = rest;
        self.before = None;
    }

    /// 층이 열려 있는지.
    pub fn is_open(&self, layer: Layer) -> bool {
        self.stack.is_open(layer)
    }

    /// 키보드를 쥔 층이 있는지.
    pub fn holds_keys(&self) -> bool {
        self.stack.holder().is_some()
    }

    /// 열려 있는 층의 화면. 층에 얹은 것과 종류가 다르면 None.
    pub fn get<V: 'static>(&self, layer: Layer) -> Option<Entity<V>> {
        self.stack.get(layer).and_then(|entry| entry.view.clone().downcast().ok())
    }

    /// 층에 화면을 얹는다. 화면은 `build`가 만든다. 만들면서 키보드를 가져가는 화면이 있어서, 그 전에 키보드가 있던 곳을 먼저 기억한다.
    pub fn open<V: Surface + 'static>(&mut self, layer: Layer, window: &mut Window, cx: &mut Context<Self>, build: impl FnOnce(&mut Window, &mut Context<V>) -> V) -> Entity<V> {
        self.open_with(layer, window, cx, |window, cx| (cx.new(|cx| build(window, cx)), None))
    }

    fn open_with<V: Surface + 'static>(&mut self, layer: Layer, window: &mut Window, cx: &mut Context<Self>, build: impl FnOnce(&mut Window, &mut Context<Self>) -> (Entity<V>, Option<Subscription>)) -> Entity<V> {
        if layer.takes_keys() && self.stack.holder().is_none() {
            self.before = window.focused(cx);
        }
        let (view, answers) = build(window, cx);
        let keys = view.read(cx).keys();
        debug_assert_eq!(keys.is_some(), layer.takes_keys(), "{layer:?}: 키보드를 쓰는지가 층의 규칙과 다르다");
        let weak = view.downgrade();
        let retheme = Box::new(move |theme: Theme, cx: &mut App| {
            let _ = weak.update(cx, |view, cx| view.retheme(theme, cx));
        });
        self.stack.open(layer, Entry { view: view.clone().into(), keys, retheme, _answers: answers });
        // 더 위의 층이 키보드를 쥐고 있었으면, 새 화면이 만들어지며 가져간 키보드를 돌려준다.
        if layer.takes_keys() && self.stack.holder() != Some(layer) {
            self.give_keys(window, cx);
        }
        cx.notify();
        view
    }

    /// 확인 창을 띄운다. 같은 층에 이미 떠 있으면 그대로 둔다. 답은 `Answer`로 알린다.
    pub fn ask(&mut self, ask: Ask, window: &mut Window, cx: &mut Context<Self>) {
        let layer = ask.layer();
        if self.is_open(layer) {
            return;
        }
        let spec = ask.spec(self.theme);
        self.open_with(layer, window, cx, |window, cx| {
            let modal = cx.new(|cx| Modal::new(spec, window, cx));
            let answers = cx.subscribe_in(&modal, window, move |this, _, event: &ModalEvent, window, cx| {
                let Some(answer) = ask.answer(event) else { return };
                if ask.closes_on_answer() {
                    this.close(layer, window, cx);
                }
                cx.emit(answer);
            });
            (modal, Some(answers))
        });
    }

    /// 물을 것이 있는 동안만 창을 띄워 둔다. 리듀서의 상태를 따라가는 창에 쓴다.
    pub fn ask_while(&mut self, layer: Layer, ask: Option<Ask>, window: &mut Window, cx: &mut Context<Self>) {
        match ask {
            Some(ask) => {
                debug_assert_eq!(ask.layer(), layer);
                self.ask(ask, window, cx);
            }
            None => self.close(layer, window, cx),
        }
    }

    /// 층과 그 층에 딸린 층을 닫는다. 닫은 층이 키보드를 쥐고 있었으면 아래 층이나 원래 있던 곳으로 돌려준다.
    pub fn close(&mut self, layer: Layer, window: &mut Window, cx: &mut Context<Self>) {
        let closed = self.stack.close(layer);
        if closed.is_empty() {
            return;
        }
        // 그사이 다른 곳이 키보드를 가져갔으면 건드리지 않는다 (입력 단계로 넘어가며 닫히는 창).
        let had_keys = closed.iter().filter_map(|(_, entry)| entry.keys.as_ref()).any(|keys| keys.is_focused(window) || keys.contains_focused(window, cx));
        if had_keys {
            self.give_keys(window, cx);
        }
        if self.stack.holder().is_none() {
            self.before = None;
        }
        cx.notify();
    }

    /// 구름 밖으로 나갔다. 구름 안에서만 뜨는 층을 닫는다.
    pub fn close_session_layers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for layer in self.stack.session_layers() {
            self.close(layer, window, cx);
        }
    }

    /// Esc를 눌렀다. 스스로 키보드를 듣지 않는 층이 떠 있으면 가장 위의 것을 닫는다.
    pub fn escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(layer) = self.stack.escapable() {
            self.close(layer, window, cx);
        }
    }

    /// 키보드를 쥐어야 하는 층에 준다. 그런 층이 없으면 층이 열리기 전에 있던 곳, 그것도 없으면 큰 화면에 돌려준다.
    fn give_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let holder = self.stack.holder().and_then(|layer| self.stack.get(layer)).and_then(|entry| entry.keys.clone());
        match holder.or_else(|| self.before.take()).or_else(|| self.rest.clone()) {
            Some(keys) => window.focus(&keys, cx),
            None => window.blur(cx),
        }
    }
}

impl Render for Layers {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().cover().children(self.stack.visible().map(|(_, entry)| entry.view.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::{Answer, Ask, Layer, Stack};
    use crate::ui::modal::ModalEvent;
    use cloudroom_logic::{room::SwitchKind, session::ReturnChoice};

    fn stack(layers: &[Layer]) -> Stack<()> {
        let mut stack = Stack::default();
        for layer in layers {
            stack.open(*layer, ());
        }
        stack
    }

    fn visible(stack: &Stack<()>) -> Vec<Layer> {
        stack.visible().map(|(layer, _)| layer).collect()
    }

    fn chosen(id: &str) -> ModalEvent {
        ModalEvent::Chosen(id.to_owned().into())
    }

    #[core::prelude::v1::test]
    fn layers_draw_in_declared_order_whatever_the_opening_order() {
        let s = stack(&[Layer::Toast, Layer::Leave, Layer::Settings, Layer::UpdatePopup, Layer::Profile, Layer::Changelog]);
        assert_eq!(visible(&s), [Layer::Settings, Layer::UpdatePopup, Layer::Changelog, Layer::Leave, Layer::Profile, Layer::Toast]);
    }

    #[core::prelude::v1::test]
    fn offline_is_not_drawn_under_settings_and_its_droplet_follows_it() {
        let mut s = stack(&[Layer::OfflineDroplet]);
        assert_eq!(visible(&s), []);
        s.open(Layer::Offline, ());
        assert_eq!(visible(&s), [Layer::Offline, Layer::OfflineDroplet]);
        s.open(Layer::Settings, ());
        assert_eq!(visible(&s), [Layer::Settings]);
        assert!(s.is_open(Layer::Offline), "가려져도 열려 있다");
        s.close(Layer::Settings);
        assert_eq!(visible(&s), [Layer::Offline, Layer::OfflineDroplet]);
    }

    #[core::prelude::v1::test]
    fn keyboard_belongs_to_the_top_layer_that_takes_it() {
        let mut s = stack(&[Layer::UpdatePopup, Layer::Toast]);
        assert_eq!(s.holder(), None);
        s.open(Layer::Settings, ());
        assert_eq!(s.holder(), Some(Layer::Settings));
        s.open(Layer::Reset, ());
        // 프로필은 키보드를 가져가지 않는다.
        s.open(Layer::Profile, ());
        assert_eq!(s.holder(), Some(Layer::Reset));
        s.close(Layer::Reset);
        assert_eq!(s.holder(), Some(Layer::Settings));
    }

    #[core::prelude::v1::test]
    fn hidden_offline_does_not_hold_the_keyboard() {
        let mut s = stack(&[Layer::Offline]);
        assert_eq!(s.holder(), Some(Layer::Offline));
        s.open(Layer::Settings, ());
        assert_eq!(s.holder(), Some(Layer::Settings));
        s.close(Layer::Settings);
        assert_eq!(s.holder(), Some(Layer::Offline));
    }

    #[core::prelude::v1::test]
    fn closing_a_layer_closes_what_belongs_to_it() {
        let mut s = stack(&[Layer::Profile, Layer::ProfilePicker, Layer::Settings, Layer::Reset, Layer::Changelog]);
        let closed: Vec<Layer> = s.close(Layer::Profile).into_iter().map(|(layer, _)| layer).collect();
        assert_eq!(closed, [Layer::Profile, Layer::ProfilePicker]);
        let closed: Vec<Layer> = s.close(Layer::Settings).into_iter().map(|(layer, _)| layer).collect();
        assert_eq!(closed, [Layer::Settings, Layer::Reset]);
        // 설정에서 연 변경사항 창은 혼자서도 뜨므로 남는다.
        assert_eq!(visible(&s), [Layer::Changelog]);
        assert!(s.close(Layer::Leave).is_empty());
    }

    #[core::prelude::v1::test]
    fn only_session_dialogs_are_listed_for_leaving_the_cloud() {
        let s = stack(&[Layer::Settings, Layer::Leave, Layer::ChatNotice, Layer::PinTip, Layer::Return, Layer::Profile]);
        assert_eq!(s.session_layers(), [Layer::Leave, Layer::ChatNotice, Layer::PinTip]);
    }

    #[core::prelude::v1::test]
    fn escape_closes_only_layers_without_a_keyboard_of_their_own() {
        let mut s = stack(&[Layer::Profile, Layer::Leave]);
        assert_eq!(s.escapable(), None);
        s.open(Layer::ProfilePicker, ());
        assert_eq!(s.escapable(), Some(Layer::ProfilePicker));
    }

    #[core::prelude::v1::test]
    fn every_modal_layer_takes_the_keyboard() {
        for ask in [Ask::Reset, Ask::InputAccess, Ask::Notice(SwitchKind::Chat), Ask::Notice(SwitchKind::Public), Ask::PinTip, Ask::AdminRestart(false), Ask::Return, Ask::Offline] {
            assert!(ask.layer().takes_keys(), "{ask:?}");
        }
        for layer in [Layer::OfflineDroplet, Layer::UpdatePopup, Layer::Profile, Layer::ProfilePicker, Layer::DevBadge, Layer::Toast] {
            assert!(!layer.takes_keys(), "{layer:?}");
        }
    }

    #[core::prelude::v1::test]
    fn only_the_accent_button_means_yes() {
        assert_eq!(Ask::Reset.answer(&chosen("ok")), Some(Answer::Reset(true)));
        assert_eq!(Ask::Reset.answer(&chosen("cancel")), Some(Answer::Reset(false)));
        // Esc로 닫으면 아니라는 답이다.
        assert_eq!(Ask::Reset.answer(&ModalEvent::Dismissed), Some(Answer::Reset(false)));
        assert_eq!(Ask::InputAccess.answer(&chosen("later")), Some(Answer::InputAccess(false)));
        assert_eq!(Ask::Notice(SwitchKind::Chat).answer(&chosen("ok")), Some(Answer::Notice(SwitchKind::Chat, true)));
        assert_eq!(Ask::PinTip.answer(&chosen("ok")), Some(Answer::PinTip));
        // 재시작 창: [재시작]이 그렇다, [나중에]와 Esc는 아니다.
        assert_eq!(Ask::AdminRestart(false).answer(&chosen("ok")), Some(Answer::AdminRestart(true)));
        assert_eq!(Ask::AdminRestart(true).answer(&chosen("later")), Some(Answer::AdminRestart(false)));
        assert_eq!(Ask::Offline.answer(&ModalEvent::Dismissed), None);
    }

    #[core::prelude::v1::test]
    fn the_return_dialog_has_three_answers() {
        assert_eq!(Ask::Return.answer(&chosen("ok")), Some(Answer::Return(ReturnChoice::Confirm)));
        assert_eq!(Ask::Return.answer(&chosen("random")), Some(Answer::Return(ReturnChoice::Random)));
        assert_eq!(Ask::Return.answer(&ModalEvent::Dismissed), Some(Answer::Return(ReturnChoice::Dismiss)));
    }

    #[core::prelude::v1::test]
    fn dialogs_that_follow_a_reducer_stay_open_after_an_answer() {
        assert!(Ask::Reset.closes_on_answer() && Ask::Return.closes_on_answer() && Ask::PinTip.closes_on_answer());
        assert!(!Ask::InputAccess.closes_on_answer());
    }
}
