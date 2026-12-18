//! 부품과 화면이 함께 쓰는 꾸밈 도우미: 길이 단위, 색 섞기, 호버 진행도, 글자 너비.
use gpui::*;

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
                crate::chrome::fit(f32::from(v.width), f32::from(v.height)).k
            }
            Unit::Fixed => 1.0,
        }
    }
}

/// 자주 쓰는 배치.
pub trait Layout: Styled {
    /// 안의 것을 가로세로 가운데에 둔다.
    fn centered(self) -> Self {
        self.flex().items_center().justify_center()
    }

    /// 부모 전체를 덮는다.
    fn cover(self) -> Self {
        self.absolute().top_0().left_0().size_full()
    }
}

impl<T: Styled> Layout for T {}

/// 직접 칠하기만 하는 층.
pub fn painted(paint: impl FnOnce(Bounds<Pixels>, &mut Window) + 'static) -> Canvas<()> {
    canvas(|_, _, _| (), move |bounds, _, window, _| paint(bounds, window))
}

/// 두 색을 t(0..1)만큼 섞는다.
pub fn lerp_rgba(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    Rgba { r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t, a: a.a + (b.a - a.a) * t }
}

/// 호버 배율(1..hover_scale)을 색 전환 진행도(0..1)로 바꾼다.
/// CSS의 색 전환(.15s)이 배율 전환(.14s)과 거의 같아서 배율을 따라가게 한다. 커지지 않는 버튼은 0이다.
pub fn hover_progress(scale: f32, hover_scale: f32) -> f32 {
    if hover_scale <= 1.0 { 0.0 } else { ((scale - 1.0) / (hover_scale - 1.0)).clamp(0.0, 1.0) }
}

/// 한 줄 글자의 너비를 잰다. 크기는 px.
pub fn measure(window: &Window, text: &str, size: f32, weight: FontWeight) -> f32 {
    measure_with(window.text_system(), text, size, weight)
}

/// 창이 없는 곳에서 한 줄 글자의 너비를 잰다. 창이 있으면 `measure`를 쓴다.
pub fn measure_without_window(cx: &App, text: &str, size: f32, weight: FontWeight) -> f32 {
    measure_with(&WindowTextSystem::new(cx.text_system().clone()), text, size, weight)
}

fn measure_with(system: &WindowTextSystem, text: &str, size: f32, weight: FontWeight) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let run = TextRun { len: text.len(), font: Font { weight, ..crate::font::font() }, color: black(), background_color: None, underline: None, strikethrough: None };
    f32::from(system.shape_line(text.to_owned().into(), px(size), &[run], None).width)
}

#[cfg(test)]
mod tests {
    use super::{hover_progress, lerp_rgba};
    use gpui::Rgba;

    #[core::prelude::v1::test]
    fn hover_progress_follows_scale() {
        assert_eq!(hover_progress(1.0, 1.04), 0.0);
        assert!((hover_progress(1.02, 1.04) - 0.5).abs() < 1e-4);
        assert_eq!(hover_progress(1.5, 1.03), 1.0);
        // 커지지 않는 버튼.
        assert_eq!(hover_progress(1.0, 1.0), 0.0);
    }

    #[core::prelude::v1::test]
    fn lerp_mixes_channels() {
        let c = lerp_rgba(Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }, Rgba { r: 1.0, g: 0.5, b: 1.0, a: 1.0 }, 0.5);
        assert_eq!((c.r, c.g, c.b, c.a), (0.5, 0.25, 0.5, 0.5));
    }
}
