//! 층들(layers.rs)을 시험용 창 하나에 얹어 돌려 보는 테스트 (PLAN-architecture.md 후보 3).
//! 순서와 닫힘 규칙은 layers.rs 안의 테스트가 보고, 여기서는 창이 있어야 볼 수 있는 것을 본다: 확인 창의 답과 키보드가 돌아가는 곳.
use cloudroom_app::layers::{Answer, Ask, Layer, Layers};
use cloudroom_app::theme::{Theme, ThemeId};
use cloudroom_app::ui::modal::{Modal, ModalEvent};
use cloudroom_logic::{account, room, room::SwitchKind, session::ReturnChoice};
use gpui::{AppContext as _, Context, Entity, FocusHandle, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext, Window, div};

/// 층들을 얹은 화면. 층 아래에 키보드를 받는 곳이 하나 있고, 돌아온 답을 적어 둔다.
struct Bench {
    layers: Entity<Layers>,
    /// 층 아래 화면에서 키보드를 받는 곳 (채팅 입력 상자 같은 것).
    field: FocusHandle,
    answers: Vec<Answer>,
}

impl Render for Bench {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.layers.clone())
    }
}

/// 시험용 창과 그 안의 화면.
struct Stage<'a> {
    bench: Entity<Bench>,
    cx: &'a mut VisualTestContext,
}

fn stage(cx: &mut TestAppContext) -> Stage<'_> {
    let (bench, cx) = cx.add_window_view(|_, cx| {
        let layers = cx.new(|_| Layers::new(Theme::get(ThemeId::Cloudroom)));
        cx.subscribe(&layers, |this: &mut Bench, _, answer: &Answer, _| this.answers.push(*answer)).detach();
        Bench { layers, field: cx.focus_handle(), answers: Vec::new() }
    });
    Stage { bench, cx }
}

impl Stage<'_> {
    fn layers<R>(&mut self, f: impl FnOnce(&mut Layers, &mut Window, &mut Context<Layers>) -> R) -> R {
        let layers = self.bench.read_with(self.cx, |bench, _| bench.layers.clone());
        let result = self.cx.update(|window, cx| layers.update(cx, |layers, cx| f(layers, window, cx)));
        self.cx.run_until_parked();
        result
    }

    fn ask(&mut self, ask: Ask) {
        self.layers(|layers, window, cx| layers.ask(ask, window, cx));
    }

    fn close(&mut self, layer: Layer) {
        self.layers(|layers, window, cx| layers.close(layer, window, cx));
    }

    fn is_open(&mut self, layer: Layer) -> bool {
        self.layers(|layers, _, _| layers.is_open(layer))
    }

    /// 층에 떠 있는 확인 창에서 일이 생긴 것처럼 한다.
    fn happen(&mut self, layer: Layer, event: ModalEvent) {
        let modal: Entity<Modal> = self.layers(|layers, _, _| layers.get(layer)).expect("확인 창이 떠 있어야 한다");
        self.cx.update(|_, cx| modal.update(cx, |_, cx| cx.emit(event)));
        self.cx.run_until_parked();
    }

    fn press(&mut self, layer: Layer, id: &str) {
        self.happen(layer, ModalEvent::Chosen(id.to_owned().into()));
    }

    fn answers(&mut self) -> Vec<Answer> {
        self.bench.update(self.cx, |bench, _| std::mem::take(&mut bench.answers))
    }

    fn field(&mut self) -> FocusHandle {
        self.bench.read_with(self.cx, |bench, _| bench.field.clone())
    }

    /// 층 아래 화면이 키보드를 가져간다.
    fn focus_field(&mut self) {
        let field = self.field();
        self.cx.update(|window, cx| window.focus(&field, cx));
    }

    fn field_has_keys(&mut self) -> bool {
        let field = self.field();
        self.cx.update(|window, _| field.is_focused(window))
    }

    /// 그 층의 확인 창이 키보드를 쥐고 있는지.
    fn dialog_has_keys(&mut self, layer: Layer) -> bool {
        let modal: Entity<Modal> = self.layers(|layers, _, _| layers.get(layer)).expect("확인 창이 떠 있어야 한다");
        self.cx.update(|window, cx| modal.read(cx).focus_handle().is_focused(window))
    }
}

fn leave() -> Ask {
    Ask::Leave(room::LeaveDialog { message: "이 구름에서 떠날까요?", wide: false })
}

fn guest() -> Ask {
    Ask::Guest(account::ModalView { text: "게스트로 쓸까요?", confirm: "확인", cancel: "취소" })
}

// ----- 답 -----

#[test]
fn an_answer_closes_the_dialog_and_reaches_the_owner() {
    let mut cx = TestAppContext::single();
    let mut stage = stage(&mut cx);
    stage.ask(leave());
    assert!(stage.is_open(Layer::Leave));
    stage.press(Layer::Leave, "ok");
    assert_eq!(stage.answers(), [Answer::Leave(true)]);
    assert!(!stage.is_open(Layer::Leave));

    stage.ask(Ask::Notice(SwitchKind::Chat));
    assert!(stage.is_open(Layer::ChatNotice) && !stage.is_open(Layer::PublicNotice));
    stage.press(Layer::ChatNotice, "cancel");
    assert_eq!(stage.answers(), [Answer::Notice(SwitchKind::Chat, false)]);
    assert!(!stage.is_open(Layer::ChatNotice));
}

#[test]
fn dismissing_the_return_dialog_is_its_own_answer() {
    let mut cx = TestAppContext::single();
    let mut stage = stage(&mut cx);
    stage.ask(Ask::Return);
    stage.happen(Layer::Return, ModalEvent::Dismissed);
    assert_eq!(stage.answers(), [Answer::Return(ReturnChoice::Dismiss)]);
    assert!(!stage.is_open(Layer::Return));
}

