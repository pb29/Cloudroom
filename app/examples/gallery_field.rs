//! 갤러리: 글자 입력 칸 세 종(비밀번호·방 코드·채팅). `GALLERY_AUTO=1`이면 자동 점검 후 스스로 끝낸다.
use cloudroom_app::font::AppFont;
use cloudroom_app::ui::field::{ChatField, FieldColors, FieldEvent, FieldSpec, TextField};
use cloudroom_logic::chat_rules::CHAT_MAX_LEN;
use cloudroom_logic::fields::{clamp_utf16, normalize_room_code, ROOM_CODE_LEN};
use gpui::*;
use std::time::Duration;

fn rgb_a(hex: u32, a: f32) -> Hsla {
    let mut c: Hsla = rgb(hex).into();
    c.a = a;
    c
}

struct Gallery {
    password: Entity<TextField>,
    code: Entity<TextField>,
    chat: Entity<ChatField>,
    shown: bool,
}

impl Gallery {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        // 비밀번호: 가림, 최대 16자.
        let spec = FieldSpec::new("비밀번호").masked(true).normalize(|s| clamp_utf16(s, 16).to_string());
        let password = cx.new(|cx| TextField::new(spec, window, cx));
        password.update(cx, |f, cx| f.set_colors(FieldColors { text: rgb(0x2f79a6).into(), placeholder: rgb(0x7fb0cf).into(), caret: rgb(0x2f79a6).into(), selection: rgb_a(0x2f79a6, 0.3) }, cx));
        // 방 코드: 대문자화 후 6자까지.
        let spec = FieldSpec::new("코드 입력").normalize(|s| clamp_utf16(&normalize_room_code(s), ROOM_CODE_LEN).to_string());
        let code = cx.new(|cx| TextField::new(spec, window, cx));
        let light = FieldColors { text: rgb(0xffffff).into(), placeholder: rgb_a(0xffffff, 0.85), caret: rgb(0xffffff).into(), selection: rgb_a(0xffffff, 0.45) };
        code.update(cx, |f, cx| f.set_colors(light, cx));
        let chat = cx.new(|cx| ChatField::new("메시지 입력...", CHAT_MAX_LEN, window, cx));
        chat.update(cx, |f, cx| f.set_colors(light, cx));

        for (name, field) in [("password", &password), ("code", &code)] {
            cx.subscribe(field, move |_, _, ev: &FieldEvent, _| println!("EVENT {name}: {ev:?}")).detach();
        }
        cx.subscribe_in(&chat, window, |_, chat, ev: &FieldEvent, window, cx| {
            println!("EVENT chat: {ev:?}");
            if matches!(ev, FieldEvent::Submit) {
                let text = chat.read(cx).value(cx);
                if !text.trim().is_empty() {
                    println!("SEND: {:?}", text.trim());
                    chat.update(cx, |f, cx| f.clear(window, cx));
                }
            }
        })
        .detach();
        password.update(cx, |f, cx| f.focus(window, cx));
        Self { password, code, chat, shown: false }
    }

    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = !self.shown;
        let masked = !self.shown;
        self.password.update(cx, |f, cx| f.set_masked(masked, window, cx));
        cx.notify();
    }
}

impl Render for Gallery {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0x8fd3f4))
            .app_font()
            .p(px(24.0))
            .flex()
            .flex_col()
            .gap(px(18.0))
            // 비밀번호 칸과 보기/숨기기 글자 버튼.
            .child(
                div()
                    .w_full()
                    .h(px(68.0))
                    .pl(px(20.0))
                    .pr(px(12.0))
                    .rounded(px(16.0))
                    .bg(rgb(0xe6f4fc))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .text_size(px(23.0))
                    .child(div().flex_1().min_w_0().child(self.password.clone()))
                    .child(
                        div()
                            .id("eye")
                            .text_size(px(14.0))
                            .text_color(rgb(0x2f79a6))
                            .cursor_pointer()
                            .child(if self.shown { "숨기기" } else { "보기" })
                            .on_click(cx.listener(|this, _, window, cx| this.toggle(window, cx))),
                    ),
            )
            // 방 코드 칸.
            .child(div().w(px(260.0)).h(px(70.0)).px(px(18.0)).rounded(px(35.0)).bg(rgb(0x3f9bd4)).flex().items_center().text_size(px(34.0)).child(self.code.clone()))
            // 채팅 칸.
            .child(
                div().w_full().min_h(px(42.0)).px(px(17.0)).py(px(10.0)).rounded(px(8.0)).bg(rgb(0x5aaee0)).text_size(px(17.0)).line_height(px(22.0)).child(self.chat.clone()),
            )
    }
}

fn check(name: &str, ok: bool, detail: String) -> bool {
    println!("{} {name}: {detail}", if ok { "PASS" } else { "FAIL" });
    ok
}

fn main() {
    let auto = std::env::var("GALLERY_AUTO").is_ok_and(|v| v == "1");
    gpui_platform::application().run(move |cx| {
        gpui_component::init(cx);
        cloudroom_app::font::init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(420.0), px(360.0)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("gallery_field".into()), ..Default::default() }),
            ..Default::default()
        };
        let (window, gallery) = cloudroom_app::open_window(options, cx, |window, cx| cx.new(|cx| Gallery::new(window, cx))).expect("window");
        // 창을 닫으면 프로세스를 끝낸다.
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        if !auto {
            return;
        }
        cx.spawn(async move |cx| {
            let executor = cx.background_executor().clone();
            let step = move || executor.timer(Duration::from_millis(300));
            step().await;
            let mut all_ok = true;
            // 입력을 흉내 내고 값을 읽는다.
            let type_into = |which: u8, text: &'static str, cx: &mut AsyncApp| {
                let gallery = gallery.clone();
                let _ = window.update(cx, move |_, window, cx| {
                    gallery.update(cx, |g, cx| match which {
                        0 => g.password.update(cx, |f, cx| f.type_text(text, window, cx)),
                        1 => g.code.update(cx, |f, cx| f.type_text(text, window, cx)),
                        _ => g.chat.update(cx, |f, cx| f.type_text(text, window, cx)),
                    })
                });
            };
            let read = |cx: &mut AsyncApp| {
                let gallery = gallery.clone();
                cx.update(|cx| {
                    let g = gallery.read(cx);
                    (g.password.read(cx).value(cx), g.code.read(cx).value(cx), g.chat.read(cx).value(cx))
                })
            };
            type_into(0, "abcdefghijklmnopqrstuvwxyz", cx);
            type_into(1, "ab1cd2ef", cx);
            type_into(2, &*Box::leak("x".repeat(250).into_boxed_str()), cx);
            step().await;
            let (pw, code, chat) = read(cx);
            all_ok &= check("password max 16", pw == "abcdefghijklmnop", format!("{pw:?}"));
            all_ok &= check("room code upper + 6", code == "AB1CD2", format!("{code:?}"));
            all_ok &= check("chat cap 200", chat.len() == 200, format!("len {}", chat.len()));
            // 한글 두 번째 입력: 대문자화가 한글에 영향 없는지, 상한에서 막히는지.
            type_into(1, "가", cx);
            step().await;
            let (_, code, _) = read(cx);
            all_ok &= check("room code stays at cap", code == "AB1CD2", format!("{code:?}"));
            println!("{}", if all_ok { "ALL PASS" } else { "SOME FAIL" });
            step().await;
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
