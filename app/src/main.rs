mod assets;
mod home;
mod host;
mod notices;
mod sky;
mod svgpath;
mod theme;

use gpui_kit::*;

/// 호스트를 앱이 끝날 때까지 붙잡아 둔다. 화면은 여기서 꺼내 구독한다.
struct HostHandle(#[allow(dead_code)] Entity<host::Host>);

impl Global for HostHandle {}

fn main() {
    // 화면보다 먼저 백엔드를 켠다. 이벤트는 호스트가 받아 간다.
    let (core, events) = cloudroom_core::start(assets::resources_dir());
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        let host = cx.new(|cx| host::Host::new(core, events, cx));
        cx.set_global(HostHandle(host.clone()));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(951.0), px(692.0)), cx))),
            // 실제로 줄일 수 있는 가장 작은 크기.
            window_min_size: Some(size(px(714.0), px(519.0))),
            titlebar: Some(TitlebarOptions { title: Some("Cloudroom".into()), ..Default::default() }),
            ..Default::default()
        };
        let for_window = host.clone();
        let (_, home) = gpui_kit::open_window(options, cx, move |window, cx| {
            host::Host::attach_window(&for_window, window, cx);
            // 시스템 시작으로 켜졌으면 최소화해 둔다. 가려진 것은 창 표시 관찰자가 core에 알린다.
            if cloudroom_core::started_minimized() {
                window.minimize_window();
            }
            cx.new(|_| home::Home { theme: theme::Theme::get(theme::ThemeId::Cloudroom), nickname: "게스트".into() })
        })
        .expect("window");
        // 설정이 바뀌면 홈 화면의 테마와 별명을 맞춘다.
        cx.observe(&host, move |host, cx| {
            let (theme, nickname) = {
                let settings = &host.read(cx).settings;
                (theme::Theme::get(theme::ThemeId::from_setting(&settings.theme)), settings.display_name())
            };
            home.update(cx, |home, cx| {
                home.theme = theme;
                home.nickname = nickname;
                cx.notify();
            });
        })
        .detach();
        host.update(cx, |host, cx| host.begin(cx));
    });
}
