//! 설정 화면의 틀: 가림막, 뒤집힌 구름, 왼쪽 탭, 스크롤되는 내용 영역, 버전, 닫기 물방울.
//! style.css의 .settings-* (L154-170, L227)와 main.js settingsMarkup / bindSettings를 옮겼다.
//! 탭의 내용은 `set_body`로 끼운다. 끼우지 않은 탭은 제목만 보인다.
use crate::home::{self, Stage, FONT};
use crate::svgpath::{self, Seg};
use crate::theme::{rgba, Theme};
use crate::ui::button::{Button, ButtonSpec, Face, Unit};
use crate::ui::style::{hover_progress, lerp_rgba};
use crate::ui::scroll::{ScrollArea, ScrollSpec};
use crate::ui::tip::{tip, Align, Side, TipState, TipStyle};
use crate::sky;
use cloudroom_logic::layout;
use gpui_kit::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Instant;

/// 설정의 탭. 순서는 왼쪽 메뉴와 같다 (main.js L1580).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SettingsTab {
    /// 소리.
    #[default]
    Sound,
    /// 디스플레이.
    Display,
    /// 알림.
    Notify,
    /// 시스템.
    System,
    /// 계정.
    Account,
}

impl SettingsTab {
    /// 메뉴 순서대로.
    pub const ALL: [Self; 5] = [Self::Sound, Self::Display, Self::Notify, Self::System, Self::Account];

    /// 메뉴에서의 순서.
    pub fn index(self) -> usize {
        self as usize
    }

    /// 메뉴 글자.
    pub fn label(self) -> &'static str {
        match self {
            Self::Sound => "소리",
            Self::Display => "디스플레이",
            Self::Notify => "알림",
            Self::System => "시스템",
            Self::Account => "계정",
        }
    }

    /// 내용의 첫 제목 (main.js settingsContent).
    pub fn heading(self) -> &'static str {
        match self {
            Self::Sound => "스피커",
            Self::Display => "테마",
            Self::Notify => "알림",
            Self::System => "시스템",
            Self::Account => "계정",
        }
    }
}

/// 설정 화면이 알리는 일.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsEvent {
    /// 닫기 (물방울, 구름 밖 클릭, Esc).
    Close,
    /// 버전을 눌러 변경사항을 보려 함.
    OpenChangelog,
}

/// 버전 글자 크기와 줄 높이 (css L227, line-height normal).
const VERSION_FONT: f32 = 14.0;
const VERSION_LINE: f32 = 17.0;
/// 탭 호버 배율과 시간 (css L506-507).
const TAB_HOVER: f32 = 1.04;
const TAB_MS: u64 = 140;
/// 3차 곡선 하나를 나누는 조각 수 (클릭 판정용 윤곽).
const FLATTEN_STEPS: usize = 12;

/// 구름 경로의 점을 무대 좌표로 옮긴다. viewBox 496x330을 1091x733으로 늘리고 좌우를 뒤집는다 (main.js L1582).
pub fn cloud_point(x: f32, y: f32) -> (f32, f32) {
    let r = layout::SETTINGS_CLOUD_RECT;
    let (vw, vh) = layout::SETTINGS_CLOUD_VIEWBOX;
    (r.x + (vw - x) * r.w / vw, r.y + y * r.h / vh)
}

fn cloud_segs() -> &'static [Seg] {
    static SEGS: OnceLock<Vec<Seg>> = OnceLock::new();
    SEGS.get_or_init(|| svgpath::parse(sky::CLOUD_PATH))
}

/// 설정 구름의 윤곽을 무대 좌표의 다각형으로 편다.
pub fn cloud_outline() -> &'static [(f32, f32)] {
    static OUTLINE: OnceLock<Vec<(f32, f32)>> = OnceLock::new();
    OUTLINE.get_or_init(|| {
        let mut out = Vec::new();
        let mut at = (0.0f32, 0.0f32);
        for seg in cloud_segs() {
            match *seg {
                Seg::Move(x, y) | Seg::Line(x, y) => {
                    at = (x, y);
                    out.push(cloud_point(x, y));
                }
                Seg::Cubic(v) => {
                    for i in 1..=FLATTEN_STEPS {
                        let t = i as f32 / FLATTEN_STEPS as f32;
                        let m = 1.0 - t;
                        let b = |p0: f32, p1: f32, p2: f32, p3: f32| m * m * m * p0 + 3.0 * m * m * t * p1 + 3.0 * m * t * t * p2 + t * t * t * p3;
                        out.push(cloud_point(b(at.0, v[0], v[2], v[4]), b(at.1, v[1], v[3], v[5])));
                    }
                    at = (v[4], v[5]);
                }
                Seg::Close => {}
            }
        }
        out
    })
}

