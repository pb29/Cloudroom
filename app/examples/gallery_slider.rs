//! 슬라이더 갤러리: 값과 호버 상태별 모습을 --surface 카드 위에 그린다.
//! 실행: cargo run -p cloudroom-app --example gallery_slider [저장폴더]
use cloudroom_app::theme::{Theme, ThemeId};
use cloudroom_app::ui::style::Unit;
use cloudroom_app::ui::slider::{Slider, SliderEvent};
use gpui::*;

mod common;

struct Gallery {
    theme: Theme,
    items: Vec<Entity<Slider>>,
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let col = div().flex().flex_col().gap(px(52.0)).pt(px(48.0)).pb(px(30.0)).px(px(24.0)).bg(self.theme.surface).rounded(px(18.0)).w(px(292.0)).children(self.items.clone());
        div().size_full().bg(self.theme.sky).p(px(30.0)).child(col)
    }
}

fn main() {
    common::gallery(
        |cx| common::sized_options(Some("gallery_slider"), (360.0, 460.0), cx),
        |_, cx| {
            let theme = Theme::get(ThemeId::Cloudroom);
            // 값, 호버(말풍선), 손잡이 호버
            let items: Vec<_> = [(0.0, false, false), (30.0, true, false), (75.0, true, true), (100.0, false, false)].into_iter().map(|(v, hover, thumb)| {
                cx.new(|cx| {
                    let mut s = Slider::new(0.0, 100.0, 1.0, Unit::Fixed, theme).with_value(v);
                    if hover { s.set_hover_state(true, thumb, cx); }
                    s
                })
            }).collect();
            for (i, s) in items.iter().enumerate() {
                cx.subscribe(s, move |_, ev: &SliderEvent, _| println!("slider {i}: {ev:?}")).detach();
            }
            cx.new(|_| Gallery { theme, items })
        },
        async |cx, shots, gallery| {
            for (name, id) in common::themes() {
                let t = Theme::get(id);
                cx.update(|cx| gallery.update(cx, |g, cx| {
                    g.theme = t;
                    for s in &g.items { s.update(cx, |s, cx| s.set_theme(t, cx)); }
                    cx.notify();
                }));
                shots.take(cx, &format!("slider_{name}"), 600).await;
            }
        },
    );
}
