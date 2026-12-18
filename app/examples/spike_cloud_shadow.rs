//! 스파이크: 구름의 흐린 그림자. 왼쪽은 지금의 겹친 선 방식, 오른쪽은 CPU 알파 마스크 + 박스 블러 이미지.
//! 실행: cargo run -p cloudroom-app --example spike_cloud_shadow [저장폴더]  (폴더를 주면 PNG를 찍고 끝낸다)
use gpui::*;
use std::{path::PathBuf, sync::Arc, time::{Duration, Instant}};

const CLOUD_PATH: &str = "M388.527 317.44H101.915C54.679 317.44 16.386 279.073 16.386 231.744c0-42.356 30.678-77.512 70.979-84.436-.747-4.387-1.158-8.888-1.158-13.489 0-44 35.6-79.669 79.513-79.669 14.343 0 27.786 3.824 39.404 10.482C226.646 30.651 264.524 8.095 307.663 8.095c63.092 0 114.932 48.241 120.801 109.916 37.233 15.702 63.375 52.597 63.375 95.613 0 57.208-46.238 103.593-103.312 103.69Z";

// ---- svgpath.rs 복사 (M L H V C Z, 대소문자) ----
#[derive(Clone, Copy)]
enum Seg { Move(f32, f32), Line(f32, f32), Cubic([f32; 6]), Close }

fn parse(d: &str) -> Vec<Seg> {
    let mut out = Vec::new();
    let b: Vec<char> = d.chars().collect();
    let (mut i, mut cur, mut start, mut cmd) = (0usize, (0f32, 0f32), (0f32, 0f32), ' ');
    let number = |i: &mut usize| -> Option<f32> {
        while *i < b.len() && (b[*i] == ',' || b[*i].is_whitespace()) { *i += 1; }
        let begin = *i;
        if *i < b.len() && (b[*i] == '-' || b[*i] == '+') { *i += 1; }
        let mut dot = false;
        while *i < b.len() { let c = b[*i]; if c.is_ascii_digit() { *i += 1 } else if c == '.' && !dot { dot = true; *i += 1 } else { break } }
        if begin == *i { return None; }
        b[begin..*i].iter().collect::<String>().parse().ok()
    };
    while i < b.len() {
        while i < b.len() && (b[i] == ',' || b[i].is_whitespace()) { i += 1; }
        if i >= b.len() { break; }
        if b[i].is_ascii_alphabetic() { cmd = b[i]; i += 1; if matches!(cmd, 'Z' | 'z') { out.push(Seg::Close); cur = start; continue; } }
        let rel = cmd.is_ascii_lowercase();
        let (bx, by) = if rel { cur } else { (0.0, 0.0) };
        match cmd.to_ascii_uppercase() {
            'M' => { let (Some(x), Some(y)) = (number(&mut i), number(&mut i)) else { break }; cur = (bx + x, by + y); start = cur; out.push(Seg::Move(cur.0, cur.1)); cmd = if rel { 'l' } else { 'L' }; }
            'L' => { let (Some(x), Some(y)) = (number(&mut i), number(&mut i)) else { break }; cur = (bx + x, by + y); out.push(Seg::Line(cur.0, cur.1)); }
            'H' => { let Some(x) = number(&mut i) else { break }; cur.0 = bx + x; out.push(Seg::Line(cur.0, cur.1)); }
            'V' => { let Some(y) = number(&mut i) else { break }; cur.1 = by + y; out.push(Seg::Line(cur.0, cur.1)); }
            'C' => {
                let mut v = [0f32; 6];
                let mut ok = true;
                for (n, slot) in v.iter_mut().enumerate() {
                    match number(&mut i) { Some(f) => *slot = f + if rel { if n % 2 == 0 { bx } else { by } } else { 0.0 }, None => { ok = false; break } }
                }
                if !ok { break; }
                cur = (v[4], v[5]);
                out.push(Seg::Cubic(v));
            }
            _ => break,
        }
    }
    out
}

fn segs() -> &'static [Seg] {
    static S: std::sync::OnceLock<Vec<Seg>> = std::sync::OnceLock::new();
    S.get_or_init(|| parse(CLOUD_PATH))
}

