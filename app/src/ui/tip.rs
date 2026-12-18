//! 말풍선 팁. 호버로 뜨는 팁과 코드로 띄우는 알림(.tip, .copy-tip, .btn-notice)을 함께 다룬다.
//!
//! 쓰는 법: 앵커(상대 위치 상자) 안에 `tip(..)`의 결과를 자식으로 넣는다. 말풍선은 `deferred`로
//! 그려서 뒤따르는 형제보다 항상 위에 나온다(GPUI에는 z-index가 없다). 소유자가 따로 할 일은 없다.
use crate::font::AppFont;
use crate::theme::{box_shadow, Theme};
use crate::ui::anim::{Easing, Transition};
use cloudroom_logic::palette::Shadow;
use gpui::*;
use std::time::{Duration, Instant};

/// 앵커의 위/아래 어느 쪽에 붙는지.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// 앵커 위 (CSS bottom: calc(100% + N)).
    Above,
    /// 앵커 아래 (CSS top: calc(100% + N)).
    Below,
}

/// 앵커 가로 방향 정렬.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    /// 왼쪽 끝 맞춤 (left: 0).
    Start,
    /// 가운데 (left: 50% + translateX(-50%)).
    Center,
    /// 오른쪽 끝 맞춤 (right: 0).
    End,
}

/// 줄바꿈 방식.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wrap {
    /// white-space: nowrap.
    NoWrap,
    /// white-space: pre (\n만 줄바꿈).
    Pre,
    /// white-space: normal 이고 max-width 안에서 접는다.
    Normal,
}

/// 말풍선 모양. 길이는 디자인 단위이고 `tip`의 u가 곱해진다.
#[derive(Clone, Copy, Debug)]
pub struct TipStyle {
    /// 배경.
    pub bg: Rgba,
    /// 글자색.
    pub fg: Rgba,
    /// 그림자 (없으면 None).
    pub shadow: Option<Shadow>,
    /// 글자 크기.
    pub font_size: f32,
    /// 줄 높이.
    pub line_height: f32,
    /// 좌우 안쪽 여백.
    pub pad_x: f32,
    /// 위아래 안쪽 여백.
    pub pad_y: f32,
    /// 모서리 반지름.
    pub radius: f32,
    /// 위/아래.
    pub side: Side,
    /// 가로 정렬.
    pub align: Align,
    /// 앵커 가장자리와의 간격.
    pub offset: f32,
    /// 가로 정렬 쪽 가장자리에서 안으로 들이는 양 (left: 6px / right: 6px).
    pub inset: f32,
    /// 숨을 때 앵커 쪽으로 밀려나 있는 거리.
    pub slide: f32,
    /// 최대 폭 (Wrap::Normal일 때).
    pub max_width: f32,
    /// 줄바꿈 방식.
    pub wrap: Wrap,
    /// 여러 줄일 때 가운데 정렬.
    pub center_text: bool,
}

impl TipStyle {
    /// 기본 `.tip`: 하이라이트 배경, 위 가운데, 간격 8, 4px 슬라이드. (style.css L76)
    pub fn hl(theme: &Theme) -> Self {
        Self {
            bg: theme.hl, fg: theme.on_accent, shadow: None,
            font_size: 16.0, line_height: 22.0, pad_x: 15.0, pad_y: 5.0, radius: 11.0,
            side: Side::Above, align: Align::Center, offset: 8.0, inset: 0.0, slide: 4.0,
            max_width: 420.0, wrap: Wrap::NoWrap, center_text: false,
        }
    }

    /// 표면색 배경 + 그림자 변형 (.droplet .tip L80, .session-fab .tip L309).
    pub fn surface(theme: &Theme) -> Self {
        Self { bg: theme.surface, fg: theme.hl_text, shadow: Some(theme.pal.tip_shadow), ..Self::hl(theme) }
    }

    /// 코드로 띄우는 `.btn-notice`: 오른쪽 맞춤, 최대 420, 접힘, 가운데 글자. (L314)
    pub fn notice(theme: &Theme) -> Self {
        Self { align: Align::End, wrap: Wrap::Normal, center_text: true, ..Self::hl(theme) }
    }

    /// `.notice-tip` (미리 듣기): 작은 글씨, 간격 2. (L408)
    pub fn small(theme: &Theme) -> Self {
        Self { font_size: 14.0, line_height: 20.0, pad_x: 12.0, pad_y: 3.0, radius: 10.0, offset: 2.0, ..Self::hl(theme) }
    }

    /// 위치만 바꾼다.
    pub fn place(mut self, side: Side, align: Align, offset: f32) -> Self {
        self.side = side;
        self.align = align;
        self.offset = offset;
        self
    }

    /// 글자 크기만 바꾼다 (줄 높이는 22 고정).
    pub fn font(mut self, size: f32) -> Self {
        self.font_size = size;
        self
    }

    /// 안쪽으로 들이는 양을 정한다.
    pub fn inset(mut self, inset: f32) -> Self {
        self.inset = inset;
        self
    }

