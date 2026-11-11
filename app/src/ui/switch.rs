//! 켜고 끄는 스위치. 세션 더보기의 `.switch`와 설정의 `.toggle-row input` 두 모양을 한 부품으로 그린다.
use crate::theme::{box_shadow, rgba, Theme};
use crate::ui::anim::{Easing, Transition};
use crate::ui::button::Unit;
use crate::ui::style::lerp_rgba as lerp;
use gpui_kit::*;
use std::time::Instant;

/// 스위치 모양.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchVariant {
    /// `.switch` 51×27 (세션 더보기, 고정 표시 지원).
    Session,
    /// `.toggle-row input` 50×26 (설정 탭).
    Toggle,
}

/// 모양별 치수. 길이는 디자인 단위.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SwitchMetrics {
    /// 가로.
    pub w: f32,
    /// 세로.
    pub h: f32,
    /// 트랙 모서리 반지름.
    pub radius: f32,
    /// 손잡이 지름.
    pub knob: f32,
}

impl SwitchVariant {
    /// 모양의 치수 (css L143-145, L190-191).
    pub fn metrics(self) -> SwitchMetrics {
        match self {
            Self::Session => SwitchMetrics { w: 51.0, h: 27.0, radius: 14.0, knob: 21.0 },
            Self::Toggle => SwitchMetrics { w: 50.0, h: 26.0, radius: 20.0, knob: 20.0 },
        }
    }
}

/// 손잡이 왼쪽 여백. 켜지면 `KNOB_ON_X`로 간다 (css L145, L147).
const KNOB_OFF_X: f32 = 3.0;
const KNOB_ON_X: f32 = 27.0;
/// 손잡이 위쪽 여백.
const KNOB_Y: f32 = 3.0;
/// 켜짐/꺼짐 전환 .16s ease (css L144, L145).
const MS_SLIDE: u64 = 160;
/// 호버 덮개 전환 .15s ease (css L487).
const MS_HOVER: u64 = 150;
/// 고정 표시 전환. 너비·배율의 .12~.16s와 지연을 하나로 묶은 근사 (css L151, L153).
const MS_PIN: u64 = 220;
/// 고정 표시 막대의 가로 (css L153). 꺼진 점은 3.
const PIN_W: f32 = 11.0;
const PIN_DOT: f32 = 3.0;

/// 켜짐 진행도(0..1)에서 손잡이 왼쪽 위치.
pub fn knob_x(t: f32) -> f32 {
    KNOB_OFF_X + (KNOB_ON_X - KNOB_OFF_X) * t
}

/// 고정 표시 진행도(0..1)에서 막대 가로. 진행도 0이면 보이지 않는다.
pub fn pin_width(t: f32) -> f32 {
    PIN_DOT + (PIN_W - PIN_DOT) * t
}

/// 켜짐 진행도(0..1)에서 표시 막대 가운데 x (손잡이 가운데). css L151-152: 13.5 → 37.5.
pub fn pin_center_x(t: f32, knob: f32) -> f32 {
    knob_x(t) + knob / 2.0
}

/// 스위치가 알리는 일.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SwitchEvent {
    /// 눌러서 상태가 바뀜. 값은 새 상태.
    Toggled(bool),
    /// 포인터가 올라오거나 벗어남 (고정 안내 말풍선용).
    Hover(bool),
}

/// 스위치 엔티티.
pub struct Switch {
    variant: SwitchVariant,
    unit: Unit,
    theme: Theme,
    checked: bool,
    pinned: bool,
    enabled: bool,
    /// 누를 수는 있지만 꺼진 것처럼 흐리게 그린다.
    dimmed: bool,
    /// 눌러도 스스로 바뀌지 않고 바꿔 달라고만 알린다.
    controlled: bool,
    hovered: bool,
    on: Transition,
    pin: Transition,
    hover: Transition,
}

impl EventEmitter<SwitchEvent> for Switch {}

