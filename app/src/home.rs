//! 홈 화면(구름 띄우기 / 구름 찾기). style.css의 .greeting, .create-cloud, .find-title, .code-entry, .search-button 좌표를 그대로 옮겼다.
use crate::ui::anim::{Easing, Transition};
use crate::ui::button::{Button, ButtonSpec, Face, Unit};
use crate::ui::field::{FieldColors, FieldEvent, FieldSpec, TextField};
use crate::{sky, theme::Theme};
use cloudroom_logic::{fields, layout};
use gpui_kit::*;
use std::{cell::Cell, rc::Rc, time::Instant};

/// style.css 글꼴 순서에서 플랫폼에 맞는 것. macOS는 Apple SD Gothic Neo, 윈도우는 Malgun Gothic.
pub const FONT: &str = if cfg!(target_os = "macos") { "Apple SD Gothic Neo" } else { "Malgun Gothic" };

/// 설계 좌표(951x692)를 창 좌표로 바꾸는 배율과 위치. 창을 덮도록 가로세로 비율을 지킨 채 커진다.
#[derive(Clone, Copy)]
pub struct Stage { pub k: f32, pub ox: f32, pub oy: f32 }

impl Stage {
    pub fn fit(size: Size<Pixels>) -> Self {
        let s = layout::Stage::fit(f32::from(size.width), f32::from(size.height));
        Self { k: s.k, ox: s.ox, oy: s.oy }
    }
    pub fn x(&self, v: f32) -> Pixels { px(self.ox + v * self.k) }
    pub fn y(&self, v: f32) -> Pixels { px(self.oy + v * self.k) }
    pub fn s(&self, v: f32) -> Pixels { px(v * self.k) }
}

fn greeting() -> &'static str {
    let hour = chrono_hour();
    if (5..12).contains(&hour) { "좋은 아침이에요" } else if (12..18).contains(&hour) { "좋은 오후예요" } else if (18..22).contains(&hour) { "좋은 저녁이에요" } else { "좋은 밤이에요" }
}

fn chrono_hour() -> u32 {
    use std::time::{SystemTime, UNIX_EPOCH};
    // 로컬 시각이 필요하다. 윈도우 API 없이 쓰기 위해 core의 chrono 대신 간단히 계산하지 않고 환경의 오프셋을 쓴다.
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let offset = cloudroom_core::local_utc_offset_seconds();
    (((secs + offset).rem_euclid(86400)) / 3600) as u32
}

/// stroke 아이콘(viewBox 44 기준) 그리기.
fn icon(window: &mut Window, origin: Point<Pixels>, size: f32, width: f32, color: Rgba, shapes: &[&[(f32, f32)]]) {
    let u = size / 44.0;
    for poly in shapes {
        let mut b = PathBuilder::stroke(px(width * u));
        for (i, (x, y)) in poly.iter().enumerate() {
            let p = point(origin.x + px(x * u), origin.y + px(y * u));
            if i == 0 { b.move_to(p) } else { b.line_to(p) }
        }
        if let Ok(path) = b.build() { window.paint_path(path, color); }
    }
}

fn circle(window: &mut Window, origin: Point<Pixels>, size: f32, width: f32, color: Rgba, cx: f32, cy: f32, r: f32) {
    let u = size / 44.0;
    let mut b = PathBuilder::stroke(px(width * u));
    let n = 48;
    for i in 0..=n {
        let a = i as f32 / n as f32 * std::f32::consts::TAU;
        let p = point(origin.x + px((cx + r * a.cos()) * u), origin.y + px((cy + r * a.sin()) * u));
        if i == 0 { b.move_to(p) } else { b.line_to(p) }
    }
    b.close();
    if let Ok(path) = b.build() { window.paint_path(path, color); }
}

