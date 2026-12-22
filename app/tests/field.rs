//! 글자 입력 칸: 단축키, 클립보드, 되돌리기, 한글 조합을 실제 키 입력 경로로 확인한다. 클립보드는 시험용이라 진짜 것을 건드리지 않는다.
use cloudroom_app::ui::field::{ChatField, FieldEvent, FieldSpec, TextField};
use gpui::{App, AppContext as _, Context, Entity, IntoElement, ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext, Window, div};
use std::{cell::RefCell, rc::Rc};

struct Form {
    text: Entity<TextField>,
    chat: Entity<ChatField>,
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.text.clone()).child(self.chat.clone())
    }
}

/// `ctrl`을 그 운영체제의 단축키로 바꿔 누른다.
fn press(cx: &mut VisualTestContext, keys: &str) {
    let keys = if cfg!(target_os = "macos") { keys.replace("ctrl-", "cmd-") } else { keys.to_owned() };
    cx.simulate_keystrokes(&keys);
}

type Events = Rc<RefCell<Vec<FieldEvent>>>;

fn form(cx: &mut TestAppContext) -> (Form, Events, &mut VisualTestContext) {
    cx.update(gpui_base::init);
    let events: Events = Rc::default();
    let seen = events.clone();
    let mut fields = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let text = cx.new(|cx| TextField::new(FieldSpec::new("안내").normalize(|s| s.replace('!', "")), window, cx));
        let chat = cx.new(|cx| ChatField::new("메시지", 10, window, cx));
        for_each(&chat, seen, cx);
        fields = Some((text.clone(), chat.clone()));
        let form = cx.new(|_| Form { text, chat });
        gpui_base::Root::new(form, window, cx)
    });
    let (text, chat) = fields.unwrap();
    (Form { text, chat }, events, cx)
}

fn for_each(chat: &Entity<ChatField>, seen: Events, cx: &mut App) {
    cx.subscribe(chat, move |_, ev: &FieldEvent, _| seen.borrow_mut().push(ev.clone())).detach();
}

#[test]
fn a_line_edits_with_the_usual_shortcuts() {
    let mut cx = TestAppContext::single();
    let (form, _, cx) = form(&mut cx);
    let field = form.text;
    field.update_in(cx, |f, window, cx| f.focus(window, cx));
    let value = |cx: &mut VisualTestContext| field.read_with(cx, |f, cx| f.value(cx));

    cx.simulate_input("hello big world");
    press(cx, "backspace left left delete");
    assert_eq!(value(cx), "hello big wol", "지우기와 화살표");
    press(cx, "home delete end backspace");
    assert_eq!(value(cx), "ello big wo", "Home과 End");
    press(cx, "shift-left shift-left");
    cx.simulate_input("X");
    assert_eq!(value(cx), "ello big X", "선택한 글자를 바꾼다");

    press(cx, "ctrl-a ctrl-c end ctrl-v");
    assert_eq!(value(cx), "ello big Xello big X", "모두 선택, 복사, 붙여넣기");
    press(cx, "ctrl-a ctrl-x");
    assert_eq!(value(cx), "", "잘라내기");
    press(cx, "ctrl-v");
    assert_eq!(value(cx), "ello big Xello big X");
    press(cx, "ctrl-z");
    assert_eq!(value(cx), "", "되돌리기");
    press(cx, if cfg!(target_os = "macos") { "cmd-shift-z" } else { "ctrl-y" });
    assert_eq!(value(cx), "ello big Xello big X", "다시 하기");

    if !cfg!(target_os = "macos") {
        press(cx, "ctrl-backspace");
        assert_eq!(value(cx), "ello big Xello big ", "낱말 지우기");
        press(cx, "ctrl-left ctrl-shift-left backspace");
        assert_eq!(value(cx), "ello big big ", "낱말 단위 이동과 선택");
    }

    // 괄호와 따옴표를 멋대로 닫지 않고, 정규화가 붙여넣기에도 걸린다.
    press(cx, "ctrl-a backspace");
    cx.simulate_input("([{\"'");
    assert_eq!(value(cx), "([{\"'");
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("a!b\nc!".into()));
    press(cx, "ctrl-a ctrl-v");
    assert_eq!(value(cx).replace(['\n', ' '], ""), "abc");
    assert!(!value(cx).contains('\n'), "한 줄 칸에는 줄바꿈이 들어가지 않는다");
}

#[test]
fn chat_submits_with_enter_and_breaks_with_shift_enter() {
    let mut cx = TestAppContext::single();
    let (form, events, cx) = form(&mut cx);
    let field = form.chat;
    field.update_in(cx, |f, window, cx| f.focus(window, cx));
    let value = |cx: &mut VisualTestContext| field.read_with(cx, |f, cx| f.value(cx));

    cx.simulate_input("가나");
    press(cx, "shift-enter");
    cx.simulate_input("다");
    assert_eq!(value(cx), "가나\n다");
    press(cx, "up home");
    cx.simulate_input("첫");
    assert_eq!(value(cx), "첫가나\n다", "윗줄 맨 앞으로 간다");
    assert!(!events.borrow().contains(&FieldEvent::Submit));
    press(cx, "enter");
    assert_eq!(events.borrow().iter().filter(|e| **e == FieldEvent::Submit).count(), 1);
    // 시험 도구는 보내기로 쓰인 Enter를 글자로도 넣으므로 비우고 이어 간다.
    field.update_in(cx, |f, window, cx| f.set_value("", window, cx));
    cx.simulate_input("가나다1234567890");
    assert_eq!(value(cx).chars().count(), 10, "길이 제한");
}
