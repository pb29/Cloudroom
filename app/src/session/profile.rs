//! 참가자 프로필 창 (profileDialogMarkup, main.js L1482; css L246-253, L300-308).
//! 뿌리 화면이 구름 화면 위에 그리고, 닫으라는 사건을 받으면 버린다. 길이는 모두 고정 px이다.
use crate::font::AppFont;
use crate::theme::{rgba, Theme};
use crate::ui::avatar::{self, Avatar};
use crate::ui::button::emitter;
use crate::ui::modal::{card_width, Opening};
use crate::ui::style::Unit;
use crate::ui::tip;
use cloudroom_logic::room::{ProfileNames, ProfileView};
use gpui::*;
use std::time::Instant;

/// 통계 줄의 글자 크기와 줄 높이 1.9 (css L307).
const STAT_FONT: f32 = 17.0;
const STAT_LINE: f32 = STAT_FONT * 1.9;

/// 프로필 창이 알리는 일.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileEvent {
    /// 창 밖을 눌러 닫는다.
    Close,
    /// 내 프로필의 이모지를 눌러 고르는 창을 연다.
    PickEmoji,
}

/// 프로필 창.
pub struct ProfileDialog {
    theme: Theme,
    view: ProfileView,
    avatar: Avatar,
    opening: Opening,
}

impl EventEmitter<ProfileEvent> for ProfileDialog {}

impl ProfileDialog {
    pub fn new(theme: Theme, view: ProfileView, cx: &mut Context<Self>) -> Self {
        let avatar = Avatar::new(Unit::Fixed, theme, &view.emoji, emitter(cx, ProfileEvent::PickEmoji), cx);
        Self { theme, view, avatar, opening: Opening::new(true) }
    }

    /// 새 내용과 테마를 받는다. 1초마다 오는 숫자 갱신도 이리로 온다.
    pub fn set_view(&mut self, theme: Theme, view: ProfileView, cx: &mut Context<Self>) {
        self.avatar.set(theme, &view.emoji, cx);
        (self.theme, self.view) = (theme, view);
        cx.notify();
    }

    /// 나타나는 전환을 건너뛴다 (갤러리 캡처용).
    pub fn settle(&mut self, cx: &mut Context<Self>) {
        self.opening.settle();
        cx.notify();
    }
}

impl Render for ProfileDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let now = Instant::now();
        if self.avatar.tip.advance(now) || self.opening.running(now) {
            window.request_animation_frame();
        }
        let (name, handle) = match self.view.names.clone() {
            ProfileNames::Big(name) => (name, None),
            ProfileNames::WithHandle { nick, handle } => (nick, Some(handle)),
        };
        // 내 프로필의 이모지만 누를 수 있다. 다른 사람의 것은 같은 모양의 그림이다 (css L304-305).
        let icon = if self.view.can_change_emoji {
            self.avatar.element("profile-emoji", 1.0, tip::on_hover(cx, |this: &mut Self| &mut this.avatar.tip), now)
        } else {
            avatar::circle(rgba(t.pal.hl_pale), &self.view.emoji, 1.0).flex_none().size(px(avatar::SIZE)).into_any_element()
        };
        let stats = self.view.rows.iter().map(|row| div().h(px(STAT_LINE)).flex().items_center().whitespace_nowrap().child(format!("{} {}", row.label, row.value)));
        let card = self.opening.card(card_width(true, f32::from(window.viewport_size().width)), &t, now)
            .pt(px(24.0))
            .px(px(25.0))
            .pb(px(20.0))
            .app_font()
            .text_color(t.hl_text)
            .child(div().mb(px(20.0)).flex().items_center().gap(px(18.0)).child(icon).child(avatar::names(name, handle, &t, 1.0)))
            .child(div().flex().flex_col().text_size(px(STAT_FONT)).children(stats));
        self.opening.backdrop("profile-dialog", &t, now)
            .p(px(20.0))
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(ProfileEvent::Close)))
            .child(card)
    }
}
