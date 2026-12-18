//! 구름 그림자용 흐린 알파 마스크. 경로를 래스터화해 박스 블러 3회로 가우시안을 근사한다. GPUI에 의존하지 않는다.
use crate::svgpath::Seg;

/// 경로 단위 하나당 텍셀 수. 마스크는 이 해상도로 한 번 굽고 GPU가 늘려 그린다.
pub const TEXELS_PER_UNIT: f32 = 1.0;
/// 베지어 곡선 하나를 나누는 선분 수.
const CURVE_STEPS: usize = 24;
/// 한 행을 나누는 주사선 수(세로 안티앨리어싱).
const SUBSAMPLES: usize = 4;

/// 블러가 끝난 마스크. coverage는 0..1, 원점과 크기는 구름 로컬(경로) 단위다.
pub struct Mask {
    /// 텍셀 가로 수.
    pub width: usize,
    /// 텍셀 세로 수.
    pub height: usize,
    /// 행 우선 덮임 값(0..1).
    pub coverage: Vec<f32>,
    /// 마스크 좌상단(로컬 단위).
    pub origin: (f32, f32),
    /// 마스크 크기(로컬 단위).
    pub size: (f32, f32),
}

/// 경로 선분을 다각형들로 편다(곡선은 steps개의 선분으로 쪼갠다).
pub fn flatten(segs: &[Seg], steps: usize) -> Vec<Vec<(f32, f32)>> {
    let mut polys: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut cur = (0f32, 0f32);
    for seg in segs {
        match *seg {
            Seg::Move(x, y) => {
                polys.push(vec![(x, y)]);
                cur = (x, y);
            }
            Seg::Line(x, y) => {
                if let Some(p) = polys.last_mut() { p.push((x, y)); }
                cur = (x, y);
            }
            Seg::Cubic(v) => {
                if let Some(p) = polys.last_mut() {
                    for n in 1..=steps {
                        let t = n as f32 / steps as f32;
                        let u = 1.0 - t;
                        let x = u * u * u * cur.0 + 3.0 * u * u * t * v[0] + 3.0 * u * t * t * v[2] + t * t * t * v[4];
                        let y = u * u * u * cur.1 + 3.0 * u * u * t * v[1] + 3.0 * u * t * t * v[3] + t * t * t * v[5];
                        p.push((x, y));
                    }
                }
                cur = (v[4], v[5]);
            }
            Seg::Close => {}
        }
    }
    polys
}

/// 다각형을 w*h 덮임 값으로 채운다(세로 4분할 주사선, 가로는 정확한 부분 덮임). q는 단위당 텍셀 수.
fn rasterize(polys: &[Vec<(f32, f32)>], w: usize, h: usize, q: f32, ox: f32, oy: f32) -> Vec<f32> {
    let mut cov = vec![0f32; w * h];
    let mut xs: Vec<f32> = Vec::new();
    for row in 0..h {
        for sub in 0..SUBSAMPLES {
            let y = row as f32 + (sub as f32 + 0.5) / SUBSAMPLES as f32;
            xs.clear();
            for poly in polys {
                let n = poly.len();
                for i in 0..n {
                    let (a, b) = (poly[i], poly[(i + 1) % n]);
                    let (ay, by) = ((a.1 - oy) * q, (b.1 - oy) * q);
                    if (ay <= y) != (by <= y) {
                        let t = (y - ay) / (by - ay);
                        xs.push(((a.0 - ox) + t * (b.0 - a.0)) * q);
                    }
                }
            }
            xs.sort_by(|a, b| a.total_cmp(b));
            for pair in xs.as_chunks::<2>().0 {
                let (x0, x1) = (pair[0].max(0.0), pair[1].min(w as f32));
                if x1 <= x0 { continue; }
                let (i0, i1) = (x0 as usize, (x1.ceil() as usize).min(w));
                for xi in i0..i1 {
                    let c = (x1.min(xi as f32 + 1.0) - x0.max(xi as f32)).max(0.0);
                    cov[row * w + xi] += c / SUBSAMPLES as f32;
                }
            }
        }
    }
    cov
}

/// 가우시안 근사용 박스 3개의 폭(홀수).
fn box_sizes(sigma: f32) -> [usize; 3] {
    let n = 3.0;
    let ideal = (12.0 * sigma * sigma / n + 1.0).sqrt();
    let mut wl = ideal.floor() as i32;
    if wl % 2 == 0 { wl -= 1; }
    let wu = wl + 2;
    let m = ((12.0 * sigma * sigma - n * (wl * wl) as f32 - 4.0 * n * wl as f32 - 3.0 * n) / (-4.0 * wl as f32 - 4.0)).round() as i32;
    let mut out = [0usize; 3];
    for (i, o) in out.iter_mut().enumerate() {
        *o = (if (i as i32) < m { wl } else { wu }).max(1) as usize;
    }
    out
}

/// 한 방향 박스 블러. 바깥은 0으로 본다.
fn box_pass(src: &[f32], dst: &mut [f32], w: usize, h: usize, r: usize, horizontal: bool) {
    let (len, lines, stride_in, stride_line) = if horizontal { (w, h, 1, w) } else { (h, w, w, 1) };
    let inv = 1.0 / (2 * r + 1) as f32;
    for l in 0..lines {
        let base = l * stride_line;
        let at = |i: isize| -> f32 { if i < 0 || i >= len as isize { 0.0 } else { src[base + i as usize * stride_in] } };
        let mut acc = 0.0;
        for i in -(r as isize)..=(r as isize) { acc += at(i); }
        for i in 0..len as isize {
            dst[base + i as usize * stride_in] = acc * inv;
            acc += at(i + r as isize + 1) - at(i - r as isize);
        }
    }
}