// ---- 테마 (palette.rs 값) ----
#[derive(Clone, Copy, PartialEq)]
struct Theme { name: &'static str, sky: Rgba, top: Rgba, bottom: Rgba, shadow: Rgba }

fn themes() -> [Theme; 2] {
    [
        Theme { name: "cloudroom", sky: rgb(0x66ccff).into(), top: rgb(0xffffff).into(), bottom: rgb(0xeff8ff).into(), shadow: Rgba { r: 79.0 / 255.0, g: 123.0 / 255.0, b: 153.0 / 255.0, a: 1.0 } },
        Theme { name: "darkcloud", sky: rgb(0x101925).into(), top: rgb(0x27374c).into(), bottom: rgb(0x27374c).into(), shadow: Rgba { r: 0.0, g: 0.0, b: 0.0, a: 1.0 } },
    ]
}

// 구름 파라미터 (layout.rs MAIN_CLOUD)
const CX: f32 = 306.33;
const CY: f32 = 295.56;
const CSCALE: f32 = 1.3906;
const ALPHA0: f32 = 0.09;
/// 비교하기 쉽게 알파를 키우는 배율(환경변수 SHADOW_BOOST, 기본 1).
fn alpha() -> f32 { ALPHA0 * std::env::var("SHADOW_BOOST").ok().and_then(|v| v.parse().ok()).unwrap_or(1.0) }
const SIGMA: f32 = 6.0;
const BLUR_PER_SIGMA: f32 = 3.0;
const OFFSET_Y: f32 = 6.0;

fn pt(ox: f32, oy: f32, s: f32, x: f32, y: f32) -> Point<Pixels> { point(px(ox + x * s), px(oy + y * s)) }

fn build(b: &mut PathBuilder, ox: f32, oy: f32, s: f32) {
    for seg in segs() {
        match *seg {
            Seg::Move(x, y) => b.move_to(pt(ox, oy, s, x, y)),
            Seg::Line(x, y) => b.line_to(pt(ox, oy, s, x, y)),
            Seg::Cubic(v) => b.cubic_bezier_to(pt(ox, oy, s, v[4], v[5]), pt(ox, oy, s, v[0], v[1]), pt(ox, oy, s, v[2], v[3])),
            Seg::Close => b.close(),
        }
    }
}

// ---- 방법 A: 지금의 겹친 선 (sky.rs paint_cloud 복사) ----
fn paint_cloud_strokes(window: &mut Window, t: &Theme, ox: f32, oy: f32, k: f32, s: f32) {
    let dy = OFFSET_Y * k;
    const LAYERS: usize = 7;
    let blur = SIGMA * BLUR_PER_SIGMA * k;
    for i in 0..LAYERS {
        let width = blur * (i as f32 + 1.0) / LAYERS as f32 * 1.4;
        let mut stroke = PathBuilder::stroke(px(width));
        build(&mut stroke, ox, oy + dy, s);
        if let Ok(path) = stroke.build() {
            let mut c = t.shadow;
            c.a = alpha() / LAYERS as f32 * 1.6;
            window.paint_path(path, c);
        }
    }
    let mut fill = PathBuilder::fill();
    build(&mut fill, ox, oy + dy, s);
    if let Ok(path) = fill.build() { let mut c = t.shadow; c.a = alpha() * 0.8; window.paint_path(path, c); }
    paint_body(window, t, ox, oy, s);
}

fn paint_body(window: &mut Window, t: &Theme, ox: f32, oy: f32, s: f32) {
    let mut body = PathBuilder::fill();
    build(&mut body, ox, oy, s);
    if let Ok(path) = body.build() {
        window.paint_path(path, linear_gradient(180.0, linear_color_stop(t.top, 0.0), linear_color_stop(t.bottom, 1.0)));
    }
}

// ---- 방법 B: CPU 마스크 -> 박스 블러 3회 -> 틴트 이미지 ----

/// 구름 로컬 좌표(경로 단위)에서의 마스크. 구름 크기와 sigma의 비가 k와 무관하므로 k가 바뀌어도 다시 만들 필요가 없다.
struct ShadowMask { img: Arc<RenderImage>, origin: (f32, f32), size: (f32, f32) } // 로컬 단위의 좌상단과 크기

fn flatten() -> Vec<Vec<(f32, f32)>> {
    let mut polys: Vec<Vec<(f32, f32)>> = Vec::new();
    let mut cur = (0f32, 0f32);
    for seg in segs() {
        match *seg {
            Seg::Move(x, y) => { polys.push(vec![(x, y)]); cur = (x, y); }
            Seg::Line(x, y) => { polys.last_mut().unwrap().push((x, y)); cur = (x, y); }
            Seg::Cubic(v) => {
                let p = polys.last_mut().unwrap();
                for n in 1..=24 {
                    let t = n as f32 / 24.0; let u = 1.0 - t;
                    let x = u * u * u * cur.0 + 3.0 * u * u * t * v[0] + 3.0 * u * t * t * v[2] + t * t * t * v[4];
                    let y = u * u * u * cur.1 + 3.0 * u * u * t * v[1] + 3.0 * u * t * t * v[3] + t * t * t * v[5];
                    p.push((x, y));
                }
                cur = (v[4], v[5]);
            }
            Seg::Close => {}
        }
    }
    polys
}

/// 다각형을 세로 4분할 주사선으로 채우고 가로는 정확한 부분 덮임을 쓴다.
fn rasterize(polys: &[Vec<(f32, f32)>], w: usize, h: usize, q: f32, ox: f32, oy: f32) -> Vec<f32> {
    let mut cov = vec![0f32; w * h];
    const SUB: usize = 4;
    let mut xs: Vec<f32> = Vec::new();
    for row in 0..h {
        for sub in 0..SUB {
            let y = row as f32 + (sub as f32 + 0.5) / SUB as f32;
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
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap());
            for pair in xs.chunks_exact(2) {
                let (x0, x1) = (pair[0].max(0.0), pair[1].min(w as f32));
                if x1 <= x0 { continue; }
                let (i0, i1) = (x0 as usize, (x1.ceil() as usize).min(w));
                for xi in i0..i1 {
                    let c = (x1.min(xi as f32 + 1.0) - x0.max(xi as f32)).max(0.0);
                    cov[row * w + xi] += c / SUB as f32;
                }
            }
        }
    }
    cov
}

