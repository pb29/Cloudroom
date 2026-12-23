//! 창 맨 위의 전용 제목 표시줄 (Windows, Linux). 기본 제목 표시줄 대신 테마 색으로 그리고, 끌기와 최소화·최대화·닫기는 OS에 맡긴다.
//! Linux는 OS가 누른 자리를 묻지 않으므로 단추와 끌기, 가장자리로 크기 바꾸기를 직접 부탁한다.
//!
//! 표시줄은 창 맨 위를 덮고, 무대(951x692)는 그 아래 영역에 맞춰진다. 무대 좌표에 높이만큼 내려 놓는 일은 `fit`이 맡으므로
//! 화면들은 무대 위치를 `home::Stage::fit(window.viewport_size(), 구름 상자)`로 구하기만 하면 된다.
use crate::font::AppFont;
use crate::theme::{rgba, Theme};
use crate::ui::style::Layout;
use cloudroom_logic::layout;
use gpui::{prelude::FluentBuilder as _, *};

/// 전용 제목 표시줄을 쓰는지. macOS는 기본 제목 표시줄을 쓴다.
const CUSTOM: bool = cfg!(any(windows, target_os = "linux"));

/// 표시줄 높이(px). 기본 제목 표시줄을 쓰면 0이다.
pub const fn height() -> f32 {
    if CUSTOM { 36.0 } else { 0.0 }
}

/// 창 크기에서 무대 위치를 구한다. 표시줄 아래 영역에 맞추고 그만큼 내린다. cloud는 창이 클 때 다 보일 구름의 상자다.
pub fn fit(win: Size<Pixels>, cloud: layout::Rect) -> layout::Stage {
    layout::Stage::fit(f32::from(win.width), f32::from(win.height) - height(), cloud).moved_down(height())
}

/// 창 크기에서 무대 배율만 구한다. 모든 화면이 같다.
pub fn scale(win: Size<Pixels>) -> f32 {
    layout::Stage::scale(f32::from(win.width), f32::from(win.height) - height()).0
}

/// 직접 그린 제목 표시줄을 쓸 창 옵션. 기본 제목 표시줄은 숨기고 창 이름은 작업 표시줄용으로 남긴다.
pub fn titlebar_options(title: &'static str) -> TitlebarOptions {
    TitlebarOptions { title: Some(title.into()), appears_transparent: CUSTOM, ..Default::default() }
}

const BUTTON_W: f32 = 46.0;

/// 제목 표시줄. 기본 제목 표시줄을 쓰면 아무것도 그리지 않는다.
pub fn bar(theme: &Theme) -> AnyElement {
    if !CUSTOM {
        return div().into_any_element();
    }
    // 하늘색 바탕에서는 흰 글씨, 먹구름에서는 본문 글자색이다.
    let fg = if theme.pal.dark { theme.hl_text } else { theme.on_accent };
    let hover = Rgba { a: if theme.pal.dark { 0.12 } else { 0.22 }, ..rgba(cloudroom_logic::palette::WHITE) };
    // 최대화 단추는 흐리게만 보인다. 지금의 Cloudroom은 최대화를 지원하지 않아서 눌러도 아무 일이 없다.
    let control = |id: &'static str, area: Option<WindowControlArea>, glyph: &'static str, hover_bg: Rgba, hover_fg: Option<Rgba>| {
        let enabled = area.is_some();
        div()
            .id(id)
            .when_some(area, |d, area| d.window_control_area(area))
            .w(px(BUTTON_W))
            .h_full()
            .centered()
            .font_family("Segoe MDL2 Assets")
            .text_size(px(10.0))
            .text_color(if enabled { fg } else { Rgba { a: 0.4, ..fg } })
            .hover(move |s| {
                if !enabled {
                    return s;
                }
                let s = s.bg(hover_bg);
                match hover_fg {
                    Some(c) => s.text_color(c),
                    None => s,
                }
            })
            .map(|d| {
                #[cfg(target_os = "linux")]
                return linux::control(d, glyph, if enabled { fg } else { Rgba { a: 0.4, ..fg } });
                #[cfg(not(target_os = "linux"))]
                d.child(glyph)
            })
    };
    let close_bg = Rgba { r: 232.0 / 255.0, g: 17.0 / 255.0, b: 35.0 / 255.0, a: 1.0 };
    div()
        .id("titlebar")
        .absolute()
        .top_0()
        .left_0()
        .w_full()
        .h(px(height()))
        .flex()
        .items_center()
        .bg(theme.sky)
        // 끌기 영역은 단추와 겹치지 않게 따로 둔다. 겹치면 먼저 그려진 끌기 영역이 단추의 눌림을 가로챈다.
        .child(
            div()
                .id("tb-drag")
                .window_control_area(WindowControlArea::Drag)
                .when(cfg!(target_os = "linux"), |d| d.on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move()))
                .flex_1()
                .h_full()
                .flex()
                .items_center()
                .pl(px(14.0))
                .app_font()
                .text_size(px(13.0))
                .font_weight(FontWeight::BOLD)
                .text_color(fg)
                .child("Cloudroom"),
        )
        .child(control("tb-min", Some(WindowControlArea::Min), "\u{E921}", hover, None))
        .child(control("tb-max", None, "\u{E922}", hover, None))
        .child(control("tb-close", Some(WindowControlArea::Close), "\u{E8BB}", close_bg, Some(Rgba { r: 1.0, g: 1.0, b: 1.0, a: 1.0 })))
        .into_any_element()
}

