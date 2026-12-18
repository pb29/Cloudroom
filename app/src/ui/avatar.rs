//! 프로필의 이모지 버튼과 이름. 설정의 계정 탭과 참가자 프로필 창이 함께 쓴다 (css L247-253, L304-306).
use crate::emoji;
use crate::theme::{rgba, Theme};
use crate::ui::button::{Button, ButtonSpec, Face};
use crate::ui::style::{hover_progress, lerp_rgba, Layout, Unit};
use crate::ui::tip::{tip, TipState, TipStyle};
use gpui::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

/// 이모지 버튼의 지름.
pub const SIZE: f32 = 72.0;
const EMOJI: f32 = 46.0;
const HOVER: f32 = 1.05;

/// 누르면 이모지를 고르는 버튼과 "아이콘 변경" 안내.
pub struct Avatar {
    /// 버튼이 그릴 때 보는 테마와 이모지.
    look: Rc<RefCell<(Theme, String)>>,
    button: Entity<Button>,
    pub tip: TipState,
}

impl Avatar {
    pub fn new(unit: Unit, theme: Theme, emoji: &str, on_click: impl Fn(&mut Window, &mut App) + 'static, cx: &mut App) -> Self {
        let look = Rc::new(RefCell::new((theme, emoji.to_owned())));
        let l = look.clone();
        let face = Rc::new(move |f: &Face, _: &mut Window, _: &mut App| {
            let (t, emoji) = &*l.borrow();
            circle(lerp_rgba(rgba(t.pal.hl_pale), rgba(t.pal.hl_pale_2), hover_progress(f.scale, HOVER)), emoji, f.u).size_full().into_any_element()
        });
        let button = Button::entity(ButtonSpec::centered(SIZE, SIZE, HOVER, 140, unit), face, on_click, cx);
        Self { look, button, tip: TipState::hover() }
    }

    /// 테마와 이모지를 바꾼다.
    pub fn set(&self, theme: Theme, emoji: &str, cx: &mut App) {
        *self.look.borrow_mut() = (theme, emoji.to_owned());
        self.button.update(cx, |_, cx| cx.notify());
    }

    /// 버튼과 안내. on_hover에는 `tip`을 움직이는 핸들러를 준다. k는 지금 배율이다.
    pub fn element(&self, id: &'static str, k: f32, on_hover: impl Fn(&bool, &mut Window, &mut App) + 'static, now: Instant) -> AnyElement {
        let style = TipStyle::hl(&self.look.borrow().0);
        div().id(id).relative().flex_none().on_hover(on_hover).child(self.button.clone())
            .child(tip(&self.tip, &style, "아이콘 변경", (SIZE * k, SIZE * k), k, now)).into_any_element()
    }
}

/// 원 위의 이모지. u는 배율이고 원의 크기는 부르는 쪽이 정한다.
pub fn circle(bg: Rgba, emoji: &str, u: f32) -> Div {
    div().centered().rounded_full().bg(bg).child(emoji::emoji(emoji, EMOJI * u))
}

/// 이모지 옆의 이름. 별명과 사용자명이 둘 다 있으면 두 줄이다.
pub fn names(name: String, handle: Option<String>, t: &Theme, k: f32) -> Div {
    let line = |text: String, size: f32, height: f32| div().truncate().text_size(px(size * k)).line_height(px(height * k)).child(text);
    let (size, height) = if handle.is_some() { (24.0, 30.0) } else { (28.0, 34.0) };
    div().min_w_0().flex().flex_col().gap(px(2.0 * k)).child(line(name, size, height).font_weight(FontWeight::BOLD))
        .children(handle.map(|handle| line(handle, 16.0, 20.0).text_color(t.hl_text_soft)))
}
