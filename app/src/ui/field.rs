//! 글자 입력 칸. gpui-base의 입력 상태를 편집 엔진으로만 쓰고, 모양은 호출한 쪽이 감싸서 그린다.
//!
//! 엔진 엔티티를 꾸밈 없이 그대로 그린다(`Input` 위젯은 쓰지 않는다: 매 프레임 전역 테마로 색을 덮어쓴다).
//! 글자 크기·줄 높이·글꼴은 감싸는 쪽 div에 주면 상속된다.
use cloudroom_logic::fields::clamp_utf16;
use gpui_base::input::{InputBaseState, InputEditorStyle, InputEvent, InputMode, InputModeKind, InputState, TextareaMode, TextareaState};
use gpui::*;
use std::rc::Rc;

/// 칸이 밖으로 알리는 사건.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldEvent {
    /// 사용자가 값을 바꿨다(정규화가 끝난 최종 값). `set_value`로는 발생하지 않는다.
    Changed(String),
    /// 조합 중이 아닐 때 Enter를 눌렀다. 보낼지 말지는 호출한 쪽이 정한다.
    Submit,
    /// 포커스를 얻었다.
    Focused,
    /// 포커스를 잃었다.
    Blurred,
}

/// 칸에 쓰는 색 네 가지. 테마가 바뀌면 `set_colors`로 다시 준다.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FieldColors {
    /// 글자 색.
    pub text: Hsla,
    /// 안내 문구 색.
    pub placeholder: Hsla,
    /// 캐럿 색.
    pub caret: Hsla,
    /// 선택 영역 색.
    pub selection: Hsla,
}

impl Default for FieldColors {
    fn default() -> Self {
        let text: Hsla = rgb(0x000000).into();
        Self { text, placeholder: hsla(0.0, 0.0, 0.5, 1.0), caret: text, selection: hsla(0.6, 0.8, 0.6, 0.4) }
    }
}

impl FieldColors {
    fn style(self) -> InputEditorStyle {
        InputEditorStyle { foreground: self.text, muted_foreground: self.placeholder, caret: self.caret, selection: self.selection, ..Default::default() }
    }
}

/// 확정된 값에 적용하는 정규화 함수.
type Normalize = Rc<dyn Fn(&str) -> String>;

/// 한 줄 칸의 설정.
#[derive(Clone, Default)]
pub struct FieldSpec {
    /// 비었을 때 보이는 안내 문구.
    pub placeholder: SharedString,
    /// 처음부터 가릴지(비밀번호).
    pub masked: bool,
    /// 확정된 값 전체에 적용하는 정규화. 결과가 다르면 값을 바꿔 넣는다(길이 제한·대문자화·문자 거르기).
    pub normalize: Option<Normalize>,
}

impl FieldSpec {
    /// 안내 문구만 있는 기본 설정.
    pub fn new(placeholder: impl Into<SharedString>) -> Self {
        Self { placeholder: placeholder.into(), ..Default::default() }
    }

    /// 가림 여부를 정한다.
    pub fn masked(mut self, masked: bool) -> Self {
        self.masked = masked;
        self
    }

    /// 정규화 함수를 정한다.
    pub fn normalize(mut self, f: impl Fn(&str) -> String + 'static) -> Self {
        self.normalize = Some(Rc::new(f));
        self
    }
}

/// 정규화 결과가 값과 다르면 새 값을 돌려준다.
fn changed_by(f: &dyn Fn(&str) -> String, value: &str) -> Option<String> {
    let out = f(value);
    (out != value).then_some(out)
}

/// UTF-16 유닛 수 상한을 넘으면 잘라낸 값을 돌려준다. (JS maxlength와 같은 단위)
fn capped(value: &str, max_units: usize) -> Option<String> {
    let cut = clamp_utf16(value, max_units);
    (cut.len() != value.len()).then(|| cut.to_string())
}

/// IME 조합 중인지.
fn composing<M: InputModeKind>(state: &Entity<InputBaseState<M>>, window: &mut Window, cx: &mut App) -> bool {
    state.update(cx, |s, cx| EntityInputHandler::marked_text_range(s, window, cx).is_some())
}

