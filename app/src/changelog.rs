//! 변경사항 창 (changelog.js; css L418-438, L518-521, L532-535).
//! 한 번에 한 버전만 보인다. 끝에서 계속 굴리면 안내가 뜨고, 더 굴리면 이전이나 최신 버전으로 넘어간다.
//! 모달이라 무대 배율을 곱하지 않는다. 머리글은 원본의 sticky 대신 스크롤 영역 밖에 둔다.
use crate::font::AppFont;
use crate::theme::{self, rgba, Theme};
use crate::ui::anim::{Easing, Transition};
use crate::ui::button::{Button, ButtonSpec, Face};
use crate::ui::icon::{self, Icon};
use crate::ui::scroll::{ScrollArea, ScrollSpec};
use crate::ui::style::{self, hover_progress, lerp_rgba, Unit};
use cloudroom_logic::changelog::{ChangelogEntry, ChangelogPager, DeltaMode, Direction, IdleTimer, ScrollAnchor};
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// 카드 폭과 높이, 창 가장자리와의 여백 (css L418, L424).
const CARD_W: f32 = 520.0;
const CARD_H: f32 = 480.0;
const EDGE_X: f32 = 40.0;
const EDGE_Y: f32 = 60.0;
/// 본문 좌우 여백 (css L419, L427).
const PAD_X: f32 = 28.0;
/// 항목 글자 크기와 줄 높이 (css L438, 16px x 1.55).
const ITEM_FONT: f32 = 16.0;
const ITEM_LINE: f32 = 24.8;
/// 글머리표 칸의 폭과 점의 지름 (css L437).
const BULLET_W: f32 = 20.0;
const DOT: f32 = 5.0;
/// 안내가 나타나고 사라지는 시간 (css L518).
const HINT_MS: u64 = 180;
/// 굴리기를 멈춘 뒤 센 횟수를 지우기까지 (changelog.js IDLE_RESET).
const IDLE_RESET: Duration = Duration::from_millis(1800);
/// 카드가 열리는 애니메이션 (css L221-222, 모달과 같다).
const FADE_MS: u64 = 140;
const POP_MS: u64 = 160;
const POP_DY: f32 = 6.0;

/// 카드 크기: min(520, 창 폭 - 40) x min(480, 창 높이 - 60).
pub fn card_size(viewport: (f32, f32)) -> (f32, f32) {
    (CARD_W.min(viewport.0 - EDGE_X).max(0.0), CARD_H.min(viewport.1 - EDGE_Y).max(0.0))
}

/// 머리글에 보일 버전. 앞의 v는 뗀다 (changelog.js L14).
pub fn version_label(version: &str) -> &str {
    version.strip_prefix(['v', 'V']).map(str::trim_start).unwrap_or(version)
}

/// 변경사항 창이 알리는 일.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ChangelogEvent {
    /// 닫기 (X, 카드 밖 클릭, Esc).
    Close,
}

/// 낱말 안에서는 줄을 바꾸지 않는 문단 (word-break: keep-all, white-space: pre-wrap).
/// 낱말을 덩어리로 두고 flex-wrap으로 늘어놓는다. 한 줄보다 긴 낱말만 안에서 꺾인다.
fn keep_all(text: &str, space_w: f32) -> Div {
    div().flex_1().min_w_0().flex().flex_col().children(text.split('\n').map(|line| {
        div().w_full().min_h(px(ITEM_LINE)).flex().flex_wrap().gap_x(px(space_w)).children(line.split_whitespace().map(|word| div().flex_none().max_w_full().child(word.to_owned())))
    }))
}

