//! 계정 입력 단계 카드(가입·로그인·사용자명·별명). main.js promptMarkup()과 style.css의 .setup-* 규칙을 옮겼다.
//! 화면은 `PromptView`와 테마의 함수이고, 사용자의 동작만 `PromptEvent`로 알린다.
use crate::home::{Stage, FONT};
use crate::theme::{self, Theme, ThemeId};
use crate::ui::button::{Button, ButtonSpec, Face, FaceFn, Unit};
use crate::ui::field::{FieldColors, FieldEvent, FieldSpec, TextField};
use crate::sky;
use cloudroom_logic::account::PromptView;
use cloudroom_logic::layout;
use gpui_kit::*;
use std::{cell::Cell, rc::Rc};

/// 글줄 높이 배율. 기준 화면의 `line-height: normal`이 약 1.15였다.
const LH: f32 = 1.15;
/// 카드 가로(.setup-card, 최종 규칙 min(440px, 78%)).
const CARD_W: f32 = 440.0;
/// 보조 버튼 글자 크기와 좌우·상하 안쪽 여백(.setup-extra).
const PILL_FONT: f32 = 15.0;
const PILL_PAD_X: f32 = 16.0;
const PILL_PAD_Y: f32 = 8.0;

/// 카드에서 사용자가 한 동작. 받는 쪽이 리듀서 입력으로 바꾼다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptEvent {
    /// 입력칸 값이 바뀜(정규화 전 원문).
    Typed(String),
    /// 입력칸에서 Enter.
    Enter,
    /// 다음 버튼.
    Submit,
    /// "← 돌아가기".
    Back,
    /// 아래 링크.
    Link,
    /// 오른쪽 첫 버튼.
    Extra,
    /// 오른쪽 둘째 버튼.
    Extra2,
    /// 눈 아이콘.
    ToggleEye,
}

/// 버튼 얼굴이 읽는 현재 모습.
#[derive(Clone, Copy)]
struct Look {
    theme: Theme,
    /// 비밀번호가 보이는 중(눈에 사선).
    eye_shown: bool,
    /// 다음 버튼이 켜진 모습(.active).
    active: bool,
    /// 잠금(버튼 disabled, opacity .6).
    locked: bool,
}

/// 계정 입력 카드 엔티티.
pub struct PromptCard {
    look: Rc<Cell<Look>>,
    view: Option<PromptView>,
    field: Entity<TextField>,
    submit: Entity<Button>,
    eye: Entity<Button>,
    back: Entity<Button>,
    extra: Option<(String, Entity<Button>)>,
    extra2: Option<(String, Entity<Button>)>,
    link: Option<(String, Entity<Button>)>,
}

impl EventEmitter<PromptEvent> for PromptCard {}

/// 가림막 없는 입력칸 색.
fn field_colors(t: &Theme) -> FieldColors {
    let mut selection: Hsla = t.hl_text.into();
    selection.a = 0.35;
    FieldColors { text: t.hl_text.into(), placeholder: t.hl_text_soft.into(), caret: t.hl_text.into(), selection }
}

/// 두 색을 t(0..1)만큼 섞는다.
fn lerp(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    Rgba { r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t, a: a.a + (b.a - a.a) * t }
}

/// 보조 버튼 크기(설계 단위). 글자 너비 + 좌우 16, 글줄 + 상하 8.
pub fn pill_size(text_w: f32) -> (f32, f32) {
    (text_w + 2.0 * PILL_PAD_X, PILL_FONT * LH + 2.0 * PILL_PAD_Y)
}

/// 호버 배율(1..hover)을 색 전환 진행도로 바꾼다. 배경 전환(.15s)이 배율 전환(.14s)과 거의 같아 배율을 따라간다.
pub fn hover_progress(scale: f32, hover: f32) -> f32 {
    if hover <= 1.0 { 0.0 } else { ((scale - 1.0) / (hover - 1.0)).clamp(0.0, 1.0) }
}

