//! 프로필 이모지를 고르는 창 (emojiPickerMarkup, main.js L1703; css L255-262, L292-299, L491).
//! 소유 화면이 자기 위에 그리고, 사건을 받으면 버린다. 설정에서는 무대 배율을, 구름 안 프로필에서는 고정 px을 쓴다.
use crate::emoji;
use crate::theme::{self, rgba, Theme};
use crate::ui::button::Unit;
use crate::ui::scroll::{ScrollArea, ScrollSpec};
use gpui_kit::*;
use std::cell::RefCell;
use std::rc::Rc;

/// 창 크기와 안쪽 여백 (css L257, L292).
const CARD_W: f32 = 400.0;
const CARD_H: f32 = 306.0;
const PAD: f32 = 14.0;
/// 한 줄의 칸 수와 칸 사이 간격 (css L258).
const COLUMNS: u16 = 8;
const GAP: f32 = 4.0;
/// 칸의 한 변: 안쪽 폭 372에서 간격 일곱 개를 뺀 것의 1/8. 칸은 정사각형이다 (css L259).
const CELL: f32 = (CARD_W - 2.0 * PAD - (COLUMNS as f32 - 1.0) * GAP) / COLUMNS as f32;
/// 이모지 크기 (css L262).
const EMOJI: f32 = 32.0;

/// 고르는 창이 알리는 일.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PickerEvent {
    /// 이모지를 골랐다.
    Chosen(String),
    /// 창 밖을 눌러 닫았다.
    Dismissed,
}

/// 칸을 그릴 때 보는 값.
struct Look {
    theme: Theme,
    selected: String,
}

/// 이모지를 고르는 창.
pub struct EmojiPicker {
    unit: Unit,
    look: Rc<RefCell<Look>>,
    scroll: Entity<ScrollArea>,
}

impl EventEmitter<PickerEvent> for EmojiPicker {}

impl EmojiPicker {
    /// selected는 지금 쓰는 이모지다.
    pub fn new(theme: Theme, selected: String, unit: Unit, cx: &mut Context<Self>) -> Self {
        let look = Rc::new(RefCell::new(Look { theme, selected }));
        let ids = emoji::picker_ids();
        let (l, me) = (look.clone(), cx.weak_entity());
        let content = Rc::new(move |window: &mut Window, _: &mut App| {
            let k = unit.k(window);
            let look = l.borrow();
            let pal = look.theme.pal;
            let cells = ids.iter().enumerate().map(|(i, id)| {
                let (me, chosen) = (me.clone(), id.clone());
                let mut cell = div()
                    .id(("emoji", i))
                    .h(px(CELL * k))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(10.0 * k))
                    .cursor_pointer()
                    .on_click(move |_, _, cx| {
                        let _ = me.update(cx, |_, cx| cx.emit(PickerEvent::Chosen(chosen.clone())));
                    })
                    .child(emoji::emoji(id, EMOJI * k));
                // 고른 칸은 호버해도 색이 그대로다 (css L260-261).
                cell = if *id == look.selected { cell.bg(rgba(pal.hl_soft)) } else { cell.hover(|s| s.bg(rgba(pal.hl_pale_2))) };
                cell
            });
            div().pr(px(PAD * k)).grid().grid_cols(COLUMNS).gap(px(GAP * k)).children(cells).into_any_element()
        });
        let scroll = cx.new(|_| ScrollArea::new(ScrollSpec::emoji(unit), theme, content));
        Self { unit, look, scroll }
    }

    /// 테마와 고른 이모지를 바꾼다.
    pub fn set_look(&mut self, theme: Theme, selected: String, cx: &mut Context<Self>) {
        *self.look.borrow_mut() = Look { theme, selected };
        self.scroll.update(cx, |s, cx| s.set_theme(theme, None, cx));
        cx.notify();
    }

    /// 스크롤 영역. 갤러리가 내려 볼 때 쓴다.
    pub fn scroll(&self) -> &Entity<ScrollArea> {
        &self.scroll
    }
}

impl Render for EmojiPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let k = self.unit.k(window);
        let t = self.look.borrow().theme;
        let card = div()
            .w(px(CARD_W * k))
            .h(px(CARD_H * k))
            .py(px(PAD * k))
            .pl(px(PAD * k))
            .rounded(px(14.0 * k))
            .bg(t.surface)
            .shadow(vec![theme::box_shadow(t.pal.popup_shadow, k)])
            // 창 안의 빈 곳을 눌러도 닫히지 않는다.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.scroll.clone());
        div()
            .id("emoji-backdrop")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(rgba(t.pal.scrim_emoji))
            .occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| {
                cx.emit(PickerEvent::Dismissed);
                cx.stop_propagation();
            }))
            .child(card)
    }
}

#[cfg(test)]
mod tests {
    use super::CELL;

    #[core::prelude::v1::test]
    fn eight_square_cells_fill_the_row() {
        assert_eq!(CELL, 43.0);
    }
}