    /// 여러 줄 (white-space: pre, text-align: center).
    pub fn pre(mut self) -> Self {
        self.wrap = Wrap::Pre;
        self.center_text = true;
        self
    }
}

/// 표시 여부와 흔들림, 보이는 시간을 가진 상태. 시각은 밖에서 받는다.
#[derive(Clone, Copy, Debug)]
pub struct TipState {
    vis: Transition,
    show_ms: u64,
    hide_ms: u64,
    shake_at: Option<Instant>,
    hold_until: Option<Instant>,
}

/// 흔들림 전체 시간 (tip-shake .32s).
pub const SHAKE_MS: u64 = 320;
/// 알림 기본 유지 시간 (notify의 duration 기본값 5000).
pub const NOTICE_HOLD_MS: u64 = 5000;

impl TipState {
    /// 나타날 때/사라질 때 전환 시간(ms)을 정해 만든다.
    pub fn new(show_ms: u64, hide_ms: u64) -> Self {
        Self { vis: Transition::new(0.0, show_ms, Easing::EASE), show_ms, hide_ms, shake_at: None, hold_until: None }
    }

    /// 호버 팁: 양쪽 .15s.
    pub fn hover() -> Self {
        Self::new(150, 150)
    }

    /// 복사 알림(.copy-tip): 나타날 때 .15s, 사라질 때 .35s.
    pub fn copy() -> Self {
        Self::new(150, 350)
    }

    fn retarget(&mut self, target: f32, ms: u64, now: Instant) {
        self.vis.retarget(target, ms, Easing::EASE, now);
    }

    /// 나타내기.
    pub fn show(&mut self, now: Instant) {
        self.hold_until = None;
        self.retarget(1.0, self.show_ms, now);
    }

    /// 사라지게 하기.
    pub fn hide(&mut self, now: Instant) {
        self.hold_until = None;
        self.retarget(0.0, self.hide_ms, now);
    }

    /// 호버 여부에 맞춰 나타내거나 숨긴다.
    pub fn set_visible(&mut self, visible: bool, now: Instant) {
        if visible { self.show(now) } else { self.hide(now) }
    }

    /// 전환 없이 바로 보이게/안 보이게 한다 (캡처용).
    pub fn force(&mut self, visible: bool) {
        self.hold_until = None;
        self.vis.jump(f32::from(visible));
    }

    /// 알림: 나타내고 `hold_ms` 뒤 사라지게 한다. 0이면 계속 둔다. 흔들림은 멈춘다.
    pub fn notify(&mut self, now: Instant, hold_ms: u64) {
        self.show(now);
        self.shake_at = None;
        self.hold_until = (hold_ms > 0).then(|| now + Duration::from_millis(hold_ms));
    }

    /// 흔들기 (tip-shake). 다시 부르면 처음부터 다시 흔들린다.
    pub fn shake(&mut self, now: Instant) {
        self.shake_at = Some(now);
    }

    /// 매 프레임 부른다. 유지 시간이 끝났으면 숨기기 시작한다.
    pub fn tick(&mut self, now: Instant) {
        if self.hold_until.is_some_and(|t| now >= t) {
            self.hide(now);
        }
    }

    /// `tick`하고, 다음 프레임이 필요한지 돌려준다.
    pub fn advance(&mut self, now: Instant) -> bool {
        self.tick(now);
        self.running(now)
    }

    /// 지금의 불투명도(0..1).
    pub fn visibility(&self, now: Instant) -> f32 {
        self.vis.value(now)
    }

    /// 목표가 보이는 쪽인지.
    pub fn is_shown(&self) -> bool {
        self.vis.target() > 0.5
    }

    /// 지금 가로 흔들림(디자인 단위).
    pub fn shake_dx(&self, now: Instant) -> f32 {
        self.shake_at.map_or(0.0, |t| shake_offset(now.saturating_duration_since(t).as_secs_f32() * 1000.0))
    }

    /// 다음 프레임이 필요한지 (전환, 흔들림, 유지 시간 대기).
    pub fn running(&self, now: Instant) -> bool {
        self.vis.running(now)
            || self.hold_until.is_some()
            || self.shake_at.is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(SHAKE_MS))
    }
}

/// 포인터가 오르내리면 안내를 나타내거나 숨기는 `on_hover` 핸들러.
pub fn on_hover<T: 'static, F: Fn(&mut T) -> &mut TipState + 'static>(cx: &Context<T>, state: F) -> impl Fn(&bool, &mut Window, &mut App) + use<T, F> {
    let me = cx.weak_entity();
    move |hovered, _, cx| {
        let _ = me.update(cx, |this, cx| {
            state(this).set_visible(*hovered, Instant::now());
            cx.notify();
        });
    }
}

/// tip-shake 키프레임: 0→-7→7→-4→3→0 (20% 간격, 구간마다 ease). 경과 ms 입력.
pub fn shake_offset(elapsed_ms: f32) -> f32 {
    const KEYS: [f32; 6] = [0.0, -7.0, 7.0, -4.0, 3.0, 0.0];
    let t = elapsed_ms / SHAKE_MS as f32;
    if !(0.0..1.0).contains(&t) {
        return 0.0;
    }
    let seg = (t * 5.0).floor().min(4.0);
    let local = t * 5.0 - seg;
    let i = seg as usize;
    KEYS[i] + (KEYS[i + 1] - KEYS[i]) * Easing::EASE.at(local)
}

