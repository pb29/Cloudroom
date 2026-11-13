//! 세로 스크롤 영역. 기본 스크롤바는 숨기고, 잠깐 나타났다 사라지는 손잡이와 잘리는 쪽의 페이드를 그린다.
//! style.css의 .settings-scrollbar / .emoji-scrollbar / .chat-scrollbar와 main.js bindFadingScrollbar를 옮겼다.
//!
//! GPUI에는 mask-image가 없어서 페이드는 내용 위에 바탕색 그라데이션을 덮어 흉내 낸다.
//! 그래서 바탕이 단색인 곳에서만 원본과 같다.
use crate::theme::{rgba, Theme};
use crate::ui::anim::{Easing, Transition};
use crate::ui::drag::follow_pointer;
use crate::ui::style::{lerp_rgba, Unit};
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// 스크롤바 폭 (css L163).
pub const BAR_W: f32 = 8.0;
/// 손잡이 최소 높이 (css L166).
pub const THUMB_MIN: f32 = 28.0;
/// 손잡이 모서리 반지름 (css L166).
const THUMB_RADIUS: f32 = 5.0;
/// 가장자리 페이드 길이 (css L530).
pub const FADE: f32 = 27.0;
/// 나타날 때 150ms, 사라질 때 500ms (css L163-164).
const MS_SHOW: u64 = 150;
const MS_HIDE: u64 = 500;
/// 손잡이 색 전환 .12s (css L166).
const MS_HOT: u64 = 120;
/// 멈춘 뒤 사라지기까지 (main.js L1723).
const HIDE_DELAY: Duration = Duration::from_millis(2000);

/// 이보다 작은 넘침은 넘치지 않은 것으로 본다. 소수점 반올림 때문에 생기는 1~2px로 스크롤바가 나타나 흔들리는 것을 막는다.
pub const SLACK: f32 = 4.0;

/// 스크롤할 수 있는 최대 길이(px). `SLACK`보다 작게 넘치면 0이다.
pub fn scroll_range(handle: &ScrollHandle) -> f32 {
    let max = f32::from(handle.max_offset().y);
    if max < SLACK { 0.0 } else { max }
}

/// 마우스 휠 한 칸이 위치를 한 번에 옮기지 않고 부드럽게 따라가게 하는 상태.
/// 터치패드처럼 이미 촘촘한 입력은 그대로 따른다.
#[derive(Default)]
pub struct Smooth {
    /// 가려는 위치(스크롤 오프셋 y, 0 이하). 없으면 움직이는 중이 아니다.
    target: Option<f32>,
    /// 마지막으로 우리가 정한 위치. 다른 곳이 위치를 바꿨는지 알아보는 데 쓴다.
    last: f32,
    at: Option<Instant>,
}

/// 목표까지 남은 거리가 1/e로 줄어드는 시간.
const SMOOTH_TAU_MS: f32 = 70.0;

impl Smooth {
    /// 휠 입력 `dy`(px, 오프셋과 같은 부호)를 받는다.
    pub fn wheel(&mut self, handle: &ScrollHandle, dy: f32, precise: bool, max: f32) {
        let cur = f32::from(handle.offset().y);
        if precise {
            self.target = None;
            handle.set_offset(point(px(0.0), px((cur + dy).clamp(-max, 0.0))));
            return;
        }
        let base = self.target.unwrap_or(cur);
        if self.target.is_none() {
            self.at = Some(Instant::now());
            self.last = cur;
        }
        self.target = Some((base + dy).clamp(-max, 0.0));
    }

    /// 한 걸음 나아간다. 아직 움직이는 중이면 true.
    pub fn step(&mut self, handle: &ScrollHandle, now: Instant) -> bool {
        let Some(target) = self.target else { return false };
        let cur = f32::from(handle.offset().y);
        // 그 사이 다른 곳(스크롤바, 코드)이 위치를 바꿨으면 따라가던 것을 멈춘다.
        if (cur - self.last).abs() > 1.0 {
            self.target = None;
            return false;
        }
        let dt = self.at.map_or(16.0, |at| now.duration_since(at).as_secs_f32() * 1000.0).clamp(0.0, 50.0);
        self.at = Some(now);
        let mut next = cur + (target - cur) * (1.0 - (-dt / SMOOTH_TAU_MS).exp());
        if (target - next).abs() < 0.5 {
            next = target;
            self.target = None;
        }
        self.last = next;
        handle.set_offset(point(px(0.0), px(next)));
        self.target.is_some()
    }

