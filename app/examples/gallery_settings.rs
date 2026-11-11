//! 설정 틀 갤러리: 홈 위에 설정 화면을 열고, 소리 탭 자리에 드롭다운이 든 시험용 내용을 끼워 본다.
//! 드롭다운, 스크롤바와 가장자리 페이드, 탭 전환, 닫기를 손으로 확인한다.
//! 실행: cargo run -p cloudroom-app --example gallery_settings [저장폴더]  (폴더를 주면 테마별 PNG를 찍고 끝낸다)
use cloudroom_app::home::{Home, FONT};
use cloudroom_app::settings::{SettingsEvent, SettingsPanel, SettingsTab};
use cloudroom_app::theme::{Theme, ThemeId};
use cloudroom_app::ui::button::Unit;
use cloudroom_app::ui::dropdown::{Dropdown, DropdownEvent};
use cloudroom_logic::layout;
use gpui_kit::*;
use std::{path::PathBuf, time::Duration};

/// 소리 탭을 흉내 낸 시험용 내용.
struct DemoBody {
    theme: Theme,
    /// (top, 드롭다운).
    dropdowns: Vec<(f32, Entity<Dropdown>)>,
}

impl DemoBody {
    fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        for (_, d) in &self.dropdowns {
            d.update(cx, |d, cx| d.set_theme(theme, cx));
        }
        cx.notify();
    }
}

impl Render for DemoBody {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let k = Unit::Stage.k(window);
        let t = self.theme;
        let heading = |text: &'static str| {
            div().ml(px(layout::HEADING_LEFT * k)).mt(px(14.0 * k)).font_weight(FontWeight::BOLD)
                .text_size(px(layout::HEADING_FONT * k)).line_height(px(layout::HEADING_LINE * k)).child(text)
        };
        // 한 줄: 왼쪽에 이름, 오른쪽에 컨트롤. 세로 가운데는 flex가 맞춘다.
        let row = |text: String| {
            div().ml(px(16.0 * k)).w(px(515.0 * k)).min_h(px(38.0 * k)).flex().flex_none().items_center().justify_between()
                .text_size(px(18.0 * k)).line_height(px(26.0 * k)).child(text)
        };
        let dd = |i: usize| self.dropdowns.get(i).map(|(_, d)| d.clone());
        let mut root = div().w(px(layout::SETTINGS_INNER_WIDTH * k)).pt(px(11.0 * k)).pb(px(layout::SETTINGS_BOTTOM_PAD * k))
            .flex().flex_col().gap(px(14.0 * k)).font_family(FONT).text_color(t.hl_text)
            .child(heading("스피커"))
            .child(row("스피커 음량".into()).children(dd(0)))
            .child(heading("장치"))
            .child(row("키보드 음량".into()).children(dd(1)))
            .child(row("마우스 음량".into()).children(dd(2)));
        for i in 0..10 {
            root = root.child(row(format!("채우는 줄 {}", i + 1)));
        }
        root.child(row("맨 아래 줄".into()).children(dd(3)))
    }
}

struct Gallery {
    theme: Theme,
    home: Entity<Home>,
    panel: Option<Entity<SettingsPanel>>,
    body: Entity<DemoBody>,
}

impl Gallery {
    fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let theme = self.theme;
        let panel = cx.new(|cx| SettingsPanel::new(theme, SettingsTab::Sound, window, cx));
        // 목록을 위로 열지 정할 때 내용 영역을 기준으로 삼는다.
        let clip = panel.read(cx).scroll().read(cx).viewport();
        let devices: Vec<(SharedString, SharedString)> = vec![
            ("".into(), "기본 출력 장치".into()),
            ("a".into(), "스피커 (Realtek High Definition Audio)".into()),
            ("b".into(), "헤드폰 (USB Audio DAC)".into()),
        ];
        let packs: Vec<(SharedString, SharedString)> = vec![("plastic".into(), "플라스틱".into()), ("thocky".into(), "도각도각".into()), ("walnut".into(), "호두나무".into())];
        let many: Vec<(SharedString, SharedString)> = (1..=12).map(|i| (format!("{i}").into(), format!("항목 {i}").into())).collect();
        let specs = [(75.0, devices, ""), (220.5, packs.clone(), "plastic"), (290.0, packs, "walnut"), (840.0, many, "9")];
        let dropdowns = specs
            .into_iter()
            .map(|(top, items, selected)| {
                let clip = clip.clone();
                let d = cx.new(|cx| Dropdown::new(Unit::Stage, theme, items, cx).with_selected(selected).with_clip(clip));
                cx.subscribe(&d, move |_, _, ev: &DropdownEvent, _| println!("dropdown at {top}: {ev:?}")).detach();
                (top, d)
            })
            .collect();
        self.body.update(cx, |b, cx| {
            b.dropdowns = dropdowns;
            cx.notify();
        });
        let body = self.body.clone();
        panel.update(cx, |p, cx| p.set_body(SettingsTab::Sound, body.into(), cx));
        cx.subscribe(&panel, |this, _, ev: &SettingsEvent, cx| {
            println!("{ev:?}");
            if *ev == SettingsEvent::Close {
                this.panel = None;
                cx.notify();
            }
        })
        .detach();
        self.panel = Some(panel);
        cx.notify();
    }

    fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        self.home.update(cx, |h, cx| h.set_look(theme, "게스트".into(), cx));
        self.body.update(cx, |b, cx| b.set_theme(theme, cx));
        if let Some(p) = &self.panel {
            p.update(cx, |p, cx| p.set_theme(theme, cx));
        }
        cx.notify();
    }
}

