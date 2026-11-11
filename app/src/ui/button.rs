//! 호버하면 커지는 버튼. div에는 변환이 없어서 기준점 주위 지오메트리를 프레임마다 다시 계산한다.
use crate::ui::anim::{Easing, Transition};
use gpui_kit::*;
use std::rc::Rc;
use std::time::Instant;

/// 디자인 단위를 픽셀로 바꾸는 배율을 고르는 방식.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// 무대 배율 k를 곱한다.
    Stage,
    /// 배율 1 (고정 CSS px).
    Fixed,
}

impl Unit {
    /// 지금 창에서 디자인 단위 하나의 픽셀 수.
    pub fn k(self, window: &Window) -> f32 {
        match self {
            Unit::Stage => {
                let v = window.viewport_size();
                cloudroom_logic::layout::Stage::fit(f32::from(v.width), f32::from(v.height)).k
            }
            Unit::Fixed => 1.0,
        }
    }
}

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
    /// 이징.
    pub easing: Easing,
    /// 배율 방식.
    pub unit: Unit,
}

impl ButtonSpec {
    /// 기준점이 상자 가운데인 규격 (CSS 기본 transform-origin).
    pub fn centered(w: f32, h: f32, hover_scale: f32, ms: u64, unit: Unit) -> Self {
        Self { w, h, origin: (w / 2.0, h / 2.0), hover_scale, ms, easing: Easing::EASE, unit }
    }

    /// 기준점만 바꾼다.
    pub fn with_origin(mut self, x: f32, y: f32) -> Self {
        self.origin = (x, y);
        self
    }

    /// 이징만 바꾼다.
    pub fn with_easing(mut self, easing: Easing) -> Self {
        self.easing = easing;
        self
    }
}

/// 얼굴 그리기에 넘기는 현재 상태.
#[derive(Clone, Copy, Debug)]
pub struct Face {
    /// k × 현재 배율. 글자 크기, 반지름, 선 굵기, 안쪽 여백에 곱한다.
    pub u: f32,
    /// 단위 배율 k.
    pub k: f32,
    /// 현재 호버 배율.
    pub scale: f32,
    /// 스케일된 상자 가로.
    pub w: Pixels,
    /// 스케일된 상자 세로.
    pub h: Pixels,
    /// 포인터가 올라와 있는지.
    pub hovered: bool,
    /// 눌려 있는지.
    pub pressed: bool,
    /// 사용 가능한지.
    pub enabled: bool,
}

/// 얼굴을 그리는 함수. 스케일된 상자를 가득 채우는 요소를 돌려준다.
pub type FaceFn = Rc<dyn Fn(&Face, &mut Window, &mut App) -> AnyElement>;

type ClickFn = Rc<dyn Fn(&mut Window, &mut App)>;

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
    enabled: bool,
}

impl Button {
    /// 새 버튼.
    pub fn new(spec: ButtonSpec, face: FaceFn) -> Self {
        Self {
            spec,
            face,
            on_click: None,
            scale: Transition::new(1.0, spec.ms, spec.easing),
            hovered: false,
            pressed: false,
            enabled: true,
        }
    }

    /// 클릭 핸들러를 달아 돌려준다.
    pub fn on_click(mut self, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }

    /// 클릭 핸들러를 바꾼다.
    pub fn set_on_click(&mut self, f: impl Fn(&mut Window, &mut App) + 'static, cx: &mut Context<Self>) {
        self.on_click = Some(Rc::new(f));
        cx.notify();
    }

    /// 얼굴 함수를 바꾸고 다시 그린다.
    pub fn set_face(&mut self, face: FaceFn, cx: &mut Context<Self>) {
        self.face = face;
        cx.notify();
    }

    /// 사용 여부를 바꾼다. 꺼지면 원래 크기로 돌아간다.
    pub fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.enabled == enabled {
            return;
        }
        self.enabled = enabled;
        if !enabled {
            self.pressed = false;
        }
        self.retarget();
        cx.notify();
    }

    /// 현재 상태에 맞는 목표 배율로 전환을 시작한다.
    fn retarget(&mut self) {
        let target = if self.hovered && self.enabled { self.spec.hover_scale } else { 1.0 };
        self.scale.set(target, Instant::now());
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
        self.retarget();
        cx.notify();
    }
}

impl Render for Button {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let spec = self.spec;
        let k = match spec.unit {
            Unit::Stage => {
                let v = window.viewport_size();
                cloudroom_logic::layout::Stage::fit(f32::from(v.width), f32::from(v.height)).k
            }
            Unit::Fixed => 1.0,
        };
        let now = Instant::now();
        let s = self.scale.value(now);
        if self.scale.running(now) {
            window.request_animation_frame();
        }
        let (x, y, w, h) = scaled_rect(spec.w, spec.h, spec.origin, s);
        let face = Face {
            u: k * s,
            k,
            scale: s,
            w: px(w * k),
            h: px(h * k),
            hovered: self.hovered && self.enabled,
            pressed: self.pressed && self.enabled,
            enabled: self.enabled,
        };
        let inner = (self.face)(&face, window, cx);
        let enabled = self.enabled;

        // 히트 영역은 스케일하지 않은 원래 상자. 가장자리에서 깜빡이지 않게.
        let mut root = div()
            .id("button")
            .relative()
            // flex 줄 안에서도 정해진 크기를 지킨다.
            .flex_none()
            .w(px(spec.w * k))
            .h(px(spec.h * k))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if this.enabled {
                    this.set_hover(*hovered, cx);
                } else if !*hovered {
                    this.set_hover(false, cx);
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                if this.enabled && !this.pressed {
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
                if !this.enabled {
                    return;
                }
                if let Some(f) = this.on_click.clone() {
                    f(window, cx);
                }
            }));
        if enabled {
            root = root.cursor_pointer();
        }
        // 얼굴은 히트 상자 밖으로 넘칠 수 있다. 자르지 않는다.
        root.child(div().absolute().left(px(x * k)).top(px(y * k)).w(px(w * k)).h(px(h * k)).child(inner))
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