/// 한 버전의 본문: 묶음 제목과 글머리표 항목들.
fn body(entry: &ChangelogEntry, has_head: bool, t: Theme, space_w: f32) -> Div {
    let mut out = div().w_full().flex().flex_col().px(px(PAD_X)).app_font().text_color(t.hl_text);
    if entry.sections.is_empty() {
        return out;
    }
    // 머리글이 없으면 위 여백을 본문이 갖는다 (css L429). 아래는 여백 24에 마지막 항목의 4가 더해진다.
    out = out.pt(px(if has_head { 0.0 } else { 22.0 })).pb(px(28.0));
    for (i, section) in entry.sections.iter().enumerate() {
        let mut block = div().flex().flex_col().gap(px(4.0));
        if let Some(number) = &section.number {
            // 제목과 첫 항목 사이는 6이라 gap 4에 2를 더한다 (css L435).
            block = block.child(div().mb(px(2.0)).font_weight(FontWeight::EXTRA_BOLD).text_size(px(18.0)).line_height(px(26.0)).child(number.clone()));
            if i > 0 {
                block = block.mt(px(14.0));
            }
        } else if i > 0 {
            block = block.mt(px(4.0));
        }
        for item in &section.items {
            let dot = div().flex_none().w(px(BULLET_W)).child(div().ml(px(4.0)).mt(px((ITEM_LINE - DOT) / 2.0)).size(px(DOT)).rounded_full().bg(t.hl_text));
            block = block.child(div().flex().items_start().text_size(px(ITEM_FONT)).line_height(px(ITEM_LINE)).child(dot).child(keep_all(item, space_w)));
        }
        out = out.child(block);
    }
    out
}

/// 변경사항 창. 소유 화면이 다른 화면 위에 그리고, `Close`를 받으면 버린다.
pub struct ChangelogDialog {
    theme: Rc<Cell<Theme>>,
    entries: Rc<Vec<ChangelogEntry>>,
    /// 지금 보이는 항목. 본문을 그리는 함수와 함께 본다.
    shown: Rc<Cell<usize>>,
    pager: ChangelogPager,
    scroll: Entity<ScrollArea>,
    close: Entity<Button>,
    focus: FocusHandle,
    fade: Transition,
    pop: Transition,
    hint_up: Transition,
    hint_down: Transition,
    /// 굴릴 때마다 올라간다. 지연 타이머가 자기 차례인지 알아본다.
    idle_gen: u64,
    /// 리듀서에 넘기는 시각(ms)의 기준.
    started: Instant,
}

impl EventEmitter<ChangelogEvent> for ChangelogDialog {}

/// 카드 바탕색: 강조색을 3% 섞은 표면색 (css L418).
fn card_bg(t: Theme) -> Rgba {
    lerp_rgba(t.surface, t.hl, 0.03)
}

impl ChangelogDialog {
    /// entries[0]이 최신이다. index 번째 버전부터 보여 주고 키보드 포커스를 가져온다.
    pub fn new(theme: Theme, entries: Vec<ChangelogEntry>, index: usize, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let pager = ChangelogPager::new(entries.len(), index);
        let (theme, entries, shown) = (Rc::new(Cell::new(theme)), Rc::new(entries), Rc::new(Cell::new(pager.index())));

        let (t, e, s) = (theme.clone(), entries.clone(), shown.clone());
        let content = Rc::new(move |window: &mut Window, _: &mut App| {
            let Some(entry) = e.get(s.get()) else { return div().into_any_element() };
            let space_w = style::measure(window, "가 가", ITEM_FONT, FontWeight::NORMAL) - 2.0 * style::measure(window, "가", ITEM_FONT, FontWeight::NORMAL);
            body(entry, has_head(entry), t.get(), space_w).into_any_element()
        });
        let now_theme = theme.get();
        let scroll = cx.new(|_| ScrollArea::new(ScrollSpec::plain(Unit::Fixed), now_theme, content).without_bar().with_fade(card_bg(now_theme)));

        let (t, me) = (theme.clone(), cx.weak_entity());
        let close = cx.new(|_| {
            // 모달 카드의 버튼이라 호버하면 1.04배가 된다 (css L215).
            Button::new(ButtonSpec::centered(36.0, 36.0, 1.04, 140, Unit::Fixed), Rc::new(move |f: &Face, _, _| {
                let t = t.get();
                let pale = rgba(t.pal.hl_pale_2);
                let bg = lerp_rgba(Rgba { a: 0.0, ..pale }, pale, hover_progress(f.scale, 1.04));
                div().size_full().rounded_full().bg(bg).child(icon::icon(Icon::Close, 36.0 * f.u, 36.0 * f.u, t.hl)).into_any_element()
            }))
            .on_click(move |_, cx| {
                let _ = me.update(cx, |_, cx| cx.emit(ChangelogEvent::Close));
            })
        });

        let now = Instant::now();
        let (mut fade, mut pop) = (Transition::new(0.0, FADE_MS, Easing::EASE), Transition::new(0.0, POP_MS, Easing::EASE));
        fade.set(1.0, now);
        pop.set(1.0, now);
        let hint = || Transition::new(0.0, HINT_MS, Easing::EASE);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self { theme, entries, shown, pager, scroll, close, focus, fade, pop, hint_up: hint(), hint_down: hint(), idle_gen: 0, started: now }
    }