/// 글자 너비를 잰다(설계 단위 글자 크기 기준).
fn measure(window: &Window, text: &str, size: f32) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let run = TextRun { len: text.len(), font: font(FONT), color: black(), background_color: None, underline: None, strikethrough: None };
    f32::from(window.text_system().shape_line(text.to_owned().into(), px(size), &[run], None).width)
}

/// 선 아이콘. 점은 viewBox 안 좌표이고 s는 viewBox 한 변이 차지하는 창 픽셀 / viewBox 한 변.
fn stroke_poly(window: &mut Window, origin: Point<Pixels>, s: f32, width: f32, color: Rgba, pts: &[(f32, f32)]) {
    let mut b = PathBuilder::stroke(px(width * s));
    for (i, (x, y)) in pts.iter().enumerate() {
        let p = point(origin.x + px(x * s), origin.y + px(y * s));
        if i == 0 { b.move_to(p) } else { b.line_to(p) }
    }
    if let Ok(path) = b.build() { window.paint_path(path, color); }
}

/// 다음 화살표(viewBox 44, 선 3). size는 창 픽셀.
fn arrow(window: &mut Window, origin: Point<Pixels>, size: f32, color: Rgba) {
    let s = size / 44.0;
    stroke_poly(window, origin, s, 3.0, color, &[(10.0, 22.0), (33.0, 22.0)]);
    stroke_poly(window, origin, s, 3.0, color, &[(23.0, 11.0), (34.0, 22.0), (23.0, 33.0)]);
}

/// 눈 아이콘(viewBox 24, 선 2). slash가 true면 사선을 더한다. size는 창 픽셀.
fn eye(window: &mut Window, origin: Point<Pixels>, size: f32, color: Rgba, slash: bool) {
    let s = size / 24.0;
    let p = |x: f32, y: f32| point(origin.x + px(x * s), origin.y + px(y * s));
    let mut b = PathBuilder::stroke(px(2.0 * s));
    b.move_to(p(2.0, 12.0));
    b.cubic_bezier_to(p(12.0, 5.0), p(2.0, 12.0), p(5.6, 5.0));
    b.cubic_bezier_to(p(22.0, 12.0), p(18.4, 5.0), p(22.0, 12.0));
    b.cubic_bezier_to(p(12.0, 19.0), p(22.0, 12.0), p(18.4, 19.0));
    b.cubic_bezier_to(p(2.0, 12.0), p(5.6, 19.0), p(2.0, 12.0));
    b.close();
    if let Ok(path) = b.build() { window.paint_path(path, color); }
    // 눈동자: 중심 (12,12) 반지름 3.
    let mut c = PathBuilder::stroke(px(2.0 * s));
    for i in 0..=32 {
        let a = i as f32 / 32.0 * std::f32::consts::TAU;
        let q = p(12.0 + 3.0 * a.cos(), 12.0 + 3.0 * a.sin());
        if i == 0 { c.move_to(q) } else { c.line_to(q) }
    }
    c.close();
    if let Ok(path) = c.build() { window.paint_path(path, color); }
    if slash { stroke_poly(window, origin, s, 2.0, color, &[(4.0, 4.0), (20.0, 20.0)]); }
}

/// 보조 버튼 얼굴(.setup-extra, .setup-link): 호버하면 hl-dark 배경.
fn pill_face(look: Rc<Cell<Look>>, label: String) -> FaceFn {
    Rc::new(move |f: &Face, _, _| {
        let t = look.get().theme;
        let bg = lerp(t.hl, t.hl_dark, hover_progress(f.scale, 1.03));
        div().size_full().flex().items_center().justify_center().rounded(px(10.0 * f.u)).bg(bg).text_color(t.on_accent)
            .font_family(FONT).text_size(px(PILL_FONT * f.u)).line_height(px(PILL_FONT * f.u * LH)).child(label.clone()).into_any_element()
    })
}

