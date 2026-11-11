//! 위쪽 알림 토스트.
//! 화면이 함께 쓰는 기본 부품. main.js showToast + style.css .toast 를 옮겼다.
//! 화면 뿌리(창 전체를 덮는 relative 요소)에 하나만 두면 스스로 위쪽 가운데에 자리 잡는다.
//! 여러 개가 오면 아래로 쌓인다 (옛 클라이언트와 달리 덮어쓰지 않는다).
use crate::home::FONT;
use crate::theme::{box_shadow, Theme};
use crate::ui::anim::{Easing, Transition};
use crate::ui::button::{Button, ButtonSpec, Face, FaceFn, Unit};
use crate::ui::style::{hover_progress, lerp_rgba};
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// 기본 표시 시간 (showToast의 duration = 5000).
pub const DEFAULT_DURATION: Duration = Duration::from_millis(5000);
/// 나타나고 사라지는 시간 (css L89 .18s ease).
const FADE_MS: u64 = 180;
/// 위쪽 간격 (css L89 top: 8px).
const TOP: f32 = 8.0;
/// 글자 크기 (css L89 font-size 15px).
const FONT_SIZE: f32 = 15.0;
/// 한 줄 높이. 기준 화면에서 토스트 높이 39 = 11 + 17 + 11 (baseline home_toast_*).
const LINE: f32 = 17.0;
/// 카드 안쪽 여백 (css L89 padding 11px 18px).
const PAD: (f32, f32) = (11.0, 18.0);
/// 글자와 버튼 사이 (css L89 gap 16px).
const GAP: f32 = 16.0;
/// 카드 모서리 (css L491 14px이 L89 12px을 덮는다).
const RADIUS: f32 = 14.0;
/// 버튼 안쪽 여백과 모서리 (css L91).
const ACTION_PAD: (f32, f32) = (6.0, 13.0);
const ACTION_RADIUS: f32 = 8.0;
/// 토스트 사이 간격.
const STACK_GAP: f32 = 8.0;
/// 동시에 보일 수 있는 최대 개수.
pub const MAX_VISIBLE: usize = 4;
/// 맨 위에 그리기 위한 deferred 우선순위.
const PRIORITY: usize = 10_000;

type ActionFn = Rc<dyn Fn(&mut Window, &mut App)>;

/// 토스트에 보일 내용.
#[derive(Clone)]
pub struct ToastSpec {
    /// 본문.
    pub text: String,
    /// 동작 버튼 (이름, 눌렀을 때). 한 번만 불린다.
    pub action: Option<(String, ActionFn)>,
    /// 표시 시간. 0이면 저절로 사라지지 않는다.
    pub duration: Duration,
}

impl ToastSpec {
    /// 글자만 있는 토스트.
    pub fn text(text: impl Into<String>) -> Self {
        Self { text: text.into(), action: None, duration: DEFAULT_DURATION }
    }

    /// 동작 버튼을 단다.
    pub fn action(mut self, label: impl Into<String>, f: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.action = Some((label.into(), Rc::new(f)));
        self
    }

    /// 표시 시간을 바꾼다.
    pub fn duration(mut self, d: Duration) -> Self {
        self.duration = d;
        self
    }
}

/// 자동으로 숨길 때까지의 시간. 0이면 숨기지 않는다 (`if (duration > 0)`).
pub fn auto_hide_delay(duration: Duration) -> Option<Duration> {
    (!duration.is_zero()).then_some(duration)
}

/// 타이머가 깨어났을 때 정말 숨겨야 하는지. 그 토스트의 타이머가 다시 걸렸으면 무시한다.
pub fn should_auto_hide(armed: u64, current: u64) -> bool {
    armed == current
}

/// 최대 너비 (css `calc(100vw - 32px)`).
pub fn max_width(win_w: f32) -> f32 {
    (win_w - 32.0).max(0.0)
}

/// 숨은 위치에서 v(0..1)만큼 내려온 세로 이동량. css `translate(-50%, -150%)` → 0. h는 카드 높이.
pub fn slide_offset(h: f32, v: f32) -> f32 {
    -1.5 * h * (1.0 - v)
}

