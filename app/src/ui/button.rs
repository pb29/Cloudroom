//! 호버하면 커지는 버튼. div에는 변환이 없어서 기준점 주위 지오메트리를 프레임마다 다시 계산한다.
use crate::font::AppFont;
use crate::theme::Theme;
use crate::ui::anim::{Easing, Transition};
use crate::ui::style::{hover_progress, lerp_rgba, Layout, Unit};
use gpui::*;
use std::rc::Rc;
use std::time::Instant;

/// 버튼 규격. 길이는 모두 디자인 단위다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonSpec {
    /// 가로.
    pub w: f32,
    /// 세로.
    pub h: f32,
    /// 변환 기준점 (상자 왼쪽 위 기준).
    pub origin: (f32, f32),
    /// 호버 배율.
    pub hover_scale: f32,
    /// 전환 시간(ms).
    pub ms: u64,
    /// 배율 방식.
    pub unit: Unit,
}

impl ButtonSpec {
    /// 기준점이 상자 가운데인 규격 (CSS 기본 transform-origin).
    pub fn centered(w: f32, h: f32, hover_scale: f32, ms: u64, unit: Unit) -> Self {
        Self { w, h, origin: (w / 2.0, h / 2.0), hover_scale, ms, unit }
    }

    /// 기준점만 바꾼다.
    pub fn with_origin(mut self, x: f32, y: f32) -> Self {
        self.origin = (x, y);
        self
    }
}

/// 얼굴 그리기에 넘기는 현재 상태.
#[derive(Clone, Copy, Debug)]
pub struct Face {
    /// k × 현재 배율. 글자 크기, 반지름, 선 굵기, 안쪽 여백에 곱한다.
    pub u: f32,
    /// 현재 호버 배율.
    pub scale: f32,
    /// 포인터가 올라와 있는지.
    pub hovered: bool,
}

/// 얼굴을 그리는 함수. 스케일된 상자를 가득 채우는 요소를 돌려준다.
pub type FaceFn = Rc<dyn Fn(&Face, &mut Window, &mut App) -> AnyElement>;

type ClickFn = Rc<dyn Fn(&mut Window, &mut App)>;

/// 강조색 버튼의 호버 배율 (css L473).
pub const ACCENT_HOVER: f32 = 1.03;

/// 강조색 바탕에 글자 한 줄이 있는 얼굴. text는 (글자 크기, 줄 높이, 굵기).
/// 호버 배경은 .15s 전환인데 배율 전환(.14s)에 맞춰 섞는다.
pub fn accent_face(t: &Theme, f: &Face, radius: f32, text: (f32, f32, FontWeight), label: impl IntoElement) -> AnyElement {
    div().size_full().centered().rounded(px(radius * f.u)).bg(lerp_rgba(t.hl, t.hl_dark, hover_progress(f.scale, ACCENT_HOVER))).text_color(t.on_accent)
        .app_font().font_weight(text.2).text_size(px(text.0 * f.u)).line_height(px(text.1 * f.u)).child(label).into_any_element()
}

/// 누르면 화면의 사건을 내보내는 클릭 핸들러.
pub fn emitter<T: EventEmitter<E>, E: Clone + 'static>(cx: &Context<T>, event: E) -> impl Fn(&mut Window, &mut App) + use<T, E> {
    let me = cx.weak_entity();
    move |_, cx| {
        let _ = me.update(cx, |_, cx| cx.emit(event.clone()));
    }
}

/// 기준점 주위로 s배 한 사각형 (x, y, w, h). 좌표는 원래 상자 왼쪽 위 기준.
pub fn scaled_rect(w: f32, h: f32, origin: (f32, f32), s: f32) -> (f32, f32, f32, f32) {
    // 점 p는 o + (p - o) * s 로 간다. p = (0, 0)이면 o * (1 - s).
    (origin.0 * (1.0 - s), origin.1 * (1.0 - s), w * s, h * s)
}

/// 버튼 엔티티. 호버·눌림 상태와 전환을 가진다.
pub struct Button {
    spec: ButtonSpec,
    face: FaceFn,
    on_click: Option<ClickFn>,
    scale: Transition,
    hovered: bool,
    pressed: bool,
}

