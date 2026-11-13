//! 화면 모서리에 뜨는 것들: 왼쪽 위의 업데이트 팝업과 개발 빌드 표시, 연결 끊김 창 위에 남는 설정 물방울.
//! main.js updatePopupMarkup(L2924)과 mountDevBadge(L1561), style.css L49-50, L237-239, L242를 옮겼다.
//! 모두 #stage 밖의 fixed라서 길이는 고정 px이다.
use crate::font::AppFont;
use crate::theme::{box_shadow, Theme};
use crate::ui::button::{Button, ButtonSpec, Face, FaceFn};
use crate::ui::style::{hover_progress, lerp_rgba, measure, Unit};
use crate::ui::tip::{tip, Align, Side, TipState, TipStyle};
use cloudroom_logic::format::{build_tip_text, local_time};
use cloudroom_logic::startup::UpdatePopupView;
use gpui_kit::*;
use crate::ui::icon;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

/// 팝업 자리 (css L49 top 14px, left 14px).
const POPUP_AT: f32 = 14.0;
/// 팝업 글자 크기와 줄 높이. 줄 높이는 토스트와 같게 잡았다.
const POPUP_FONT: f32 = 15.0;
const POPUP_LINE: f32 = 17.0;
/// 버튼 안쪽 여백과 모서리 (css L50 padding 6px 14px, radius 9px).
const BUTTON_PAD: (f32, f32) = (6.0, 14.0);
const BUTTON_RADIUS: f32 = 9.0;
/// 버튼 호버 배율 (css L473).
const BUTTON_HOVER: f32 = 1.03;

/// 개발 빌드 표시의 자리, 글자 크기, 줄 높이, 안쪽 여백 (css L237).
const BADGE_AT: (f32, f32) = (10.0, 8.0);
const BADGE_FONT: f32 = 12.0;
const BADGE_LINE: f32 = 15.0;
const BADGE_PAD: (f32, f32) = (2.0, 6.0);

/// 팝업 최대 너비 (css `calc(100vw - 100px)`).
pub fn popup_max_width(win_w: f32) -> f32 {
    (win_w - 100.0).max(0.0)
}

/// 빌드 해시에 커서를 올렸을 때 보일 두 줄. 빌드 시각을 모르면 비어 있다 (bindBuildTip, main.js L1549).
pub fn build_tip(built_at: Option<u64>) -> String {
    let Some(built) = built_at.map(|b| b as i64) else { return String::new() };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(built);
    let offset = cloudroom_core::local_utc_offset_seconds();
    build_tip_text(now - built, &local_time(built, offset), (built + offset).rem_euclid(60) as u32)
}

/// 업데이트 팝업이 알리는 일.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateEvent {
    /// "업데이트" 또는 "다시 시도"를 눌렀다.
    Start,
}

/// 업데이트 팝업. 보일 내용이 없으면 아무것도 그리지 않는다.
pub struct UpdatePopup {
    theme: Theme,
    view: Option<UpdatePopupView>,
    button: Option<Entity<Button>>,
}

impl EventEmitter<UpdateEvent> for UpdatePopup {}

fn button_face(theme: Theme, label: &'static str) -> FaceFn {
    Rc::new(move |f: &Face, _, _| {
        // 호버 배경은 배율 전환을 따라 섞는다.
        let bg = lerp_rgba(theme.hl, theme.hl_dark, hover_progress(f.scale, BUTTON_HOVER));
        div().size_full().flex().items_center().justify_center().rounded(px(BUTTON_RADIUS * f.u)).bg(bg).text_color(theme.on_accent)
            .app_font().font_weight(FontWeight::BOLD).text_size(px(POPUP_FONT * f.u)).line_height(px(POPUP_LINE * f.u))
            .child(label).into_any_element()
    })
}

impl UpdatePopup {
    /// 빈 팝업.
    pub fn new(theme: Theme) -> Self {
        Self { theme, view: None, button: None }
    }

    /// 지금 보이는 내용. 예제에서 확인할 때 쓴다.
    pub fn view(&self) -> Option<&UpdatePopupView> {
        self.view.as_ref()
    }

    /// 버튼을 누른 것처럼 알린다. 예제에서 쓴다.
    pub fn press(&mut self, cx: &mut Context<Self>) {
        if self.view.as_ref().is_some_and(|v| v.button.is_some()) {
            cx.emit(UpdateEvent::Start);
        }
    }

    /// 테마와 내용을 바꾼다. 버튼 이름이 바뀌면 버튼을 새로 만든다.
    pub fn set(&mut self, theme: Theme, view: Option<UpdatePopupView>, window: &Window, cx: &mut Context<Self>) {
        if theme.id == self.theme.id && view == self.view {
            return;
        }
        let label = view.as_ref().and_then(|v| v.button);
        let old = self.view.as_ref().and_then(|v| v.button);
        if label != old || theme.id != self.theme.id {
            self.button = label.map(|label| {
                let w = measure(window, label, POPUP_FONT, FontWeight::BOLD) + BUTTON_PAD.1 * 2.0;
                let spec = ButtonSpec::centered(w, POPUP_LINE + BUTTON_PAD.0 * 2.0, BUTTON_HOVER, 140, Unit::Fixed);
                let me = cx.weak_entity();
                cx.new(|_| {
                    Button::new(spec, button_face(theme, label)).on_click(move |_, cx| {
                        let _ = me.update(cx, |_, cx| cx.emit(UpdateEvent::Start));
                    })
                })
            });
        }
        self.theme = theme;
        self.view = view;
        cx.notify();
    }
}