impl Switch {
    /// 꺼진 상태의 새 스위치.
    pub fn new(variant: SwitchVariant, unit: Unit, theme: Theme) -> Self {
        Self {
            variant,
            unit,
            theme,
            checked: false,
            pinned: false,
            enabled: true,
            dimmed: false,
            controlled: false,
            hovered: false,
            on: Transition::new(0.0, MS_SLIDE, Easing::EASE),
            pin: Transition::new(0.0, MS_PIN, Easing::EASE),
            hover: Transition::new(0.0, MS_HOVER, Easing::EASE),
        }
    }

    /// 눌러도 스스로 바뀌지 않게 한다. `Toggled`는 바꾸려는 값을 알리고, 실제 값은 주인이 `set_checked`로 정한다.
    pub fn controlled(mut self) -> Self {
        self.controlled = true;
        self
    }

    /// 누를 수 있는 채로 흐리게 그린다 (잠긴 채팅 스위치, main.js L1441).
    pub fn set_dimmed(&mut self, dimmed: bool, cx: &mut Context<Self>) {
        if self.dimmed != dimmed {
            self.dimmed = dimmed;
            self.hover.set(if self.hover_visible() { 1.0 } else { 0.0 }, Instant::now());
            cx.notify();
        }
    }

    /// 켜짐 여부.
    pub fn checked(&self) -> bool {
        self.checked
    }

    /// 포인터가 올라와 있는지.
    pub fn hovered(&self) -> bool {
        self.hovered
    }

    /// 테마를 바꾼다.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    /// 상태를 바꾼다. animate가 거짓이면 전환 없이 바로 바뀐다.
    pub fn set_checked(&mut self, checked: bool, animate: bool, cx: &mut Context<Self>) {
        self.checked = checked;
        let target = if checked { 1.0 } else { 0.0 };
        if animate {
            self.on.set(target, Instant::now());
        } else {
            self.on.jump(target);
        }
        cx.notify();
    }

    /// 손잡이에 고정 표시를 켜거나 끈다.
    pub fn set_pinned(&mut self, pinned: bool, cx: &mut Context<Self>) {
        self.pinned = pinned;
        self.pin.set(if pinned { 1.0 } else { 0.0 }, Instant::now());
        cx.notify();
    }

    /// 사용 여부. 꺼지면 반투명하고 눌러도 반응하지 않는다.
    pub fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.enabled = enabled;
        cx.notify();
    }

    /// 호버 상태를 강제로 정한다 (갤러리 캡처용).
    pub fn set_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.hovered != hovered {
            self.hovered = hovered;
            self.hover.set(if self.hover_visible() { 1.0 } else { 0.0 }, Instant::now());
            cx.emit(SwitchEvent::Hover(hovered));
            cx.notify();
        }
    }

    /// 호버 덮개를 보일지. 세션 모양은 비활성이면 없다 (css L488).
    fn hover_visible(&self) -> bool {
        self.hovered && !(self.variant == SwitchVariant::Session && (!self.enabled || self.dimmed))
    }
}

impl Render for Switch {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let m = self.variant.metrics();
        let pal = self.theme.pal;
        let k = self.unit.k(window);
        let now = Instant::now();
        let t = self.on.value(now);
        let pin = self.pin.value(now);
        let hv = self.hover.value(now);
        if self.on.running(now) || self.pin.running(now) || self.hover.running(now) {
            window.request_animation_frame();
        }

        let off_bg = rgba(if self.variant == SwitchVariant::Session { pal.switch_off_bg } else { pal.toggle_off_bg });
        let track = lerp(off_bg, self.theme.hl, t);
        let knob_bg = lerp(rgba(pal.toggle_knob), rgba(pal.toggle_knob_checked), t);
        let shadow = if self.variant == SwitchVariant::Session { pal.switch_knob_shadow } else { pal.toggle_knob_shadow };
        // 켜진 다크 테마는 표시 막대 색이 따로 있다 (css L464).
        let pin_color = match (pal.switch_on_overlay, t > 0.5) {
            (Some(c), true) => rgba(c),
            _ => rgba(pal.hl_mid),
        };