/// 덮임 값을 가로·세로 박스 블러 3회로 흐린다. sigma는 텍셀 단위.
fn blur(cov: &mut [f32], w: usize, h: usize, sigma: f32) {
    if sigma <= 0.0 { return; }
    let mut tmp = vec![0f32; w * h];
    for r in box_sizes(sigma).map(|b| b / 2) {
        box_pass(cov, &mut tmp, w, h, r, true);
        box_pass(&tmp, cov, w, h, r, false);
    }
}

/// 경로의 흐린 마스크를 만든다. sigma_units는 경로 단위의 가우시안 sigma, q는 단위당 텍셀 수.
pub fn build_mask(segs: &[Seg], q: f32, sigma_units: f32) -> Option<Mask> {
    let polys = flatten(segs, CURVE_STEPS);
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &(x, y) in polys.iter().flatten() {
        x0 = x0.min(x);
        y0 = y0.min(y);
        x1 = x1.max(x);
        y1 = y1.max(y);
    }
    if x1 < x0 || y1 < y0 { return None; }
    // 3 sigma 바깥까지 여백을 둬 블러가 잘리지 않게 한다.
    let pad = sigma_units.max(0.0) * 3.0 + 2.0;
    let (ox, oy) = (x0 - pad, y0 - pad);
    let (lw, lh) = (x1 - x0 + pad * 2.0, y1 - y0 + pad * 2.0);
    let (w, h) = ((lw * q).ceil() as usize, (lh * q).ceil() as usize);
    let mut coverage = rasterize(&polys, w, h, q, ox, oy);
    blur(&mut coverage, w, h, sigma_units * q);
    Some(Mask { width: w, height: h, coverage, origin: (ox, oy), size: (lw, lh) })
}

/// 마스크를 BGRA 바이트로 바꾼다(비-premultiplied). 색은 상수, 알파는 덮임×alpha.
pub fn to_bgra(mask: &Mask, rgb: [u8; 3], alpha: f32) -> Vec<u8> {
    let mut out = Vec::with_capacity(mask.coverage.len() * 4);
    for c in &mask.coverage {
        out.extend_from_slice(&[rgb[2], rgb[1], rgb[0], ((c * alpha).clamp(0.0, 1.0) * 255.0 + 0.5) as u8]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square() -> Vec<Seg> {
        vec![Seg::Move(0.0, 0.0), Seg::Line(40.0, 0.0), Seg::Line(40.0, 40.0), Seg::Line(0.0, 40.0), Seg::Close]
    }

    #[test]
    fn coverage_sum_matches_area() {
        let m = build_mask(&square(), 1.0, 0.0).unwrap();
        let sum: f32 = m.coverage.iter().sum();
        assert!((sum - 1600.0).abs() < 1.0, "sum={sum}");
    }

    #[test]
    fn blur_preserves_sum_with_padding() {
        let m = build_mask(&square(), 1.0, 4.0).unwrap();
        let sum: f32 = m.coverage.iter().sum();
        assert!((sum - 1600.0).abs() < 16.0, "sum={sum}");
        assert!(m.coverage.iter().all(|c| (-0.001..=1.001).contains(c)));
    }

    #[test]
    fn dimensions_follow_padding_and_q() {
        let m = build_mask(&square(), 1.0, 4.0).unwrap();
        let pad = 4.0 * 3.0 + 2.0;
        assert_eq!(m.origin, (-pad, -pad));
        assert_eq!(m.size, (40.0 + 2.0 * pad, 40.0 + 2.0 * pad));
        assert_eq!((m.width, m.height), (m.size.0.ceil() as usize, m.size.1.ceil() as usize));
        assert_eq!(m.coverage.len(), m.width * m.height);
        let m2 = build_mask(&square(), 2.0, 4.0).unwrap();
        assert_eq!(m2.width, (m2.size.0 * 2.0).ceil() as usize);
    }

    #[test]
    fn box_sizes_sane() {
        for sigma in [1.0f32, 3.0, 9.0, 13.5] {
            let b = box_sizes(sigma);
            assert!(b.iter().all(|w| w % 2 == 1));
            // 박스 3개의 분산 합이 sigma^2 근처
            let var: f32 = b.iter().map(|&w| ((w * w) as f32 - 1.0) / 12.0).sum();
            assert!((var.sqrt() - sigma).abs() < 0.6, "sigma={sigma} got {}", var.sqrt());
        }
    }

    #[test]
    fn bgra_layout() {
        let m = Mask { width: 2, height: 1, coverage: vec![1.0, 0.5], origin: (0.0, 0.0), size: (2.0, 1.0) };
        let px = to_bgra(&m, [10, 20, 30], 0.5);
        assert_eq!(px, vec![30, 20, 10, 128, 30, 20, 10, 64]);
    }

    #[test]
    fn empty_path_has_no_mask() {
        assert!(build_mask(&[], 1.0, 3.0).is_none());
    }
}