impl PromptCard {
    /// 카드를 만든다. `set_view`를 부르기 전에는 빈 하늘만 보인다.
    pub fn new(theme: Theme, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let look = Rc::new(Cell::new(Look { theme, eye_shown: false, active: false, locked: false }));
        let me = cx.weak_entity();
        let emit = move |ev: PromptEvent| {
            let me = me.clone();
            move |_: &mut Window, cx: &mut App| { let _ = me.update(cx, |_, cx| cx.emit(ev.clone())); }
        };
        // 다음 버튼: 켜지면 hl 배경, 호버하면 hl-dark. 커지지 않는다. 잠기면 opacity .6.
        let l = look.clone();
        let submit = cx.new(|_| Button::new(ButtonSpec::centered(44.0, 44.0, 1.0, 0, Unit::Stage), Rc::new(move |f: &Face, _, _| {
            let (lk, u) = (l.get(), f.u);
            let t = lk.theme;
            let (mut bg, mut fg) = if lk.active { (if f.hovered { t.hl_dark } else { t.hl }, t.on_accent) } else { (Rgba { a: 0.0, ..t.hl }, t.hl_text_soft) };
            if lk.locked { bg.a *= 0.6; fg.a *= 0.6; }
            div().size_full().rounded(px(13.0 * u)).bg(bg)
                .child(canvas(|_, _, _| (), move |b, _, window, _| arrow(window, point(b.origin.x + px(7.0 * u), b.origin.y + px(7.0 * u)), 30.0 * u, fg)).size_full())
                .into_any_element()
        })).on_click(emit(PromptEvent::Submit)));
        // 눈 버튼: 호버하면 hl-pale-2 배경.
        let l = look.clone();
        let eye_btn = cx.new(|_| Button::new(ButtonSpec::centered(36.0, 36.0, 1.0, 0, Unit::Stage), Rc::new(move |f: &Face, _, _| {
            let (lk, u) = (l.get(), f.u);
            let t = lk.theme;
            let mut face = div().size_full().rounded(px(10.0 * u));
            if f.hovered { face = face.bg(theme::rgba(t.pal.hl_pale_2)); }
            let (color, shown) = (t.hl_text, lk.eye_shown);
            face.child(canvas(|_, _, _| (), move |b, _, window, _| eye(window, point(b.origin.x + px(7.0 * u), b.origin.y + px(7.0 * u)), 22.0 * u, color, shown)).size_full())
                .into_any_element()
        })).on_click(emit(PromptEvent::ToggleEye)));
        let back_w = pill_size(measure(window, "← 돌아가기", PILL_FONT));
        let back = cx.new(|_| Button::new(ButtonSpec::centered(back_w.0, back_w.1, 1.03, 140, Unit::Stage), pill_face(look.clone(), "← 돌아가기".into())).on_click(emit(PromptEvent::Back)));
        // 입력칸은 카드 수명 동안 하나다. 정규화는 리듀서가 한다.
        let field = cx.new(|cx| TextField::new(FieldSpec::new(""), window, cx));
        field.update(cx, |f, cx| f.set_colors(field_colors(&theme), cx));
        cx.subscribe(&field, |_, _, ev: &FieldEvent, cx| match ev {
            FieldEvent::Changed(s) => cx.emit(PromptEvent::Typed(s.clone())),
            FieldEvent::Submit => cx.emit(PromptEvent::Enter),
            _ => cx.notify(),
        })
        .detach();
        Self { look, view: None, field, submit, eye: eye_btn, back, extra: None, extra2: None, link: None }
    }