/// 앵커 가장자리에서 말풍선 가장자리까지의 거리. 숨은 만큼(1-v) 앵커 쪽으로 slide만큼 밀려 있다.
pub fn edge_distance(offset: f32, slide: f32, v: f32, u: f32) -> f32 {
    (offset - slide * (1.0 - v)) * u
}

/// 말풍선을 그린다. 앵커(상대 위치 상자)의 자식으로 넣는다.
/// anchor는 앵커의 현재 크기(px), u는 디자인 단위 배율(무대 안이면 k, 1/k로 줄여 그리는 영역은 1).
pub fn tip(state: &TipState, style: &TipStyle, text: impl Into<SharedString>, anchor: (f32, f32), u: f32, now: Instant) -> impl IntoElement {
    let v = state.visibility(now);
    let shaking = state.shake_dx(now) != 0.0;
    if v <= 0.001 && !shaking {
        return div().into_any_element();
    }
    let gap = anchor.1 + edge_distance(style.offset, style.slide, v, u);
    // 앵커와 같은 폭의 가로 줄에 말풍선을 놓고, 정렬은 flex가 맡는다 (글자 폭을 재지 않는다).
    let mut row = div().absolute().left(px(0.0)).w(px(anchor.0)).flex().flex_row();
    row = match style.side { Side::Above => row.bottom(px(gap)), Side::Below => row.top(px(gap)) };
    row = match style.align {
        Align::Start => row.justify_start().pl(px(style.inset * u)),
        Align::Center => row.justify_center(),
        Align::End => row.justify_end().pr(px(style.inset * u)),
    };
    let mut bubble = div()
        .relative()
        .left(px(state.shake_dx(now) * u))
        .flex_none()
        .px(px(style.pad_x * u))
        .py(px(style.pad_y * u))
        .rounded(px(style.radius * u))
        .bg(style.bg)
        .text_color(style.fg)
        .app_font()
        .font_weight(FontWeight::BOLD)
        .text_size(px(style.font_size * u))
        .line_height(px(style.line_height * u))
        // 투명도는 배경, 글자, 그림자에 모두 곱해진다.
        .opacity(v);
    bubble = match style.wrap {
        Wrap::NoWrap | Wrap::Pre => bubble.whitespace_nowrap(),
        Wrap::Normal => bubble.max_w(px(style.max_width * u)),
    };
    if style.center_text {
        bubble = bubble.text_center();
    }
    if let Some(s) = style.shadow {
        bubble = bubble.shadow(vec![box_shadow(s, u)]);
    }
    deferred(row.child(bubble.child(text.into()))).with_priority(1).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::{edge_distance, shake_offset, TipState};
    use std::time::{Duration, Instant};

    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-3, "{a} != {b}");
    }

    #[test]
    fn shake_keyframes() {
        near(shake_offset(0.0), 0.0);
        near(shake_offset(64.0), -7.0);
        near(shake_offset(128.0), 7.0);
        near(shake_offset(192.0), -4.0);
        near(shake_offset(256.0), 3.0);
        near(shake_offset(320.0), 0.0);
        near(shake_offset(999.0), 0.0);
    }

    #[test]
    fn edge_distance_slides_toward_anchor() {
        near(edge_distance(8.0, 4.0, 1.0, 1.0), 8.0);
        near(edge_distance(8.0, 4.0, 0.0, 1.0), 4.0);
        near(edge_distance(8.0, 4.0, 0.5, 2.0), 12.0);
    }

    #[test]
    fn notice_holds_then_hides() {
        let t0 = Instant::now();
        let ms = |n| t0 + Duration::from_millis(n);
        let mut s = TipState::hover();
        s.notify(t0, 1000);
        assert!(s.running(ms(500)));
        near(s.visibility(ms(200)), 1.0);
        s.tick(ms(900));
        assert!(s.is_shown());
        s.tick(ms(1000));
        assert!(!s.is_shown());
        near(s.visibility(ms(1150)), 0.0);
        assert!(!s.running(ms(1200)));
    }

    #[test]
    fn copy_tip_hides_slower_than_it_shows() {
        let t0 = Instant::now();
        let mut s = TipState::copy();
        s.show(t0);
        near(s.visibility(t0 + Duration::from_millis(150)), 1.0);
        s.hide(t0 + Duration::from_millis(200));
        assert!(s.visibility(t0 + Duration::from_millis(350)) > 0.1);
        near(s.visibility(t0 + Duration::from_millis(550)), 0.0);
    }

    #[test]
    fn persistent_notice_has_no_deadline() {
        let t0 = Instant::now();
        let mut s = TipState::hover();
        s.notify(t0, 0);
        s.tick(t0 + Duration::from_secs(60));
        assert!(s.is_shown());
    }
}