impl Render for UpdatePopup {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Some(view) = &self.view else { return div().into_any_element() };
        let t = &self.theme;
        div()
            .absolute()
            .top(px(POPUP_AT + crate::chrome::height()))
            .left(px(POPUP_AT))
            .max_w(px(popup_max_width(f32::from(window.viewport_size().width))))
            .flex()
            .items_center()
            .gap(px(12.0))
            .pl(px(16.0))
            .pr(px(12.0))
            .py(px(10.0))
            .rounded(px(14.0))
            .bg(t.surface)
            .shadow(vec![box_shadow(t.pal.card_shadow, 1.0)])
            .app_font()
            .font_weight(FontWeight::BOLD)
            .text_size(px(POPUP_FONT))
            .line_height(px(POPUP_LINE))
            .text_color(t.hl_text)
            // 팝업 뒤의 화면이 호버와 클릭을 받지 않게 한다.
            .occlude()
            .child(div().min_w_0().child(view.text.clone()))
            .children(self.button.clone())
            .into_any_element()
    }
}

/// 개발 빌드 표시. 커서를 올리면 언제 빌드했는지 보여 준다.
pub struct DevBadge {
    theme: Theme,
    label: SharedString,
    built_at: Option<u64>,
    tip: TipState,
    /// 커서를 올린 순간에 만든 문구. 떠 있는 동안 바꾸지 않는다.
    tip_text: SharedString,
}

impl DevBadge {
    /// 해시와 빌드 시각(초)으로 만든다.
    pub fn new(theme: Theme, hash: &str, built_at: Option<u64>) -> Self {
        Self { theme, label: format!("개발 빌드 {hash}").into(), built_at, tip: TipState::hover(), tip_text: SharedString::default() }
    }

    /// 테마를 바꾼다.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    /// 말풍선을 바로 띄운다 (캡처용).
    pub fn force_tip(&mut self, cx: &mut Context<Self>) {
        self.tip_text = build_tip(self.built_at).into();
        self.tip.force(true);
        cx.notify();
    }
}

impl Render for DevBadge {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        self.tip.tick(now);
        if self.tip.running(now) {
            window.request_animation_frame();
        }
        let w = measure(window, &self.label, BADGE_FONT, FontWeight::NORMAL) + BADGE_PAD.1 * 2.0;
        let h = BADGE_LINE + BADGE_PAD.0 * 2.0;
        // 표면색 말풍선이 표시 아래 왼쪽에 붙는다 (css L238).
        let style = TipStyle::surface(&self.theme).place(Side::Below, Align::Start, 6.0).font(15.0).pre();
        let bubble = (!self.tip_text.is_empty()).then(|| tip(&self.tip, &style, self.tip_text.clone(), (w, h), 1.0, now));
        div()
            .id("dev-badge")
            .absolute()
            .left(px(BADGE_AT.0))
            .top(px(BADGE_AT.1 + crate::chrome::height()))
            .w(px(w))
            .h(px(h))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(8.0))
            .whitespace_nowrap()
            .app_font()
            .text_size(px(BADGE_FONT))
            .line_height(px(BADGE_LINE))
            .text_color(white())
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if *hovered {
                    this.tip_text = build_tip(this.built_at).into();
                }
                this.tip.set_visible(*hovered, Instant::now());
                cx.notify();
            }))
            .child(self.label.clone())
            .children(bubble)
    }
}

/// 연결 끊김 창 위의 물방울이 알리는 일.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropletEvent {
    /// 눌렀다. 설정을 연다.
    OpenSettings,
}

/// 연결 끊김 창 위에서도 눌리는 설정 물방울 (css L242). 홈과 구름 화면의 물방울과 같은 자리, 같은 크기다.
pub struct OfflineDroplet {
    look: Rc<Cell<Theme>>,
    button: Entity<Button>,
}

impl EventEmitter<DropletEvent> for OfflineDroplet {}

impl OfflineDroplet {
    pub fn new(theme: Theme, cx: &mut Context<Self>) -> Self {
        let look = Rc::new(Cell::new(theme));
        let (l, me) = (look.clone(), cx.weak_entity());
        let button = cx.new(|_| {
            Button::new(ButtonSpec::centered(35.0, 49.0, 1.08, 140, Unit::Fixed), Rc::new(move |f: &Face, _, _| icon::droplet(f.u, l.get().droplet, None).into_any_element())).on_click(move |_, cx| {
                let _ = me.update(cx, |_, cx| cx.emit(DropletEvent::OpenSettings));
            })
        });
        Self { look, button }
    }

    /// 테마를 바꾼다.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.look.set(theme);
        self.button.update(cx, |_, cx| cx.notify());
    }
}

impl Render for OfflineDroplet {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().absolute().right(px(18.0)).top(px(16.0 + crate::chrome::height())).child(self.button.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::{build_tip, popup_max_width};

    #[core::prelude::v1::test]
    fn popup_leaves_room_for_the_droplet() {
        assert_eq!(popup_max_width(951.0), 851.0);
        assert_eq!(popup_max_width(50.0), 0.0);
    }

    #[core::prelude::v1::test]
    fn tip_is_empty_without_build_time() {
        assert_eq!(build_tip(None), "");
        let text = build_tip(Some(1_700_000_000));
        assert_eq!(text.lines().count(), 2);
        assert!(text.lines().next().is_some_and(|l| l.ends_with("전 빌드")));
    }
}
