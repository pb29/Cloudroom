//! 스파이크: 버튼 호버 스케일. GPUI에는 div용 변환이 없어서 지오메트리를 프레임마다 직접 스케일한다.
use gpui::*;
use std::time::{Duration, Instant};

const FONT: &str = if cfg!(target_os = "macos") { "Apple SD Gothic Neo" } else { "Malgun Gothic" };

/// CSS cubic-bezier(x1,y1,x2,y2)와 같은 이징. 진행도 x에서 t를 풀어 y를 돌려준다.
fn cubic_bezier(x1: f32, y1: f32, x2: f32, y2: f32) -> impl Fn(f32) -> f32 {
    let at = move |a: f32, b: f32, t: f32| 3.0 * a * (1.0 - t).powi(2) * t + 3.0 * b * (1.0 - t) * t * t + t * t * t;
    move |x: f32| {
        let x = x.clamp(0.0, 1.0);
        // 이분법으로 충분하다. 20번이면 오차가 1e-6 아래다.
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        for _ in 0..20 {
            let mid = (lo + hi) / 2.0;
            if at(x1, x2, mid) < x { lo = mid } else { hi = mid }
        }
        at(y1, y2, (lo + hi) / 2.0)
    }
}

/// CSS의 `ease`.
fn ease(x: f32) -> f32 { cubic_bezier(0.25, 0.1, 0.25, 1.0)(x) }

#[derive(Clone, Copy)]
enum Kind { Text(&'static str, f32, bool), Icon }

/// 버튼 하나: 기본 사각형, 변환 기준점, 목표 배율, 시간.
struct Spec { x: f32, y: f32, w: f32, h: f32, radius: f32, origin: (f32, f32), scale: f32, ms: u64, bg: Option<u32>, fg: u32, kind: Kind }

/// 호버 전환 상태. 방향이 바뀌면 지금 값에서 다시 출발한다.
struct Anim { from: f32, to: f32, start: Instant, hovered: bool }

impl Anim {
    fn value(&self, ms: u64, now: Instant) -> f32 {
        let t = now.duration_since(self.start).as_secs_f32() / (ms as f32 / 1000.0);
        if t >= 1.0 { self.to } else { self.from + (self.to - self.from) * ease(t) }
    }
    fn running(&self, ms: u64, now: Instant) -> bool { now.duration_since(self.start) < Duration::from_millis(ms) }
}

struct Demo { specs: Vec<Spec>, anims: Vec<Anim>, log: bool }

fn rgb_(v: u32) -> Rgba { rgb(v) }

/// 44 기준 viewBox 안의 선 그리기.
fn stroke(window: &mut Window, origin: Point<Pixels>, size: f32, width: f32, color: Rgba, pts: &[(f32, f32)]) {
    let u = size / 44.0;
    let mut b = PathBuilder::stroke(px(width * u));
    for (i, (x, y)) in pts.iter().enumerate() {
        let p = point(origin.x + px(x * u), origin.y + px(y * u));
        if i == 0 { b.move_to(p) } else { b.line_to(p) }
    }
    if let Ok(path) = b.build() { window.paint_path(path, color); }
}

fn circle(window: &mut Window, origin: Point<Pixels>, size: f32, width: f32, color: Rgba, c: (f32, f32), r: f32) {
    let pts: Vec<(f32, f32)> = (0..=48).map(|i| { let a = i as f32 / 48.0 * std::f32::consts::TAU; (c.0 + r * a.cos(), c.1 + r * a.sin()) }).collect();
    stroke(window, origin, size, width, color, &pts);
}

impl Render for Demo {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let mut root = div().size_full().relative().overflow_hidden().bg(rgb_(0x66ccff));
        let mut animating = false;
        for (i, spec) in self.specs.iter().enumerate() {
            let s = self.anims[i].value(spec.ms, now);
            animating |= self.anims[i].running(spec.ms, now);
            if self.log { eprintln!("btn{i} scale={s:.4}"); }
            // 기준점 주위로 스케일: 점 p는 o + (p - o) * s 로 간다.
            let (ox, oy) = (spec.x + spec.origin.0, spec.y + spec.origin.1);
            let (x, y) = (ox + (spec.x - ox) * s, oy + (spec.y - oy) * s);
            let (w, h) = (spec.w * s, spec.h * s);
            let mut face = div().absolute().left(px(x)).top(px(y)).w(px(w)).h(px(h)).rounded(px(spec.radius * s));
            if let Some(bg) = spec.bg { face = face.bg(rgb_(bg)); }
            let fg = rgb_(spec.fg);
            face = match spec.kind {
                Kind::Text(label, size, bold) => {
                    let mut t = div().flex().items_center().justify_center().size_full().font_family(FONT).text_size(px(size * s)).line_height(px(size * s * 1.2)).text_color(fg);
                    if bold { t = t.font_weight(FontWeight::BOLD); }
                    face.child(t.child(label))
                }
                Kind::Icon => face.child(canvas(|_, _, _| (), move |b, _, window, _| {
                    // 아이콘은 42px 상자를 버튼 가운데에 둔다.
                    let size = 42.0 * s;
                    let origin = point(b.origin.x + (b.size.width - px(size)) / 2.0, b.origin.y + (b.size.height - px(size)) / 2.0);
                    circle(window, origin, size, 3.2, fg, (19.0, 19.0), 11.0);
                    stroke(window, origin, size, 3.2, fg, &[(27.5, 27.5), (37.0, 37.0)]);
                }).size_full()),
            };
            root = root.child(face);
        }
        // 히트 영역은 스케일하지 않은 원래 사각형에 둔다. 가장자리에서 깜빡이지 않게.
        for (i, spec) in self.specs.iter().enumerate() {
            root = root.child(div().id(("hit", i)).absolute().left(px(spec.x)).top(px(spec.y)).w(px(spec.w)).h(px(spec.h))
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| this.set_hover(i, *hovered, cx))));
        }
        if animating { window.request_animation_frame(); }
        root
    }
}

