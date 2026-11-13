//! 하늘 배경과 구름 그림. main.js의 drawCloud/paintSky를 GPUI 경로 그리기로 옮겼다.
use crate::{shadow, svgpath::{self, Seg}, theme::Theme};
use cloudroom_logic::layout;
use gpui_kit::*;
use std::{cell::RefCell, collections::HashMap, sync::{Arc, OnceLock}};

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

/// sigma를 비율로 양자화하는 간격(5%). 창 크기를 끌어 바꿀 때마다 새 그림자를 굽고(CPU) 이미지(메모리 약 1MB씩)를 쌓지 않게 한다.
/// 5% 차이의 흐림 반경은 눈으로 구별되지 않는다.
const SIGMA_STEP: f32 = 1.05;
/// 캐시 항목 상한. 넘으면 비운다.
const CACHE_LIMIT: usize = 16;

/// 구워 둔 그림자 이미지와 로컬 단위 위치·크기.
struct Baked { img: Arc<RenderImage>, origin: (f32, f32), size: (f32, f32) }

/// 그림자 캐시. 같은 색 항목만 유지한다.
#[derive(Default)]
struct ShadowCache { color: [u32; 3], entries: HashMap<(u32, u32), Baked> }

thread_local! {
    static CACHE: RefCell<ShadowCache> = RefCell::new(ShadowCache::default());
}

/// 마스크를 구워 이미지로 만든다.
fn bake(color: Rgba, alpha: f32, sigma_units: f32) -> Option<Baked> {
    let mask = shadow::build_mask(segs(), shadow::TEXELS_PER_UNIT, sigma_units)?;
    let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let data = shadow::to_bgra(&mask, [to_u8(color.r), to_u8(color.g), to_u8(color.b)], alpha);
    // RenderImage는 BGRA 바이트를 그대로 받는다.
    let buf = image::RgbaImage::from_raw(mask.width as u32, mask.height as u32, data)?;
    Some(Baked { img: Arc::new(RenderImage::new(vec![image::Frame::new(buf)])), origin: mask.origin, size: mask.size })
}

/// sigma를 5% 간격의 값으로 맞춘다. 0 이하는 0이다.
fn quantize_sigma(sigma: f32) -> f32 {
    if sigma <= 0.01 { return 0.0; }
    SIGMA_STEP.powf((sigma.ln() / SIGMA_STEP.ln()).round())
}

/// 캐시에서 이미지를 가져온다. 색이 바뀌면 이전 색 항목은 아틀라스에서도 내린다.
fn cached(window: &mut Window, color: Rgba, alpha: f32, sigma_units: f32) -> Option<(Arc<RenderImage>, (f32, f32), (f32, f32))> {
    let color_key = [color.r.to_bits(), color.g.to_bits(), color.b.to_bits()];
    let key = (quantize_sigma(sigma_units).to_bits(), alpha.to_bits());
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.color != color_key || c.entries.len() >= CACHE_LIMIT {
            for (_, b) in c.entries.drain() { let _ = window.drop_image(b.img); }
            c.color = color_key;
        }
        if !c.entries.contains_key(&key) {
            let baked = bake(color, alpha, f32::from_bits(key.0))?;
            c.entries.insert(key, baked);
        }
        let b = &c.entries[&key];
        Some((b.img.clone(), b.origin, b.size))
    })
}

/// 구름 하나를 그린다. (ox, oy)는 창 좌표의 구름 원점, k는 스테이지 배율, s는 구름 배율(k 포함)이다.
/// 캔버스 그림자의 흐림과 y 오프셋은 구름 배율이 아니라 캔버스 전체(k)만 따라간다.
pub fn paint_cloud(window: &mut Window, theme: &Theme, ox: f32, oy: f32, k: f32, s: f32, alpha: f32, sigma: f32) {
    if alpha > 0.0 && s > 0.0 {
        // 가우시안 sigma(창 px)를 구름 로컬 단위로 바꾼다.
        let sigma_units = sigma * layout::SHADOW_BLUR_PER_SIGMA / 2.0 * k / s;
        if let Some((img, origin, size_u)) = cached(window, theme.cloud_shadow, alpha, sigma_units) {
            let dy = layout::SHADOW_OFFSET_Y * k;
            let bounds = Bounds {
                origin: point(px(ox + origin.0 * s), px(oy + dy + origin.1 * s)),
                size: size(px(size_u.0 * s), px(size_u.1 * s)),
            };
            let _ = window.paint_image(bounds, bounds, Corners::default(), img, 0, false);
        }
    }
    let mut body = PathBuilder::fill();
    build(&mut body, ox, oy, s);
    if let Ok(path) = body.build() {
        window.paint_path(path, linear_gradient(180.0, linear_color_stop(theme.cloud_top, 0.0), linear_color_stop(theme.cloud_bottom, 1.0)));
    }
}

#[cfg(test)]
mod tests {
    use super::quantize_sigma;

    #[core::prelude::v1::test]
    fn nearby_sigmas_share_a_cache_key() {
        assert_eq!(quantize_sigma(30.0).to_bits(), quantize_sigma(30.2).to_bits());
        assert_ne!(quantize_sigma(30.0).to_bits(), quantize_sigma(36.0).to_bits());
        assert_eq!(quantize_sigma(0.0), 0.0);
        assert!((quantize_sigma(30.0) / 30.0 - 1.0).abs() < 0.03);
    }
}
