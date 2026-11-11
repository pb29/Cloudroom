//! 말풍선 갤러리: 배치 변형을 앵커 상자마다 보여 준다. 인자로 폴더를 주면 세 테마를 강제 표시 상태로 찍고 끝낸다.
//! 그냥 실행하면 호버로 뜨고, 코드 입력 상자를 누르면 알림(5초), 스위치를 누르면 흔들린다.
use cloudroom_app::home::FONT;
use cloudroom_app::theme::{Theme, ThemeId};
use cloudroom_app::ui::button::{Button, ButtonSpec, Face, FaceFn, Unit};
use cloudroom_app::ui::tip::{tip, Align, Side, TipState, TipStyle, NOTICE_HOLD_MS};
use gpui_kit::*;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// 앵커 하나: 위치, 크기, 팁 모양, 글자.
struct Item {
    label: &'static str,
    rect: (f32, f32, f32, f32),
    style: fn(&Theme) -> TipStyle,
    text: &'static str,
    state: TipState,
}

struct Gallery {
    theme: Theme,
    items: Vec<Item>,
    find: Entity<Button>,
}

fn items() -> Vec<Item> {
    use Align::*;
    use Side::*;
    let it = |label, rect, style: fn(&Theme) -> TipStyle, text, state| Item { label, rect, style, text, state };
    vec![
        // 0: 돋보기 버튼 위 가운데 (.tip)
        it("", (480.0, 540.0, 92.0, 80.0), |t| TipStyle::hl(t), "공개된 구름 찾기", TipState::hover()),
        // 1: 코드 입력의 알림 (.enter-button .btn-notice, 간격 18)
        it("코드 입력 (클릭: 알림)", (120.0, 540.0, 282.0, 80.0), |t| TipStyle::notice(t).place(Above, End, 18.0), "구름 코드를 6자리로 입력해 주세요.", TipState::hover()),
        // 2: 물방울 (.droplet .tip)
        it("", (880.0, 16.0, 35.0, 49.0), |t| TipStyle::surface(t).place(Below, End, 8.0), "설정", TipState::hover()),
        // 3: 개발 빌드 배지 (.dev-badge .tip)
        it("개발 빌드", (10.0, 8.0, 110.0, 24.0), |t| TipStyle { bg: rgba_white(), ..TipStyle::surface(t) }.place(Below, Start, 6.0).font(15.0).pre(), "3분 전 빌드\n2026. 11. 11. 오후 3:00", TipState::hover()),
        // 4: 코드 복사 (.code-wrap .tip)
        it("K7XM2P", (760.0, 250.0, 110.0, 30.0), |t| TipStyle::hl(t).place(Above, End, 8.0), "클릭해 복사", TipState::hover()),
        // 5: 핀 스위치 (.pin-tip, 클릭: 흔들기)
        it("스위치 (클릭: 흔들기)", (760.0, 400.0, 130.0, 30.0), |t| TipStyle::hl(t).place(Above, End, 8.0).pre(), "우클릭해 활성화 상태를\n기본값으로 고정합니다.", TipState::hover()),
        // 6: 멤버 (.member > .tip, 왼쪽 6, 간격 -2)
        it("멤버", (40.0, 300.0, 274.0, 49.0), |t| TipStyle::hl(t).place(Above, Start, -2.0).inset(6.0).font(15.0), "3회 · 12분", TipState::hover()),
        // 7: 더보기 버튼 (.more-button .tip)
        it("", (870.0, 620.0, 42.0, 42.0), |t| TipStyle::surface(t).place(Above, End, 8.0), "더보기", TipState::hover()),
        // 8: 미리 듣기 (.notice-tip)
        it("알림음 이름", (360.0, 300.0, 110.0, 28.0), |t| TipStyle::small(t), "미리 듣기", TipState::hover()),
        // 9: 호스트만 (.host-tip, 오른쪽 6)
        it("공개 구름", (420.0, 170.0, 260.0, 34.0), |t| TipStyle::hl(t).place(Above, End, 8.0).inset(6.0).font(15.0), "호스트만 조작할 수 있습니다.", TipState::hover()),
    ]
}