impl Demo {
    fn set_hover(&mut self, i: usize, hovered: bool, cx: &mut Context<Self>) {
        if self.log { eprintln!("set_hover {i} {hovered}"); }
        if self.anims[i].hovered == hovered { return; }
        let now = Instant::now();
        let cur = self.anims[i].value(self.specs[i].ms, now);
        self.anims[i] = Anim { from: cur, to: if hovered { self.specs[i].scale } else { 1.0 }, start: now, hovered };
        cx.notify();
    }
}

fn main() {
    gpui_platform::application().run(|cx| {
        gpui_component::init(cx);
        // 창이 닫히면 프로세스도 끝낸다.
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(520.0), px(360.0)), cx))),
            titlebar: Some(TitlebarOptions { title: Some("spike_hover_scale".into()), ..Default::default() }),
            ..Default::default()
        };
        let auto = std::env::var("SPIKE_AUTO").is_ok();
        let specs = vec![
            // .create-cloud: scale(1.03), .16s ease, 기준점 182,-58
            Spec { x: 30.0, y: 30.0, w: 458.0, h: 110.0, radius: 0.0, origin: (182.0, -58.0), scale: 1.03, ms: 160, bg: None, fg: 0xffffff, kind: Kind::Text("구름 띄우기", 44.0, false) },
            // .pill: scale(1.05), .14s ease
            Spec { x: 40.0, y: 180.0, w: 150.0, h: 42.0, radius: 21.0, origin: (75.0, 21.0), scale: 1.05, ms: 140, bg: Some(0xf3f8fe), fg: 0x66ccff, kind: Kind::Text("구름 찾기", 21.0, true) },
            // .session-fab류: scale(1.08), .14s ease. 선 아이콘은 canvas로 그린다.
            Spec { x: 240.0, y: 160.0, w: 92.0, h: 80.0, radius: 18.0, origin: (46.0, 40.0), scale: 1.08, ms: 140, bg: Some(0xbbe1fd), fg: 0xffffff, kind: Kind::Icon },
        ];
        let anims = specs.iter().map(|_| Anim { from: 1.0, to: 1.0, start: Instant::now() - Duration::from_secs(10), hovered: false }).collect();
        let (_, demo) = cloudroom_app::open_window(options, cx, move |_, cx| cx.new(|_| Demo { specs, anims, log: auto })).expect("window");
        if auto {
            // 마우스 없이 확인: 1초에 호버 들어가고 중간에 빠졌다가 다시 들어간다.
            let d = demo.clone();
            cx.spawn(async move |cx| {
                for (ms, hov) in [(1000u64, true), (80, false), (400, true), (600, false)] {
                    cx.background_executor().timer(Duration::from_millis(ms)).await;
                    d.update(cx, |d, cx| d.set_hover(0, hov, cx));
                }
            }).detach();
        }
        // 20초 뒤 스스로 끝낸다.
        cx.spawn(async move |cx| {
            cx.background_executor().timer(Duration::from_secs(if auto { 4 } else { 20 })).await;
            cx.update(|cx| cx.quit());
        }).detach();
    });
}
