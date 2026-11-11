//! 모달 카드와 뒤 배경. style.css의 .modal-backdrop / .modal-card (L208~222)를 옮겼다.
//! 카드는 `position: fixed` 안의 고정 px이라 무대 배율을 곱하지 않는다.
use crate::home::FONT;
use crate::theme::{self, Theme};
use crate::ui::anim::{Easing, Transition};
use crate::ui::button::{Button, ButtonSpec, Face, FaceFn, Unit};
use gpui_kit::*;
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
const POP_MS: u64 = 160;
const POP_DY: f32 = 6.0;

/// 카드 너비: min(기준, 창 너비 - 40).
pub fn card_width(wide: bool, viewport_w: f32) -> f32 {
    (if wide { CARD_W_WIDE } else { CARD_W }).min(viewport_w - 2.0 * EDGE).max(0.0)
}

/// 메시지를 줄(\n)로, 줄을 낱말(공백)로 나눈다. keep-all이라 낱말 안에서는 줄을 바꾸지 않는다.
/// 빈 줄은 빈 Vec으로 남긴다. (pre-line: 줄바꿈 유지, 공백 연속은 하나로)
pub fn split_message(message: &str) -> Vec<Vec<String>> {
    message.split('\n').map(|l| l.split_whitespace().map(str::to_owned).collect()).collect()
}

/// 두 색을 t(0..1)만큼 섞는다.
pub fn lerp_rgba(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let t = t.clamp(0.0, 1.0);
    Rgba { r: a.r + (b.r - a.r) * t, g: a.g + (b.g - a.g) * t, b: a.b + (b.b - a.b) * t, a: a.a + (b.a - a.a) * t }
}

/// 버튼 가로: max(96, 글자 너비 + 좌우 14).
pub fn button_width(text_w: f32) -> f32 {
    BTN_MIN_W.max(text_w + 2.0 * BTN_PAD_X)
}

/// 호버 배율(1..1.04)을 색 전환 진행도(0..1)로. 색 전환(.15s)이 배율 전환(.14s)과 거의 같아 배율을 따라간다.
pub fn hover_progress(scale: f32, hover_scale: f32) -> f32 {
    ((scale - 1.0) / (hover_scale - 1.0)).clamp(0.0, 1.0)
}

/// 버튼 얼굴. 호버하면 .modal-confirm은 hl-dark, .modal-cancel은 hl-soft 바탕에 on-accent 글자.
fn face(theme: Theme, kind: ModalKind, label: SharedString) -> FaceFn {
    Rc::new(move |f: &Face, _, _| {
        let p = hover_progress(f.scale, 1.04);
        let (bg, fg) = match kind {
            ModalKind::Confirm => (lerp_rgba(theme.hl, theme.hl_dark, p), theme.on_accent),
            ModalKind::Cancel => (lerp_rgba(theme::rgba(theme.pal.hl_pale_2), theme::rgba(theme.pal.hl_soft), p), lerp_rgba(theme.hl_text, theme.on_accent, p)),
        };
        div().size_full().flex().items_center().justify_center().rounded(px(10.0 * f.u)).bg(bg).text_color(fg)
            .font_family(FONT).font_weight(FontWeight::BOLD).text_size(px(BTN_FONT * f.u)).line_height(px(BTN_FONT * f.u * 1.2))
            .child(label.clone()).into_any_element()
    })
}

/// 글자 너비를 잰다.
fn measure(window: &Window, text: &str, size: f32) -> f32 {
    if text.is_empty() {
        return 0.0;
    }
    let run = TextRun { len: text.len(), font: font(FONT).bold(), color: black(), background_color: None, underline: None, strikethrough: None };
    f32::from(window.text_system().shape_line(text.to_owned().into(), px(size), &[run], None).width)
}

/// 메시지와 버튼이 있는 확인 카드. 소유 화면이 마지막 자식으로 그리고, 사건을 받으면 버린다.
pub struct Modal {
    spec: ModalSpec,
    buttons: Vec<Entity<Button>>,
    focus: FocusHandle,
    fade: Transition,
    pop: Transition,
    /// 낱말 사이 공백 너비.
    space_w: f32,
}

impl EventEmitter<ModalEvent> for Modal {}