/// 가우시안 근사용 박스 3개의 폭 (Kutskir 방식).
fn box_sizes(sigma: f32) -> [usize; 3] {
    let n = 3.0;
    let ideal = (12.0 * sigma * sigma / n + 1.0).sqrt();
    let mut wl = ideal.floor() as i32; if wl % 2 == 0 { wl -= 1; }
    let wu = wl + 2;
    let m = ((12.0 * sigma * sigma - n * (wl * wl) as f32 - 4.0 * n * wl as f32 - 3.0 * n) / (-4.0 * wl as f32 - 4.0)).round() as i32;
    let mut out = [0usize; 3];
    for (i, o) in out.iter_mut().enumerate() { *o = (if (i as i32) < m { wl } else { wu }).max(1) as usize; }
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

fn blur(cov: &mut Vec<f32>, w: usize, h: usize, sigma_px: f32) {
    let mut tmp = vec![0f32; w * h];
    for r in box_sizes(sigma_px).map(|b| b / 2) {
        box_pass(cov, &mut tmp, w, h, r, true);
        box_pass(&tmp, cov, w, h, r, false);
    }
}

/// 마스크를 만든다. q는 경로 단위당 텍셀 수. sigma_units는 경로 단위의 가우시안 sigma.
fn make_mask(color: Rgba, alpha: f32, q: f32, sigma_units: f32) -> ShadowMask {
    let polys = flatten();
    let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for &(x, y) in polys.iter().flatten() { x0 = x0.min(x); y0 = y0.min(y); x1 = x1.max(x); y1 = y1.max(y); }
    let pad = sigma_units * 3.0 + 2.0;
    let (ox, oy) = (x0 - pad, y0 - pad);
    let (lw, lh) = (x1 - x0 + pad * 2.0, y1 - y0 + pad * 2.0);
    let (w, h) = ((lw * q).ceil() as usize, (lh * q).ceil() as usize);
    let mut cov = rasterize(&polys, w, h, q, ox, oy);
    blur(&mut cov, w, h, sigma_units * q);
    // GPUI 스프라이트 셰이더는 곱해지지 않은(비-premultiplied) BGRA를 기대한다. 색은 상수라 가장자리 번짐이 없다.
    let (r, g, b) = ((color.r * 255.0 + 0.5) as u8, (color.g * 255.0 + 0.5) as u8, (color.b * 255.0 + 0.5) as u8);
    let mut px_data = Vec::with_capacity(w * h * 4);
    for c in &cov { px_data.extend_from_slice(&[b, g, r, ((c * alpha).clamp(0.0, 1.0) * 255.0 + 0.5) as u8]); }
    let buf = image::RgbaImage::from_raw(w as u32, h as u32, px_data).unwrap();
    let img = Arc::new(RenderImage::new(vec![image::Frame::new(buf)]));
    ShadowMask { img, origin: (ox, oy), size: (lw, lh) }
}

/// 테마별 캐시. 마스크는 구름 로컬 좌표라 창 크기(k)와 무관하고, 테마가 바뀔 때만 다시 만든다.
#[derive(Default)]
struct MaskCache { entry: Option<(&'static str, f32, ShadowMask)> } // (테마, q, 마스크)

fn paint_cloud_mask(window: &mut Window, cache: &mut MaskCache, t: &Theme, ox: f32, oy: f32, k: f32, s: f32, q: f32) {
    let sigma_units = SIGMA * BLUR_PER_SIGMA / 2.0 * k / s; // 캔버스 sigma는 k만 따르고, 로컬 단위로는 k/s
    if !matches!(&cache.entry, Some((n, qq, _)) if *n == t.name && *qq == q) {
        let t0 = Instant::now();
        let m = make_mask(t.shadow, alpha(), q, sigma_units);
        let (w, h) = (m.img.size(0).width.0, m.img.size(0).height.0);
        println!("마스크 생성 {} q={q}: {w}x{h} ({} KB) {:.1} ms", t.name, w * h * 4 / 1024, t0.elapsed().as_secs_f64() * 1000.0);
        cache.entry = Some((t.name, q, m));
    }
    let m = &cache.entry.as_ref().unwrap().2;
    let bounds = Bounds { origin: point(px(ox + m.origin.0 * s), px(oy + OFFSET_Y * k + m.origin.1 * s)), size: size(px(m.size.0 * s), px(m.size.1 * s)) };
    let _ = window.paint_image(bounds, bounds, Corners::default(), m.img.clone(), 0, false);
    paint_body(window, t, ox, oy, s);
}

// ---- 창 ----
const STAGE_H: f32 = 760.0; // 홈은 692지만 그림자 아래쪽도 보이도록 조금 더 보여 준다
const K: f32 = 0.6;

struct Demo { theme: usize, q: f32, cache: Rc<RefCell<MaskCache>> }
use std::{cell::RefCell, rc::Rc};

impl Render for Demo {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = themes()[self.theme];
        let (q, cache) = (self.q, self.cache.clone());
        let panel_w = 951.0 * K;
        let panel_h = STAGE_H * K;
        let sky_layer = canvas(|_, _, _| (), move |b, _, window, _| {
            let half = panel_w;
            let (x0, y0) = (f32::from(b.origin.x), f32::from(b.origin.y));
            let s = CSCALE * K;
            for (i, left) in [true, false].into_iter().enumerate() {
                let px0 = x0 + i as f32 * half;
                window.paint_quad(fill(Bounds { origin: point(px(px0), px(y0)), size: size(px(half), px(panel_h)) }, t.sky));
                window.with_content_mask(Some(ContentMask { bounds: Bounds { origin: point(px(px0), px(y0)), size: size(px(half), px(panel_h)) } }), |window| {
                    let (ox, oy) = (px0 + CX * K, y0 + CY * K);
                    if left { paint_cloud_strokes(window, &t, ox, oy, K, s) } else { paint_cloud_mask(window, &mut cache.borrow_mut(), &t, ox, oy, K, s, q) }
                });
            }
        }).size_full();
        div().size_full().relative().bg(t.sky).child(sky_layer)
            .child(div().absolute().top(px(6.0)).left(px(10.0)).text_size(px(14.0)).text_color(rgb(0x000000)).child(format!("겹친 선 (현재) / {}", t.name)))
            .child(div().absolute().top(px(6.0)).left(px(panel_w + 10.0)).text_size(px(14.0)).text_color(rgb(0x000000)).child(format!("마스크+블러 q={}", self.q)))
    }
}

fn main() {
    let out: Option<PathBuf> = std::env::args().nth(1).map(PathBuf::from);
    let q: f32 = std::env::args().nth(2).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    let theme0: usize = std::env::args().nth(3).and_then(|s| s.parse().ok()).unwrap_or(0);
    // 비용 측정: 홈 큰 구름을 951x692@2x에서 기기 해상도로 만든 경우(q = s*k*2)와 고정 해상도(q=1)
    {
        let t = themes()[0];
        for (label, q) in [("고정 q=1", 1.0f32), ("기기 해상도 @2x", CSCALE * 2.0), ("기기 해상도 @1x", CSCALE)] {
            let sigma_units = SIGMA * BLUR_PER_SIGMA / 2.0 / CSCALE;
            let t0 = Instant::now();
            let m = make_mask(t.shadow, alpha(), q, sigma_units);
            let (w, h) = (m.img.size(0).width.0, m.img.size(0).height.0);
            println!("[벤치] {label}: {w}x{h} {} KB, {:.1} ms (래스터+블러+변환)", w * h * 4 / 1024, t0.elapsed().as_secs_f64() * 1000.0);
        }
    }
    gpui_platform::application().run(move |cx| {
        gpui_component::init(cx);
        let (w, h) = (951.0 * K * 2.0, STAGE_H * K);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(w), px(h)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("spike_cloud_shadow".into()), ..Default::default() }),
            ..Default::default()
        };
        let (handle, view) = cloudroom_app::open_window(options, cx, move |_, cx| cx.new(|_| Demo { theme: theme0, q, cache: Rc::default() })).expect("window");
        cx.spawn(async move |cx| {
            if let Some(dir) = out {
                std::fs::create_dir_all(&dir).ok();
                for (n, th) in [theme0, 1 - theme0].into_iter().enumerate() {
                    cx.background_executor().timer(Duration::from_millis(700)).await;
                    let _ = cx.update(|cx| view.update(cx, |d, cx| { d.theme = th; cx.notify(); }));
                    cx.background_executor().timer(Duration::from_millis(1200)).await;
                    let r = cx.update(|cx| cx.update_window(handle, |_, window, cx| { window.draw(cx).clear(cx); window.render_to_image() })).and_then(|r| r);
                    match r {
                        Ok(img) => {
                            // 왼쪽(선)과 오른쪽(마스크) 구름 아래 같은 위치의 세로 픽셀열을 찍는다
                            let col = |x: u32| (430..456).step_by(4).map(|y| { let w = img.size().width.0 as usize; let p = &img.pixels()[y * w + x as usize]; format!("{},{},{}", p[0], p[1], p[2]) }).collect::<Vec<_>>().join(" | ");
                            println!("px 선  x=400: {}\npx 마스크 x=971: {}", col(400), col(971));
                            let size = img.size();
                            let mut rgba = Vec::with_capacity(img.as_bytes().len());
                            for p in img.pixels() { rgba.extend_from_slice(&[p[2], p[1], p[0], p[3]]); } // BGRA -> RGBA
                            let raw = image::RgbaImage::from_raw(size.width.0 as u32, size.height.0 as u32, rgba).expect("pixel buffer");
                            let png_path = dir.join(format!("shadow_{}_q{}.png", themes()[th].name, q));
                            let mut file = std::fs::File::create(&png_path).expect("save");
                            image::DynamicImage::ImageRgba8(raw).write_to(&mut file, image::ImageFormat::Png).expect("save");
                            println!("saved {} {}x{} (n={n})", png_path.display(), size.width.0, size.height.0); }
                        Err(e) => println!("render_to_image 실패: {e}"),
                    }
                }
                cx.update(|cx| cx.quit());
            } else {
                // 6초마다 테마를 바꿔 캐시 재생성을 보여 주고 20초 뒤 끝낸다
                for i in 1..=3 {
                    cx.background_executor().timer(Duration::from_secs(6)).await;
                    let _ = cx.update(|cx| view.update(cx, |d, cx| { d.theme = i % 2; cx.notify(); }));
                }
                cx.background_executor().timer(Duration::from_secs(2)).await;
                cx.update(|cx| cx.quit());
            }
        }).detach();
        cx.on_window_closed(|cx, _| { if cx.windows().is_empty() { cx.quit(); } }).detach();
    });
}