    /// 키보드를 받는 곳. 위에 떴던 창이 닫힌 뒤 키보드를 돌려받을 때 쓴다.
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// 테마를 바꾼다.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme.set(theme);
        self.scroll.update(cx, |s, cx| s.set_theme(theme, Some(card_bg(theme)), cx));
        self.close.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    /// 지금 보이는 항목의 위치.
    pub fn index(&self) -> usize {
        self.shown.get()
    }

    /// 다른 버전을 보여 준다. 갤러리와 시험에서도 쓴다.
    pub fn show(&mut self, index: usize, anchor: ScrollAnchor, cx: &mut Context<Self>) {
        let index = index.min(self.entries.len().saturating_sub(1));
        self.pager.show(index);
        self.shown.set(index);
        self.scroll.update(cx, |s, cx| {
            s.reset(cx);
            if anchor == ScrollAnchor::Bottom {
                s.scroll_to_bottom(cx);
            }
        });
        self.set_hint(None);
        cx.notify();
    }

    /// 안내를 한쪽만 보이거나 모두 숨긴다.
    pub fn set_hint(&mut self, hint: Option<Direction>) {
        let now = Instant::now();
        self.hint_up.set(if hint == Some(Direction::Up) { 1.0 } else { 0.0 }, now);
        self.hint_down.set(if hint == Some(Direction::Down) { 1.0 } else { 0.0 }, now);
    }