impl Render for Gallery {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div().size_full().relative().child(self.home.clone());
        match &self.panel {
            Some(p) => root = root.child(p.clone()),
            // 닫힌 뒤에는 아무 데나 눌러 다시 연다.
            None => root = root.child(div().id("reopen").absolute().top_0().left_0().size_full().on_click(cx.listener(|this, _, window, cx| this.open(window, cx)))),
        }
        root
    }
}

fn main() {
    let out: Option<PathBuf> = std::env::args().nth(1).map(PathBuf::from);
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(951.0), px(692.0)), cx))),
            window_min_size: Some(size(px(714.0), px(519.0))),
            titlebar: Some(TitlebarOptions { title: Some("gallery_settings".into()), ..Default::default() }),
            ..Default::default()
        };
        let theme = Theme::get(ThemeId::Cloudroom);
        let (handle, gallery) = gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                let home = cx.new(|cx| Home::new(theme, "게스트".into(), window, cx));
                let body = cx.new(|_| DemoBody { theme, dropdowns: Vec::new() });
                let mut g = Gallery { theme, home, panel: None, body };
                g.open(window, cx);
                g
            })
        })
        .expect("window");
        let Some(dir) = out else { return };
        cx.spawn(async move |cx| {
            std::fs::create_dir_all(&dir).ok();
            let shoot = async |cx: &mut AsyncApp, name: String| {
                cx.background_executor().timer(Duration::from_millis(700)).await;
                // 가려진 창은 스스로 다시 그리지 않으므로 직접 그린 뒤 찍는다. 스크롤 범위는 한 프레임 늦으니 두 번 그린다.
                let shot = cx
                    .update(|cx| cx.update_window(handle, |_, window, cx| {
                        window.draw(cx).clear(cx);
                        window.draw(cx).clear(cx);
                        window.render_to_image()
                    }))
                    .and_then(|r| r);
                match shot {
                    Ok(img) => {
                        let p = dir.join(format!("{name}.png"));
                        img.save(&p).expect("save");
                        println!("saved {}", p.display());
                    }
                    Err(e) => println!("capture failed: {e:#}"),
                }
            };
            for (name, id) in [("cloudroom", ThemeId::Cloudroom), ("pastel", ThemeId::Pastel), ("darkcloud", ThemeId::Darkcloud)] {
                let _ = cx.update(|cx| gallery.update(cx, |g, cx| g.set_theme(Theme::get(id), cx)));
                shoot(cx, format!("settings_shell_{name}")).await;
                // 첫 드롭다운을 아래로 연 모습.
                let first = cx.update(|cx| gallery.read(cx).body.read(cx).dropdowns[0].1.clone());
                let _ = cx.update(|cx| cx.update_window(handle, |_, window, cx| first.update(cx, |d, cx| d.open(window, cx))));
                shoot(cx, format!("settings_dropdown_{name}")).await;
                // 맨 아래로 내리고 스크롤바를 보인 채, 마지막 드롭다운을 위로 연 모습.
                let _ = cx.update(|cx| {
                    let g = gallery.read(cx);
                    let (body, scroll) = (g.body.clone(), g.panel.as_ref().expect("panel").read(cx).scroll().clone());
                    body.read(cx).dropdowns[0].1.clone().update(cx, |d, cx| d.close(cx));
                    scroll.update(cx, |s, cx| {
                        s.set_scroll_top(1.0e6, cx);
                        s.force_bar(true, cx);
                    });
                });
                // 스크롤이 자리 잡은 뒤에 열어야 방향을 제대로 정한다.
                cx.background_executor().timer(Duration::from_millis(300)).await;
                let last = cx.update(|cx| gallery.read(cx).body.read(cx).dropdowns[3].1.clone());
                let _ = cx.update(|cx| cx.update_window(handle, |_, window, cx| {
                    window.draw(cx).clear(cx);
                    window.draw(cx).clear(cx);
                    last.update(cx, |d, cx| d.open(window, cx));
                }));
                shoot(cx, format!("settings_scrolled_{name}")).await;
                // 내용이 없는 탭은 제목만 보인다.
                let _ = cx.update(|cx| {
                    let g = gallery.read(cx);
                    let (last, panel) = (g.body.read(cx).dropdowns[3].1.clone(), g.panel.clone().expect("panel"));
                    last.update(cx, |d, cx| d.close(cx));
                    panel.update(cx, |p, cx| p.set_tab(SettingsTab::Display, cx));
                });
                shoot(cx, format!("settings_display_{name}")).await;
                let _ = cx.update(|cx| gallery.read(cx).panel.clone().expect("panel").update(cx, |p, cx| p.set_tab(SettingsTab::Sound, cx)));
            }
            cx.update(|cx| cx.quit());
        })
        .detach();
    });
}