/// 설정 물방울. CSS에서 35x49 고정 크기라 스테이지 배율을 따르지 않는다. viewBox 36x49를 meet로 맞춘다. m은 호버 배율.
pub fn droplet(window: &mut Window, theme: &Theme, origin: Point<Pixels>, m: f32) {
    let u = 35.0 / 36.0 * m;
    let p = |x: f32, y: f32| point(origin.x + px(x * u), origin.y + px(0.5 * (49.0 * m - 49.0 * u) + y * u));
    let mut b = PathBuilder::fill();
    b.move_to(p(18.0, 1.0));
    b.cubic_bezier_to(p(2.0, 31.0), p(13.0, 10.0), p(2.0, 20.0));
    b.cubic_bezier_to(p(18.0, 47.0), p(2.0, 39.84), p(9.16, 47.0));
    b.cubic_bezier_to(p(34.0, 31.0), p(26.84, 47.0), p(34.0, 39.84));
    b.cubic_bezier_to(p(18.0, 1.0), p(34.0, 20.0), p(23.0, 10.0));
    b.close();
    if let Ok(path) = b.build() { window.paint_path(path, theme.droplet); }
}

/// 홈에서 사용자가 고른 동작. 받아서 리듀서에 넣는 쪽은 아직 없다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HomeEvent {
    /// 구름 띄우기.
    Create,
    /// 코드로 참가. 입력 원문을 넘긴다.
    Join(String),
    /// 공개된 구름 찾기.
    Find,
    /// 설정 열기.
    OpenSettings,
}

/// 코드 입력 상자(.code-entry)의 설계 좌표.
const ENTRY: layout::Rect = layout::Rect { x: 469.0, y: 522.0, w: 279.0, h: 80.0 };
/// 구름 띄우기 버튼의 클릭 상자(.cloud-hit) 크기.
const CREATE_HIT: (f32, f32) = (500.0, 330.0);
/// .create-cloud 상자의 위치(스테이지 좌표).
const CREATE_BOX: (f32, f32) = (0.0, 318.0);

pub struct Home {
    look: Rc<Cell<Theme>>,
    nickname: String,
    create: Entity<Button>,
    enter: Entity<Button>,
    search: Entity<Button>,
    settings: Entity<Button>,
    code: Entity<TextField>,
    /// 코드 입력에 포커스가 있을 때의 배율(.code-entry:focus-within).
    entry_scale: Transition,
}

impl EventEmitter<HomeEvent> for Home {}

fn field_colors(t: &Theme) -> FieldColors {
    let mut selection: Hsla = t.code_input.into();
    selection.a = 0.35;
    FieldColors { text: t.code_input.into(), placeholder: t.home_idle_fg.into(), caret: t.code_input.into(), selection }
}