    /// 휠 한 번. GPUI의 delta는 내용이 움직이는 방향이라 부호를 뒤집어 넘긴다.
    fn on_wheel(&mut self, delta: ScrollDelta, cx: &mut Context<Self>) {
        let (dy, mode) = match delta {
            ScrollDelta::Pixels(p) => (-f64::from(f32::from(p.y)), DeltaMode::Pixel),
            ScrollDelta::Lines(l) => (-f64::from(l.y), DeltaMode::Line),
        };
        let (top, max) = {
            let s = self.scroll.read(cx);
            (s.scroll_top(), s.max_scroll())
        };
        let now = self.started.elapsed().as_secs_f64() * 1000.0;
        let Some(out) = self.pager.wheel(now, dy, mode, top <= 1.0, top >= max - 1.0) else { return };
        self.idle_gen += 1;
        if out.timer == IdleTimer::Arm {
            let generation = self.idle_gen;
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(IDLE_RESET).await;
                let _ = this.update(cx, |this, cx| {
                    if this.idle_gen == generation {
                        this.pager.idle_reset();
                        this.set_hint(None);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        match out.switch {
            Some(switch) => self.show(switch.index, switch.anchor, cx),
            None => self.set_hint(out.hint),
        }
        cx.notify();
    }
}

/// 머리글에 보일 것이 있는지.
fn has_head(entry: &ChangelogEntry) -> bool {
    entry.tagline.is_some() || entry.date.is_some() || entry.version.is_some()
}

/// 끝에서 뜨는 안내 한 개. v는 보이는 정도(0..1)이고, 숨은 동안에는 4px 아래에 있다.
fn hint(text: &'static str, v: f32, above: bool, t: Theme) -> Div {
    let shift = 4.0 * (1.0 - v);
    let place = div().absolute().left_0().right_0().flex().justify_center().opacity(v);
    let place = if above { place.top(px(14.0 + shift)) } else { place.bottom(px(14.0 - shift)) };
    place.child(
        div().px(px(15.0)).py(px(5.0)).rounded(px(11.0)).bg(t.hl).text_color(t.on_accent).flex().flex_col().items_center()
            .app_font().font_weight(FontWeight::BOLD).text_size(px(15.0)).line_height(px(22.0))
            .children(text.split('\n').map(|line| div().whitespace_nowrap().child(line))),
    )
}

impl Render for ChangelogDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme.get();
        let now = Instant::now();
        let (fade, pop) = (self.fade.value(now), self.pop.value(now));
        let (up, down) = (self.hint_up.value(now), self.hint_down.value(now));
        if [&self.fade, &self.pop, &self.hint_up, &self.hint_down].iter().any(|tr| tr.running(now)) {
            window.request_animation_frame();
        }
        let v = window.viewport_size();
        let (w, h) = card_size((f32::from(v.width), f32::from(v.height)));

        let entry = self.entries.get(self.shown.get());
        let head = entry.filter(|e| has_head(e)).map(|e| {
            let line = |text: &str, size: f32, height: f32| div().text_size(px(size)).line_height(px(height)).child(text.to_owned());
            div().flex_none().flex().flex_col().gap(px(2.0)).pt(px(22.0)).pr(px(62.0)).pb(px(14.0)).pl(px(PAD_X)).app_font().text_color(t.hl_text)
                .children(e.tagline.as_deref().map(|s| line(s, 28.0, 36.0).font_weight(FontWeight::EXTRA_BOLD)))
                .children(e.date.as_deref().map(|s| line(s, 17.0, 24.0)))
                .children(e.version.as_deref().map(|s| line(version_label(s), 14.0, 20.0).text_color(t.hl_text_soft)))
        });

        // 휠은 창 어디에서 굴려도 센다 (원본은 뒤 배경 전체에서 듣는다).
        // 본문 스크롤 영역이 휠을 받아 전파를 막으므로(ui/scroll.rs), 그보다 먼저 받도록 캡처 단계에서 듣는다.
        // 끝인지는 이번 휠이 본문을 옮기기 전의 위치로 따진다.
        let me = cx.entity();
        let wheel = canvas(|_, _, _| (), move |_, _, window, _| {
            window.on_mouse_event(move |ev: &ScrollEvent, phase, _, cx| {
                if phase == DispatchPhase::Capture {
                    me.update(cx, |this, cx| this.on_wheel(ev.delta, cx));
                }
            });
        })
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let mut card = div()
            .relative()
            .top(px(POP_DY * (1.0 - pop)))
            .w(px(w))
            .h(px(h))
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(14.0))
            .bg(card_bg(t))
            .shadow(vec![theme::box_shadow(t.pal.card_shadow, 1.0)])
            // 카드 안 클릭은 배경 클릭으로 새지 않게 한다.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .children(head)
            .child(div().flex_1().min_h_0().child(self.scroll.clone()))
            .child(div().absolute().top(px(15.0)).right(px(16.0)).child(self.close.clone()));
        if up > 0.001 {
            card = card.child(hint("위로 더 올리면\n최신 변경사항을 표시합니다.", up, true, t));
        }
        if down > 0.001 {
            card = card.child(hint("아래로 더 내리면\n이전 변경사항을 표시합니다.", down, false, t));
        }
        if pop < 1.0 {
            card = card.opacity(pop);
        }

        let mut root = div()
            .id("changelog")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(t.pal.scrim_modal))
            // 뒤 화면이 호버·클릭을 받지 못하게 막는다.
            .occlude()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|_, ev: &KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    cx.emit(ChangelogEvent::Close);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(ChangelogEvent::Close)))
            .child(wheel)
            .child(card);
        if fade < 1.0 {
            root = root.opacity(fade);
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::{card_size, version_label};

    #[core::prelude::v1::test]
    fn card_shrinks_with_the_window() {
        assert_eq!(card_size((951.0, 692.0)), (520.0, 480.0));
        assert_eq!(card_size((500.0, 519.0)), (460.0, 459.0));
    }

    #[core::prelude::v1::test]
    fn version_drops_a_leading_v() {
        assert_eq!(version_label("v0.1.10"), "0.1.10");
        assert_eq!(version_label("V 0.1.4"), "0.1.4");
        assert_eq!(version_label("0.1.10"), "0.1.10");
    }
}