#[test]
fn a_dialog_that_follows_a_reducer_stays_until_it_is_withdrawn() {
    let mut cx = TestAppContext::single();
    let mut stage = stage(&mut cx);
    stage.layers(|layers, window, cx| layers.ask_while(Layer::Guest, Some(guest()), window, cx));
    stage.press(Layer::Guest, "cancel");
    assert_eq!(stage.answers(), [Answer::Guest(false)]);
    assert!(stage.is_open(Layer::Guest), "계정 흐름이 거둘 때까지 떠 있다");
    // 같은 물음이 다시 와도 창을 새로 만들지 않는다.
    let before: Option<Entity<Modal>> = stage.layers(|layers, _, _| layers.get(Layer::Guest));
    stage.layers(|layers, window, cx| layers.ask_while(Layer::Guest, Some(guest()), window, cx));
    let after: Option<Entity<Modal>> = stage.layers(|layers, _, _| layers.get(Layer::Guest));
    assert_eq!(before, after);
    stage.layers(|layers, window, cx| layers.ask_while(Layer::Guest, None, window, cx));
    assert!(!stage.is_open(Layer::Guest));
}

#[test]
fn an_answer_after_closing_is_not_heard() {
    let mut cx = TestAppContext::single();
    let mut stage = stage(&mut cx);
    stage.ask(leave());
    let modal: Entity<Modal> = stage.layers(|layers, _, _| layers.get(Layer::Leave)).unwrap();
    stage.close(Layer::Leave);
    stage.cx.update(|_, cx| modal.update(cx, |_, cx| cx.emit(ModalEvent::Chosen("ok".into()))));
    stage.cx.run_until_parked();
    assert_eq!(stage.answers(), []);
}

#[test]
fn leaving_the_cloud_closes_only_the_cloud_dialogs() {
    let mut cx = TestAppContext::single();
    let mut stage = stage(&mut cx);
    stage.ask(leave());
    stage.ask(Ask::PinTip);
    stage.ask(Ask::Return);
    stage.layers(|layers, window, cx| layers.close_session_layers(window, cx));
    assert!(!stage.is_open(Layer::Leave) && !stage.is_open(Layer::PinTip));
    assert!(stage.is_open(Layer::Return));
    assert_eq!(stage.answers(), [], "닫히는 것은 답이 아니다");
}

// ----- 키보드 -----

#[test]
fn the_keyboard_returns_to_where_it_was() {
    let mut cx = TestAppContext::single();
    let mut stage = stage(&mut cx);
    stage.focus_field();
    stage.ask(Ask::Reset);
    assert!(stage.dialog_has_keys(Layer::Reset) && !stage.field_has_keys());
    stage.happen(Layer::Reset, ModalEvent::Dismissed);
    assert!(stage.field_has_keys());
}

#[test]
fn the_keyboard_steps_down_one_layer_at_a_time() {
    let mut cx = TestAppContext::single();
    let mut stage = stage(&mut cx);
    stage.focus_field();
    stage.ask(guest());
    stage.ask(leave());
    assert!(stage.dialog_has_keys(Layer::Leave));
    stage.press(Layer::Leave, "cancel");
    assert!(stage.dialog_has_keys(Layer::Guest), "아래에 남은 창이 받는다");
    stage.close(Layer::Guest);
    assert!(stage.field_has_keys(), "창이 다 닫히면 처음 있던 곳으로 간다");
}

#[test]
fn a_dialog_opened_under_another_does_not_take_the_keyboard() {
    let mut cx = TestAppContext::single();
    let mut stage = stage(&mut cx);
    stage.focus_field();
    stage.ask(leave());
    // 게스트 확인은 떠나기 창보다 아래 층이다.
    stage.ask(guest());
    assert!(stage.dialog_has_keys(Layer::Leave));
    stage.close(Layer::Guest);
    assert!(stage.dialog_has_keys(Layer::Leave), "아래 층이 닫혀도 키보드는 그대로다");
    stage.press(Layer::Leave, "ok");
    assert!(stage.field_has_keys());
}

#[test]
fn the_screen_gets_the_keyboard_when_nothing_had_it() {
    let mut cx = TestAppContext::single();
    let mut stage = stage(&mut cx);
    let field = stage.field();
    stage.layers(|layers, _, _| layers.set_rest(Some(field)));
    stage.ask(Ask::PinTip);
    assert!(!stage.field_has_keys());
    stage.press(Layer::PinTip, "ok");
    assert!(stage.field_has_keys());
}

#[test]
fn a_new_screen_forgets_the_place_remembered_on_the_old_one() {
    let mut cx = TestAppContext::single();
    let mut stage = stage(&mut cx);
    stage.focus_field();
    stage.ask(Ask::Return);
    // 창이 떠 있는 동안 큰 화면이 바뀌었다. 전에 키보드가 있던 곳은 이제 없는 화면이다.
    stage.layers(|layers, _, _| layers.set_rest(None));
    stage.press(Layer::Return, "ok");
    assert!(!stage.field_has_keys());
}

#[test]
fn a_closing_dialog_leaves_the_keyboard_alone_if_something_else_took_it() {
    let mut cx = TestAppContext::single();
    let mut stage = stage(&mut cx);
    let other = stage.cx.update(|_, cx| cx.focus_handle());
    stage.cx.update(|window, cx| window.focus(&other, cx));
    stage.ask(guest());
    // 입력 단계로 넘어가며 입력 상자가 키보드를 가져간 뒤에 창이 닫힌다.
    stage.focus_field();
    stage.close(Layer::Guest);
    assert!(stage.field_has_keys());
}