/// 쌓인 카드들의 위쪽 y. 위에서부터 top, 높이, 간격 순으로 놓는다.
pub fn stack_ys(heights: &[f32], top: f32, gap: f32) -> Vec<f32> {
    let mut y = top;
    heights
        .iter()
        .map(|h| {
            let at = y;
            y += h + gap;
            at
        })
        .collect()
}

/// 같은 글자(동작 버튼 없음)로 지금 보이는 토스트가 있으면 그 자리. (글자, 동작 있음, 보임)
pub fn find_duplicate(items: &[(&str, bool, bool)], text: &str, has_action: bool) -> Option<usize> {
    if has_action {
        return None;
    }
    items.iter().position(|(t, a, vis)| *vis && !*a && *t == text)
}

/// 새 토스트를 더하기 전에 가장 오래된 것부터 숨겨야 하는 개수.
pub fn overflow_to_hide(visible: usize, cap: usize) -> usize {
    (visible + 1).saturating_sub(cap)
}

/// 쌓이는 토스트 한 장.
struct Item {
    id: u64,
    spec: ToastSpec,
    /// 동작 버튼.
    button: Option<Entity<Button>>,
    visible: bool,
    /// 보임 정도 0..1. 불투명도와 미끄러짐이 같은 곡선을 쓴다.
    vis: Transition,
    /// 위쪽 y. 아래로 쌓인 칸이 바뀌면 미끄러져 옮겨 간다.
    y: Transition,
    /// y를 처음 정했는지.
    placed: bool,
    /// 타이머를 걸 때마다 올라가는 번호.
    timer: u64,
    /// 지난 프레임에 잰 카드 높이 (px).
    height: Rc<Cell<f32>>,
}

