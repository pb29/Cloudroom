//! 도움말 버튼: 물음표 원에 커서를 올린 동안 설명이 든 팝업이 뜬다. 어느 화면에서나 쓸 수 있다.
//!
//! 쓰는 법: `cx.new(|_| Help::new(Unit::Stage, theme, "설명"))`로 만들어 이름 옆에 자식으로 넣는다. 테마가 바뀌면 `set_theme`을 부른다.
//! 팝업은 `deferred`로 그려서 스크롤 영역에 잘리지 않고, 버튼 가운데에 맞춰 위아래 가운데 넓은 쪽으로 열린다. 창 밖으로는 나가지 않는다. 버튼이 움직이면(스크롤, 창 크기) 닫는다.
use crate::font::AppFont;
use crate::theme::{box_shadow, Theme, ThemeId};
use crate::ui::anim::{Easing, Transition};
use crate::ui::icon::{icon, Icon};
use crate::ui::style::{Layout, Unit};
use gpui::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

/// 물음표 원의 지름과, 커서를 올리지 않았을 때의 불투명도.
const SIZE: f32 = 20.0;
const IDLE_OPACITY: f32 = 0.6;
/// 커서를 올리면 원만 이만큼 커진다.
const HOVER_SCALE: f32 = 1.15;
/// 팝업의 폭, 안쪽 여백, 버튼과의 간격, 창 가장자리에서 띄우는 거리.
const POPUP_W: f32 = 380.0;
const POPUP_PAD: (f32, f32) = (20.0, 16.0);
const POPUP_GAP: f32 = 8.0;
const EDGE: f32 = 8.0;
/// 열리고 닫히는 시간과 거리. 구름의 더보기 팝업과 같다.
const POPUP_MS: u64 = 140;
const POPUP_SLIDE: f32 = 6.0;
/// 드롭다운 목록과 같은 순서로 그린다.
const PRIORITY: usize = 2;

/// 버튼 아래보다 위가 더 넓은지.
fn opens_up(button: Bounds<Pixels>, window_h: Pixels) -> bool {
    button.top() > window_h - button.bottom()
}

/// 도움말 버튼과 팝업.
pub struct Help {
    unit: Unit,
    theme: Theme,
    text: SharedString,
    open: bool,
    popup: Transition,
    hover: Transition,
    button: Rc<Cell<Bounds<Pixels>>>,
    /// 열렸을 때의 버튼 위치. 달라지면 닫는다.
    opened_at: Bounds<Pixels>,
}

impl Help {
    pub fn new(unit: Unit, theme: Theme, text: impl Into<SharedString>) -> Self {
        Self {
            unit,
            theme,
            text: text.into(),
            open: false,
            popup: Transition::new(0.0, POPUP_MS, Easing::EASE),
            hover: Transition::new(0.0, POPUP_MS, Easing::EASE),
            button: Rc::default(),
            opened_at: Bounds::default(),
        }
    }

    /// 테마를 바꾼다.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    /// 팝업을 열거나 닫는다.
    pub fn set_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.open == open {
            return;
        }
        self.open = open;
        self.popup.set(f32::from(open), Instant::now());
        if open {
            self.opened_at = self.button.get();
        }
        cx.notify();
    }
}

