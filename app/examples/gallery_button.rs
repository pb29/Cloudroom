//! 버튼 갤러리: 호버 스케일 버튼 세 가지.
use cloudroom_app::font::AppFont;
use cloudroom_app::ui::button::{Button, ButtonSpec, Face, FaceFn};
use cloudroom_app::ui::icon::{icon, Icon};
use cloudroom_app::ui::style::{Layout, Unit};
use gpui::*;
use std::rc::Rc;

mod common;

/// 글자만 있는 얼굴.
fn text_face(label: &'static str, size: f32, bold: bool, bg: Option<u32>, fg: u32, radius: f32) -> FaceFn {
    Rc::new(move |f: &Face, _, _| {
        let mut d = div().size_full().flex().items_center().justify_center().app_font()
            .text_size(px(size * f.u)).line_height(px(size * f.u * 1.2)).text_color(rgb(fg)).rounded(px(radius * f.u));
        if let Some(bg) = bg { d = d.bg(rgb(bg)); }
        if bold { d = d.font_weight(FontWeight::BOLD); }
        d.child(label).into_any_element()
    })
}

/// 돋보기 아이콘 얼굴.
fn icon_face() -> FaceFn {
    Rc::new(|f: &Face, _, _| {
        div().size_full().centered().rounded(px(18.0 * f.u)).bg(rgb(0xbbe1fd)).child(icon(Icon::Search, 42.0 * f.u, 42.0 * f.u, rgb(0xffffff))).into_any_element()
    })
}

/// 갤러리 화면.
struct Gallery {
    buttons: [Entity<Button>; 3],
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        // 위치는 화면이 정한다. 버튼은 스스로 크기를 정한다.
        let at = |x: f32, y: f32, b: &Entity<Button>| div().absolute().left(px(x)).top(px(y)).child(b.clone());
        div().size_full().relative().bg(rgb(0x66ccff))
            .child(at(30.0, 30.0, &self.buttons[0]))
            .child(at(40.0, 180.0, &self.buttons[1]))
            .child(at(240.0, 160.0, &self.buttons[2]))
    }
}

fn main() {
    gpui_platform::application().run(|cx| {
        gpui_component::init(cx);
        cloudroom_app::font::init(cx);
        // 창이 닫히면 프로세스도 끝낸다.
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let options = common::sized_options(Some("gallery_button"), (520.0, 360.0), cx);
        cloudroom_app::open_window(options, cx, |_, cx| {
            let make = |spec: ButtonSpec, face: FaceFn, name: &'static str, cx: &mut App| {
                cx.new(|_| Button::new(spec, face).on_click(move |_, _| println!("click: {name}")))
            };
            // .create-cloud: 1.03, .16s ease, 기준점 182,-58
            let a = make(ButtonSpec::centered(458.0, 110.0, 1.03, 160, Unit::Stage).with_origin(182.0, -58.0),
                text_face("구름 띄우기", 44.0, false, None, 0xffffff, 0.0), "구름 띄우기", cx);
            // .pill: 1.05, .14s ease
            let b = make(ButtonSpec::centered(150.0, 42.0, 1.05, 140, Unit::Stage),
                text_face("구름 찾기", 21.0, true, Some(0xf3f8fe), 0x66ccff, 21.0), "pill", cx);
            // 아이콘 버튼: 1.08, .14s ease
            let c = make(ButtonSpec::centered(92.0, 80.0, 1.08, 140, Unit::Stage), icon_face(), "icon", cx);
            cx.new(|_| Gallery { buttons: [a, b, c] })
        }).expect("window");
        if std::env::var("GALLERY_AUTO").is_ok() {
            cx.spawn(async move |cx| {
                common::wait(cx, 3000).await;
                cx.update(|cx| cx.quit());
            }).detach();
        }
    });
}
