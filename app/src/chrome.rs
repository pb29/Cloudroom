//! 창 맨 위의 전용 제목 표시줄 (Windows). 기본 제목 표시줄 대신 테마 색으로 그리고, 끌기와 최소화·최대화·닫기는 OS에 맡긴다.
//!
//! 표시줄은 창 맨 위를 덮고, 무대(951x692)는 그 아래 영역에 맞춰진다. 무대 좌표에 높이만큼 내려 놓는 일은 `fit`이 맡으므로
//! 화면들은 무대 위치를 `home::Stage::fit(window.viewport_size())`로 구하기만 하면 된다.
use crate::font::AppFont;
use crate::theme::{rgba, Theme};
use cloudroom_logic::layout;
use gpui_kit::*;

/// 표시줄 높이(px). Windows 밖에서는 기본 제목 표시줄을 쓰므로 0이다.
pub const fn height() -> f32 {
    if cfg!(windows) { 36.0 } else { 0.0 }
}

/// 창 크기에서 무대 위치를 구한다. 표시줄 아래 영역을 덮도록 맞추고 그만큼 내린다.
pub fn fit(win_w: f32, win_h: f32) -> layout::Stage {
    let bar = height();
    let mut stage = layout::Stage::fit(win_w, win_h - bar);
    stage.oy += bar;
    stage.win_h = (win_h - bar).max(1.0);
    stage
}

/// 직접 그린 제목 표시줄을 쓸 창 옵션. 기본 제목 표시줄은 숨기고 창 이름은 작업 표시줄용으로 남긴다.
pub fn titlebar_options(title: &'static str) -> TitlebarOptions {
    TitlebarOptions { title: Some(title.into()), appears_transparent: cfg!(windows), ..Default::default() }
}

const BUTTON_W: f32 = 46.0;

/// 제목 표시줄. Windows가 아니면 아무것도 그리지 않는다.
pub fn bar(theme: &Theme, window: &Window) -> AnyElement {
    if !cfg!(windows) {
        return div().into_any_element();
    }
    // 하늘색 바탕에서는 흰 글씨, 먹구름에서는 본문 글자색이다.
    let fg = if theme.pal.dark { theme.hl_text } else { theme.on_accent };
    let hover = Rgba { a: if theme.pal.dark { 0.12 } else { 0.22 }, ..rgba(layout_white()) };
    let glyph_font = "Segoe MDL2 Assets";
    let _ = window;
    // 최대화 단추는 흐리게만 보인다. 지금의 Cloudroom은 최대화를 지원하지 않아서 눌러도 아무 일이 없다.
    let control = |id: &'static str, area: Option<WindowControlArea>, glyph: &'static str, hover_bg: Rgba, hover_fg: Option<Rgba>| {
        let enabled = area.is_some();
        let base = div().id(id);
        let base = match area {
            Some(area) => base.window_control_area(area),
            None => base,
        };
        base
            .w(px(BUTTON_W))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .font_family(glyph_font)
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
            .child(glyph)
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

fn layout_white() -> cloudroom_logic::palette::Rgba {
    cloudroom_logic::palette::WHITE
}