        let mut overlay_color = rgba(pal.toggle_hover_overlay);
        overlay_color.a *= hv;

        // 비활성은 그룹 투명도 .5 (css L148). div별 투명도는 겹쳐 비치므로 카드 바탕과 섞은 불투명 색으로 대신한다.
        let (track, knob_bg, shadow_a, pin_color) = if self.enabled && !self.dimmed {
            (track, knob_bg, 1.0, pin_color)
        } else {
            let bg = self.theme.surface;
            (lerp(bg, track, 0.5), lerp(bg, knob_bg, 0.5), 0.5, lerp(bg, pin_color, 0.5))
        };
        let mut shadow_box = box_shadow(shadow, k);
        shadow_box.color.a *= shadow_a;

        let pin_w = pin_width(pin) * k * pin;
        let pin_cx = pin_center_x(t, m.knob);
        let enabled = self.enabled;

        let mut root = div()
            .id("switch")
            .relative()
            // 좁은 flex 줄에서도 줄어들지 않게 한다. 줄어들면 손잡이가 밖으로 나간다.
            .flex_none()
            .w(px(m.w * k))
            .h(px(m.h * k))
            .rounded(px(m.radius * k))
            .bg(track)
            .on_hover(cx.listener(|this, h: &bool, _, cx| this.set_hovered(*h, cx)))
            .on_click(cx.listener(|this, _, _, cx| {
                if !this.enabled {
                    return;
                }
                let next = !this.checked;
                if !this.controlled {
                    this.set_checked(next, true, cx);
                }
                cx.emit(SwitchEvent::Toggled(next));
            }))
            // 호버 덮개: inset 0 0 0 40px (css L488)
            .child(div().absolute().inset_0().rounded(px(m.radius * k)).bg(overlay_color))
            .child(
                div()
                    .absolute()
                    .left(px(knob_x(t) * k))
                    .top(px(KNOB_Y * k))
                    .size(px(m.knob * k))
                    .rounded_full()
                    .bg(knob_bg)
                    .shadow(vec![shadow_box]),
            );
        if pin > 0.001 {
            // 막대는 손잡이 가운데에 놓이고 가로로만 자란다.
            root = root.child(
                div()
                    .absolute()
                    .left(px(pin_cx * k) - px(pin_w / 2.0))
                    .top(px(13.5 * k) - px(PIN_DOT * k * pin / 2.0))
                    .w(px(pin_w))
                    .h(px(PIN_DOT * k * pin))
                    .rounded(px(2.0 * k))
                    .bg(pin_color),
            );
        }
        // 꺼진 스위치는 반투명 (css L148)
        if enabled { root.cursor_pointer() } else { root }
    }
}

#[cfg(test)]
mod tests {
    use super::{knob_x, pin_center_x, pin_width, SwitchVariant};

    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-4, "{a} != {b}");
    }

    #[test]
    fn knob_travels_between_offsets() {
        near(knob_x(0.0), 3.0);
        near(knob_x(1.0), 27.0);
        near(knob_x(0.5), 15.0);
    }

    #[test]
    fn pin_mark_follows_knob_centre() {
        let m = SwitchVariant::Session.metrics();
        near(pin_center_x(0.0, m.knob), 13.5);
        near(pin_center_x(1.0, m.knob), 37.5);
    }

    #[test]
    fn pin_widens_from_dot_to_bar() {
        near(pin_width(0.0), 3.0);
        near(pin_width(1.0), 11.0);
    }

    #[test]
    fn metrics_match_css() {
        let s = SwitchVariant::Session.metrics();
        assert_eq!((s.w, s.h, s.knob), (51.0, 27.0, 21.0));
        let t = SwitchVariant::Toggle.metrics();
        assert_eq!((t.w, t.h, t.knob), (50.0, 26.0, 20.0));
    }
}
