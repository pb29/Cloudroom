//! 설정의 계정 탭: 프로필, 별명과 사용자명 변경, 로그아웃 (accountMarkup, main.js L1690-1701).
use super::rows::{action_button, Ui, ROW_LEFT};
use super::{Model, TabEvent};
use crate::theme::Theme;
use crate::ui::avatar::{self, Avatar};
use crate::ui::button::{emitter, Button};
use crate::ui::style::Unit;
use crate::ui::tip;
use cloudroom_logic::settings::Settings;
use gpui::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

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

/// 계정 탭.
pub struct AccountTab {
    model: Model,
    /// 버튼 얼굴이 보는 테마.
    theme: Rc<Cell<Theme>>,
    avatar: Avatar,
    change_nickname: Entity<Button>,
    change_handle: Entity<Button>,
    logout: Entity<Button>,
}

impl EventEmitter<TabEvent> for AccountTab {}

impl AccountTab {
    pub fn new(model: Model, cx: &mut Context<Self>) -> Self {
        let theme = Rc::new(Cell::new(model.theme));
        let avatar = Avatar::new(Unit::Stage, model.theme, model.settings.emoji(), emitter(cx, TabEvent::PickEmoji), cx);
        let mut button = |label, event| action_button(BUTTON_W, BUTTON_FONT, label, theme.clone(), emitter(cx, event), cx);
        let (change_nickname, change_handle, logout) = (button("별명 변경", TabEvent::ChangeNickname), button("사용자명 변경", TabEvent::ChangeHandle), button("로그아웃", TabEvent::Logout));
        Self { model, theme, avatar, change_nickname, change_handle, logout }
    }

    /// 새 설정과 테마를 받아 다시 그린다.
    pub fn set_model(&mut self, model: Model, cx: &mut Context<Self>) {
        self.model = model;
        self.avatar.set(self.model.theme, self.model.settings.emoji(), cx);
        self.theme.set(self.model.theme);
        for b in [&self.change_nickname, &self.change_handle, &self.logout] {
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
        if self.avatar.tip.advance(now) {
            window.request_animation_frame();
        }
        let (name, handle) = profile_names(s);
        let emoji = self.avatar.element("pick-emoji", ui.k, tip::on_hover(cx, |this: &mut Self| &mut this.avatar.tip), now);
        ui.body()
            .child(ui.heading(0.0, "계정"))
            .child(
                div().flex_none().mt(ui.u(19.0)).mx(ui.u(ROW_LEFT)).h(ui.u(avatar::SIZE)).flex().items_center().gap(ui.u(18.0))
                    .child(emoji)
                    .child(avatar::names(name, handle, &ui.t, ui.k)),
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