/// .dev-badge .tip 의 흰 배경 (style.css L238).
fn rgba_white() -> Rgba {
    rgb(0xffffff).into()
}

fn find_face() -> FaceFn {
    Rc::new(|f: &Face, _, _| div().size_full().rounded(px(18.0 * f.u)).bg(rgb(0xbbe1fd)).into_any_element())
}

impl Gallery {
    fn on_item_hover(&mut self, i: usize, hovered: bool, cx: &mut Context<Self>) {
        self.items[i].state.set_visible(hovered, Instant::now());
        cx.notify();
    }
}

impl Render for Gallery {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let theme = self.theme;
        let mut busy = false;
        // 위쪽 띠는 하늘, 나머지는 구름 색 위에 올려 본다.
        let mut root = div().size_full().relative().bg(theme.sky).font_family(FONT)
            .child(div().absolute().left(px(0.0)).top(px(110.0)).w_full().h(px(582.0)).bg(theme.cloud_base));
        for i in 0..self.items.len() {
            self.items[i].state.tick(now);
            busy |= self.items[i].state.running(now);
            let (x, y, w, h) = self.items[i].rect;
            let (label, text) = (self.items[i].label, self.items[i].text);
            let style = (self.items[i].style)(&theme);
            let bubble = tip(&self.items[i].state, &style, text, (w, h), 1.0, now);
            let mut anchor = div().id(("anchor", i)).absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h))
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| this.on_item_hover(i, *hovered, cx)));
            anchor = if i == 0 {
                anchor.child(self.find.clone())
            } else {
                anchor.rounded(px(10.0)).bg(rgba_of(&theme)).text_color(theme.hl_text).text_size(px(14.0)).flex().items_center().justify_center().child(label)
            };
            // 알림(1번)은 클릭, 흔들기(5번)는 클릭.
            if i == 1 || i == 5 {
                anchor = anchor.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| {
                    let now = Instant::now();
                    let s = &mut this.items[i].state;
                    if i == 1 { s.notify(now, NOTICE_HOLD_MS) } else { s.show(now); s.shake(now) }
                    cx.notify();
                }));
            }
            root = root.child(anchor.child(bubble));
        }
        if busy {
            window.request_animation_frame();
        }
        root
    }
}

fn rgba_of(theme: &Theme) -> Rgba {
    theme.entry
}

fn main() {
    let out: Option<PathBuf> = std::env::args().nth(1).map(PathBuf::from);
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(951.0), px(692.0)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("gallery_tip".into()), ..Default::default() }),
            ..Default::default()
        };
        let (handle, gallery) = gpui_kit::open_window(options, cx, |_, cx| {
            let find = cx.new(|_| Button::new(ButtonSpec::centered(92.0, 80.0, 1.08, 140, Unit::Fixed), find_face()));
            cx.new(|_| Gallery { theme: Theme::get(ThemeId::Cloudroom), items: items(), find })
        }).expect("window");
        let Some(dir) = out else { return };
        cx.spawn(async move |cx| {
            std::fs::create_dir_all(&dir).ok();
            for (name, id) in [("cloudroom", ThemeId::Cloudroom), ("pastel", ThemeId::Pastel), ("darkcloud", ThemeId::Darkcloud)] {
                let _ = cx.update(|cx| gallery.update(cx, |g, cx| {
                    g.theme = Theme::get(id);
                    for item in g.items.iter_mut() { item.state.force(true); }
                    cx.notify();
                }));
                cx.background_executor().timer(Duration::from_millis(600)).await;
                let shot = cx.update(|cx| cx.update_window(handle, |_, window, cx| { window.draw(cx).clear(cx); window.render_to_image() })).and_then(|r| r);
                match shot {
                    Ok(img) => { let p = dir.join(format!("tip_{name}.png")); img.save(&p).expect("save"); println!("saved {}", p.display()); }
                    Err(e) => println!("capture failed: {e:#}"),
                }
            }
            cx.update(|cx| cx.quit());
        }).detach();
    });
}