/// 동작 버튼을 만든다. 너비 = 글자 너비 + 좌우 여백 (css L91 padding 6px 13px).
fn make_button(cx: &mut App, theme: Theme, label: &str, f: ActionFn) -> Entity<Button> {
    let run = TextRun {
        len: label.len(),
        font: Font { family: FONT.into(), weight: FontWeight::BOLD, ..Font::default() },
        color: black(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let tw = f32::from(WindowTextSystem::new(cx.text_system().clone()).shape_line(label.to_owned().into(), px(FONT_SIZE), &[run], None).width);
    let bs = ButtonSpec::centered(tw + ACTION_PAD.1 * 2.0, LINE + ACTION_PAD.0 * 2.0, 1.03, 140, Unit::Fixed);
    let fired = Rc::new(Cell::new(false));
    cx.new(|_| {
        Button::new(bs, face_fn(theme, label.to_owned())).on_click(move |w, a| {
            // addEventListener(..., { once: true })
            if !fired.replace(true) {
                f(w, a);
            }
        })
    })
}

fn face_fn(theme: Theme, label: String) -> FaceFn {
    Rc::new(move |f: &Face, _, _| action_face(&theme, &label, f))
}

/// 토스트 엔티티. 여러 장을 아래로 쌓는다.
pub struct Toast {
    theme: Theme,
    items: Vec<Item>,
    next_id: u64,
}

impl Toast {
    /// 빈 토스트.
    pub fn new(theme: Theme) -> Self {
        Self { theme, items: Vec::new(), next_id: 0 }
    }

    /// 테마를 바꾼다.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        for it in &self.items {
            if let (Some(b), Some((label, _))) = (&it.button, &it.spec.action) {
                let face = face_fn(theme, label.clone());
                b.update(cx, |b, cx| b.set_face(face, cx));
            }
        }
        cx.notify();
    }

    /// 보이는 토스트가 하나라도 있는지 (목표 기준).
    pub fn is_visible(&self) -> bool {
        self.items.iter().any(|i| i.visible)
    }

    /// 토스트를 맨 아래에 더한다. 같은 글자가 보이면 새로 만들지 않고 그 타이머만 다시 건다.
    pub fn show(&mut self, spec: ToastSpec, cx: &mut Context<Self>) {
        let view: Vec<(&str, bool, bool)> = self.items.iter().map(|i| (i.spec.text.as_str(), i.spec.action.is_some(), i.visible)).collect();
        if let Some(n) = find_duplicate(&view, &spec.text, spec.action.is_some()) {
            self.items[n].spec.duration = spec.duration;
            let id = self.items[n].id;
            self.arm(id, cx);
            return;
        }
        // 넘치면 가장 오래된 것부터 사라지게 한다.
        let visible = self.items.iter().filter(|i| i.visible).count();
        let drop = overflow_to_hide(visible, MAX_VISIBLE);
        let olds: Vec<u64> = self.items.iter().filter(|i| i.visible).take(drop).map(|i| i.id).collect();
        for id in olds {
            self.hide_one(id, cx);
        }
        self.next_id += 1;
        let id = self.next_id;
        let button = spec.action.as_ref().map(|(label, f)| make_button(cx, self.theme, label, f.clone()));
        let mut vis = Transition::new(0.0, FADE_MS, Easing::EASE);
        vis.set(1.0, Instant::now());
        self.items.push(Item {
            id,
            spec,
            button,
            visible: true,
            vis,
            y: Transition::new(TOP, FADE_MS, Easing::EASE),
            placed: false,
            timer: 0,
            height: Rc::new(Cell::new(0.0)),
        });
        self.arm(id, cx);
        cx.notify();
    }

    /// 그 토스트의 자동 숨김 타이머를 (다시) 건다.
    fn arm(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(it) = self.items.iter_mut().find(|i| i.id == id) else { return };
        it.timer += 1;
        let armed = it.timer;
        let Some(delay) = auto_hide_delay(it.spec.duration) else { return };
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |t, cx| {
                // 이미 지워졌거나 타이머가 다시 걸렸으면 무시한다.
                if t.items.iter().any(|i| i.id == id && should_auto_hide(armed, i.timer)) {
                    t.hide_one(id, cx);
                }
            });
        })
        .detach();
    }

    /// 토스트 한 장을 숨긴다. 내용은 사라지는 동안 그대로 둔다.
    fn hide_one(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(it) = self.items.iter_mut().find(|i| i.id == id && i.visible) {
            // 대기 중인 타이머를 무효로 한다.
            it.timer += 1;
            it.visible = false;
            it.vis.set(0.0, Instant::now());
            cx.notify();
        }
    }

    /// 가장 오래된 보이는 토스트를 숨긴다.
    pub fn hide_oldest(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.items.iter().find(|i| i.visible).map(|i| i.id) {
            self.hide_one(id, cx);
        }
    }

    /// 이 글자의 토스트를 숨긴다. 저절로 사라지지 않는 대기 알림을 거둘 때 쓴다.
    pub fn hide_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let ids: Vec<u64> = self.items.iter().filter(|i| i.visible && i.spec.text == text).map(|i| i.id).collect();
        for id in ids {
            self.hide_one(id, cx);
        }
    }

    /// 모든 토스트를 숨긴다.
    pub fn hide(&mut self, cx: &mut Context<Self>) {
        let ids: Vec<u64> = self.items.iter().filter(|i| i.visible).map(|i| i.id).collect();
        for id in ids {
            self.hide_one(id, cx);
        }
    }

    /// 전환을 건너뛰고 목표 상태로 바로 간다 (갤러리 캡처용).
    pub fn settle(&mut self, cx: &mut Context<Self>) {
        self.items.retain(|i| i.visible);
        for it in &mut self.items {
            it.vis.jump(1.0);
            it.placed = false;
        }
        cx.notify();
    }
}

/// 동작 버튼의 얼굴: 배경 hl, 호버 hl-dark (css L91, L473).
fn action_face(theme: &Theme, label: &str, f: &Face) -> AnyElement {
    // 호버 배경은 .15s 전환인데 배율 전환(.14s)에 맞춰 섞는다.
    let bg = lerp_rgba(theme.hl, theme.hl_dark, hover_progress(f.scale, 1.03));
    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(ACTION_RADIUS * f.u))
        .bg(bg)
        .text_color(theme.on_accent)
        .font_family(FONT)
        .font_weight(FontWeight::BOLD)
        .text_size(px(FONT_SIZE * f.u))
        .line_height(px(LINE * f.u))
        .child(label.to_owned())
        .into_any_element()
}

