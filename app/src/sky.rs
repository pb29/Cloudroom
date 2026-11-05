//! 하늘 배경과 구름 그림. main.js의 drawCloud/paintSky를 GPUI 경로 그리기로 옮겼다.
use crate::{svgpath::{self, Seg}, theme::Theme};
use gpui_kit::*;
use std::sync::OnceLock;

pub const CLOUD_PATH: &str = "M388.527 317.44H101.915C54.679 317.44 16.386 279.073 16.386 231.744c0-42.356 30.678-77.512 70.979-84.436-.747-4.387-1.158-8.888-1.158-13.489 0-44 35.6-79.669 79.513-79.669 14.343 0 27.786 3.824 39.404 10.482C226.646 30.651 264.524 8.095 307.663 8.095c63.092 0 114.932 48.241 120.801 109.916 37.233 15.702 63.375 52.597 63.375 95.613 0 57.208-46.238 103.593-103.312 103.69Z";

fn segs() -> &'static [Seg] {
    static SEGS: OnceLock<Vec<Seg>> = OnceLock::new();
    SEGS.get_or_init(|| svgpath::parse(CLOUD_PATH))
}

fn pt(ox: f32, oy: f32, s: f32, x: f32, y: f32) -> Point<Pixels> { point(px(ox + x * s), px(oy + y * s)) }

fn build(builder: &mut PathBuilder, ox: f32, oy: f32, s: f32) {
    for seg in segs() {
        match *seg {
            Seg::Move(x, y) => builder.move_to(pt(ox, oy, s, x, y)),
            Seg::Line(x, y) => builder.line_to(pt(ox, oy, s, x, y)),
            Seg::Cubic(v) => builder.cubic_bezier_to(pt(ox, oy, s, v[4], v[5]), pt(ox, oy, s, v[0], v[1]), pt(ox, oy, s, v[2], v[3])),
            Seg::Close => builder.close(),
        }
    }
}

/// 구름 하나를 그린다. (ox, oy)는 창 좌표의 구름 원점, s는 화면 배율, shadow는 (alpha, sigma)다.
pub fn paint_cloud(window: &mut Window, theme: &Theme, ox: f32, oy: f32, s: f32, alpha: f32, sigma: f32) {
    // 캔버스의 그림자 흐림을 겹친 굵은 선으로 흉내 낸다. 아래로 6px 내려서 그린다.
    let alpha = alpha * theme.cloud_shadow_alpha_scale;
    if alpha > 0.0 {
        const LAYERS: usize = 7;
        let blur = sigma * 3.0 * s;
        for i in 0..LAYERS {
            let width = blur * (i as f32 + 1.0) / LAYERS as f32 * 1.4;
            let mut stroke = PathBuilder::stroke(px(width));
            build(&mut stroke, ox, oy + 6.0 * s, s);
            if let Ok(path) = stroke.build() {
                let mut color = theme.cloud_shadow;
                color.a = alpha / LAYERS as f32 * 1.6;
                window.paint_path(path, color);
            }
        }
        let mut fill = PathBuilder::fill();
        build(&mut fill, ox, oy + 6.0 * s, s);
        if let Ok(path) = fill.build() {
            let mut color = theme.cloud_shadow;
            color.a = alpha * 0.8;
            window.paint_path(path, color);
        }
    }
    let mut body = PathBuilder::fill();
    build(&mut body, ox, oy, s);
    if let Ok(path) = body.build() {
        window.paint_path(path, linear_gradient(180.0, linear_color_stop(theme.cloud_top, 0.0), linear_color_stop(theme.cloud_bottom, 1.0)));
    }
}
