//! 음량 슬라이더. 트랙·손잡이·따라다니는 말풍선을 그리고 끌기를 처리한다.
use crate::theme::{rgba, Theme};
use crate::ui::anim::{Easing, Transition};
use crate::ui::button::Unit;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

/// 손잡이 지름 (css L177).
const THUMB: f32 = 21.0;
/// 손잡이 테두리 (css L177).
const THUMB_BORDER: f32 = 2.0;
/// 트랙 두께 (css L176).
const TRACK_H: f32 = 6.0;
/// 상자 높이 (css L175).
const BOX_H: f32 = 14.0;
/// 손잡이 호버 배율과 시간 (css L509-510).
const THUMB_HOVER_SCALE: f32 = 1.1;
const MS_THUMB: u64 = 120;
/// 말풍선 페이드 .12s ease (css L173).
const MS_TIP: u64 = 120;
/// 말풍선과 슬라이더 위쪽 사이 간격 (main.js L1832).
const TIP_GAP: f32 = 11.0;
/// 말풍선 높이 = 줄 20 + 위아래 여백 3 (css L173).
const TIP_H: f32 = 26.0;
/// 말풍선 그림자 0 2 8 rgba(46,100,140,.2) (css L173).
const TIP_SHADOW: (f32, f32, f32) = (2.0, 8.0, 0.2);

/// 값을 [min, max] 안으로 자르고 step 배수로 맞춘다 (input[type=range] 규칙).
pub fn snap(v: f32, min: f32, max: f32, step: f32) -> f32 {
    let v = v.clamp(min, max);
    if step <= 0.0 {
        return v;
    }
    (min + ((v - min) / step).round() * step).clamp(min, max)
}

/// 값의 진행도 0..1 (main.js L1829).
pub fn progress(v: f32, min: f32, max: f32) -> f32 {
    ((v - min) / (max - min).max(1.0)).clamp(0.0, 1.0)
}

/// 손잡이 가운데의 x (main.js L1831). 상자 왼쪽 기준.
pub fn thumb_center(w: f32, p: f32) -> f32 {
    THUMB / 2.0 + p * (w - THUMB)
}

/// 포인터 x(상자 왼쪽 기준)에 해당하는 값. grab은 손잡이를 잡은 위치의 어긋남.
pub fn x_to_value(x: f32, grab: f32, w: f32, min: f32, max: f32, step: f32) -> f32 {
    let p = ((x - grab - THUMB / 2.0) / (w - THUMB).max(1.0)).clamp(0.0, 1.0);
    snap(min + p * (max - min), min, max, step)
}

/// 트랙 채움 비율: css는 손잡이 보정 없이 --percent를 트랙 전체에 건다 (css L176).
pub fn fill_ratio(p: f32) -> f32 {
    p
}

/// 슬라이더가 알리는 일.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SliderEvent {
    /// 끄는 동안 값이 바뀜.
    Changed(f32),
    /// 마우스를 놓아 값이 확정됨.
    Committed(f32),
}

/// 슬라이더 엔티티.
pub struct Slider {
    min: f32,
    max: f32,
    step: f32,
    unit: Unit,
    theme: Theme,
    width: f32,
    value: f32,
    tooltip: fn(f32) -> String,
    /// 따라다니는 말풍선을 그릴지.
    show_tip: bool,
    hovered: bool,
    thumb_hovered: bool,
    dragging: bool,
    grab: f32,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    thumb_scale: Transition,
    tip: Transition,
}

impl EventEmitter<SliderEvent> for Slider {}

fn percent_text(v: f32) -> String {
    format!("{}%", v.round() as i64)
}

impl Slider {
    /// 새 슬라이더. 값은 min에서 시작한다. 기본 가로는 244.
    pub fn new(min: f32, max: f32, step: f32, unit: Unit, theme: Theme) -> Self {
        Self {
            min,
            max,
            step,
            unit,
            theme,
            width: 244.0,
            value: min,
            tooltip: percent_text,
            show_tip: true,
            hovered: false,
            thumb_hovered: false,
            dragging: false,
            grab: 0.0,
            bounds: Rc::new(Cell::new(Bounds::default())),
            thumb_scale: Transition::new(1.0, MS_THUMB, Easing::EASE),
            tip: Transition::new(0.0, MS_TIP, Easing::EASE),
        }
    }

    /// 가로를 바꾼다 (디자인 단위).
    pub fn with_width(mut self, w: f32) -> Self {
        self.width = w;
        self
    }

    /// 말풍선 없이 쓴다 (값을 옆에 따로 적는 음소거 팝업).
    pub fn without_tooltip(mut self) -> Self {
        self.show_tip = false;
        self
    }

