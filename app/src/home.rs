//! 홈 화면(구름 띄우기 / 구름 찾기). style.css의 .greeting, .create-cloud, .find-title, .code-entry, .search-button 좌표를 그대로 옮겼다.
use crate::{sky, theme::Theme};
use cloudroom_logic::layout;
use gpui_kit::*;

/// style.css 글꼴 순서에서 플랫폼에 맞는 것. macOS는 Apple SD Gothic Neo, 윈도우는 Malgun Gothic.
pub const FONT: &str = if cfg!(target_os = "macos") { "Apple SD Gothic Neo" } else { "Malgun Gothic" };

/// 설계 좌표(951x692)를 창 좌표로 바꾸는 배율과 위치. 창을 덮도록 가로세로 비율을 지킨 채 커진다.
#[derive(Clone, Copy)]
pub struct Stage { pub k: f32, pub ox: f32, pub oy: f32 }

impl Stage {
    pub fn fit(size: Size<Pixels>) -> Self {
        let s = layout::Stage::fit(f32::from(size.width), f32::from(size.height));
        Self { k: s.k, ox: s.ox, oy: s.oy }
    }
    pub fn x(&self, v: f32) -> Pixels { px(self.ox + v * self.k) }
    pub fn y(&self, v: f32) -> Pixels { px(self.oy + v * self.k) }
    pub fn s(&self, v: f32) -> Pixels { px(v * self.k) }
}

fn greeting() -> &'static str {
    let hour = chrono_hour();
    if (5..12).contains(&hour) { "좋은 아침이에요" } else if (12..18).contains(&hour) { "좋은 오후예요" } else if (18..22).contains(&hour) { "좋은 저녁이에요" } else { "좋은 밤이에요" }
}

fn chrono_hour() -> u32 {
    use std::time::{SystemTime, UNIX_EPOCH};
    // 로컬 시각이 필요하다. 윈도우 API 없이 쓰기 위해 core의 chrono 대신 간단히 계산하지 않고 환경의 오프셋을 쓴다.
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let offset = cloudroom_core::local_utc_offset_seconds();
    (((secs + offset).rem_euclid(86400)) / 3600) as u32
}

/// stroke 아이콘(viewBox 44 기준) 그리기.
fn icon(window: &mut Window, origin: Point<Pixels>, size: f32, width: f32, color: Rgba, shapes: &[&[(f32, f32)]]) {
    let u = size / 44.0;
    for poly in shapes {
        let mut b = PathBuilder::stroke(px(width * u));
        for (i, (x, y)) in poly.iter().enumerate() {
            let p = point(origin.x + px(x * u), origin.y + px(y * u));
            if i == 0 { b.move_to(p) } else { b.line_to(p) }
        }
        if let Ok(path) = b.build() { window.paint_path(path, color); }
    }
}

fn circle(window: &mut Window, origin: Point<Pixels>, size: f32, width: f32, color: Rgba, cx: f32, cy: f32, r: f32) {
    let u = size / 44.0;
    let mut b = PathBuilder::stroke(px(width * u));
    let n = 48;
    for i in 0..=n {
        let a = i as f32 / n as f32 * std::f32::consts::TAU;
        let p = point(origin.x + px((cx + r * a.cos()) * u), origin.y + px((cy + r * a.sin()) * u));
        if i == 0 { b.move_to(p) } else { b.line_to(p) }
    }
    b.close();
    if let Ok(path) = b.build() { window.paint_path(path, color); }
}

/// 설정 물방울. CSS에서 35x49 고정 크기라 스테이지 배율을 따르지 않는다. viewBox 36x49를 meet로 맞춘다.
pub fn droplet(window: &mut Window, theme: &Theme, origin: Point<Pixels>) {
    let u = 35.0 / 36.0;
    let p = |x: f32, y: f32| point(origin.x + px(x * u), origin.y + px(0.5 * (49.0 - 49.0 * u) + y * u));
    let mut b = PathBuilder::fill();
    b.move_to(p(18.0, 1.0));
    b.cubic_bezier_to(p(2.0, 31.0), p(13.0, 10.0), p(2.0, 20.0));
    b.cubic_bezier_to(p(18.0, 47.0), p(2.0, 39.84), p(9.16, 47.0));
    b.cubic_bezier_to(p(34.0, 31.0), p(26.84, 47.0), p(34.0, 39.84));
    b.cubic_bezier_to(p(18.0, 1.0), p(34.0, 20.0), p(23.0, 10.0));
    b.close();
    if let Ok(path) = b.build() { window.paint_path(path, theme.droplet); }
}

