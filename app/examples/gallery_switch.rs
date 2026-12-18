//! 스위치 갤러리: 두 모양의 여러 상태를 --surface 카드 위에 그린다.
//! 실행: cargo run -p cloudroom-app --example gallery_switch [저장폴더]
use cloudroom_app::theme::{Theme, ThemeId};
use cloudroom_app::ui::style::Unit;
use cloudroom_app::ui::switch::{Switch, SwitchEvent, SwitchVariant};
use gpui::*;

mod common;

struct Gallery {
    theme: Theme,
    items: Vec<Entity<Switch>>,
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let row = |items: &[Entity<Switch>]| div().flex().gap(px(24.0)).items_center().children(items.to_vec());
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
    common::gallery(
        |cx| common::sized_options(Some("gallery_switch"), (480.0, 260.0), cx),
        |_, cx| {
            use SwitchVariant::{Session as S, Toggle as T};
            let theme = Theme::get(ThemeId::Cloudroom);
            // 모양, 켜짐, 고정, 조작 가능, 호버
            let items: Vec<_> = [
                (S, false, false, true, false), (S, true, false, true, false), (S, true, true, true, false),
                (S, true, false, false, false), (S, false, false, false, false), (S, false, false, true, true),
                (T, false, false, true, false), (T, true, false, true, false), (T, false, false, true, true),
            ].into_iter().map(|(variant, on, pin, enabled, hover)| {
                cx.new(|cx| {
                    let mut s = Switch::new(variant, Unit::Fixed, theme);
                    s.set_checked(on, false, cx);
                    s.set_pinned(pin, cx);
                    s.set_enabled(enabled, cx);
                    if hover { s.set_hovered(true, cx); }
                    s
                })
            }).collect();
            for (i, s) in items.iter().enumerate() {
                cx.subscribe(s, move |_, ev: &SwitchEvent, _| println!("switch {i}: {ev:?}")).detach();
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
                shots.take(cx, &format!("switch_{name}"), 600).await;
            }
        },
    );
}