    /// 휠을 따라 움직이는 중인가.
    pub fn active(&self) -> bool {
        self.target.is_some()
    }

    /// 움직이는 중이면 멈춘다.
    pub fn cancel(&mut self) {
        self.target = None;
    }
}

/// 손잡이 높이 (main.js L1715). 길이는 모두 px.
pub fn thumb_height(bar_h: f32, view_h: f32, content_h: f32, min: f32) -> f32 {
    (bar_h * view_h / content_h.max(1.0)).max(min)
}

/// 손잡이 위쪽 위치 (main.js L1718).
pub fn thumb_top(travel: f32, top: f32, max: f32) -> f32 {
    if max <= 0.0 { 0.0 } else { travel * top / max }
}

/// 트랙을 눌렀을 때의 스크롤 위치: 손잡이 가운데가 포인터로 온다 (main.js L1736).
pub fn track_click_top(y: f32, bar_h: f32, thumb_h: f32, max: f32) -> f32 {
    ((y - thumb_h / 2.0) / (bar_h - thumb_h).max(1.0)).clamp(0.0, 1.0) * max
}

/// 손잡이를 dy만큼 끌었을 때의 스크롤 위치 (main.js L1745).
pub fn drag_top(start_top: f32, dy: f32, max: f32, travel: f32) -> f32 {
    (start_top + dy * max / travel.max(1.0)).clamp(0.0, max.max(0.0))
}

/// 위·아래 페이드를 보일지 (main.js L1058-1059).
pub fn fades(top: f32, max: f32) -> (bool, bool) {
    (top > 1.0, top < max - 1.0)
}

/// 스크롤바 자리. 길이는 디자인 단위이고 스크롤 영역의 가장자리에서 잰다.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollSpec {
    /// 배율 방식.
    pub unit: Unit,
    /// 스크롤바 오른쪽 여백.
    pub bar_right: f32,
    /// 스크롤바 위쪽 여백.
    pub bar_top: f32,
    /// 스크롤바 아래쪽 여백.
    pub bar_bottom: f32,
}

impl ScrollSpec {
    /// 설정 화면: 내용 영역(296,137,566x504) 안에서 left 835, top 187, 높이 403 (css L161-163).
    pub const SETTINGS: Self = Self { unit: Unit::Stage, bar_right: 19.0, bar_top: 50.0, bar_bottom: 51.0 };
    /// 이모지 선택 창 (css L295). 영역은 창의 위아래 안쪽 여백 사이에 두고 오른쪽 끝까지 채운다.
    pub const fn emoji(unit: Unit) -> Self {
        Self { unit, bar_right: 4.0, bar_top: 0.0, bar_bottom: 0.0 }
    }
    /// 스크롤바 없이 쓰는 영역.
    pub const fn plain(unit: Unit) -> Self {
        Self { unit, bar_right: 0.0, bar_top: 0.0, bar_bottom: 0.0 }
    }
    /// 채팅 입력 칸 (css L368).
    pub const CHAT_INPUT: Self = Self { unit: Unit::Stage, bar_right: 4.0, bar_top: 8.0, bar_bottom: 8.0 };
}

/// 내용을 그리는 함수. 폭은 영역에 맞추고 높이는 내용이 정한다.
pub type ContentFn = Rc<dyn Fn(&mut Window, &mut App) -> AnyElement>;

/// 스크롤 영역 엔티티. 놓인 자리를 가득 채운다.
pub struct ScrollArea {
    spec: ScrollSpec,
    theme: Theme,
    /// 페이드에 쓸 바탕색. None이면 페이드를 그리지 않는다.
    fade: Option<Rgba>,
    /// 아래쪽 페이드만 다른 색일 때. 바탕이 세로 그라데이션인 구름 위에서 쓴다.
    fade_bottom: Option<Rgba>,
    /// 스크롤바를 그릴지. 끄면 페이드만 남는다 (.scroll-area).
    bar: bool,
    content: ContentFn,
    handle: ScrollHandle,
    last_top: f32,
    shown: Transition,
    hot: Transition,
    bar_hovered: bool,
    /// 끌기 시작한 포인터 y와 그때의 스크롤 위치.
    drag: Option<(f32, f32)>,
    hide_at: Option<Instant>,
    hide_loop: bool,
    view: Rc<Cell<Bounds<Pixels>>>,
    overflowing: Rc<Cell<bool>>,
    smooth: Smooth,
}

