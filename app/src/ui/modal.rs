//! 모달 카드와 뒤 배경. style.css의 .modal-backdrop / .modal-card (L208~222)를 옮겼다.
//! 카드는 `position: fixed` 안의 고정 px이라 무대 배율을 곱하지 않는다.
use crate::font::AppFont;
use crate::theme::{self, Theme};
use crate::ui::anim::{Easing, Transition};
use crate::ui::button::{emitter, Button, ButtonSpec, Face, FaceFn};
use crate::ui::style::{hover_progress, lerp_rgba, measure, Layout, Unit};
use gpui::*;
use std::rc::Rc;
use std::time::Instant;

/// 버튼 색 종류. `.modal-confirm` / `.modal-cancel`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModalKind {
    /// 강조색 바탕 (.modal-confirm).
    Confirm,
    /// 옅은 바탕 (.modal-cancel).
    Cancel,
}

/// 모달 버튼 하나.
#[derive(Clone, Debug)]
pub struct ModalButton {
    /// 버튼 글자.
    pub label: SharedString,
    /// 색 종류.
    pub kind: ModalKind,
    /// 눌렀을 때 `Chosen`으로 나가는 값.
    pub id: SharedString,
}

impl ModalButton {
    /// 강조 버튼.
    pub fn confirm(label: &str, id: &str) -> Self {
        Self { label: label.to_owned().into(), kind: ModalKind::Confirm, id: id.to_owned().into() }
    }
    /// 옅은 버튼.
    pub fn cancel(label: &str, id: &str) -> Self {
        Self { label: label.to_owned().into(), kind: ModalKind::Cancel, id: id.to_owned().into() }
    }
}

/// 모달 내용.
#[derive(Clone)]
pub struct ModalSpec {
    /// 메시지. `\n`은 줄바꿈 (white-space: pre-line).
    pub message: SharedString,
    /// 버튼들 (왼쪽부터).
    pub buttons: Vec<ModalButton>,
    /// 뒷배경을 누르면 닫는지 (홈의 돌아가기 팝업만 그렇다).
    pub dismiss_on_backdrop: bool,
    /// Esc로 닫는지 (설정 초기화 팝업만 그렇다).
    pub dismiss_on_escape: bool,
    /// `.wide` 카드 (너비 380).
    pub wide: bool,
    /// 열릴 때 애니메이션을 재생하는지 (`.still`이면 false).
    pub animate: bool,
    /// 색.
    pub theme: Theme,
}

/// 모달이 내보내는 사건.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModalEvent {
    /// 버튼을 눌렀다.
    Chosen(SharedString),
    /// 뒷배경 클릭이나 Esc로 닫혔다.
    Dismissed,
}

// style.css L210: 카드 너비 min(320, 100vw-40), .wide는 380.
const CARD_W: f32 = 320.0;
const CARD_W_WIDE: f32 = 380.0;
// L208 padding 20px (배경), L210 padding 24 25 20.
const EDGE: f32 = 20.0;
const PAD: (f32, f32, f32) = (24.0, 25.0, 20.0);
// L211 글자 18px/700, line-height 1.5, 아래 여백 20.
const MSG_SIZE: f32 = 18.0;
const MSG_LINE: f32 = 27.0;
const MSG_GAP: f32 = 20.0;
// L213~215 버튼.
const BTN_H: f32 = 38.0;
const BTN_MIN_W: f32 = 96.0;
const BTN_PAD_X: f32 = 14.0;
const BTN_FONT: f32 = 16.0;
const BTN_GAP: f32 = 10.0;
// L221 modal-fade .14s ease, L222 modal-pop .16s ease (translateY(6px)).
const FADE_MS: u64 = 140;
/// 카드 모서리 반지름.
pub const CARD_RADIUS: f32 = 14.0;
const POP_MS: u64 = 160;
const POP_DY: f32 = 6.0;

/// 화면 전체를 덮는 창이 열리는 움직임: 뒤 배경이 서서히 나타나고 카드가 올라온다. 확인 창, 프로필, 변경사항 창이 함께 쓴다.
pub struct Opening {
    fade: Transition,
    pop: Transition,
}