/// 엔진 사건을 처리하고 밖으로 내보낼 사건을 돌려준다. 한 줄·여러 줄이 함께 쓴다.
fn process<M: InputModeKind>(
    state: &Entity<InputBaseState<M>>,
    ev: &InputEvent,
    fix: &dyn Fn(&str) -> Option<String>,
    window: &mut Window,
    cx: &mut App,
) -> Option<FieldEvent> {
    let composing = composing(state, window, cx);
    match ev {
        InputEvent::Change => {
            // 조합 중에 값을 바꿔 넣으면 IME가 깨지므로 확정된 뒤의 Change에서만 고친다.
            if !composing {
                let value = state.read(cx).value();
                if let Some(fixed) = fix(&value) {
                    state.update(cx, |s, cx| {
                        let end = fixed.len();
                        s.set_value(fixed, window, cx);
                        // 여러 줄 입력은 set_value가 캐럿을 맨 앞으로 보내므로 끝으로 되돌린다.
                        s.set_selected_range(end..end, cx);
                    });
                }
            }
            Some(FieldEvent::Changed(state.read(cx).value().to_string()))
        }
        InputEvent::PressEnter { shift, .. } => {
            // 여러 줄 칸의 Shift+Enter는 엔진이 줄바꿈으로 처리한다.
            let newline = *shift && state.read(cx).is_multi_line();
            (!composing && !newline).then_some(FieldEvent::Submit)
        }
        InputEvent::Focus => Some(FieldEvent::Focused),
        InputEvent::Blur => Some(FieldEvent::Blurred),
    }
}

/// 글자 입력 칸. 한 줄은 `TextField`, 여러 줄은 `ChatField`다.
pub struct Field<M: InputModeKind> {
    engine: Entity<InputBaseState<M>>,
    /// 입력한 글자의 색은 엔진이 상속받은 글자색을 쓰므로 그릴 때 직접 준다.
    colors: FieldColors,
}

/// 한 줄 글자 입력 칸.
pub type TextField = Field<InputMode>;

/// 여러 줄 채팅 입력 칸. 1~5줄로 늘어나고 Enter는 `Submit`, Shift+Enter는 줄바꿈이다.
///
/// Enter는 조합 중이 아니면 내용과 상관없이 `Submit`을 내보낸다. 빈 글 거르기는 호출한 쪽이 한다.
pub type ChatField = Field<TextareaMode>;

impl<M: InputModeKind> EventEmitter<FieldEvent> for Field<M> {}

impl TextField {
    /// 칸을 만든다. `cx.new(|cx| TextField::new(spec, window, cx))`로 부른다.
    pub fn new(spec: FieldSpec, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let FieldSpec { placeholder, masked, normalize } = spec;
        let engine = cx.new(|cx| InputState::new(window, cx).masked(masked).placeholder(placeholder));
        Self::with_engine(engine, move |v| normalize.as_deref().and_then(|f| changed_by(f, v)), window, cx)
    }

    /// 글자를 가릴지 바꾼다(보기/숨기기 토글).
    pub fn set_masked(&mut self, masked: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.engine.update(cx, |s, cx| s.set_masked(masked, window, cx));
    }
}

impl ChatField {
    /// 칸을 만든다. `max_units`는 UTF-16 유닛 상한(옛 클라이언트 maxlength 200).
    pub fn new(placeholder: impl Into<SharedString>, max_units: usize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let engine = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 5).submit_on_enter(true).placeholder(placeholder));
        Self::with_engine(engine, move |v| capped(v, max_units), window, cx)
    }
}

impl<M: InputModeKind> Field<M> {
    fn with_engine(engine: Entity<InputBaseState<M>>, fix: impl Fn(&str) -> Option<String> + 'static, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let colors = FieldColors::default();
        engine.update(cx, |s, _| s.set_editor_style(colors.style()));
        cx.subscribe_in(&engine, window, move |_, state, ev: &InputEvent, window, cx| {
            if let Some(out) = process(state, ev, &fix, window, cx) {
                cx.emit(out);
            }
        })
        .detach();
        Self { engine, colors }
    }

    /// 지금 값.
    pub fn value(&self, cx: &App) -> String {
        self.engine.read(cx).value().to_string()
    }

    /// 값을 바꿔 넣는다. `Changed`는 발생하지 않고 캐럿은 끝으로 간다.
    pub fn set_value(&mut self, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.engine.update(cx, |s, cx| {
            s.set_value(value.to_string(), window, cx);
            // 한 줄 칸은 엔진이 캐럿을 끝에 두고, 여러 줄 칸은 맨 앞으로 보낸다.
            if s.is_multi_line() {
                s.set_selected_range(value.len()..value.len(), cx);
            }
        });
    }