impl Modal {
    /// 모달을 만들고 키보드 포커스를 가져온다.
    pub fn new(spec: ModalSpec, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let now = Instant::now();
        let mut fade = Transition::new(0.0, FADE_MS, Easing::EASE);
        let mut pop = Transition::new(0.0, POP_MS, Easing::EASE);
        if spec.animate {
            fade.set(1.0, now);
            pop.set(1.0, now);
        } else {
            fade.jump(1.0);
            pop.jump(1.0);
        }
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let me = cx.entity().downgrade();
        let buttons = spec.buttons.iter().map(|b| {
            let w = button_width(measure(window, &b.label, BTN_FONT));
            let id = b.id.clone();
            let me = me.clone();
            cx.new(|_| {
                Button::new(ButtonSpec::centered(w, BTN_H, 1.04, 140, Unit::Fixed), face(spec.theme, b.kind, b.label.clone())).on_click(move |_, cx| {
                    let id = id.clone();
                    me.update(cx, |_, cx| cx.emit(ModalEvent::Chosen(id))).ok();
                })
            })
        }).collect();
        let space_w = measure(window, "가 가", MSG_SIZE) - 2.0 * measure(window, "가", MSG_SIZE);
        Self { spec, buttons, focus, fade, pop, space_w }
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
        let (fade, pop) = (self.fade.value(now), self.pop.value(now));
        if self.fade.running(now) || self.pop.running(now) {
            window.request_animation_frame();
        }
        let vw = f32::from(window.viewport_size().width);
        let w = card_width(self.spec.wide, vw);

        // 낱말마다 줄을 바꿀 수 없는 덩어리로 두고 flex-wrap으로 늘어놓는다 (keep-all).
        let lines = split_message(&self.spec.message).into_iter().map(|words| {
            let mut row = div().w_full().min_h(px(MSG_LINE)).flex().flex_row().flex_wrap().justify_center().gap_x(px(self.space_w));
            for word in words {
                row = row.child(div().flex_none().whitespace_nowrap().child(word));
            }
            row
        });
        let message = div().w_full().flex().flex_col().mb(px(MSG_GAP)).font_family(FONT).font_weight(FontWeight::BOLD)
            .text_size(px(MSG_SIZE)).line_height(px(MSG_LINE)).text_color(t.hl_text).children(lines);
        let buttons = div().flex().flex_row().justify_center().gap(px(BTN_GAP)).children(self.buttons.iter().cloned());

        let mut card = div()
            .relative().top(px(POP_DY * (1.0 - pop)))
            .w(px(w)).pt(px(PAD.0)).px(px(PAD.1)).pb(px(PAD.2))
            .flex().flex_col().items_center()
            .rounded(px(14.0)).bg(t.surface).shadow(vec![theme::box_shadow(t.pal.card_shadow, 1.0)])
            // 카드 안 클릭은 배경 클릭으로 새지 않게 한다.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(message).child(buttons);
        if pop < 1.0 {
            card = card.opacity(pop);
        }

        let dismiss_backdrop = self.spec.dismiss_on_backdrop;
        let dismiss_esc = self.spec.dismiss_on_escape;
        let mut root = div()
            .id("modal")
            .absolute().top_0().left_0().size_full()
            .flex().items_center().justify_center().p(px(EDGE))
            .bg(theme::rgba(t.pal.scrim_modal))
            // 뒤 화면이 호버·클릭을 받지 못하게 모든 마우스 입력을 막는다 (CSS의 fixed 배경과 같다).
            .occlude()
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
            .child(card);
        if fade < 1.0 {
            root = root.opacity(fade);
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::{button_width, card_width, hover_progress, lerp_rgba, split_message};
    use gpui_kit::Rgba;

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

    #[core::prelude::v1::test]
    fn hover_progress_follows_scale() {
        assert_eq!(hover_progress(1.0, 1.04), 0.0);
        assert!((hover_progress(1.02, 1.04) - 0.5).abs() < 1e-4);
        assert_eq!(hover_progress(1.04, 1.04), 1.0);
    }

    #[core::prelude::v1::test]
    fn lerp_mixes_channels() {
        let c = lerp_rgba(Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.0 }, Rgba { r: 1.0, g: 0.5, b: 1.0, a: 1.0 }, 0.5);
        assert_eq!((c.r, c.g, c.b, c.a), (0.5, 0.25, 0.5, 0.5));
    }
}
