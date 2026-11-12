//! 설정의 계정 탭: 프로필, 별명과 사용자명 변경, 로그아웃 (accountMarkup, main.js L1690-1701).
use super::rows::{action_button, Ui, ROW_LEFT};
use super::{Model, TabEvent};
use crate::emoji;
use crate::theme::{rgba, Theme};
use crate::ui::button::{Button, ButtonSpec, Face};
use crate::ui::style::{hover_progress, lerp_rgba, Unit};
use crate::ui::tip::{tip, TipState, TipStyle};
use cloudroom_logic::settings::Settings;
use gpui_kit::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

/// 프로필 이모지 버튼: 지름, 이모지 크기, 호버 (css L247-249).
const EMOJI_BOX: f32 = 72.0;
const EMOJI_SIZE: f32 = 46.0;
const EMOJI_HOVER: f32 = 1.05;
/// 변경 버튼과 로그아웃 버튼의 폭과 글자 크기 (css L226, L254).
const BUTTON_W: f32 = 154.0;
const BUTTON_FONT: f32 = 17.0;

/// 로그인한 계정인지. 게스트에게는 사용자명 변경이 없다 (main.js L1693).
pub fn has_account(s: &Settings) -> bool {
    !s.is_guest && s.token.as_deref().is_some_and(|t| !t.is_empty())
}

/// 프로필에 보일 이름: 별명과 사용자명이 둘 다 있으면 두 줄, 아니면 표시 이름 한 줄 (main.js L1694).
pub fn profile_names(s: &Settings) -> (String, Option<String>) {
    let nickname = s.nickname.trim();
    match s.handle.as_deref().filter(|h| !h.is_empty()) {
        Some(handle) if !nickname.is_empty() => (nickname.to_owned(), Some(format!("@{handle}"))),
        _ => (s.display_name(), None),
    }
}

/// 버튼 얼굴이 보는 값.
struct Look {
    theme: Theme,
    emoji: String,
}

/// 계정 탭.
pub struct AccountTab {
    model: Model,
    look: Rc<RefCell<Look>>,
    theme: Rc<std::cell::Cell<Theme>>,
    emoji: Entity<Button>,
    emoji_tip: TipState,
    change_nickname: Entity<Button>,
    change_handle: Entity<Button>,
    logout: Entity<Button>,
}

impl EventEmitter<TabEvent> for AccountTab {}

impl AccountTab {
    pub fn new(model: Model, cx: &mut Context<Self>) -> Self {
        let look = Rc::new(RefCell::new(Look { theme: model.theme, emoji: model.settings.emoji().to_owned() }));
        let theme = Rc::new(std::cell::Cell::new(model.theme));
        let me = cx.weak_entity();
        let emit = |event: TabEvent| {
            let me = me.clone();
            move |_: &mut Window, cx: &mut App| {
                let _ = me.update(cx, |_, cx| cx.emit(event.clone()));
            }
        };
        let face_look = look.clone();
        let emoji = cx.new(|_| {
            Button::new(ButtonSpec::centered(EMOJI_BOX, EMOJI_BOX, EMOJI_HOVER, 140, Unit::Stage), Rc::new(move |f: &Face, _, _| {
                let l = face_look.borrow();
                let bg = lerp_rgba(rgba(l.theme.pal.hl_pale), rgba(l.theme.pal.hl_pale_2), hover_progress(f.scale, EMOJI_HOVER));
                div().size_full().flex().items_center().justify_center().rounded_full().bg(bg).child(emoji::emoji(&l.emoji, EMOJI_SIZE * f.u)).into_any_element()
            }))
            .on_click(emit(TabEvent::PickEmoji))
        });
        let mut button = |label, event| cx.new(|_| action_button(BUTTON_W, BUTTON_FONT, label, theme.clone(), emit(event)));
        let (change_nickname, change_handle, logout) = (button("별명 변경", TabEvent::ChangeNickname), button("사용자명 변경", TabEvent::ChangeHandle), button("로그아웃", TabEvent::Logout));
        Self { model, look, theme, emoji, emoji_tip: TipState::hover(), change_nickname, change_handle, logout }
    }

    /// 새 설정과 테마를 받아 다시 그린다.
    pub fn set_model(&mut self, model: Model, cx: &mut Context<Self>) {
        self.model = model;
        *self.look.borrow_mut() = Look { theme: self.model.theme, emoji: self.model.settings.emoji().to_owned() };
        self.theme.set(self.model.theme);
        for b in [&self.emoji, &self.change_nickname, &self.change_handle, &self.logout] {
            b.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }
}

impl Render for AccountTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = Ui::new(window, self.model.theme);
        let s = &self.model.settings;
        let now = Instant::now();
        self.emoji_tip.tick(now);
        if self.emoji_tip.running(now) {
            window.request_animation_frame();
        }
        let line = |text: String, size: f32, height: f32| div().truncate().text_size(ui.u(size)).line_height(ui.u(height)).child(text);
        let names = match profile_names(s) {
            (nick, Some(handle)) => div().child(line(nick, 24.0, 30.0).font_weight(FontWeight::BOLD)).child(line(handle, 16.0, 20.0).text_color(ui.t.hl_text_soft)),
            (name, None) => div().child(line(name, 28.0, 34.0).font_weight(FontWeight::BOLD)),
        };
        let box_px = EMOJI_BOX * ui.k;
        let emoji = div()
            .id("pick-emoji")
            .relative()
            .flex_none()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.emoji_tip.set_visible(*hovered, Instant::now());
                cx.notify();
            }))
            .child(self.emoji.clone())
            .child(tip(&self.emoji_tip, &TipStyle::hl(&ui.t), "아이콘 변경", (box_px, box_px), ui.k, now));
        ui.body()
            .child(ui.heading(0.0, "계정"))
            .child(
                div().flex_none().mt(ui.u(19.0)).mx(ui.u(ROW_LEFT)).h(ui.u(EMOJI_BOX)).flex().items_center().gap(ui.u(18.0))
                    .child(emoji)
                    .child(names.min_w_0().flex().flex_col().justify_center().gap(ui.u(2.0))),
            )
            .child(
                div().flex_none().mt(ui.u(17.0)).ml(ui.u(ROW_LEFT)).flex().gap(ui.u(12.0))
                    .child(self.change_nickname.clone())
                    .children(has_account(s).then(|| self.change_handle.clone())),
            )
            // 로그아웃은 원본에서도 한참 아래 오른쪽에 떨어져 있다 (css L254, top 440).
            .child(ui.end_row(237.0, ROW_LEFT).child(self.logout.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::{has_account, profile_names};
    use cloudroom_logic::settings::Settings;

    #[core::prelude::v1::test]
    fn names_use_two_lines_only_with_nickname_and_handle() {
        let both = Settings { nickname: " 수달 ".into(), handle: Some("otter".into()), ..Settings::default() };
        assert_eq!(profile_names(&both), ("수달".into(), Some("@otter".into())));
        let handle_only = Settings { handle: Some("otter".into()), ..Settings::default() };
        assert_eq!(profile_names(&handle_only), ("@otter".into(), None));
        assert_eq!(profile_names(&Settings::default()), ("게스트".into(), None));
    }

    #[core::prelude::v1::test]
    fn guests_and_tokenless_users_have_no_account() {
        assert!(!has_account(&Settings::default()));
        assert!(!has_account(&Settings { is_guest: true, token: Some("t".into()), ..Settings::default() }));
        assert!(has_account(&Settings { token: Some("t".into()), ..Settings::default() }));
    }
}