pub struct Home { pub theme: Theme, pub nickname: String }

impl Render for Home {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let st = Stage::fit(window.viewport_size());
        let soft = t.home_idle_fg;
        let arrow: &'static [&'static [(f32, f32)]] = &[&[(10.0, 22.0), (33.0, 22.0)], &[(23.0, 11.0), (34.0, 22.0), (23.0, 33.0)]];
        let lens: &'static [&'static [(f32, f32)]] = &[&[(27.5, 27.5), (37.0, 37.0)]];
        let text = |v: &str, size: f32, color: Rgba| div().font_family(FONT).text_size(st.s(size)).text_color(color).child(v.to_owned());
        let sky_layer = canvas(|_, _, _| (), move |_, _, window, _| {
            let at = |x: f32, y: f32| (st.ox + x * st.k, st.oy + y * st.k);
            // 홈 배경 캔버스의 큰 구름 다음에 구름 그림 캔버스의 작은 구름을 얹는다.
            for c in layout::HOME_BACKGROUND_CANVAS_CLOUDS {
                let (x, y) = at(c.x, c.y);
                sky::paint_cloud(window, &t, x, y, st.k, st.k * c.scale, c.shadow_alpha, c.sigma);
            }
            for c in layout::CLOUD_ART_CLOUDS {
                let (x, y) = at(layout::CLOUD_ART_LEFT + c.x, layout::CLOUD_ART_TOP + c.y);
                sky::paint_cloud(window, &t, x, y, st.k, st.k * c.scale, c.shadow_alpha, c.sigma);
            }
        }).absolute().size_full();
        let entry = div().absolute().left(st.x(469.0)).top(st.y(522.0)).w(st.s(279.0)).h(st.s(80.0)).rounded(st.s(18.0)).bg(t.entry);
        let enter_btn = canvas(|_, _, _| (), move |b, _, window, _| icon(window, point(b.origin.x + st.s(10.0), b.origin.y + st.s(14.0)), 32.0 * st.k, 3.0, soft, arrow))
            .absolute().left(st.x(469.0 + 221.0)).top(st.y(522.0 + 10.0)).w(st.s(52.0)).h(st.s(60.0));
        let search = div().absolute().left(st.x(759.0)).top(st.y(522.0)).w(st.s(92.0)).h(st.s(80.0)).rounded(st.s(18.0)).bg(t.entry);
        let search_icon = canvas(|_, _, _| (), move |b, _, window, _| {
            let origin = point(b.origin.x + st.s(25.0), b.origin.y + st.s(19.0));
            circle(window, origin, 42.0 * st.k, 3.2, soft, 19.0, 19.0, 11.0);
            icon(window, origin, 42.0 * st.k, 3.2, soft, lens);
        }).absolute().left(st.x(759.0)).top(st.y(522.0)).w(st.s(92.0)).h(st.s(80.0));
        let drop = canvas(|_, _, _| (), move |b, _, window, _| droplet(window, &t, b.origin))
            .absolute().right(px(18.0)).top(px(16.0)).w(px(35.0)).h(px(49.0));
        div().size_full().relative().overflow_hidden().bg(t.sky)
            .child(sky_layer)
            .child(div().absolute().left(st.x(440.0)).top(st.y(108.0)).w(st.s(420.0)).flex().flex_col().items_center().gap(st.s(13.0))
                .child(text(greeting(), 44.0, t.greeting).line_height(st.s(44.0)))
                .child(text(&format!("{} 님!", self.nickname), 44.0, t.greeting).line_height(st.s(44.0))))
            .child(div().absolute().left(st.x(0.0)).top(st.y(318.0)).w(st.s(458.0)).h(st.s(110.0)).flex().items_center().justify_center()
                .child(text("구름 띄우기", 44.0, t.hl_text)))
            .child(div().absolute().left(st.x(470.0)).top(st.y(452.0)).h(st.s(60.0)).flex().items_center().child(text("구름 찾기", 40.0, t.hl_text)))
            .child(entry)
            .child(div().absolute().left(st.x(469.0 + 18.0)).top(st.y(522.0 + 10.0)).h(st.s(60.0)).flex().items_center().child(text("코드 입력", 26.0, soft)))
            .child(enter_btn)
            .child(search).child(search_icon)
            .child(drop)
    }
}
