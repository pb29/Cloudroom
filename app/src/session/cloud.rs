//! 구름 화면의 큰 구름. 원 네 개와 사각형 하나를 겹쳐 그린다 (sessionCloudSvg, main.js L767; css L95-99).
//! GPUI의 그라데이션은 색이 두 개뿐이라, 정지점 네 개짜리 세로 그라데이션을 구간마다 잘라 그린다.
use crate::home::Stage;
use crate::theme::{box_shadow, rgba, Theme};
use crate::ui::style::lerp_rgba;
use cloudroom_logic::layout;
use gpui_kit::*;

/// 그라데이션 정지점의 설계 y와 색. 구름을 내린 만큼(SESSION_CLOUD_DY) 함께 내려간다.
fn stops(t: &Theme) -> [(f32, Rgba); 4] {
    let (y0, y1) = layout::SESSION_CLOUD_GRADIENT_Y;
    let at = |i: usize| layout::SESSION_CLOUD_DY + y0 + (y1 - y0) * layout::SESSION_CLOUD_GRADIENT_STOPS[i];
    [(at(0), t.cloud_top), (at(1), rgba(t.pal.cloud_mid)), (at(2), rgba(t.pal.cloud_low)), (at(3), rgba(t.pal.cloud_foot))]
}

/// 설계 y에서의 구름 색. 스크롤 영역의 가장자리 페이드가 바탕과 이어지게 할 때 쓴다.
pub fn color_at(t: &Theme, y: f32) -> Rgba {
    let s = stops(t);
    if y <= s[0].0 {
        return s[0].1;
    }
    for pair in s.windows(2) {
        let ((ya, ca), (yb, cb)) = (pair[0], pair[1]);
        if y <= yb {
            return lerp_rgba(ca, cb, (y - ya) / (yb - ya));
        }
    }
    s[3].1
}

/// 구름을 이루는 도형의 설계 좌표 (x, y, w, h, 모서리 반지름). 원은 반지름이 절반인 사각형이다.
pub fn shapes() -> [(f32, f32, f32, f32, f32); 5] {
    let dy = layout::SESSION_CLOUD_DY;
    let circle = |(cx, cy, r): (f32, f32, f32)| (cx - r, cy - r + dy, r * 2.0, r * 2.0, r);
    let c = layout::SESSION_CLOUD_SHAPES;
    let (x, y, w, h) = layout::SESSION_CLOUD_RECT;
    [circle(c[0]), circle(c[1]), circle(c[2]), circle(c[3]), (x, y + dy, w, h, 0.0)]
}

/// 구름을 그린다. 그림자를 모두 먼저 깔고 그 위에 몸통을 칠한다.
pub fn paint(window: &mut Window, st: Stage, t: &Theme) {
    let rect = |(x, y, w, h, r): (f32, f32, f32, f32, f32)| (Bounds { origin: point(st.x(x), st.y(y)), size: size(st.s(w), st.s(h)) }, st.s(r));
    let shadow = [box_shadow(t.pal.session_cloud_shadow, st.k)];
    for shape in shapes() {
        let (bounds, radius) = rect(shape);
        window.paint_drop_shadows(bounds, Corners::all(radius), &shadow);
    }
    let s = stops(t);
    // 첫 정지점 위쪽은 한 가지 색이다. 창 위로 벗어난 부분까지 덮도록 넉넉히 올린다.
    let bands = [(f32::MIN, s[0].0, s[0].1, s[0].1), (s[0].0, s[1].0, s[0].1, s[1].1), (s[1].0, s[2].0, s[1].1, s[2].1), (s[2].0, s[3].0, s[2].1, s[3].1)];
    for shape in shapes() {
        let (bounds, radius) = rect(shape);
        let (top, bottom) = (shape.1, shape.1 + shape.3);
        for (y0, y1, c0, c1) in bands {
            // 이 도형과 구간이 겹치는 높이만 잘라서 칠한다.
            let (a, b) = (y0.max(top), y1.min(bottom));
            if b <= a {
                continue;
            }
            let color = |y: f32| if y1 - y0 > 1e6 { c0 } else { lerp_rgba(c0, c1, (y - y0) / (y1 - y0)) };
            let fill_color = linear_gradient(180.0, linear_color_stop(color(a), (a - top) / shape.3), linear_color_stop(color(b), (b - top) / shape.3));
            // 구간 경계는 화면 px에 맞춰 이음매가 비치지 않게 한다.
            let (clip_top, clip_bottom) = (st.y(a).round(), st.y(b).round());
            let clip = Bounds { origin: point(bounds.origin.x, clip_top), size: size(bounds.size.width, clip_bottom - clip_top) };
            window.with_content_mask(Some(ContentMask { bounds: clip }), |window| window.paint_quad(fill(bounds, fill_color).corner_radii(radius)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{color_at, shapes, stops};
    use crate::theme::{Theme, ThemeId};

    #[core::prelude::v1::test]
    fn gradient_runs_from_the_shifted_top_to_the_cloud_foot() {
        let t = Theme::get(ThemeId::Cloudroom);
        let s = stops(&t);
        assert_eq!((s[0].0, s[3].0), (33.0, 618.0));
        // 정지점 위아래 밖은 끝 색 그대로다.
        assert_eq!(color_at(&t, -200.0), s[0].1);
        assert_eq!(color_at(&t, 900.0), s[3].1);
        // 정지점 사이는 두 색의 가운데다.
        let mid = color_at(&t, (s[2].0 + s[3].0) / 2.0);
        assert!((mid.b - (s[2].1.b + s[3].1.b) / 2.0).abs() < 1e-4);
    }

    #[core::prelude::v1::test]
    fn every_shape_ends_at_or_above_the_foot() {
        for (_, y, _, h, _) in shapes() {
            assert!(y + h <= 618.0 + 1e-3);
        }
        // 사각형은 원 네 개의 아래를 잇는다.
        assert_eq!(shapes()[4], (150.0, 333.0, 710.0, 285.0, 0.0));
    }
}
