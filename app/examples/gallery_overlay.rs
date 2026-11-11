//! 왼쪽 위 겹침 갤러리: 홈 화면 위에 업데이트 팝업과 개발 빌드 표시를 띄워 본다.
//! 실행: cargo run -p cloudroom-app --example gallery_overlay [저장폴더]
//! 키: 1 새 버전 2 받는 중 3 설치 중 4 실패 0 없음, b 개발 빌드 표시, t 테마 바꾸기. 폴더를 주면 테마별 PNG를 찍고 끝낸다.
use cloudroom_app::home::Home;
use cloudroom_app::overlay::{DevBadge, UpdateEvent, UpdatePopup};
use cloudroom_app::theme::{Theme, ThemeId};
use cloudroom_logic::startup::UpdatePopupView;
use gpui_kit::*;
use std::{path::PathBuf, time::Duration};

/// 팝업의 네 가지 모습 (updatePopupMarkup, main.js L2924).
const SCENES: [(&str, &str, Option<&str>); 4] = [
    ("update_available", "새로운 버전을 사용할 수 있어요.", Some("업데이트")),
    ("update_downloading", "업데이트 받는 중... 42%", None),
    ("update_installing", "설치하고 다시 시작하는 중...", None),
    ("update_error", "업데이트에 실패했어요.", Some("다시 시도")),
];

struct Gallery {
    home: Entity<Home>,
    popup: Entity<UpdatePopup>,
    badge: Option<Entity<DevBadge>>,
    scene: Option<usize>,
    theme: ThemeId,
    focus: FocusHandle,
}

impl Gallery {
    fn show(&mut self, scene: Option<usize>, badge: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.scene = scene;
        let theme = Theme::get(self.theme);
        let view = scene.map(|n| UpdatePopupView { text: SCENES[n].1.to_owned(), button: SCENES[n].2 });
        self.popup.update(cx, |p, cx| p.set(theme, view, window, cx));
        self.home.update(cx, |h, cx| h.set_look(theme, "게스트".into(), cx));
        self.badge = badge.then(|| cx.new(|_| DevBadge::new(theme, "abc1234-dirty", Some(1_794_400_000))));
        cx.notify();
    }
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full().relative().track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let badge = this.badge.is_some();
                match ev.keystroke.key.as_str() {
                    "0" => this.show(None, badge, window, cx),
                    "1" => this.show(Some(0), badge, window, cx),
                    "2" => this.show(Some(1), badge, window, cx),
                    "3" => this.show(Some(2), badge, window, cx),
                    "4" => this.show(Some(3), badge, window, cx),
                    "b" => this.show(this.scene, !badge, window, cx),
                    "t" => {
                        this.theme = match this.theme { ThemeId::Cloudroom => ThemeId::Pastel, ThemeId::Pastel => ThemeId::Darkcloud, ThemeId::Darkcloud => ThemeId::Cloudroom };
                        this.show(this.scene, badge, window, cx);
                    }
                    _ => {}
                }
            }))
            .child(self.home.clone())
            .child(self.popup.clone())
            .children(self.badge.clone())
    }
}

fn main() {
    let out: Option<PathBuf> = std::env::args().nth(1).map(PathBuf::from);
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(951.0), px(692.0)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("gallery_overlay".into()), ..Default::default() }),
            ..Default::default()
        };
        let (handle, gallery) = gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| {
            let theme = Theme::get(ThemeId::Cloudroom);
            let home = cx.new(|cx| Home::new(theme, "게스트".into(), window, cx));
            let popup = cx.new(|_| UpdatePopup::new(theme));
            cx.subscribe(&popup, |_, _, ev: &UpdateEvent, _| println!("{ev:?}")).detach();
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            let mut gallery = Gallery { home, popup, badge: None, scene: None, theme: ThemeId::Cloudroom, focus };
            gallery.show(Some(0), false, window, cx);
            gallery
        })).expect("window");
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let Some(dir) = out else { return };
        cx.spawn(async move |cx| {
            std::fs::create_dir_all(&dir).ok();
            for (tname, id) in [("cloudroom", ThemeId::Cloudroom), ("pastel", ThemeId::Pastel), ("darkcloud", ThemeId::Darkcloud)] {
                // 팝업 네 가지와, 팝업 없이 개발 빌드 표시의 말풍선.
                for n in 0..=SCENES.len() {
                    let name = SCENES.get(n).map_or("dev_badge_tip", |s| s.0);
                    let _ = cx.update(|cx| cx.update_window(handle, |_, window, cx| gallery.update(cx, |g, cx| {
                        g.theme = id;
                        g.show((n < SCENES.len()).then_some(n), n == SCENES.len(), window, cx);
                        if let Some(badge) = &g.badge {
                            badge.update(cx, |b, cx| b.force_tip(cx));
                        }
                    })));
                    cx.background_executor().timer(Duration::from_millis(300)).await;
                    // 가려진 창은 스스로 다시 그리지 않으므로 직접 한 번 그린 뒤 찍는다.
                    let shot = cx.update(|cx| cx.update_window(handle, |_, window, cx| { window.draw(cx).clear(cx); window.render_to_image() })).and_then(|r| r);
                    match shot {
                        Ok(img) => { let p = dir.join(format!("{name}__{tname}.png")); img.save(&p).expect("save"); println!("saved {}", p.display()); }
                        Err(e) => println!("capture failed: {e:#}"),
                    }
                }
            }
            cx.update(|cx| cx.quit());
        }).detach();
    });
}