/// 무대 좌표의 점이 설정 구름 안인지. 구름 밖 가림막을 누르면 닫히는 판정에 쓴다 (main.js L2820).
pub fn in_cloud(x: f32, y: f32) -> bool {
    let poly = cloud_outline();
    let mut inside = false;
    let mut j = poly.len().wrapping_sub(1);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.1 > y) != (b.1 > y) && x < (b.0 - a.0) * (y - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// 구름을 그린다.
fn paint_cloud(window: &mut Window, st: Stage, color: Rgba) {
    let p = |x: f32, y: f32| {
        let (x, y) = cloud_point(x, y);
        point(st.x(x), st.y(y))
    };
    let mut b = PathBuilder::fill();
    for seg in cloud_segs() {
        match *seg {
            Seg::Move(x, y) => b.move_to(p(x, y)),
            Seg::Line(x, y) => b.line_to(p(x, y)),
            Seg::Cubic(v) => b.cubic_bezier_to(p(v[4], v[5]), p(v[0], v[1]), p(v[2], v[3])),
            Seg::Close => b.close(),
        }
    }
    if let Ok(path) = b.build() {
        window.paint_path(path, color);
    }
}

/// 닫기 물방울의 X. viewBox 36x49의 "M12 25 24 37M24 25 12 37", 굵기 4.4 (css L84-85). m은 호버 배율.
fn paint_droplet_x(window: &mut Window, origin: Point<Pixels>, m: f32, color: Rgba) {
    let u = 35.0 / 36.0 * m;
    let p = |x: f32, y: f32| point(origin.x + px(x * u), origin.y + px(0.5 * (49.0 * m - 49.0 * u) + y * u));
    for (a, b) in [((12.0, 25.0), (24.0, 37.0)), ((24.0, 25.0), (12.0, 37.0))] {
        let mut path = PathBuilder::stroke(px(4.4 * u));
        path.move_to(p(a.0, a.1));
        path.line_to(p(b.0, b.1));
        if let Ok(path) = path.build() {
            window.paint_path(path, color);
        }
    }
}

/// 탭 버튼과 내용이 함께 보는 모습.
#[derive(Clone, Copy)]
struct Look {
    theme: Theme,
    tab: SettingsTab,
}

/// 설정 화면. 소유 화면이 다른 화면 위에 그리고, `Close`를 받으면 버린다.
pub struct SettingsPanel {
    look: Rc<Cell<Look>>,
    bodies: Rc<RefCell<[Option<AnyView>; 5]>>,
    tabs: Vec<Entity<Button>>,
    close: Entity<Button>,
    scroll: Entity<ScrollArea>,
    focus: FocusHandle,
    version_tip: TipState,
    version_hovered: bool,
}

impl EventEmitter<SettingsEvent> for SettingsPanel {}

impl SettingsPanel {
    /// 설정 화면을 만들고 키보드 포커스를 가져온다.
    pub fn new(theme: Theme, tab: SettingsTab, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let look = Rc::new(Cell::new(Look { theme, tab }));
        let bodies: Rc<RefCell<[Option<AnyView>; 5]>> = Rc::default();
        let me = cx.weak_entity();

        let (tab_w, tab_h) = (layout::SETTINGS_TABS_BOX.1, layout::SETTINGS_TABS_BOX.2);
        let tabs = SettingsTab::ALL
            .into_iter()
            .map(|id| {
                let (l, me) = (look.clone(), me.clone());
                cx.new(|_| {
                    Button::new(ButtonSpec::centered(tab_w, tab_h, TAB_HOVER, TAB_MS, Unit::Stage), Rc::new(move |f: &Face, _, _| {
                        let Look { theme: t, tab } = l.get();
                        let soft = rgba(t.pal.hl_soft);
                        // 고른 탭은 강조색과 굵은 글씨, 나머지는 호버할 때만 옅은 강조색이 된다 (css L158-160, L512).
                        let (bg, fg, weight) = if tab == id {
                            (t.hl, t.on_accent, FontWeight::BOLD)
                        } else {
                            let v = hover_progress(f.scale, TAB_HOVER);
                            (lerp_rgba(Rgba { a: 0.0, ..soft }, soft, v), lerp_rgba(t.hl_text_soft, t.on_accent, v), FontWeight::NORMAL)
                        };
                        div().size_full().px(px(10.0 * f.u)).flex().items_center().rounded(px(9.0 * f.u)).bg(bg).text_color(fg)
                            .font_family(FONT).font_weight(weight).text_size(px(layout::SETTINGS_TAB_FONT * f.u)).line_height(px(layout::SETTINGS_TAB_FONT * f.u * 1.2))
                            .child(id.label()).into_any_element()
                    }))
                    .on_click(move |_, cx| {
                        let _ = me.update(cx, |this, cx| this.set_tab(id, cx));
                    })
                })
            })
            .collect();

        // 닫기 물방울. 홈의 설정 물방울과 같은 자리, 같은 크기다 (css L78).
        let (l, closer) = (look.clone(), me.clone());
        let close = cx.new(|_| {
            Button::new(ButtonSpec::centered(35.0, 49.0, 1.08, 140, Unit::Fixed), Rc::new(move |f: &Face, _, _| {
                let (t, m, hovered) = (l.get().theme, f.u, f.hovered);
                canvas(|_, _, _| (), move |b, _, window, _| {
                    home::droplet(window, &t, b.origin, m);
                    paint_droplet_x(window, b.origin, m, if hovered { rgba(t.pal.hl_text_dark) } else { t.hl_text });
                })
                .size_full()
                .into_any_element()
            }))
            .on_click(move |_, cx| {
                let _ = closer.update(cx, |_, cx| cx.emit(SettingsEvent::Close));
            })
        });

        let (l, b) = (look.clone(), bodies.clone());
        let content = Rc::new(move |window: &mut Window, _: &mut App| {
            let k = Unit::Stage.k(window);
            let Look { theme: t, tab } = l.get();
            let inner = div().relative().w(px(layout::SETTINGS_INNER_WIDTH * k));
            match b.borrow()[tab.index()].clone() {
                Some(body) => inner.child(body).into_any_element(),
                // 내용이 아직 없는 탭은 제목만 그린다.
                None => inner
                    .h(px((layout::HEADING_TOP + layout::HEADING_LINE + layout::SETTINGS_BOTTOM_PAD) * k))
                    .child(
                        div().absolute().left(px(layout::HEADING_LEFT * k)).top(px(layout::HEADING_TOP * k))
                            .font_family(FONT).font_weight(FontWeight::BOLD).text_color(t.hl_text)
                            .text_size(px(layout::HEADING_FONT * k)).line_height(px(layout::HEADING_LINE * k))
                            .child(tab.heading()),
                    )
                    .into_any_element(),
            }
        });
        let scroll = cx.new(|_| ScrollArea::new(ScrollSpec::SETTINGS, theme, content).with_fade(rgba(theme.pal.settings_cloud_fill)));

        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self { look, bodies, tabs, close, scroll, focus, version_tip: TipState::hover(), version_hovered: false }
    }

    /// 지금 탭.
    pub fn tab(&self) -> SettingsTab {
        self.look.get().tab
    }

    /// 내용 스크롤 영역. 탭 내용이 드롭다운의 기준 영역(`viewport`)을 얻을 때 쓴다.
    pub fn scroll(&self) -> &Entity<ScrollArea> {
        &self.scroll
    }

    /// 탭을 바꾸고 내용을 맨 위로 되돌린다 (main.js L2751).
    pub fn set_tab(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        let mut look = self.look.get();
        if look.tab == tab {
            return;
        }
        look.tab = tab;
        self.look.set(look);
        self.scroll.update(cx, |s, cx| s.reset(cx));
        cx.notify();
    }

    /// 탭의 내용을 끼운다. 내용은 폭 550, 높이는 가장 아래 요소 + 25(`SETTINGS_BOTTOM_PAD`)인 상자를 그려야 한다.
    pub fn set_body(&mut self, tab: SettingsTab, body: AnyView, cx: &mut Context<Self>) {
        self.bodies.borrow_mut()[tab.index()] = Some(body);
        self.scroll.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    /// 테마를 바꾼다. 탭 내용의 테마는 내용이 스스로 맡는다.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        let mut look = self.look.get();
        look.theme = theme;
        self.look.set(look);
        self.scroll.update(cx, |s, cx| s.set_theme(theme, Some(rgba(theme.pal.settings_cloud_fill)), cx));
        cx.notify();
    }
}

impl Render for SettingsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.look.get().theme;
        let st = Stage::fit(window.viewport_size());
        let now = Instant::now();
        self.version_tip.tick(now);
        if self.version_tip.running(now) {
            window.request_animation_frame();
        }
        let fill = rgba(t.pal.settings_cloud_fill);
        let cloud = canvas(|_, _, _| (), move |_, _, window, _| paint_cloud(window, st, fill)).absolute().top_0().left_0().size_full();

        let (tabs_left, _, _) = layout::SETTINGS_TABS_BOX;
        let content = layout::SETTINGS_CONTENT_RECT;
        let (v_left, v_top, v_w) = layout::VERSION_BOX;
        let version_color = if self.version_hovered { t.hl_text } else { rgba(t.pal.muted_note) };
        let tip_style = TipStyle::hl(&t).place(Side::Above, Align::End, 8.0).font(15.0);
        let version_tip = tip(
            &self.version_tip,
            &tip_style,
            "변경사항 확인",
            (v_w * st.k, VERSION_LINE * st.k),
            st.k,
            now,
        );
        let version = div()
            .id("version")
            .absolute()
            .left(st.x(v_left))
            .top(st.y(v_top))
            .w(st.s(v_w))
            .h(st.s(VERSION_LINE))
            .flex()
            .justify_end()
            .items_center()
            .cursor_pointer()
            .font_family(FONT)
            .text_size(st.s(VERSION_FONT))
            .line_height(st.s(VERSION_LINE))
            .text_color(version_color)
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.version_hovered = *hovered;
                this.version_tip.set_visible(*hovered, Instant::now());
                cx.notify();
            }))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::OpenChangelog)))
            .child(env!("CARGO_PKG_VERSION"))
            .child(version_tip);

        let mut root = div()
            .id("settings")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .overflow_hidden()
            .bg(rgba(t.pal.scrim_settings))
            // 뒤 화면이 호버·클릭을 받지 못하게 막는다.
            .occlude()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|_, ev: &KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    cx.emit(SettingsEvent::Close);
                    cx.stop_propagation();
                }
            }))
            // 구름 밖 가림막을 누르면 닫는다. 구름 안의 빈 곳은 닫지 않는다.
            .on_mouse_down(MouseButton::Left, cx.listener(move |_, ev: &MouseDownEvent, _, cx| {
                let (x, y) = ((f32::from(ev.position.x) - st.ox) / st.k, (f32::from(ev.position.y) - st.oy) / st.k);
                if !in_cloud(x, y) {
                    cx.emit(SettingsEvent::Close);
                }
            }))
            .child(cloud);
        // 탭은 첫 탭 자리에서 아래로 쌓는다. 간격은 원본의 top 차이(46)에서 버튼 높이를 뺀 값이다.
        let tops = layout::SETTINGS_TAB_TOPS;
        let tab_gap = tops[1] - tops[0] - layout::SETTINGS_TABS_BOX.2;
        root = root.child(div().absolute().left(st.x(tabs_left)).top(st.y(tops[0])).flex().flex_col().gap(st.s(tab_gap)).children(self.tabs.iter().cloned()));
        root.child(div().absolute().left(st.x(content.x)).top(st.y(content.y)).w(st.s(content.w)).h(st.s(content.h)).child(self.scroll.clone()))
            .child(version)
            .child(div().absolute().right(px(18.0)).top(px(16.0)).child(self.close.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::{cloud_outline, cloud_point, in_cloud, SettingsTab};
    use cloudroom_logic::layout;

    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-3, "{a} != {b}");
    }

    #[core::prelude::v1::test]
    fn cloud_is_stretched_and_mirrored() {
        // viewBox의 왼쪽 위는 구름 상자의 오른쪽 위로 간다.
        let (x, y) = cloud_point(0.0, 0.0);
        near(x, 15.0 + 1091.0);
        near(y, -35.0);
        let (x, y) = cloud_point(496.0, 330.0);
        near(x, 15.0);
        near(y, -35.0 + 733.0);
    }

    #[core::prelude::v1::test]
    fn controls_sit_inside_the_cloud() {
        assert!(cloud_outline().len() > 50);
        let c = layout::SETTINGS_CONTENT_RECT;
        // 내용 영역 가운데와 탭, 버전 글자는 구름 안이다.
        assert!(in_cloud(c.x + c.w / 2.0, c.y + c.h / 2.0));
        for top in layout::SETTINGS_TAB_TOPS {
            assert!(in_cloud(layout::SETTINGS_TABS_BOX.0 + 10.0, top + 18.0));
        }
        assert!(in_cloud(layout::VERSION_BOX.0 + layout::VERSION_BOX.2 - 5.0, layout::VERSION_BOX.1 + 8.0));
    }

    #[core::prelude::v1::test]
    fn corners_of_the_stage_are_outside() {
        assert!(!in_cloud(5.0, 5.0));
        assert!(!in_cloud(5.0, 400.0));
        // 닫기 물방울 근처(오른쪽 위)도 구름 밖이다.
        assert!(!in_cloud(915.0, 40.0));
    }

    #[core::prelude::v1::test]
    fn tabs_keep_menu_order() {
        let labels: Vec<_> = SettingsTab::ALL.iter().map(|t| t.label()).collect();
        assert_eq!(labels, ["소리", "디스플레이", "알림", "시스템", "계정"]);
        assert_eq!(SettingsTab::Account.index(), 4);
        assert_eq!(SettingsTab::default(), SettingsTab::Sound);
    }
}