impl Home {
    pub fn new(theme: Theme, nickname: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let look = Rc::new(Cell::new(theme));
        let me = cx.weak_entity();
        let emit = move |ev: HomeEvent| {
            let me = me.clone();
            move |_: &mut Window, cx: &mut App| { let _ = me.update(cx, |_, cx| cx.emit(ev.clone())); }
        };
        // 구름 띄우기: 작은 구름 그림과 글자가 함께 커진다. 클릭 상자는 구름을 감싸는 사각형이다.
        let cloud = layout::CLOUD_ART_CLOUDS[0];
        let cloud_at = (layout::CLOUD_ART_LEFT + layout::CLOUD_ART_CLOUD_X, layout::CLOUD_ART_TOP + cloud.y);
        let label_at = (CREATE_BOX.0 - cloud_at.0, CREATE_BOX.1 - cloud_at.1);
        let create_spec = ButtonSpec { w: CREATE_HIT.0, h: CREATE_HIT.1, origin: (label_at.0 + 182.0, label_at.1 - 58.0), hover_scale: 1.03, ms: 160, easing: Easing::EASE, unit: Unit::Stage };
        let l = look.clone();
        let create = cx.new(|_| Button::new(create_spec, Rc::new(move |f: &Face, _, _| {
            let (t, u) = (l.get(), f.u);
            div().size_full().relative()
                .child(canvas(|_, _, _| (), move |b, _, window, _| {
                    sky::paint_cloud(window, &t, f32::from(b.origin.x), f32::from(b.origin.y), u, u * cloud.scale, cloud.shadow_alpha, cloud.sigma);
                }).absolute().size_full())
                .child(div().absolute().left(px(label_at.0 * u)).top(px(label_at.1 * u)).w(px(458.0 * u)).h(px(110.0 * u)).flex().items_center().justify_center()
                    .font_family(FONT).text_size(px(44.0 * u)).text_color(t.hl_text).child("구름 띄우기"))
                .into_any_element()
        })).on_click(emit(HomeEvent::Create)));
        // 참가 버튼: 커지지 않고 호버 때 배경과 색만 바뀐다.
        let l = look.clone();
        let enter = cx.new(|_| Button::new(ButtonSpec::centered(52.0, 60.0, 1.0, 0, Unit::Stage), Rc::new(move |f: &Face, _, _| {
            let (t, u) = (l.get(), f.u);
            let color = if f.hovered { t.enter_hover_fg } else { t.home_idle_fg };
            let arrow: &'static [&'static [(f32, f32)]] = &[&[(10.0, 22.0), (33.0, 22.0)], &[(23.0, 11.0), (34.0, 22.0), (23.0, 33.0)]];
            let mut face = div().size_full().rounded(px(13.0 * u));
            if f.hovered { face = face.bg(t.enter_hover_bg); }
            face.child(canvas(|_, _, _| (), move |b, _, window, _| icon(window, point(b.origin.x + px(10.0 * u), b.origin.y + px(14.0 * u)), 32.0 * u, 3.0, color, arrow)).size_full())
                .into_any_element()
        })));
        // 찾기 버튼.
        let l = look.clone();
        let search = cx.new(|_| Button::new(ButtonSpec::centered(92.0, 80.0, 1.05, 140, Unit::Stage), Rc::new(move |f: &Face, _, _| {
            let (t, u) = (l.get(), f.u);
            let (bg, color) = if f.hovered { (t.hl_dark, t.on_accent) } else { (t.entry, t.home_idle_fg) };
            let lens: &'static [&'static [(f32, f32)]] = &[&[(27.5, 27.5), (37.0, 37.0)]];
            div().size_full().rounded(px(18.0 * u)).bg(bg)
                .child(canvas(|_, _, _| (), move |b, _, window, _| {
                    let origin = point(b.origin.x + px(25.0 * u), b.origin.y + px(19.0 * u));
                    circle(window, origin, 42.0 * u, 3.2, color, 19.0, 19.0, 11.0);
                    icon(window, origin, 42.0 * u, 3.2, color, lens);
                }).size_full())
                .into_any_element()
        })).on_click(emit(HomeEvent::Find)));
        // 설정 물방울. 고정 크기다.
        let l = look.clone();
        let settings = cx.new(|_| Button::new(ButtonSpec::centered(35.0, 49.0, 1.08, 140, Unit::Fixed), Rc::new(move |f: &Face, _, _| {
            let (t, m) = (l.get(), f.u);
            canvas(|_, _, _| (), move |b, _, window, _| droplet(window, &t, b.origin, m)).size_full().into_any_element()
        })).on_click(emit(HomeEvent::OpenSettings)));
        // 코드 입력: 대문자로 바꾸고 6자에서 자른다.
        let spec = FieldSpec::new("코드 입력").normalize(|s| fields::clamp_utf16(&fields::normalize_room_code(s), fields::ROOM_CODE_LEN).to_string());
        let code = cx.new(|cx| TextField::new(spec, window, cx));
        code.update(cx, |c, cx| c.set_colors(field_colors(&theme), cx));
        cx.subscribe(&code, |this, code, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit => { let text = code.read(cx).value(cx); cx.emit(HomeEvent::Join(text)); }
            FieldEvent::Focused => this.set_entry_focus(true, cx),
            FieldEvent::Blurred => this.set_entry_focus(false, cx),
            FieldEvent::Changed(_) => cx.notify(),
        })
        .detach();
        let (me, field) = (cx.weak_entity(), code.clone());
        enter.update(cx, |b, cx| b.set_on_click(move |_, cx| {
            let text = field.read(cx).value(cx);
            let _ = me.update(cx, |_, cx| cx.emit(HomeEvent::Join(text)));
        }, cx));
        Self { look, nickname, create, enter, search, settings, code, entry_scale: Transition::new(1.0, 150, Easing::EASE) }
    }

    /// 코드 입력 칸. 예제와 시험에서 글자를 넣어 볼 때 쓴다.
    pub fn code_field(&self) -> &Entity<TextField> {
        &self.code
    }

    /// 테마와 별명을 바꾼다.
    pub fn set_look(&mut self, theme: Theme, nickname: String, cx: &mut Context<Self>) {
        self.look.set(theme);
        self.nickname = nickname;
        self.code.update(cx, |c, cx| c.set_colors(field_colors(&theme), cx));
        cx.notify();
    }

    fn set_entry_focus(&mut self, focused: bool, cx: &mut Context<Self>) {
        if self.entry_scale.set(if focused { 1.012 } else { 1.0 }, Instant::now()) { cx.notify(); }
    }
}