impl Render for Toast {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        // 다 사라진 토스트는 지운다. 아래 것들은 아래에서 새 자리로 미끄러진다.
        self.items.retain(|i| i.visible || i.vis.running(now) || i.vis.value(now) > 0.0);
        if self.items.is_empty() {
            return div().into_any_element();
        }
        let win_w = f32::from(window.viewport_size().width);
        // 토스트는 #stage 밖의 fixed라서 창이 커져도 크기가 그대로다. 배율은 1.
        let est = LINE + PAD.0 * 2.0;
        let hs: Vec<f32> = self.items.iter().map(|i| if i.height.get() > 0.0 { i.height.get() } else { est }).collect();
        let slots = stack_ys(&hs, TOP, STACK_GAP);
        let mut running = false;
        for (it, slot) in self.items.iter_mut().zip(&slots) {
            if !it.placed {
                it.y.jump(*slot);
                it.placed = true;
            } else {
                it.y.set(*slot, now);
            }
            running |= it.vis.running(now) || it.y.running(now);
        }
        if running {
            window.request_animation_frame();
        }
        let t = &self.theme;
        let mut root = div().absolute().top_0().left_0().size_full();
        for (it, h) in self.items.iter().zip(&hs) {
            let v = it.vis.value(now);
            let top = it.y.value(now) + slide_offset(*h, v);
            let measure = it.height.clone();
            let mut card = div()
                .relative()
                .flex()
                .items_center()
                .gap(px(GAP))
                .max_w(px(max_width(win_w)))
                .px(px(PAD.1))
                .py(px(PAD.0))
                .rounded(px(RADIUS))
                .bg(t.surface)
                .shadow(vec![box_shadow(t.pal.card_shadow, 1.0)])
                .font_family(FONT)
                .font_weight(FontWeight::BOLD)
                .text_size(px(FONT_SIZE))
                .line_height(px(LINE))
                .text_color(t.hl_text)
                .child(div().min_w_0().child(it.spec.text.clone()))
                .child(canvas(move |b, _, _| measure.set(f32::from(b.size.height)), |_, _, _, _| ()).absolute().size_full());
            if it.visible {
                // 떠 있는 카드만 뒤쪽 마우스를 막는다. 카드 사이 빈틈은 막지 않는다.
                card = card.occlude();
            }
            if let Some(b) = &it.button {
                card = card.child(b.clone());
            }
            // 불투명도는 자손(글자, 그림자, 버튼)까지 곱해진다.
            root = root.child(div().absolute().top(px(top)).left_0().w_full().flex().justify_center().opacity(v).child(card));
        }
        // 맨 위에 그리려고 deferred를 쓴다.
        deferred(root).with_priority(PRIORITY).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{auto_hide_delay, find_duplicate, max_width, overflow_to_hide, should_auto_hide, slide_offset, stack_ys};
    use std::time::Duration;

    #[test]
    fn zero_duration_is_sticky() {
        assert_eq!(auto_hide_delay(Duration::ZERO), None);
        assert_eq!(auto_hide_delay(Duration::from_millis(5000)), Some(Duration::from_millis(5000)));
    }

    #[test]
    fn stale_timer_is_ignored() {
        assert!(should_auto_hide(3, 3));
        assert!(!should_auto_hide(3, 4));
    }

    #[test]
    fn width_leaves_16px_each_side() {
        assert_eq!(max_width(951.0), 919.0);
        assert_eq!(max_width(10.0), 0.0);
    }

    #[test]
    fn slide_from_150_percent_to_zero() {
        assert_eq!(slide_offset(40.0, 0.0), -60.0);
        assert_eq!(slide_offset(40.0, 1.0), 0.0);
        assert_eq!(slide_offset(40.0, 0.5), -30.0);
    }

    #[test]
    fn stack_uses_each_height() {
        assert_eq!(stack_ys(&[39.0, 56.0, 39.0], 8.0, 8.0), vec![8.0, 55.0, 119.0]);
        assert!(stack_ys(&[], 8.0, 8.0).is_empty());
    }

    #[test]
    fn duplicate_only_visible_plain() {
        let items = [("a", false, false), ("b", true, true), ("a", false, true)];
        assert_eq!(find_duplicate(&items, "a", false), Some(2));
        assert_eq!(find_duplicate(&items, "b", false), None);
        assert_eq!(find_duplicate(&items, "a", true), None);
        assert_eq!(find_duplicate(&items, "z", false), None);
    }

    #[test]
    fn cap_hides_oldest_overflow() {
        assert_eq!(overflow_to_hide(3, 4), 0);
        assert_eq!(overflow_to_hide(4, 4), 1);
        assert_eq!(overflow_to_hide(0, 4), 0);
    }
}
