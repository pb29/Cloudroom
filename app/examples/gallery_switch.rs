//! 스위치 갤러리: 두 모양의 여러 상태를 --surface 카드 위에 그린다.
//! 실행: cargo run -p cloudroom-app --example gallery_switch [저장폴더]
use cloudroom_app::theme::{Theme, ThemeId};
use cloudroom_app::ui::style::Unit;
use cloudroom_app::ui::switch::{Switch, SwitchEvent, SwitchVariant};
use gpui::*;
use std::path::PathBuf;

mod common;

struct Gallery {
    theme: Theme,
    items: Vec<Entity<Switch>>,
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let row = |items: &[Entity<Switch>]| {
            let mut d = div().flex().gap(px(24.0)).items_center();
            for s in items {
                d = d.child(s.clone());
            }
            d
        };
        div().size_full().bg(self.theme.sky).p(px(30.0)).child(
            div().flex().flex_col().gap(px(24.0)).p(px(24.0)).bg(self.theme.surface).rounded(px(18.0)).w(px(420.0))
                // 세션: 꺼짐, 켜짐, 켜짐+고정, 켜짐+비활성, 꺼짐+비활성, 호버
                .child(row(&self.items[0..6]))
                // 설정: 꺼짐, 켜짐, 호버
                .child(row(&self.items[6..9])),
        )
    }
}

fn main() {
    let out: Option<PathBuf> = std::env::args().nth(1).map(PathBuf::from);
    gpui_platform::application().run(move |cx| {
        gpui_component::init(cx);
        cloudroom_app::font::init(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(480.0), px(260.0)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("gallery_switch".into()), ..Default::default() }),
            ..Default::default()
        };
        let theme = Theme::get(ThemeId::Cloudroom);
        let (handle, gallery) = cloudroom_app::open_window(options, cx, |_, cx| {
            let mk = |v: SwitchVariant, on: bool, pin: bool, enabled: bool, hover: bool, cx: &mut App| {
                cx.new(|cx| {
                    let mut s = Switch::new(v, Unit::Fixed, theme);
                    s.set_checked(on, false, cx);
                    s.set_pinned(pin, cx);
                    s.set_enabled(enabled, cx);
                    if hover { s.set_hovered(true, cx); }
                    s
                })
            };
            use SwitchVariant::{Session as S, Toggle as T};
            let items = vec![
                mk(S, false, false, true, false, cx), mk(S, true, false, true, false, cx), mk(S, true, true, true, false, cx),
                mk(S, true, false, false, false, cx), mk(S, false, false, false, false, cx), mk(S, false, false, true, true, cx),
                mk(T, false, false, true, false, cx), mk(T, true, false, true, false, cx), mk(T, false, false, true, true, cx),
            ];
            for (i, s) in items.iter().enumerate() {
                cx.subscribe(s, move |_, ev: &SwitchEvent, _| println!("switch {i}: {ev:?}")).detach();
            }
            cx.new(|_| Gallery { theme, items })
        }).expect("window");
        let Some(dir) = out else { return };
        cx.spawn(async move |cx| {
            std::fs::create_dir_all(&dir).ok();
            for (name, id) in common::themes() {
                let t = Theme::get(id);
                let _ = cx.update(|cx| gallery.update(cx, |g, cx| {
                    g.theme = t;
                    for s in &g.items { s.update(cx, |s, cx| s.set_theme(t, cx)); }
                    cx.notify();
                }));
                common::wait(cx, 600).await;
                let p = dir.join(format!("switch_{name}.png"));
                if common::capture(cx, handle, &p) { println!("saved {}", p.display()); }
            }
            cx.update(|cx| cx.quit());
        }).detach();
    });
}