impl Opening {
    /// animate가 거짓이면 다 열린 모습에서 시작한다.
    pub fn new(animate: bool) -> Self {
        let now = Instant::now();
        let start = |ms| {
            let mut t = Transition::new(f32::from(!animate), ms, Easing::EASE);
            t.set(1.0, now);
            t
        };
        Self { fade: start(FADE_MS), pop: start(POP_MS) }
    }

    /// 아직 움직이는 중인지.
    pub fn running(&self, now: Instant) -> bool {
        self.fade.running(now) || self.pop.running(now)
    }

    /// 다 열린 모습으로 건너뛴다.
    pub fn settle(&mut self) {
        self.fade.jump(1.0);
        self.pop.jump(1.0);
    }

    /// 뒤 배경. 카드는 부르는 쪽이 넣는다.
    pub fn backdrop(&self, id: &'static str, t: &Theme, now: Instant) -> Stateful<Div> {
        let fade = self.fade.value(now);
        // 뒤 화면이 호버·클릭을 받지 못하게 모든 마우스 입력을 막는다 (CSS의 fixed 배경과 같다).
        let root = div().id(id).cover().centered().bg(theme::rgba(t.pal.scrim_modal)).occlude();
        if fade < 1.0 { root.opacity(fade) } else { root }
    }

    /// 너비 w인 카드의 바탕.
    pub fn card(&self, w: f32, t: &Theme, now: Instant) -> Div {
        let pop = self.pop.value(now);
        let card = div().relative().top(px(POP_DY * (1.0 - pop))).w(px(w)).rounded(px(CARD_RADIUS)).bg(t.surface).shadow(vec![theme::box_shadow(t.pal.card_shadow, 1.0)])
            // 카드 안 클릭은 배경 클릭으로 새지 않게 한다.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        if pop < 1.0 { card.opacity(pop) } else { card }
    }
}

/// 카드 너비: min(기준, 창 너비 - 40).
pub fn card_width(wide: bool, viewport_w: f32) -> f32 {
    (if wide { CARD_W_WIDE } else { CARD_W }).min(viewport_w - 2.0 * EDGE).max(0.0)
}

/// 메시지를 줄(\n)로, 줄을 낱말(공백)로 나눈다. keep-all이라 낱말 안에서는 줄을 바꾸지 않는다.
/// 빈 줄은 빈 Vec으로 남긴다. (pre-line: 줄바꿈 유지, 공백 연속은 하나로)
pub fn split_message(message: &str) -> Vec<Vec<String>> {
    message.split('\n').map(|l| l.split_whitespace().map(str::to_owned).collect()).collect()
}

/// 버튼 가로: max(96, 글자 너비 + 좌우 14).
pub fn button_width(text_w: f32) -> f32 {
    BTN_MIN_W.max(text_w + 2.0 * BTN_PAD_X)
}

/// 버튼 얼굴. 호버하면 .modal-confirm은 hl-dark, .modal-cancel은 hl-soft 바탕에 on-accent 글자.
fn face(theme: Theme, kind: ModalKind, label: SharedString) -> FaceFn {
    Rc::new(move |f: &Face, _, _| {
        let p = hover_progress(f.scale, 1.04);
        let (bg, fg) = match kind {
            ModalKind::Confirm => (lerp_rgba(theme.hl, theme.hl_dark, p), theme.on_accent),
            ModalKind::Cancel => (lerp_rgba(theme::rgba(theme.pal.hl_pale_2), theme::rgba(theme.pal.hl_soft), p), lerp_rgba(theme.hl_text, theme.on_accent, p)),
        };
        div().size_full().centered().rounded(px(10.0 * f.u)).bg(bg).text_color(fg)
            .app_font().font_weight(FontWeight::BOLD).text_size(px(BTN_FONT * f.u)).line_height(px(BTN_FONT * f.u * 1.2))
            .child(label.clone()).into_any_element()
    })
}

/// 낱말 사이 공백의 너비.
pub fn space_width(window: &Window, size: f32, weight: FontWeight) -> f32 {
    measure(window, "가 가", size, weight) - 2.0 * measure(window, "가", size, weight)
}

/// 메시지와 버튼이 있는 확인 카드. 소유 화면이 마지막 자식으로 그리고, 사건을 받으면 버린다.
pub struct Modal {
    spec: ModalSpec,
    buttons: Vec<Entity<Button>>,
    focus: FocusHandle,
    opening: Opening,
    /// 낱말 사이 공백 너비.
    space_w: f32,
}