impl ScrollArea {
    /// 새 스크롤 영역.
    pub fn new(spec: ScrollSpec, theme: Theme, content: ContentFn) -> Self {
        Self {
            spec,
            theme,
            fade: None,
            fade_bottom: None,
            bar: true,
            content,
            handle: ScrollHandle::new(),
            last_top: 0.0,
            shown: Transition::new(0.0, MS_SHOW, Easing::EASE),
            hot: Transition::new(0.0, MS_HOT, Easing::EASE),
            bar_hovered: false,
            drag: None,
            hide_at: None,
            hide_loop: false,
            view: Rc::new(Cell::new(Bounds::default())),
            overflowing: Rc::new(Cell::new(false)),
            smooth: Smooth::default(),
        }
    }

    /// 페이드 바탕색을 정해 돌려준다.
    pub fn with_fade(mut self, color: Rgba) -> Self {
        self.fade = Some(color);
        self
    }

    /// 스크롤바 없이 페이드만 쓴다.
    pub fn without_bar(mut self) -> Self {
        self.bar = false;
        self
    }

    /// 테마와 페이드 바탕색을 바꾼다.
    pub fn set_theme(&mut self, theme: Theme, fade: Option<Rgba>, cx: &mut Context<Self>) {
        self.theme = theme;
        self.fade = fade;
        cx.notify();
    }

    /// 위와 아래 페이드의 바탕색을 따로 정한다. 다시 그리라고 알리지 않으니 주인이 그릴 때 부른다.
    pub fn set_fades(&mut self, top: Rgba, bottom: Rgba) {
        self.fade = Some(top);
        self.fade_bottom = Some(bottom);
    }

    /// 내용 함수를 바꾼다.
    pub fn set_content(&mut self, content: ContentFn, cx: &mut Context<Self>) {
        self.content = content;
        cx.notify();
    }

    /// 영역의 창 좌표 사각형. 한 프레임 늦다. 드롭다운이 위로 열지 정할 때 쓴다.
    pub fn viewport(&self) -> Rc<Cell<Bounds<Pixels>>> {
        self.view.clone()
    }

    /// 스크롤 위치를 직접 읽고 쓰는 손잡이. 이 영역을 그리는 중에도 쓸 수 있다.
    pub fn handle(&self) -> ScrollHandle {
        self.handle.clone()
    }

    /// 지금 스크롤 위치(px).
    pub fn scroll_top(&self) -> f32 {
        -f32::from(self.handle.offset().y)
    }

    /// 스크롤할 수 있는 최대 길이(px). 한 프레임 늦다.
    pub fn max_scroll(&self) -> f32 {
        scroll_range(&self.handle)
    }

    /// 휠을 따라 부드럽게 움직이는 중인가. 채팅이 "맨 아래에 붙기"를 잠시 미루는 데 쓴다.
    pub fn smooth_active(&self) -> bool {
        self.smooth.active()
    }

    /// 휠 입력. 마우스 휠은 부드럽게 따라가고, 터치패드는 그대로 따른다.
    fn on_wheel(&mut self, dy: f32, precise: bool, cx: &mut Context<Self>) {
        let max = self.max_scroll();
        self.smooth.wheel(&self.handle, dy, precise, max);
        cx.notify();
    }

    /// 스크롤 위치를 정한다. 사용자가 굴린 것처럼 스크롤바가 나타난다.
    pub fn set_scroll_top(&mut self, top: f32, cx: &mut Context<Self>) {
        self.smooth.cancel();
        self.handle.set_offset(point(px(0.0), px(-top.clamp(0.0, self.max_scroll()))));
        cx.notify();
    }