    /// 이 칸에 포커스를 둔다.
    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.engine.update(cx, |s, cx| s.focus(window, cx));
    }

    /// IME 조합 중인지.
    pub fn is_composing(&self, window: &mut Window, cx: &mut App) -> bool {
        composing(&self.engine, window, cx)
    }

    /// 색을 바꾼다. 테마가 바뀔 때 다시 부른다.
    pub fn set_colors(&mut self, colors: FieldColors, cx: &mut Context<Self>) {
        self.colors = colors;
        self.engine.update(cx, |s, cx| {
            s.set_editor_style(colors.style());
            cx.notify();
        });
    }

    /// 안내 문구를 바꾼다.
    pub fn set_placeholder(&mut self, text: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        self.engine.update(cx, |s, cx| s.set_placeholder(text, window, cx));
    }

    /// 입력을 막거나 푼다(잠금 상태).
    pub fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.engine.update(cx, |s, cx| s.set_disabled(!enabled, cx));
    }

    /// 글자를 직접 넣는 입력 흉내. 시험과 데모용이며 엔진의 일반 입력 경로를 탄다.
    pub fn type_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.engine.update(cx, |s, cx| EntityInputHandler::replace_text_in_range(s, None, text, window, cx));
    }
}

impl<M: InputModeKind> Render for Field<M> {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w_full().min_w_0().text_color(self.colors.text).child(self.engine.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // gpui::*의 test 매크로와 이름이 겹쳐 표준 test를 직접 지정한다.
    #[core::prelude::v1::test]
    fn changed_by_reports_only_differences() {
        let up = |s: &str| s.to_uppercase();
        assert_eq!(changed_by(&up, "abc"), Some("ABC".to_string()));
        assert_eq!(changed_by(&up, "ABC"), None);
        assert_eq!(changed_by(&up, ""), None);
    }

    // gpui::*의 test 매크로와 이름이 겹쳐 표준 test를 직접 지정한다.
    #[core::prelude::v1::test]
    fn capped_counts_utf16_units() {
        assert_eq!(capped("abcdef", 3), Some("abc".to_string()));
        assert_eq!(capped("abc", 3), None);
        assert_eq!(capped("가나다", 2), Some("가나".to_string()));
        // 이모지는 2유닛이라 쪼개지 않고 버린다.
        assert_eq!(capped("a😀b", 2), Some("a".to_string()));
        assert_eq!(capped("", 200), None);
    }

    /// 창에 올린 채팅 칸(최대 3자)에서 IME가 하는 대로 글을 조합하고 확정한다.
    #[core::prelude::v1::test]
    fn composing_hangul_is_not_cut_until_it_is_committed() {
        let mut cx = TestAppContext::single();
        cx.update(gpui_base::init);
        let (field, cx) = cx.add_window_view(|window, cx| ChatField::new("", 3, window, cx));
        let events = Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen = events.clone();
        cx.update(|_, cx| cx.subscribe(&field, move |_, ev: &FieldEvent, _| seen.borrow_mut().push(ev.clone())).detach());
        field.update_in(cx, |f, window, cx| f.focus(window, cx));
        let engine = field.read_with(cx, |f, _| f.engine.clone());
        let mark = |text: &str, cx: &mut VisualTestContext| {
            engine.update_in(cx, |s, window, cx| EntityInputHandler::replace_and_mark_text_in_range(s, None, text, None, window, cx));
            field.update_in(cx, |f, window, cx| (f.value(cx), f.is_composing(window, cx)))
        };
        for text in ["ㅎ", "하", "한"] {
            assert_eq!(mark(text, cx), (text.to_owned(), true));
        }
        assert!(events.borrow().is_empty(), "조합하는 동안에는 알리지 않는다: {:?}", events.borrow());
        let commit = |text: &str, cx: &mut VisualTestContext| {
            field.update_in(cx, |f, window, cx| f.type_text(text, window, cx));
            field.update_in(cx, |f, window, cx| (f.value(cx), f.is_composing(window, cx)))
        };
        assert_eq!(commit("한", cx), ("한".to_owned(), false));
        assert_eq!(*events.borrow(), [FieldEvent::Changed("한".to_owned())]);
        assert_eq!(commit("글자", cx).0, "한글자");
        assert_eq!(mark("넘", cx), ("한글자넘".to_owned(), true), "조합 중에는 상한을 넘어도 자르지 않는다");
        assert_eq!(commit("넘", cx), ("한글자".to_owned(), false), "확정되면 자른다");
    }
}