    /// 지금 값.
    pub fn value(&self) -> f32 {
        self.value
    }

    /// 값을 바깥에서 정한다. 이벤트는 내보내지 않는다.
    pub fn set_value(&mut self, v: f32, cx: &mut Context<Self>) {
        self.value = snap(v, self.min, self.max, self.step);
        cx.notify();
    }

    /// 말풍선 글자를 만드는 함수를 바꾼다.
    pub fn set_tooltip_text(&mut self, f: fn(f32) -> String, cx: &mut Context<Self>) {
        self.tooltip = f;
        cx.notify();
    }

    /// 테마를 바꾼다.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    /// 호버·끌기 상태를 강제로 정한다 (갤러리 캡처용).
    pub fn set_hover_state(&mut self, hovered: bool, thumb_hovered: bool, cx: &mut Context<Self>) {
        self.hovered = hovered;
        self.thumb_hovered = thumb_hovered;
        self.retarget();
        cx.notify();
    }

    fn tip_visible(&self) -> bool {
        self.show_tip && (self.hovered || self.dragging)
    }

    fn retarget(&mut self) {
        let now = Instant::now();
        self.tip.set(if self.tip_visible() { 1.0 } else { 0.0 }, now);
        let s = if self.thumb_hovered || self.dragging { THUMB_HOVER_SCALE } else { 1.0 };
        self.thumb_scale.set(s, now);
    }

    fn k(&self, window: &Window) -> f32 {
        self.unit.k(window)
    }

    /// 창 좌표의 포인터로 값을 갱신하고 바뀌었으면 알린다.
    fn drag_to(&mut self, pos: Point<Pixels>, k: f32, cx: &mut Context<Self>) {
        let b = self.bounds.get();
        let x = f32::from(pos.x - b.origin.x) / k;
        let v = x_to_value(x, self.grab, self.width, self.min, self.max, self.step);
        if v != self.value {
            self.value = v;
            cx.emit(SliderEvent::Changed(v));
        }
        cx.notify();
    }
}

impl Render for Slider {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let k = self.k(window);
        let pal = self.theme.pal;
        let hl = self.theme.hl;
        let now = Instant::now();
        let s = self.thumb_scale.value(now);
        let tip_a = self.tip.value(now);
        if self.thumb_scale.running(now) || self.tip.running(now) {
            window.request_animation_frame();
        }
        let w = self.width;
        let p = progress(self.value, self.min, self.max);
        let cxp = thumb_center(w, p);
        let thumb = THUMB * s;
        let track_top = (BOX_H - TRACK_H) / 2.0;
        let fill = fill_ratio(p);