impl Render for Help {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (k, t, now) = (self.unit.k(window), self.theme, Instant::now());
        if self.popup.running(now) || self.hover.running(now) {
            window.request_animation_frame();
        }
        // 원은 어느 테마에서나 파란색이고, 물음표는 바탕색이라 뚫린 것처럼 보인다.
        let blue = if t.id == ThemeId::Pastel { Theme::get(ThemeId::Cloudroom).hl } else { t.hl };
        let hover = self.hover.value(now);
        let grown = SIZE * k * (HOVER_SCALE - 1.0) / 2.0 * hover;
        let (cell, me, watch) = (self.button.clone(), cx.entity(), self.open.then_some(self.opened_at));
        let button = div()
            .id("help-button")
            .size_full()
            .opacity(IDLE_OPACITY + (1.0 - IDLE_OPACITY) * hover)
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.hover.set(f32::from(*hovered), Instant::now());
                this.set_open(*hovered, cx);
                cx.notify();
            }))
            .child(div().absolute().left(px(-grown)).top(px(-grown)).size(px(SIZE * k + 2.0 * grown)).rounded_full().bg(blue))
            .child(div().cover().child(icon(Icon::Question, SIZE * k, SIZE * k, t.surface)))
            .child(
                canvas(
                    move |b, window, _| {
                        cell.set(b);
                        if watch.is_some_and(|at| at != b) {
                            window.on_next_frame(move |_, cx| me.update(cx, |this, cx| this.set_open(false, cx)));
                        }
                    },
                    |_, _, _, _| (),
                )
                .cover(),
            );

        let v = self.popup.value(now);
        let popup = (v > 0.001).then(|| {
            let card = div()
                .w(px(POPUP_W * k))
                .px(px(POPUP_PAD.0 * k))
                .py(px(POPUP_PAD.1 * k))
                .rounded(px(14.0 * k))
                .bg(t.surface)
                .shadow(vec![box_shadow(t.pal.card_shadow, k)])
                .app_font()
                .font_weight(FontWeight::NORMAL)
                .text_size(px(15.0 * k))
                .line_height(px(23.0 * k))
                .text_color(t.hl_text)
                .opacity(v)
                .child(self.text.clone());
            // 버튼 가운데에 맞춰, 위아래 가운데 더 넓은 쪽으로 연다.
            let b = self.opened_at;
            let gap = px((POPUP_GAP - POPUP_SLIDE * (1.0 - v)) * k);
            let (anchor, y) = if opens_up(b, window.viewport_size().height) { (Anchor::BottomCenter, b.top() - gap) } else { (Anchor::TopCenter, b.bottom() + gap) };
            deferred(anchored().anchor(anchor).position(point(b.center().x, y)).snap_to_window_with_margin(px(EDGE)).child(card)).with_priority(PRIORITY)
        });

        div()
            .relative()
            .flex_none()
            .size(px(SIZE * k))
            .child(button)
            .children(popup)
    }
}

#[cfg(test)]
mod tests {
    use super::{opens_up, Help};
    use crate::theme::{Theme, ThemeId};
    use crate::ui::style::Unit;
    use gpui::{point, px, size, Bounds, Modifiers, TestAppContext};

    #[core::prelude::v1::test]
    fn opens_toward_the_roomier_side() {
        let button = |y: f32| Bounds { origin: point(px(500.0), px(y)), size: size(px(20.0), px(20.0)) };
        assert!(!opens_up(button(200.0), px(692.0)));
        assert!(opens_up(button(420.0), px(692.0)));
    }

    /// 커서를 올리면 열리고, 누르거나 가만히 있어도 그대로이며, 벗어나면 닫힌다.
    #[core::prelude::v1::test]
    fn opens_only_while_hovered() {
        let mut cx = TestAppContext::single();
        let (help, cx) = cx.add_window_view(|_, _| Help::new(Unit::Stage, Theme::get(ThemeId::Cloudroom), "설명"));
        cx.run_until_parked();
        let (on, off) = (cx.update(|_, cx| help.read(cx).button.get().center()), point(px(400.0), px(400.0)));
        for _ in 0..2 {
            cx.simulate_mouse_move(on, None, Modifiers::default());
            cx.run_until_parked();
            assert!(cx.update(|_, cx| help.read(cx).open));
            cx.simulate_click(on, Modifiers::default());
            cx.run_until_parked();
            assert!(cx.update(|_, cx| help.read(cx).open));
            cx.simulate_mouse_move(off, None, Modifiers::default());
            cx.run_until_parked();
            assert!(!cx.update(|_, cx| help.read(cx).open));
        }
    }
}
