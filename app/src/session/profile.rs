//! 참가자 프로필 창 (profileDialogMarkup, main.js L1482; css L246-253, L300-308).
//! 뿌리 화면이 구름 화면 위에 그리고, 닫으라는 사건을 받으면 버린다. 길이는 모두 고정 px이다.
use crate::emoji;
use crate::home::FONT;
use crate::host::Host;
use crate::theme::{box_shadow, rgba, Theme};
use crate::ui::anim::{Easing, Transition};
use crate::ui::button::{Button, ButtonSpec, Face, Unit};
use crate::ui::modal::card_width;
use crate::ui::style::{hover_progress, lerp_rgba};
use crate::ui::tip::{tip, TipState, TipStyle};
use cloudroom_logic::format::LocalDateTime;
use cloudroom_logic::room::{self, ProfileNames, ProfileView};
use gpui_kit::*;
use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

/// 이모지 버튼: 지름, 이모지 크기, 호버 배율 (css L247-249).
const EMOJI_BOX: f32 = 72.0;
const EMOJI_SIZE: f32 = 46.0;
const EMOJI_HOVER: f32 = 1.05;
/// 통계 줄의 글자 크기와 줄 높이 1.9 (css L307).
const STAT_FONT: f32 = 17.0;
const STAT_LINE: f32 = STAT_FONT * 1.9;

/// 1970-01-01부터 센 날수를 (연, 월, 일)로 바꾼다. Howard Hinnant의 civil_from_days.
fn civil_from_days(days: i64) -> (i32, u32, u32) {
    let z = days + 719_468;
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (day, month) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    ((yoe + era * 400 + i64::from(month <= 2)) as i32, month as u32, day as u32)
}

/// 유닉스 시각(초)에 시간대 차이(초)를 더한 로컬 날짜와 시각.
pub fn local_time(seconds: i64, offset_seconds: i64) -> LocalDateTime {
    let local = seconds + offset_seconds;
    let (year, month, day) = civil_from_days(local.div_euclid(86_400));
    let of_day = local.rem_euclid(86_400);
    LocalDateTime { year, month, day, hour: (of_day / 3600) as u32, minute: (of_day % 3600 / 60) as u32 }
}

/// 호스트가 들고 있는 프로필을 그릴 모양으로 만든다. 가입 시기는 지금의 시간대로 적는다.
pub fn view_from_host(host: &Host, now_ms: i64) -> Option<ProfileView> {
    let data = host.profile.as_ref()?;
    let created = data.created.filter(|c| c.is_finite()).map(|c| local_time(c as i64, cloudroom_core::local_utc_offset_seconds()));
    let recent = cloudroom_core::is_dev_build().then(|| host.recent_inputs.recent(data.slot, now_ms));
    Some(room::profile_view(data, host.room.my_slot, created.as_ref(), recent))
}

/// 프로필 창이 알리는 일.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProfileEvent {
    /// 창 밖을 눌러 닫는다.
    Close,
    /// 내 프로필의 이모지를 눌러 고르는 창을 연다.
    PickEmoji,
}

/// 이모지 버튼이 그릴 때 보는 값.
struct Look {
    theme: Theme,
    emoji: String,
}

/// 프로필 창.
pub struct ProfileDialog {
    view: ProfileView,
    look: Rc<RefCell<Look>>,
    emoji: Entity<Button>,
    emoji_tip: TipState,
    fade: Transition,
    pop: Transition,
}

impl EventEmitter<ProfileEvent> for ProfileDialog {}

impl ProfileDialog {
    pub fn new(theme: Theme, view: ProfileView, cx: &mut Context<Self>) -> Self {
        let look = Rc::new(RefCell::new(Look { theme, emoji: view.emoji.clone() }));
        let (l, me) = (look.clone(), cx.weak_entity());
        let emoji = cx.new(|_| {
            Button::new(ButtonSpec::centered(EMOJI_BOX, EMOJI_BOX, EMOJI_HOVER, 140, Unit::Fixed), Rc::new(move |f: &Face, _, _| {
                let l = l.borrow();
                let bg = lerp_rgba(rgba(l.theme.pal.hl_pale), rgba(l.theme.pal.hl_pale_2), hover_progress(f.scale, EMOJI_HOVER));
                div().size_full().flex().items_center().justify_center().rounded_full().bg(bg).child(emoji::emoji(&l.emoji, EMOJI_SIZE * f.u)).into_any_element()
            }))
            .on_click(move |_, cx| {
                let _ = me.update(cx, |_, cx| cx.emit(ProfileEvent::PickEmoji));
            })
        });
        // 모달과 같은 방식으로 나타난다 (css L221-222).
        let now = Instant::now();
        let (mut fade, mut pop) = (Transition::new(0.0, 140, Easing::EASE), Transition::new(0.0, 160, Easing::EASE));
        fade.set(1.0, now);
        pop.set(1.0, now);
        Self { view, look, emoji, emoji_tip: TipState::hover(), fade, pop }
    }