        let bounds_cell = self.bounds.clone();
        let dragging = self.dragging;
        let entity = cx.entity();
        let paint_hooks = canvas(
            move |b, _, _| bounds_cell.set(b),
            move |_, _, window, _| {
                // 끄는 동안에는 포인터가 상자를 벗어나도 창 단위로 따라간다.
                if dragging {
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseMoveEvent, _, window, cx| {
                        let k = e.read(cx).k(window);
                        e.update(cx, |this, cx| if this.dragging { this.drag_to(ev.position, k, cx) });
                    });
                    let e = entity.clone();
                    window.on_mouse_event(move |ev: &MouseUpEvent, _, _, cx| {
                        if ev.button != MouseButton::Left {
                            return;
                        }
                        e.update(cx, |this, cx| {
                            if this.dragging {
                                this.dragging = false;
                                this.retarget();
                                cx.emit(SliderEvent::Committed(this.value));
                                cx.notify();
                            }
                        });
                    });
                }
            },
        )
        .absolute()
        .size_full();

        let tip_x = cxp * k;
        let mut tip_color = rgba(pal.volume_tooltip_bg);
        tip_color.a *= tip_a;
        let mut tip_fg = rgba(pal.volume_tooltip_fg);
        tip_fg.a *= tip_a;
        let tip_shadow = BoxShadow {
            color: Rgba { r: 46.0 / 255.0, g: 100.0 / 255.0, b: 140.0 / 255.0, a: TIP_SHADOW.2 * tip_a }.into(),
            offset: point(px(0.0), px(TIP_SHADOW.0 * k)),
            // GPUI의 blur_radius는 sigma라서 CSS blur의 절반이다.
            blur_radius: px(TIP_SHADOW.1 * k / 2.0),
            spread_radius: px(0.0),
            inset: false,
        };

        div()
            .id("slider")
            .relative()
            .w(px(w * k))
            .h(px(BOX_H * k))
            .cursor_pointer()
            .on_hover(cx.listener(|this, h: &bool, _, cx| {
                this.hovered = *h;
                if !*h {
                    this.thumb_hovered = false;
                }
                this.retarget();
                cx.notify();
            }))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                // 손잡이 위에 있을 때만 커진다.
                let k = this.k(window);
                let b = this.bounds.get();
                let x = f32::from(ev.position.x - b.origin.x) / k;
                let hit = (x - thumb_center(this.width, progress(this.value, this.min, this.max))).abs() <= THUMB / 2.0;
                if hit != this.thumb_hovered {
                    this.thumb_hovered = hit;
                    this.retarget();
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                let k = this.k(window);
                let b = this.bounds.get();
                let x = f32::from(ev.position.x - b.origin.x) / k;
                let c = thumb_center(this.width, progress(this.value, this.min, this.max));
                // 손잡이를 잡았으면 잡은 자리를 유지하고, 트랙을 누르면 손잡이가 포인터로 온다.
                this.grab = if (x - c).abs() <= THUMB / 2.0 { x - c } else { 0.0 };
                this.dragging = true;
                this.retarget();
                this.drag_to(ev.position, k, cx);
            }))
            // 트랙
            .child(
                div()
                    .absolute()
                    .left_0()
                    .top(px(track_top * k))
                    .w(px(w * k))
                    .h(px(TRACK_H * k))
                    .rounded(px(3.0 * k))
                    .bg(linear_gradient(90.0, linear_color_stop(hl, fill), linear_color_stop(rgba(pal.hl_pale_2), fill))),
            )
            // 손잡이: 가운데 기준으로 배율만큼 커진다.
            .child(
                div()
                    .absolute()
                    .left(px((cxp - thumb / 2.0) * k))
                    .top(px((BOX_H / 2.0 - thumb / 2.0) * k))
                    .size(px(thumb * k))
                    .rounded_full()
                    .border(px(THUMB_BORDER * s * k))
                    .border_color(hl)
                    .bg(rgba(pal.slider_thumb_fill)),
            )
            // 말풍선: 손잡이 위 가운데
            .child(
                div()
                    .absolute()
                    .left(px(tip_x - 100.0))
                    .w(px(200.0))
                    .top(px(-(TIP_H + TIP_GAP) * k))
                    .flex()
                    .justify_center()
                    .child(
                        div()
                            .px(px(9.0 * k))
                            .py(px(3.0 * k))
                            .rounded(px(13.0 * k))
                            .bg(tip_color)
                            .shadow(vec![tip_shadow])
                            .text_color(tip_fg)
                            .text_size(px(15.0 * k))
                            .line_height(px(20.0 * k))
                            .font_family(crate::home::FONT)
                            .whitespace_nowrap()
                            .child((self.tooltip)(self.value)),
                    ),
            )
            .child(paint_hooks)
    }
}

#[cfg(test)]
mod tests {
    use super::{progress, snap, thumb_center, x_to_value};

    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-3, "{a} != {b}");
    }

    #[test]
    fn snap_clamps_and_rounds_to_step() {
        near(snap(49.6, 0.0, 100.0, 1.0), 50.0);
        near(snap(-5.0, 0.0, 100.0, 1.0), 0.0);
        near(snap(500.0, 80.0, 150.0, 1.0), 150.0);
        near(snap(83.0, 80.0, 150.0, 5.0), 85.0);
    }

    #[test]
    fn progress_and_thumb_center() {
        near(progress(75.0, 0.0, 100.0), 0.75);
        near(progress(115.0, 80.0, 150.0), 0.5);
        near(thumb_center(244.0, 0.0), 10.5);
        near(thumb_center(244.0, 1.0), 233.5);
        near(thumb_center(244.0, 0.5), 122.0);
    }

    #[test]
    fn x_maps_back_to_value() {
        near(x_to_value(10.5, 0.0, 244.0, 0.0, 100.0, 1.0), 0.0);
        near(x_to_value(233.5, 0.0, 244.0, 0.0, 100.0, 1.0), 100.0);
        near(x_to_value(-50.0, 0.0, 244.0, 0.0, 100.0, 1.0), 0.0);
        near(x_to_value(999.0, 0.0, 244.0, 0.0, 100.0, 1.0), 100.0);
        near(x_to_value(122.0, 0.0, 244.0, 0.0, 100.0, 1.0), 50.0);
        // 손잡이를 가장자리에서 잡았으면 어긋남만큼 보정한다.
        near(x_to_value(132.0, 10.0, 244.0, 0.0, 100.0, 1.0), 50.0);
    }

    #[test]
    fn roundtrip_value_x() {
        for v in [0.0, 13.0, 50.0, 99.0, 100.0] {
            let x = thumb_center(244.0, progress(v, 0.0, 100.0));
            near(x_to_value(x, 0.0, 244.0, 0.0, 100.0, 1.0), v);
        }
    }
}
