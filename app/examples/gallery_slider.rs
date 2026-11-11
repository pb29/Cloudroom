//! 슬라이더 갤러리: 값과 호버 상태별 모습을 --surface 카드 위에 그린다.
//! 실행: cargo run -p cloudroom-app --example gallery_slider [저장폴더]
use cloudroom_app::theme::{Theme, ThemeId};
use cloudroom_app::ui::button::Unit;
use cloudroom_app::ui::slider::{Slider, SliderEvent};
use gpui_kit::*;
use std::{path::PathBuf, time::Duration};

struct Gallery {
    theme: Theme,
    items: Vec<Entity<Slider>>,
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut col = div().flex().flex_col().gap(px(52.0)).pt(px(48.0)).pb(px(30.0)).px(px(24.0)).bg(self.theme.surface).rounded(px(18.0)).w(px(292.0));
        for s in &self.items {
            col = col.child(s.clone());
        }
        div().size_full().bg(self.theme.sky).p(px(30.0)).child(col)
    }
}

fn main() {
    let out: Option<PathBuf> = std::env::args().nth(1).map(PathBuf::from);
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(360.0), px(460.0)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("gallery_slider".into()), ..Default::default() }),
            ..Default::default()
        };
        let theme = Theme::get(ThemeId::Cloudroom);
        let (handle, gallery) = gpui_kit::open_window(options, cx, |_, cx| {
            // 값, 호버(말풍선), 손잡이 호버
            let mk = |v: f32, hover: bool, thumb: bool, cx: &mut App| {
                cx.new(|cx| {
                    let mut s = Slider::new(0.0, 100.0, 1.0, Unit::Fixed, theme);
                    s.set_value(v, cx);
                    if hover { s.set_hover_state(true, thumb, cx); }
                    s
                })
            };
            let items = vec![mk(0.0, false, false, cx), mk(30.0, true, false, cx), mk(75.0, true, true, cx), mk(100.0, false, false, cx)];
            for (i, s) in items.iter().enumerate() {
                cx.subscribe(s, move |_, ev: &SliderEvent, _| println!("slider {i}: {ev:?}")).detach();
            }
            cx.new(|_| Gallery { theme, items })
        }).expect("window");
        let Some(dir) = out else { return };
        cx.spawn(async move |cx| {
            std::fs::create_dir_all(&dir).ok();
            for (name, id) in [("cloudroom", ThemeId::Cloudroom), ("pastel", ThemeId::Pastel), ("darkcloud", ThemeId::Darkcloud)] {
                let t = Theme::get(id);
                let _ = cx.update(|cx| gallery.update(cx, |g, cx| {
                    g.theme = t;
                    for s in &g.items { s.update(cx, |s, cx| s.set_theme(t, cx)); }
                    cx.notify();
                }));
                cx.background_executor().timer(Duration::from_millis(600)).await;
                let shot = cx.update(|cx| cx.update_window(handle, |_, window, cx| { window.draw(cx).clear(cx); window.render_to_image() })).and_then(|r| r);
                match shot {
                    Ok(img) => { let p = dir.join(format!("slider_{name}.png")); img.save(&p).expect("save"); println!("saved {}", p.display()); }
                    Err(e) => println!("capture failed: {e:#}"),
                }
            }
            cx.update(|cx| cx.quit());
        }).detach();
    });
}