    /// 다음에 그릴 때 맨 아래로 내린다. 새 내용의 높이는 그때 정해진다.
    pub fn scroll_to_bottom(&mut self, cx: &mut Context<Self>) {
        self.handle.scroll_to_bottom();
        cx.notify();
    }

    /// 맨 위로 되돌린다. 새 내용을 보여 줄 때 쓰며 스크롤바는 나타나지 않는다.
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.smooth.cancel();
        self.handle.set_offset(point(px(0.0), px(0.0)));
        self.last_top = 0.0;
        self.hide_at = None;
        self.shown.jump(0.0);
        cx.notify();
    }

    /// 스크롤바를 강제로 보이거나 숨긴다 (갤러리 캡처용).
    pub fn force_bar(&mut self, shown: bool, cx: &mut Context<Self>) {
        self.hide_at = None;
        self.shown.jump(if shown { 1.0 } else { 0.0 });
        cx.notify();
    }

    fn set_shown(&mut self, shown: bool, now: Instant) {
        let target = if shown { 1.0 } else { 0.0 };
        if self.shown.target() == target {
            return;
        }
        // 전환 시간이 방향마다 달라서 지금 값에서 새 전환을 만든다.
        let mut t = Transition::new(self.shown.value(now), if shown { MS_SHOW } else { MS_HIDE }, Easing::EASE);
        t.set(target, now);
        self.shown = t;
    }

    /// 스크롤바를 보이고 2초 뒤에 숨기도록 건다.
    fn reveal(&mut self, cx: &mut Context<Self>) {
        self.set_shown(true, Instant::now());
        self.arm_hide(cx);
    }

    /// 2초 뒤에 숨긴다. 그동안 다시 걸리면 그때부터 다시 센다.
    fn arm_hide(&mut self, cx: &mut Context<Self>) {
        self.hide_at = Some(Instant::now() + HIDE_DELAY);
        if self.hide_loop {
            return;
        }
        self.hide_loop = true;
        cx.spawn(async move |this, cx| {
            loop {
                let wait = this.update(cx, |t, cx| {
                    let now = Instant::now();
                    match t.hide_at {
                        Some(at) if now < at => Some(at - now),
                        Some(_) => {
                            t.hide_at = None;
                            // 포인터가 올라와 있거나 끄는 중이면 그대로 둔다.
                            if !t.bar_hovered && t.drag.is_none() {
                                t.set_shown(false, now);
                                cx.notify();
                            }
                            t.hide_loop = false;
                            None
                        }
                        None => {
                            t.hide_loop = false;
                            None
                        }
                    }
                });
                match wait {
                    Ok(Some(wait)) => cx.background_executor().timer(wait).await,
                    _ => break,
                }
            }
        })
        .detach();
    }

    fn set_hot(&mut self) {
        let hot = self.bar_hovered || self.drag.is_some();
        self.hot.set(if hot { 1.0 } else { 0.0 }, Instant::now());
    }

    /// 스크롤바의 창 좌표 사각형.
    fn bar_bounds(&self, k: f32) -> Bounds<Pixels> {
        let v = self.view.get();
        let s = self.spec;
        Bounds {
            origin: point(v.origin.x + v.size.width - px((s.bar_right + BAR_W) * k), v.origin.y + px(s.bar_top * k)),
            size: size(px(BAR_W * k), (v.size.height - px((s.bar_top + s.bar_bottom) * k)).max(px(0.0))),
        }
    }

    /// (스크롤바 높이, 손잡이 높이, 손잡이 위쪽) px.
    fn thumb(&self, k: f32) -> (f32, f32, f32) {
        let bar_h = f32::from(self.bar_bounds(k).size.height);
        let view_h = f32::from(self.view.get().size.height);
        let max = self.max_scroll();
        let th = thumb_height(bar_h, view_h, view_h + max, THUMB_MIN * k).min(bar_h);
        (bar_h, th, thumb_top(bar_h - th, self.scroll_top().clamp(0.0, max), max))
    }

    fn on_bar_down(&mut self, pos: Point<Pixels>, k: f32, cx: &mut Context<Self>) {
        let max = self.max_scroll();
        if max <= 0.0 {
            return;
        }
        let (bar_h, th, tt) = self.thumb(k);
        let y = f32::from(pos.y - self.bar_bounds(k).origin.y);
        if y >= tt && y <= tt + th {
            self.drag = Some((f32::from(pos.y), self.scroll_top()));
            self.set_hot();
        } else {
            self.handle.set_offset(point(px(0.0), px(-track_click_top(y, bar_h, th, max))));
        }
        self.reveal(cx);
        cx.notify();
    }

    fn on_drag_move(&mut self, pos: Point<Pixels>, k: f32, cx: &mut Context<Self>) {
        let Some((y0, top0)) = self.drag else { return };
        let (bar_h, th, _) = self.thumb(k);
        let top = drag_top(top0, f32::from(pos.y) - y0, self.max_scroll(), bar_h - th);
        self.handle.set_offset(point(px(0.0), px(-top)));
        cx.notify();
    }
}