    /// 새 내용과 테마를 받는다. 1초마다 오는 숫자 갱신도 이리로 온다.
    pub fn set_view(&mut self, theme: Theme, view: ProfileView, cx: &mut Context<Self>) {
        *self.look.borrow_mut() = Look { theme, emoji: view.emoji.clone() };
        self.view = view;
        self.emoji.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    /// 나타나는 전환을 건너뛴다 (갤러리 캡처용).
    pub fn settle(&mut self, cx: &mut Context<Self>) {
        self.fade.jump(1.0);
        self.pop.jump(1.0);
        cx.notify();
    }
}

impl Render for ProfileDialog {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.look.borrow().theme;
        let now = Instant::now();
        self.emoji_tip.tick(now);
        let (fade, pop) = (self.fade.value(now), self.pop.value(now));
        if self.fade.running(now) || self.pop.running(now) || self.emoji_tip.running(now) {
            window.request_animation_frame();
        }
        let line = |text: String, size: f32, height: f32| div().truncate().text_size(px(size)).line_height(px(height)).child(text);
        let names = match &self.view.names {
            ProfileNames::Big(name) => div().child(line(name.clone(), 28.0, 34.0).font_weight(FontWeight::BOLD)),
            ProfileNames::WithHandle { nick, handle } => div().child(line(nick.clone(), 24.0, 30.0).font_weight(FontWeight::BOLD)).child(line(handle.clone(), 16.0, 20.0).text_color(t.hl_text_soft)),
        };
        // 내 프로필의 이모지만 누를 수 있다. 다른 사람의 것은 같은 모양의 그림이다 (css L304-305).
        let icon = if self.view.can_change_emoji {
            div()
                .id("profile-emoji")
                .relative()
                .flex_none()
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    this.emoji_tip.set_visible(*hovered, Instant::now());
                    cx.notify();
                }))
                .child(self.emoji.clone())
                .child(tip(&self.emoji_tip, &TipStyle::hl(&t), "아이콘 변경", (EMOJI_BOX, EMOJI_BOX), 1.0, now))
                .into_any_element()
        } else {
            div().flex_none().size(px(EMOJI_BOX)).flex().items_center().justify_center().rounded_full().bg(rgba(t.pal.hl_pale)).child(emoji::emoji(&self.view.emoji, EMOJI_SIZE)).into_any_element()
        };
        let stats = self.view.rows.iter().map(|row| div().h(px(STAT_LINE)).flex().items_center().whitespace_nowrap().child(format!("{} {}", row.label, row.value)));
        let mut card = div()
            .relative()
            .top(px(6.0 * (1.0 - pop)))
            .w(px(card_width(true, f32::from(window.viewport_size().width))))
            .pt(px(24.0))
            .px(px(25.0))
            .pb(px(20.0))
            .rounded(px(14.0))
            .bg(t.surface)
            .shadow(vec![box_shadow(t.pal.card_shadow, 1.0)])
            .font_family(FONT)
            .text_color(t.hl_text)
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(div().mb(px(20.0)).flex().items_center().gap(px(18.0)).child(icon).child(names.min_w_0().flex().flex_col().gap(px(2.0))))
            .child(div().flex().flex_col().text_size(px(STAT_FONT)).children(stats));
        if pop < 1.0 {
            card = card.opacity(pop);
        }
        let mut root = div()
            .id("profile-dialog")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .p(px(20.0))
            .bg(rgba(t.pal.scrim_modal))
            .occlude()
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(ProfileEvent::Close)))
            .child(card);
        if fade < 1.0 {
            root = root.opacity(fade);
        }
        root
    }
}

#[cfg(test)]
mod tests {
    use super::{civil_from_days, local_time};

    #[core::prelude::v1::test]
    fn days_become_calendar_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        // 윤년의 2월 29일과 그다음 날.
        assert_eq!(civil_from_days(19_782), (2024, 2, 29));
        assert_eq!(civil_from_days(19_783), (2024, 3, 1));
    }

    #[core::prelude::v1::test]
    fn offset_can_move_the_date() {
        // 2026-03-01 16:30 UTC는 한국 시각으로 다음 날 01:30이다.
        let utc = 20_513 * 86_400 + 16 * 3600 + 30 * 60;
        let t = local_time(utc, 0);
        assert_eq!((t.year, t.month, t.day, t.hour, t.minute), (2026, 3, 1, 16, 30));
        let t = local_time(utc, 9 * 3600);
        assert_eq!((t.year, t.month, t.day, t.hour, t.minute), (2026, 3, 2, 1, 30));
    }
}