impl Render for Home {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.look.get();
        let st = Stage::fit(window.viewport_size());
        let now = Instant::now();
        let f = self.entry_scale.value(now);
        if self.entry_scale.running(now) { window.request_animation_frame(); }
        // 코드 입력 상자 안의 점을 상자 가운데 기준으로 f배 한다.
        let (ecx, ecy) = (ENTRY.x + ENTRY.w / 2.0, ENTRY.y + ENTRY.h / 2.0);
        let ex = |x: f32| st.x(ecx + (ENTRY.x + x - ecx) * f);
        let ey = |y: f32| st.y(ecy + (ENTRY.y + y - ecy) * f);
        let text = |v: &str, size: f32, color: Rgba| div().font_family(FONT).text_size(st.s(size)).text_color(color).child(v.to_owned());
        let sky_layer = canvas(|_, _, _| (), move |_, _, window, _| {
            // 홈 배경 캔버스의 큰 구름. 작은 구름은 구름 띄우기 버튼이 그린다.
            for c in layout::HOME_BACKGROUND_CANVAS_CLOUDS {
                sky::paint_cloud(window, &t, st.ox + c.x * st.k, st.oy + c.y * st.k, st.k, st.k * c.scale, c.shadow_alpha, c.sigma);
            }
        }).absolute().size_full();
        let cloud = layout::CLOUD_ART_CLOUDS[0];
        let entry = div().absolute().left(ex(0.0)).top(ey(0.0)).w(st.s(ENTRY.w * f)).h(st.s(ENTRY.h * f)).rounded(st.s(18.0 * f)).bg(t.entry);
        // 안내 문구는 26px, 입력한 글자는 34px이다.
        let empty = self.code.read(cx).value(cx).is_empty();
        let code_size = if empty { 26.0 } else { 34.0 };
        // 브라우저는 안내 문구를 34px 글줄의 기준선에 맞추므로 조금 내려 그린다.
        let code_drop = if empty { 6.0 } else { 0.0 };
        let code = div().absolute().left(ex(18.0)).top(ey(10.0)).w(st.s(205.0 * f)).h(st.s(60.0 * f)).pt(st.s(code_drop * f)).flex().items_center()
            .font_family(FONT).text_size(st.s(code_size * f)).line_height(st.s(code_size * f * 1.2)).child(self.code.clone());
        div().size_full().relative().overflow_hidden().bg(t.sky)
            .child(sky_layer)
            .child(div().absolute().left(st.x(440.0)).top(st.y(108.0)).w(st.s(420.0)).flex().flex_col().items_center().gap(st.s(13.0))
                .child(text(greeting(), 44.0, t.greeting).line_height(st.s(44.0)))
                .child(text(&format!("{} 님!", self.nickname), 44.0, t.greeting).line_height(st.s(44.0))))
            .child(div().absolute().left(st.x(layout::CLOUD_ART_LEFT + layout::CLOUD_ART_CLOUD_X)).top(st.y(layout::CLOUD_ART_TOP + cloud.y)).child(self.create.clone()))
            .child(div().absolute().left(st.x(470.0)).top(st.y(452.0)).h(st.s(60.0)).flex().items_center().child(text("구름 찾기", 40.0, t.hl_text)))
            .child(entry)
            .child(code)
            .child(div().absolute().left(ex(221.0)).top(ey(10.0)).child(self.enter.clone()))
            .child(div().absolute().left(st.x(759.0)).top(st.y(522.0)).child(self.search.clone()))
            .child(div().absolute().right(px(18.0)).top(px(16.0)).child(self.settings.clone()))
    }
}
