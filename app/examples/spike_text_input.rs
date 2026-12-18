//! 스파이크: gpui-component 입력 상태 + 맨 텍스트 엘리먼트를 직접 꾸며 쓰는 한글 IME 입력창 세 종.
use gpui_base::input::InputEditorStyle;
use gpui_component::input::{InputEvent, InputState, TextareaState};
use gpui::*;
use std::time::Duration;

const FONT: &str = "Apple SD Gothic Neo";

fn rgb_a(hex: u32, a: f32) -> Hsla {
    let mut c: Hsla = rgb(hex).into();
    c.a = a;
    c
}

/// 입력창마다 글자·플레이스홀더·캐럿 색을 따로 준다.
fn style(text: Hsla, soft: Hsla) -> InputEditorStyle {
    InputEditorStyle { foreground: text, muted_foreground: soft, caret: text, selection: rgb_a(0xffffff, 0.45), ..Default::default() }
}

struct Spike {
    setup: Entity<InputState>,
    code: Entity<InputState>,
    chat: Entity<TextareaState>,
}

impl Spike {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // 설정 입력: 비밀번호 마스킹, 최대 16자.
        let setup = cx.new(|cx| InputState::new(window, cx).masked(true).placeholder("비밀번호").validate(|t, _| t.chars().count() <= 16));
        // 방 코드: 6자, 입력하는 대로 대문자로 바꾼다.
        let code = cx.new(|cx| InputState::new(window, cx).placeholder("코드 입력").validate(|t, _| t.chars().count() <= 6));
        // 채팅: 1~5줄 자동 확장, Enter는 전송 이벤트, Shift+Enter는 줄바꿈.
        let chat = cx.new(|cx| TextareaState::new(window, cx).auto_grow(1, 5).submit_on_enter(true).placeholder("메시지 입력..."));
        setup.update(cx, |s, _| s.set_editor_style(style(rgb(0x2f79a6).into(), rgb(0x7fb0cf).into())));
        code.update(cx, |s, _| s.set_editor_style(style(rgb(0xffffff).into(), rgb_a(0xffffff, 0.85))));
        chat.update(cx, |s, _| s.set_editor_style(style(rgb(0xffffff).into(), rgb_a(0xffffff, 0.85))));

        cx.subscribe_in(&code, window, |_, state, ev: &InputEvent, window, cx| {
            if matches!(ev, InputEvent::Change) {
                let value = state.read(cx).value();
                let upper = value.to_uppercase();
                // 조합 중에는 Change가 오지 않으므로 확정된 글자만 바꾼다.
                if upper != value.as_ref() {
                    state.update(cx, |s, cx| s.set_value(upper, window, cx));
                }
            }
        })
        .detach();
        cx.subscribe_in(&chat, window, |_, state, ev: &InputEvent, window, cx| match ev {
            InputEvent::PressEnter { shift: false, .. } => {
                // 조합 중이면 전송하지 않는다.
                let composing = state.update(cx, |s, cx| EntityInputHandler::marked_text_range(s, window, cx).is_some());
                if composing {
                    return;
                }
                let text = state.read(cx).value().trim().to_string();
                if !text.is_empty() {
                    println!("SEND: {text:?}");
                    state.update(cx, |s, cx| s.clean(window, cx));
                }
            }
            InputEvent::Change => {
                // 글자 수 제한은 여러 줄 입력에 없어서 변경 후에 자른다.
                let value = state.read(cx).value();
                if value.chars().count() > 200 {
                    let cut: String = value.chars().take(200).collect();
                    state.update(cx, |s, cx| s.set_value(cut, window, cx));
                }
            }
            _ => {}
        })
        .detach();
        // 시작할 때 첫 필드에 포커스를 둔다.
        setup.update(cx, |s, cx| s.focus(window, cx));
        Self { setup, code, chat }
    }
}

impl Render for Spike {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0x8fd3f4))
            .font_family(FONT)
            .p(px(24.0))
            .flex()
            .flex_col()
            .gap(px(18.0))
            // 설정 필드: 연한 배경, 23px.
            .child(
                div().w_full().h(px(68.0)).px(px(20.0)).rounded(px(16.0)).bg(rgb(0xe6f4fc)).flex().items_center().text_size(px(23.0)).child(div().flex_1().child(self.setup.clone())),
            )
            // 방 코드 필드: 진한 배경, 34px, 자간.
            .child(div().w(px(260.0)).h(px(70.0)).px(px(18.0)).rounded(px(35.0)).bg(rgb(0x3f9bd4)).flex().items_center().text_size(px(34.0)).child(div().flex_1().child(self.code.clone())))
            // 채팅창: 17px, 최소 42px에서 늘어난다.
            .child(
                div()
                    .w_full()
                    .min_h(px(42.0))
                    .px(px(17.0))
                    .py(px(10.0))
                    .rounded(px(8.0))
                    .bg(rgb(0x5aaee0))
                    .text_size(px(17.0))
                    .line_height(px(22.0))
                    .child(self.chat.clone()),
            )
    }
}

fn main() {
    gpui_platform::application().run(|cx| {
        gpui_component::init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(420.0), px(360.0)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("spike_text_input".into()), ..Default::default() }),
            ..Default::default()
        };
        let (_, spike) = cloudroom_app::open_window(options, cx, |window, cx| cx.new(|cx| Spike::new(window, cx))).expect("window");
        let _ = spike;
        // 창이 닫히거나 60초가 지나면 끝낸다.
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(60)).await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