#[cfg(target_os = "linux")]
pub use linux::resize_edges;

#[cfg(target_os = "linux")]
mod linux {
    use gpui::*;

    /// 제목 표시줄 단추의 그림과 눌렀을 때 할 일. Windows의 아이콘 글꼴이 없어 같은 모양을 그린다.
    pub fn control(button: Stateful<Div>, glyph: &str, color: Rgba) -> Stateful<Div> {
        macro_rules! shape {
            ($path:literal) => {
                concat!(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10"><path d=""#, $path, r#"" fill="none" stroke="black"/></svg>"#)
            };
        }
        let draw = |shape: &'static str| svg().data(shape.as_bytes()).size(px(10.0)).text_color(color);
        match glyph {
            "\u{E921}" => button.child(draw(shape!("M0 5.5h10"))).on_click(|_, window, _| window.minimize_window()),
            "\u{E8BB}" => button.child(draw(shape!("M0 0 10 10M10 0 0 10"))).on_click(|_, window, cx| crate::shell::close(window, cx)),
            _ => button.child(draw(shape!("M.5.5h9v9h-9z"))),
        }
    }

    /// 창의 가장자리와 모서리를 끌어 크기를 바꾸는 자리. 화면 가장자리에 붙은 창에는 없다.
    pub fn resize_edges(window: &Window) -> Vec<AnyElement> {
        const SIDE: f32 = 5.0;
        const CORNER: f32 = 12.0;
        if !matches!(window.window_decorations(), Decorations::Client { tiling } if !tiling.is_tiled()) {
            return Vec::new();
        }
        use CursorStyle as C;
        use ResizeEdge as E;
        let zone = || div().absolute().occlude();
        let corner = || zone().size(px(CORNER));
        [
            (zone().w_full().left_0().top_0().h(px(SIDE)), E::Top, C::ResizeUpDown),
            (zone().w_full().left_0().bottom_0().h(px(SIDE)), E::Bottom, C::ResizeUpDown),
            (zone().h_full().top_0().left_0().w(px(SIDE)), E::Left, C::ResizeLeftRight),
            (zone().h_full().top_0().right_0().w(px(SIDE)), E::Right, C::ResizeLeftRight),
            (corner().top_0().left_0(), E::TopLeft, C::ResizeUpLeftDownRight),
            (corner().bottom_0().right_0(), E::BottomRight, C::ResizeUpLeftDownRight),
            (corner().top_0().right_0(), E::TopRight, C::ResizeUpRightDownLeft),
            (corner().bottom_0().left_0(), E::BottomLeft, C::ResizeUpRightDownLeft),
        ]
        .map(|(zone, edge, cursor)| zone.cursor(cursor).on_mouse_down(MouseButton::Left, move |_, window, _| window.start_window_resize(edge)).into_any_element())
        .into()
    }
}
