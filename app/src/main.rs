mod home;
mod sky;
mod svgpath;
mod theme;

use gpui_kit::*;

fn main() {
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(951.0), px(692.0)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("Cloudroom".into()), ..Default::default() }),
            ..Default::default()
        };
        gpui_kit::open_window(options, cx, |_, cx| {
            cx.new(|_| home::Home { theme: theme::Theme::get(theme::ThemeId::Cloudroom), nickname: "게스트".into() })
        }).expect("window");
    });
}
