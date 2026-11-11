//! 참가자를 우클릭하면 뜨는 메뉴: 프로필, 사용자 음량, 음소거 (openMemberMenu, main.js L2128; css L317-323, L391-395).
//! 구름 화면이 누른 자리에 그리고, 밖을 누르거나 Esc를 누르면 버린다. 길이는 모두 고정 px이다.
use crate::home::FONT;
use crate::theme::{box_shadow, rgba, Theme};
use crate::ui::button::Unit;
use crate::ui::slider::{Slider, SliderEvent};
use cloudroom_logic::room;
use gpui_kit::*;

/// 메뉴 폭. 음량 줄이 있으면 최소 폭 128의 1.2배로 넓힌다 (main.js L2176).
const W_PLAIN: f32 = 128.0;
const W_VOLUME: f32 = 154.0;
/// 메뉴 안쪽 여백과 줄의 좌우 여백 (css L317-318).
const PAD: f32 = 6.0;
const ITEM_PAD_X: f32 = 12.0;
/// 단추 한 줄의 높이: 글줄 22에 위아래 여백 8.
const ITEM_H: f32 = 38.0;
/// 음량 줄의 높이: 위 여백 6, 글줄 22, 간격 8, 슬라이더 14, 아래 여백 10 (css L391-392).
const VOLUME_H: f32 = 60.0;
/// 창 가장자리에서 띄우는 거리 (main.js L2199).
const EDGE: f32 = 8.0;

/// 메뉴의 크기 (폭, 높이).
pub fn menu_size(show_volume: bool) -> (f32, f32) {
    if show_volume { (W_VOLUME, 2.0 * PAD + 2.0 * ITEM_H + VOLUME_H) } else { (W_PLAIN, 2.0 * PAD + 2.0 * ITEM_H) }
}

/// 누른 자리에서 열되 창 밖으로 나가지 않게 한 왼쪽 위 좌표 (main.js L2199-2200).
pub fn menu_origin(at: (f32, f32), size: (f32, f32), viewport: (f32, f32)) -> (f32, f32) {
    let fit = |v: f32, len: f32, max: f32| v.min(max - len - EDGE).max(EDGE);
    (fit(at.0, size.0, viewport.0), fit(at.1, size.1, viewport.1))
}

/// 메뉴가 알리는 일.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuEvent {
    /// 프로필 보기. 메뉴는 닫힌다.
    Profile,
    /// 사용자 음량. save가 거짓이면 끄는 중이다.
    Volume { value: f64, save: bool },
    /// 음소거하거나 푼다. 메뉴는 열어 둔다.
    ToggleMute,
}

/// 참가자 메뉴.
pub struct MemberMenu {
    theme: Theme,
    view: room::MemberMenu,
    /// 누른 자리 (창 좌표).
    at: (f32, f32),
    slider: Option<Entity<Slider>>,
}

impl EventEmitter<MenuEvent> for MemberMenu {}

impl MemberMenu {
    pub fn new(theme: Theme, view: room::MemberMenu, at: (f32, f32), cx: &mut Context<Self>) -> Self {
        let slider = view.show_volume.then(|| {
            let slider = cx.new(|cx| {
                let mut s = Slider::new(0.0, 100.0, 1.0, Unit::Fixed, theme).with_width(W_VOLUME - 2.0 * (PAD + ITEM_PAD_X));
                s.set_value(view.volume as f32, cx);
                s
            });
            cx.subscribe(&slider, |_, _, event: &SliderEvent, cx| {
                let (value, save) = match *event {
                    SliderEvent::Changed(v) => (v, false),
                    SliderEvent::Committed(v) => (v, true),
                };
                cx.emit(MenuEvent::Volume { value: f64::from(value), save });
            })
            .detach();
            slider
        });
        Self { theme, view, at, slider }
    }