    /// 보조 버튼 하나를 글자가 바뀐 때만 새로 만든다.
    fn sync_pill(slot: &mut Option<(String, Entity<Button>)>, text: Option<&str>, ev: PromptEvent, look: &Rc<Cell<Look>>, window: &mut Window, cx: &mut Context<Self>) {
        match text {
            None => *slot = None,
            Some(t) if slot.as_ref().map(|(s, _)| s.as_str()) == Some(t) => {}
            Some(t) => {
                let (w, h) = pill_size(measure(window, t, PILL_FONT));
                let me = cx.weak_entity();
                let btn = cx.new(|_| Button::new(ButtonSpec::centered(w, h, 1.03, 140, Unit::Stage), pill_face(look.clone(), t.to_owned())).on_click(move |_, cx| { let _ = me.update(cx, |_, cx| cx.emit(ev.clone())); }));
                *slot = Some((t.to_owned(), btn));
            }
        }
    }

    /// 화면에 보일 값을 통째로 받는다. 입력칸 글자는 조합 중이 아니고 다를 때만 덮어쓴다.
    pub fn set_view(&mut self, view: PromptView, window: &mut Window, cx: &mut Context<Self>) {
        let old = self.view.take();
        let step_changed = old.as_ref().map(|o| o.step) != Some(view.step);
        let mut lk = self.look.get();
        lk.eye_shown = view.eye_visible && !view.masked;
        lk.active = view.submit_enabled;
        lk.locked = view.input_disabled;
        self.look.set(lk);
        let was_disabled = old.as_ref().map(|o| o.input_disabled).unwrap_or(false);
        let (placeholder, masked, enabled, value) = (view.placeholder, view.masked, !view.input_disabled, view.value.clone());
        self.field.update(cx, |f, cx| {
            if step_changed || old.as_ref().map(|o| o.placeholder) != Some(placeholder) { f.set_placeholder(placeholder, window, cx); }
            if step_changed || old.as_ref().map(|o| o.masked) != Some(masked) { f.set_masked(masked, window, cx); }
            f.set_enabled(enabled, cx);
            // 조합 중에 값을 덮어쓰면 IME가 깨지고, 같은 값을 다시 쓰면 캐럿이 끝으로 간다.
            if step_changed || (f.value(cx) != value && !f.is_composing(window, cx)) { f.set_value(&value, window, cx); }
            // showPrompt와 잠금 해제 뒤에는 입력칸에 포커스를 둔다.
            if (step_changed || was_disabled) && enabled { f.focus(window, cx); }
        });
        self.submit.update(cx, |b, cx| b.set_enabled(enabled, cx));
        let look = self.look.clone();
        Self::sync_pill(&mut self.extra, view.extra, PromptEvent::Extra, &look, window, cx);
        Self::sync_pill(&mut self.extra2, view.extra2, PromptEvent::Extra2, &look, window, cx);
        Self::sync_pill(&mut self.link, view.link, PromptEvent::Link, &look, window, cx);
        self.view = Some(view);
        cx.notify();
    }

    /// 테마를 바꾼다.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        let mut lk = self.look.get();
        lk.theme = theme;
        self.look.set(lk);
        self.field.update(cx, |f, cx| f.set_colors(field_colors(&theme), cx));
        cx.notify();
    }

    /// 입력칸에 포커스를 둔다.
    pub fn focus_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |f, cx| f.focus(window, cx));
    }

    /// 입력칸 엔티티. 예제와 시험에서 글자를 넣어 볼 때 쓴다.
    pub fn field(&self) -> &Entity<TextField> {
        &self.field
    }
}

impl Render for PromptCard {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let lk = self.look.get();
        let t = lk.theme;
        let st = Stage::fit(window.viewport_size());
        let u = st.k;
        let sky_layer = canvas(|_, _, _| (), move |_, _, window, _| {
            // 입력 화면 배경: backgroundCanvas의 구름 두 개.
            for c in layout::BACKGROUND_CANVAS_CLOUDS {
                sky::paint_cloud(window, &t, st.ox + c.x * st.k, st.oy + c.y * st.k, st.k, st.k * c.scale, c.shadow_alpha, c.sigma);
            }
        }).absolute().size_full();
        let root = div().size_full().relative().overflow_hidden().bg(t.sky).child(sky_layer);
        let Some(v) = &self.view else { return root };