impl Button {
    /// 새 버튼.
    pub fn new(spec: ButtonSpec, face: FaceFn) -> Self {
        Self { spec, face, on_click: None, scale: Transition::new(1.0, spec.ms, Easing::EASE), hovered: false, pressed: false }
    }

    /// 누를 수 있는 버튼 엔티티.
    pub fn entity(spec: ButtonSpec, face: FaceFn, on_click: impl Fn(&mut Window, &mut App) + 'static, cx: &mut App) -> Entity<Self> {
        cx.new(|_| Self::new(spec, face).on_click(on_click))
    }

    /// 클릭 핸들러를 달아 돌려준다.
    pub fn on_click(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }

    /// 얼굴 함수를 바꾸고 다시 그린다.
    pub fn set_face(&mut self, face: FaceFn, cx: &mut Context<Self>) {
        self.face = face;
        cx.notify();
    }

    fn set_hover(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.hovered == hovered {
            return;
        }
        self.hovered = hovered;
        // 누른 채 벗어나면 누름을 취소한다.
        if !hovered {
            self.pressed = false;
        }
        self.scale.set(if hovered { self.spec.hover_scale } else { 1.0 }, Instant::now());
        cx.notify();
    }
}

impl Render for Button {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let spec = self.spec;
        let k = spec.unit.k(window);
        let now = Instant::now();
        let s = self.scale.value(now);
        if self.scale.running(now) {
            window.request_animation_frame();
        }
        let (x, y, w, h) = scaled_rect(spec.w, spec.h, spec.origin, s);
        let inner = (self.face)(&Face { u: k * s, scale: s, hovered: self.hovered }, window, cx);

        // 히트 영역은 스케일하지 않은 원래 상자. 가장자리에서 깜빡이지 않게.
        div()
            .id("button")
            .relative()
            // flex 줄 안에서도 정해진 크기를 지킨다.
            .flex_none()
            .w(px(spec.w * k))
            .h(px(spec.h * k))
            .cursor_pointer()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| this.set_hover(*hovered, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                if !this.pressed {
                    this.pressed = true;
                    cx.notify();
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, cx| {
                if this.pressed {
                    this.pressed = false;
                    cx.notify();
                }
            }))
            .on_click(cx.listener(|this, _, window, cx| {
                this.pressed = false;
                cx.notify();
                if let Some(f) = this.on_click.clone() {
                    f(window, cx);
                }
            }))
            // 얼굴은 히트 상자 밖으로 넘칠 수 있다. 자르지 않는다.
            .child(div().absolute().left(px(x * k)).top(px(y * k)).w(px(w * k)).h(px(h * k)).child(inner))
    }
}

#[cfg(test)]
mod tests {
    use super::{scaled_rect, ButtonSpec, Unit};

    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-4, "{a} != {b}");
    }

    #[test]
    fn identity_at_scale_one() {
        assert_eq!(scaled_rect(100.0, 40.0, (30.0, 7.0), 1.0), (0.0, 0.0, 100.0, 40.0));
    }

    #[test]
    fn center_origin_grows_evenly() {
        let (x, y, w, h) = scaled_rect(100.0, 40.0, (50.0, 20.0), 1.1);
        near(w, 110.0);
        near(h, 44.0);
        near(x, -5.0);
        near(y, -2.0);
    }

    #[test]
    fn origin_point_stays_fixed() {
        let o = (182.0, -58.0);
        let (x, y, w, h) = scaled_rect(458.0, 110.0, o, 1.03);
        // 기준점은 스케일 뒤에도 같은 자리에 있어야 한다.
        near(x + o.0 * (w / 458.0), o.0);
        near(y + o.1 * (h / 110.0), o.1);
    }

    #[test]
    fn left_origin_keeps_left_edge() {
        let (x, _, w, _) = scaled_rect(80.0, 20.0, (0.0, 10.0), 1.07);
        near(x, 0.0);
        near(w, 85.6);
    }

    #[test]
    fn centered_spec() {
        let s = ButtonSpec::centered(150.0, 42.0, 1.05, 140, Unit::Stage);
        assert_eq!(s.origin, (75.0, 21.0));
    }
}