    /// 지금 차지하는 사각형 (창 좌표). 구름 화면이 메뉴 밖을 눌렀는지 볼 때 쓴다.
    pub fn bounds(&self, window: &Window) -> Bounds<Pixels> {
        let v = window.viewport_size();
        let size_px = menu_size(self.view.show_volume);
        let (x, y) = menu_origin(self.at, size_px, (f32::from(v.width), f32::from(v.height)));
        Bounds { origin: point(px(x), px(y)), size: size(px(size_px.0), px(size_px.1)) }
    }

    /// 음량과 음소거 단추를 새 값에 맞춘다. 끄는 중인 슬라이더는 자기 값을 이미 알고 있다.
    pub fn set_view(&mut self, theme: Theme, view: room::MemberMenu, cx: &mut Context<Self>) {
        if let Some(slider) = &self.slider {
            slider.update(cx, |s, cx| {
                s.set_theme(theme, cx);
                if s.value() != view.volume as f32 {
                    s.set_value(view.volume as f32, cx);
                }
            });
        }
        (self.theme, self.view) = (theme, view);
        cx.notify();
    }
}

impl Render for MemberMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let b = self.bounds(window);
        let (soft, on_accent, hl_dark) = (rgba(t.pal.hl_soft), t.on_accent, t.hl_dark);
        let item = |id: &'static str| div().id(id).h(px(ITEM_H)).px(px(ITEM_PAD_X)).flex().items_center().rounded(px(9.0));
        let profile = item("profile").cursor_pointer().hover(move |s| s.bg(soft).text_color(on_accent)).on_click(cx.listener(|_, _, _, cx| cx.emit(MenuEvent::Profile))).child("프로필");
        // 음소거한 사람의 단추는 강조색이고, 내 메뉴의 단추는 흐리고 눌리지 않는다 (css L320-323).
        let mut mute = item("mute").child(self.view.mute_label);
        mute = if self.view.mute_disabled {
            mute.opacity(0.45)
        } else {
            let mute = mute.cursor_pointer().on_click(cx.listener(|_, _, _, cx| cx.emit(MenuEvent::ToggleMute)));
            if self.view.mute_active { mute.bg(t.hl).text_color(on_accent).hover(move |s| s.bg(hl_dark)) } else { mute.hover(move |s| s.bg(soft).text_color(on_accent)) }
        };
        let volume = self.slider.clone().map(|slider| div().h(px(VOLUME_H)).pt(px(6.0)).px(px(ITEM_PAD_X)).flex().flex_col().gap(px(8.0)).child("사용자 음량").child(slider));
        div()
            .id("member-menu")
            .absolute()
            .left(b.origin.x)
            .top(b.origin.y)
            .w(b.size.width)
            .p(px(PAD))
            .flex()
            .flex_col()
            .rounded(px(14.0))
            .bg(t.surface)
            .shadow(vec![box_shadow(t.pal.card_shadow, 1.0)])
            .font_family(FONT)
            .font_weight(FontWeight::BOLD)
            .text_size(px(17.0))
            .line_height(px(22.0))
            .text_color(t.hl_text)
            .whitespace_nowrap()
            // 메뉴 아래의 참가자 줄이 호버나 클릭을 받지 않게 한다.
            .occlude()
            .child(profile)
            .children(volume)
            .child(mute)
    }
}

#[cfg(test)]
mod tests {
    use super::{menu_origin, menu_size};

    #[core::prelude::v1::test]
    fn size_matches_the_old_menu() {
        // 기준 화면에서 다른 사람의 메뉴는 154x148, 내 메뉴는 128x88이다.
        assert_eq!(menu_size(true), (154.0, 148.0));
        assert_eq!(menu_size(false), (128.0, 88.0));
    }

    #[core::prelude::v1::test]
    fn menu_stays_inside_the_window() {
        let size = menu_size(true);
        assert_eq!(menu_origin((625.0, 314.0), size, (951.0, 692.0)), (625.0, 314.0));
        assert_eq!(menu_origin((940.0, 680.0), size, (951.0, 692.0)), (951.0 - 154.0 - 8.0, 692.0 - 148.0 - 8.0));
        assert_eq!(menu_origin((0.0, 2.0), size, (951.0, 692.0)), (8.0, 8.0));
    }
}