        let text = |s: String, size: f32| div().font_family(FONT).text_size(px(size * u)).line_height(px(size * u * LH)).child(s);
        let mut card = div().w(px(CARD_W * u)).flex().flex_col().pt(px(28.0 * u)).pb(px(26.0 * u)).px(px(30.0 * u))
            .rounded(px(14.0 * u)).bg(t.surface).shadow(vec![theme::box_shadow(t.pal.card_shadow, u)]).text_color(t.hl_text);
        if !v.heading.is_empty() {
            card = card.child(text(v.heading.to_owned(), 28.0).w_full().flex().justify_center().font_weight(FontWeight::BOLD).mb(px(26.0 * u)));
        }
        if !v.label.is_empty() {
            card = card.child(text(v.label.to_owned(), 17.0).font_weight(FontWeight::BOLD).ml(px(4.0 * u)).mb(px(10.0 * u)));
        }
        // 입력 상자: 접두, 입력칸, 눈, 다음 버튼.
        let mut wrap = div().flex().items_center().min_h(px(68.0 * u)).pl(px(20.0 * u)).pr(px(12.0 * u)).rounded(px(16.0 * u)).bg(theme::rgba(t.pal.hl_pale));
        if let Some(prefix) = v.prefix {
            wrap = wrap.child(text(prefix.to_owned(), 23.0).text_color(t.hl_text).line_height(px(23.0 * u * 1.2)));
        }
        let input_pl = if v.prefix.is_some() { 2.0 } else { 0.0 };
        wrap = wrap.child(div().flex_1().min_w_0().h(px(58.0 * u)).flex().items_center().pl(px(input_pl * u)).pr(px(8.0 * u))
            .font_family(FONT).text_size(px(23.0 * u)).line_height(px(23.0 * u * 1.2)).child(self.field.clone()));
        if v.eye_visible {
            wrap = wrap.child(div().mr(px(4.0 * u)).child(self.eye.clone()));
        }
        wrap = wrap.child(self.submit.clone());
        card = card.child(wrap);
        // 안내 문구(오류면 붉은색).
        // 먹구름의 `.setup-hint` 규칙이 `.error`보다 구체적이라 오류여도 붉어지지 않는다.
        let hint_color = if v.hint_is_error && t.id != ThemeId::Darkcloud { theme::rgba(t.pal.error_text) } else { theme::rgba(t.pal.setup_hint) };
        card = card.child(text(v.hint.clone(), 14.0).min_h(px(24.0 * u)).mt(px(11.0 * u)).mx(px(4.0 * u)).text_color(hint_color));
        if v.back_visible || v.extra.is_some() {
            let mut row = div().flex().items_center().justify_between().mt(px(14.0 * u));
            if v.back_visible { row = row.child(self.back.clone()); }
            if let Some((_, extra)) = &self.extra {
                let mut right = div().flex().items_center().gap(px(10.0 * u)).ml_auto().child(extra.clone());
                if let Some((_, extra2)) = &self.extra2 { right = right.child(extra2.clone()); }
                row = row.child(right);
            }
            card = card.child(row);
        }
        if let Some((_, link)) = &self.link {
            card = card.child(div().mt(px(14.0 * u)).flex().justify_center().child(link.clone()));
        }
        root.child(div().absolute().inset_0().flex().items_center().justify_center().child(card))
    }
}

#[cfg(test)]
mod tests {
    use super::{hover_progress, pill_size};

    #[test]
    fn pill_adds_padding() {
        let (w, h) = pill_size(100.0);
        assert!((w - 132.0).abs() < 1e-4);
        assert!((h - 33.25).abs() < 1e-3);
    }

    #[test]
    fn progress_follows_scale() {
        assert_eq!(hover_progress(1.0, 1.03), 0.0);
        assert!((hover_progress(1.015, 1.03) - 0.5).abs() < 1e-4);
        assert_eq!(hover_progress(1.5, 1.03), 1.0);
        assert_eq!(hover_progress(1.0, 1.0), 0.0);
    }
}