impl EventEmitter<ModalEvent> for Modal {}

impl Modal {
    /// 모달을 만들고 키보드 포커스를 가져온다.
    pub fn new(spec: ModalSpec, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let opening = Opening::new(spec.animate);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let buttons = spec.buttons.iter().map(|b| {
            let w = button_width(measure(window, &b.label, BTN_FONT, FontWeight::BOLD));
            let click = emitter(cx, ModalEvent::Chosen(b.id.clone()));
            Button::entity(ButtonSpec::centered(w, BTN_H, 1.04, 140, Unit::Fixed), face(spec.theme, b.kind, b.label.clone()), click, cx)
        }).collect();
        let space_w = space_width(window, MSG_SIZE, FontWeight::BOLD);
        Self { spec, buttons, focus, opening, space_w }
    }

    /// 키보드를 받는 곳. 위에 떴던 창이 닫힌 뒤 키보드를 돌려받을 때 쓴다.
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// 테마를 바꾼다.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.spec.theme = theme;
        for (entity, b) in self.buttons.iter().zip(&self.spec.buttons) {
            let f = face(theme, b.kind, b.label.clone());
            entity.update(cx, |btn, cx| btn.set_face(f, cx));
        }
        cx.notify();
    }
}

impl Render for Modal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.spec.theme;
        let now = Instant::now();
        if self.opening.running(now) {
            window.request_animation_frame();
        }
        let w = card_width(self.spec.wide, f32::from(window.viewport_size().width));

        // 낱말마다 줄을 바꿀 수 없는 덩어리로 두고 flex-wrap으로 늘어놓는다 (keep-all).
        let lines = split_message(&self.spec.message).into_iter().map(|words| {
            let mut row = div().w_full().min_h(px(MSG_LINE)).flex().flex_row().flex_wrap().justify_center().gap_x(px(self.space_w));
            for word in words {
                row = row.child(div().flex_none().whitespace_nowrap().child(word));
            }
            row
        });
        // 버튼이 없는 카드(연결 끊김)는 메시지 아래 여백도 없다 (css L241).
        let gap = if self.buttons.is_empty() { 0.0 } else { MSG_GAP };
        let message = div().w_full().flex().flex_col().mb(px(gap)).app_font().font_weight(FontWeight::BOLD)
            .text_size(px(MSG_SIZE)).line_height(px(MSG_LINE)).text_color(t.hl_text).children(lines);
        let buttons = div().flex().flex_row().justify_center().gap(px(BTN_GAP)).children(self.buttons.iter().cloned());

        let card = self.opening.card(w, &t, now).pt(px(PAD.0)).px(px(PAD.1)).pb(px(PAD.2)).flex().flex_col().items_center().child(message).child(buttons);

        let dismiss_backdrop = self.spec.dismiss_on_backdrop;
        let dismiss_esc = self.spec.dismiss_on_escape;
        self.opening.backdrop("modal", &t, now)
            .p(px(EDGE))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(move |_, ev: &KeyDownEvent, _, cx| {
                if dismiss_esc && ev.keystroke.key == "escape" {
                    cx.emit(ModalEvent::Dismissed);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(move |_, _, _, cx| {
                if dismiss_backdrop {
                    cx.emit(ModalEvent::Dismissed);
                }
            }))
            .child(card)
    }
}

#[cfg(test)]
mod tests {
    use super::{button_width, card_width, split_message};

    #[core::prelude::v1::test]
    fn card_width_clamps_to_window() {
        assert_eq!(card_width(false, 951.0), 320.0);
        assert_eq!(card_width(true, 951.0), 380.0);
        assert_eq!(card_width(true, 300.0), 260.0);
    }

    #[core::prelude::v1::test]
    fn split_keeps_explicit_lines_and_words() {
        let m = split_message("이 구름에서 떠날까요?\n\n위임합니다.");
        assert_eq!(m.len(), 3);
        assert_eq!(m[0], vec!["이", "구름에서", "떠날까요?"]);
        assert!(m[1].is_empty());
        assert_eq!(m[2], vec!["위임합니다."]);
    }

    #[core::prelude::v1::test]
    fn button_has_min_width() {
        assert_eq!(button_width(40.0), 96.0);
        assert_eq!(button_width(100.0), 128.0);
    }

}