impl Render for ScrollArea {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let k = self.spec.unit.k(window);
        let now = Instant::now();
        if self.smooth.step(&self.handle, now) {
            window.request_animation_frame();
        }
        // 위치가 바뀌었으면 스크롤바를 보인다 (scroll 이벤트).
        let top = self.scroll_top();
        if (top - self.last_top).abs() > 0.01 {
            self.last_top = top;
            if self.bar {
                self.reveal(cx);
            }
        }
        let shown = self.shown.value(now);
        let hot = self.hot.value(now);
        if self.shown.running(now) || self.hot.running(now) {
            window.request_animation_frame();
        }
        let pal = self.theme.pal;
        let mut thumb_color = lerp_rgba(rgba(pal.hl_pale_2), rgba(pal.hl_soft), hot);
        thumb_color.a *= shown;

        let body = div().id("scroll-body").size_full().overflow_x_hidden().overflow_y_scroll().track_scroll(&self.handle).child((self.content)(window, cx));

        // 페이드와 손잡이는 이번 프레임의 스크롤 범위로 그린다. 범위는 prepaint에서야 정해진다.
        let (handle, view, overflowing) = (self.handle.clone(), self.view.clone(), self.overflowing.clone());
        let (spec, fade, bar, dragging) = (self.spec, self.fade, self.bar, self.drag.is_some());
        let fade_bottom = self.fade_bottom;
        let entity = cx.entity();
        let for_prepaint = entity.clone();
        let for_wheel = entity.clone();
        let overlay = canvas(
            move |b, window, _| {
                view.set(b);
                // 넘침 여부가 바뀌면 커서 모양을 맞추려고 한 번 더 그린다.
                let over = scroll_range(&handle) > 0.0;
                if overflowing.replace(over) != over {
                    window.on_next_frame(move |_, cx| for_prepaint.update(cx, |_, cx| cx.notify()));
                }
                (handle, window.insert_hitbox(b, HitboxBehavior::Normal))
            },
            move |b, (handle, hitbox), window, _| {
                // 휠은 여기서 받아 부드럽게 옮기고, 기본 처리는 막는다. 이 칸이 눌려 있지 않으면 지나간다.
                let wheel_target = for_wheel.clone();
                window.on_mouse_event(move |ev: &ScrollEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                        let dy = f32::from(ev.delta.pixel_delta(window.line_height()).y);
                        if dy != 0.0 {
                            let precise = ev.delta.precise();
                            wheel_target.update(cx, |this, cx| this.on_wheel(dy, precise, cx));
                            cx.stop_propagation();
                        }
                    }
                });
                let max = scroll_range(&handle);
                let top = (-f32::from(handle.offset().y)).clamp(0.0, max);
                if let Some(c) = fade {
                    let clear = Rgba { a: 0.0, ..c };
                    let (above, below) = fades(top, max);
                    let h = px(FADE * k).min(b.size.height / 2.0);
                    if above {
                        let r = Bounds { origin: b.origin, size: size(b.size.width, h) };
                        window.paint_quad(fill(r, linear_gradient(180.0, linear_color_stop(c, 0.0), linear_color_stop(clear, 1.0))));
                    }
                    if below {
                        let r = Bounds { origin: point(b.origin.x, b.origin.y + b.size.height - h), size: size(b.size.width, h) };
                        let c = fade_bottom.unwrap_or(c);
                        window.paint_quad(fill(r, linear_gradient(180.0, linear_color_stop(Rgba { a: 0.0, ..c }, 0.0), linear_color_stop(c, 1.0))));
                    }
                }
                if bar && max > 0.0 && thumb_color.a > 0.001 {
                    let bar_h = f32::from(b.size.height) - (spec.bar_top + spec.bar_bottom) * k;
                    let view_h = f32::from(b.size.height);
                    let th = thumb_height(bar_h, view_h, view_h + max, THUMB_MIN * k).min(bar_h);
                    let r = Bounds {
                        origin: point(b.origin.x + b.size.width - px((spec.bar_right + BAR_W) * k), b.origin.y + px(spec.bar_top * k + thumb_top(bar_h - th, top, max))),
                        size: size(px(BAR_W * k), px(th)),
                    };
                    window.paint_quad(fill(r, thumb_color).corner_radii(px(THUMB_RADIUS * k)));
                }
                // 끄는 동안에는 포인터가 스크롤바를 벗어나도 창 단위로 따라간다.
                if dragging {
                    follow_pointer(
                        window,
                        &entity,
                        move |this, pos, _, cx| this.on_drag_move(pos, k, cx),
                        |this, cx| {
                            if this.drag.take().is_some() {
                                this.set_hot();
                                this.arm_hide(cx);
                                cx.notify();
                            }
                        },
                    );
                }
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let mut root = div().relative().size_full().child(body).child(overlay);
        if self.bar {
            let s = self.spec;
            let mut hit = div()
                .id("scrollbar")
                .absolute()
                .right(px(s.bar_right * k))
                .top(px(s.bar_top * k))
                .bottom(px(s.bar_bottom * k))
                .w(px(BAR_W * k))
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    this.bar_hovered = *hovered;
                    this.set_hot();
                    if !this.overflowing.get() {
                        return;
                    }
                    if *hovered {
                        // 올라와 있는 동안에는 숨기지 않는다.
                        this.hide_at = None;
                        this.set_shown(true, Instant::now());
                    } else {
                        this.arm_hide(cx);
                    }
                    cx.notify();
                }))
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| this.on_bar_down(ev.position, k, cx)));
            if self.overflowing.get() {
                hit = hit.cursor_pointer();
            }
            root = root.child(hit);
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::{drag_top, fades, thumb_height, thumb_top, track_click_top};

    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-3, "{a} != {b}");
    }

    #[core::prelude::v1::test]
    fn thumb_height_is_proportional_with_a_floor() {
        // 설정 화면: 스크롤바 403, 보이는 높이 504, 내용 1008이면 절반.
        near(thumb_height(403.0, 504.0, 1008.0, 28.0), 201.5);
        near(thumb_height(403.0, 504.0, 50_000.0, 28.0), 28.0);
    }

    #[core::prelude::v1::test]
    fn thumb_top_spans_the_travel() {
        near(thumb_top(200.0, 0.0, 500.0), 0.0);
        near(thumb_top(200.0, 250.0, 500.0), 100.0);
        near(thumb_top(200.0, 500.0, 500.0), 200.0);
        near(thumb_top(200.0, 0.0, 0.0), 0.0);
    }

    #[core::prelude::v1::test]
    fn track_click_centres_the_thumb() {
        near(track_click_top(0.0, 400.0, 100.0, 600.0), 0.0);
        near(track_click_top(200.0, 400.0, 100.0, 600.0), 300.0);
        near(track_click_top(400.0, 400.0, 100.0, 600.0), 600.0);
    }

    #[core::prelude::v1::test]
    fn drag_maps_thumb_travel_to_scroll_range() {
        near(drag_top(0.0, 150.0, 600.0, 300.0), 300.0);
        near(drag_top(500.0, 150.0, 600.0, 300.0), 600.0);
        near(drag_top(100.0, -900.0, 600.0, 300.0), 0.0);
    }

    #[core::prelude::v1::test]
    fn fades_follow_scroll_position() {
        assert_eq!(fades(0.0, 0.0), (false, false));
        assert_eq!(fades(0.0, 300.0), (false, true));
        assert_eq!(fades(150.0, 300.0), (true, true));
        assert_eq!(fades(300.0, 300.0), (true, false));
        assert_eq!(fades(1.0, 300.0), (false, true));
    }
}
