//! 설정의 시스템 탭: 시작과 트레이, 시간, 로그, 설정 초기화 (main.js L1641-1662).
use super::rows::{action_button, edit_on_select, sync_dropdown, Toggle, Ui};
use super::{Choices, Model, TabEvent};
use crate::theme::Theme;
use crate::ui::button::{emitter, Button};
use crate::ui::dropdown::Dropdown;
use crate::ui::help::Help;
use crate::ui::style::Unit;
use gpui::*;
use std::cell::Cell;
use std::rc::Rc;

/// 자리비움 타이머로 고를 수 있는 분 (IDLE_CHOICES, main.js L226).
const IDLE_CHOICES: [(u32, &str); 3] = [(15, "15분"), (30, "30분"), (60, "1시간")];
/// 버튼의 오른쪽 끝은 켜고 끄는 줄의 끝과 같다: 550 - (16 + 505) (css L223, L243).
const BUTTON_RIGHT: f32 = 29.0;

/// 전송 방식의 도움말.
const ALPHA_ROWS_HELP: &str = "키보드 소리는 문자열을 구분하여 자연스럽게 들리도록 만들었습니다. 사용자가 정확히 어떤 문자를 입력했는지 구분하는게 아닌 키보드의 \"ZXCVBNM<>?\", \"ASDFGHJKL;'\" 이렇게 열 단위로만 구분하여 전송합니다. 그러나 이 옵션을 사용할 때만 그렇게 전송하고, 사용하지 않으면 기능 키를 제외한 모든 문자 키는 무작위로 전송되며, 내게도 그렇게 들립니다.";
const PEN_MOTION_HELP: &str = "타블렛 펜 소리는 사용자의 펜이 움직이는 각도에 따라 다른 소리를 출력하도록 해 최대한 자연스럽게 들리도록 만들어졌습니다. 그러나 이 옵션을 사용할 때만 그대로 전송합니다. 사용하지 않으면 서버와 타인에게는 타블렛 펜 소리를 무작위로 변형하여 전송하고 본인에게만 원래의 소리 그대로 들리며 서버와 타인에게는 각도를 따라 출력된 소리가 절대 전송되지 않습니다.";

/// 저장된 값이 선택지에 없으면 30분으로 본다 (main.js L1646).
pub fn idle_choice(saved: u32) -> u32 {
    if IDLE_CHOICES.iter().any(|c| c.0 == saved) { saved } else { 30 }
}

/// 시스템 탭.
pub struct SystemTab {
    model: Model,
    look: Rc<Cell<Theme>>,
    start: Toggle,
    auto_join: Toggle,
    /// 관리자로 실행(Windows만).
    admin: Option<Toggle>,
    tray: Toggle,
    menu_bar_only: Toggle,
    alpha_rows: Toggle,
    alpha_rows_help: Entity<Help>,
    pen_motion: Toggle,
    pen_motion_help: Entity<Help>,
    use_24h: Toggle,
    log: Toggle,
    input_log: Toggle,
    idle: Entity<Dropdown>,
    open_logs: Entity<Button>,
    reset: Entity<Button>,
}

impl EventEmitter<TabEvent> for SystemTab {}

impl SystemTab {
    pub fn new(model: Model, clip: Rc<Cell<Bounds<Pixels>>>, cx: &mut Context<Self>) -> Self {
        let look = Rc::new(Cell::new(model.theme));
        let items: Choices = IDLE_CHOICES.iter().map(|(minutes, name)| (minutes.to_string().into(), (*name).into())).collect();
        let selected = idle_choice(model.settings.idle_minutes).to_string();
        let idle = cx.new(|cx| Dropdown::new(Unit::Stage, model.theme, items, cx).with_selected(selected).with_clip(clip));
        // 항목의 id는 `IDLE_CHOICES`의 분이라 늘 숫자다.
        edit_on_select(&idle, |s, id| s.idle_minutes = id.parse().unwrap_or(s.idle_minutes), cx);
        let mut button = |label, event| action_button(140.0, 16.0, label, look.clone(), emitter(cx, event), cx);
        let (open_logs, reset) = (button("로그 폴더 열기", TabEvent::OpenLogs), button("설정 초기화", TabEvent::Reset));
        let help = |text: &'static str, cx: &mut Context<Self>| cx.new(|_| Help::new(Unit::Stage, model.theme, text));
        Self {
            start: Toggle::new(&model, |s| s.start_with_system, |s, v| s.start_with_system = v, cx),
            auto_join: Toggle::new(&model, |s| s.auto_join, |s, v| s.auto_join = v, cx),
            admin: cfg!(windows).then(|| Toggle::new(&model, |s| s.run_as_admin, |s, v| s.run_as_admin = v, cx)),
            tray: Toggle::new(&model, |s| s.minimize_to_tray, |s, v| s.minimize_to_tray = v, cx),
            menu_bar_only: Toggle::new(&model, |s| s.menu_bar_only_on_close, |s, v| s.menu_bar_only_on_close = v, cx),
            alpha_rows: Toggle::new(&model, |s| s.random_alpha_rows, |s, v| s.random_alpha_rows = v, cx),
            alpha_rows_help: help(ALPHA_ROWS_HELP, cx),
            pen_motion: Toggle::new(&model, |s| s.share_pen_motion, |s, v| s.share_pen_motion = v, cx),
            pen_motion_help: help(PEN_MOTION_HELP, cx),
            use_24h: Toggle::new(&model, |s| s.use_24h, |s, v| s.use_24h = v, cx),
            log: Toggle::new(&model, |s| s.log_enabled, |s, v| s.log_enabled = v, cx),
            input_log: Toggle::new(&model, |s| s.input_log_enabled, |s, v| s.input_log_enabled = v, cx),
            model,
            look,
            idle,
            open_logs,
            reset,
        }
    }

    /// 도움말 버튼들. 갤러리가 팝업을 열어 볼 때도 쓴다.
    pub fn helps(&self) -> impl Iterator<Item = &Entity<Help>> {
        [&self.alpha_rows_help, &self.pen_motion_help].into_iter()
    }

    /// 새 설정과 테마를 받아 컨트롤을 맞춘다.
    pub fn set_model(&mut self, model: Model, cx: &mut Context<Self>) {
        let theme = (model.theme.id != self.model.theme.id).then_some(model.theme);
        self.model = model;
        self.look.set(self.model.theme);
        let s = &self.model.settings;
        for t in [&self.start, &self.auto_join, &self.tray, &self.menu_bar_only, &self.alpha_rows, &self.pen_motion, &self.use_24h, &self.log, &self.input_log].into_iter().chain(&self.admin) {
            t.sync(s, theme, cx);
        }
        sync_dropdown(&self.idle, &idle_choice(s.idle_minutes).to_string(), theme, cx);
        if let Some(theme) = theme {
            for help in self.helps() {
                help.update(cx, |help, cx| help.set_theme(theme, cx));
            }
            for b in [&self.open_logs, &self.reset] {
                b.update(cx, |_, cx| cx.notify());
            }
        }
        cx.notify();
    }
}

impl Render for SystemTab {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let ui = Ui::new(window, self.model.theme);
        let (s, mac) = (&self.model.settings, self.model.is_mac);
        let mut body = ui.body()
            .child(ui.heading(0.0, "시스템"))
            .child(ui.toggle_row(19.0, "시스템과 함께 시작", &self.start))
            // 시스템과 함께 시작을 켜야 보인다.
            .children(s.start_with_system.then(|| ui.hinted_toggle_row(8.0, "구름 자동 참가", "Cloudroom을 켤 때, 구름에 자동으로 참가합니다.", &self.auto_join)))
            // Windows에서만 관리자 권한 줄이 보인다.
            .children(self.admin.as_ref().map(|admin| ui.hinted_toggle_row(8.0, "관리자 권한으로 실행", "관리자 권한으로 실행되는 앱에서 입력을 감지합니다.", admin)))
            .child(ui.toggle_row(8.0, if mac { "메뉴 막대에서 보기" } else { "시스템 트레이에 최소화" }, &self.tray));
        // 맥에서 메뉴 막대 표시를 켜면 한 줄이 더 생긴다.
        if mac && s.minimize_to_tray {
            body = body.child(ui.toggle_row(8.0, "앱을 닫으면 메뉴 막대에서만 표시", &self.menu_bar_only));
        }
        body = body
            .child(ui.heading(42.0, "전송 방식"))
            .child(ui.helped_toggle_row(19.0, "키보드 문자열 구분 전송", &self.alpha_rows_help, &self.alpha_rows))
            .child(ui.helped_toggle_row(8.0, "타블렛 펜 스트로크 그대로 전송", &self.pen_motion_help, &self.pen_motion))
            .child(ui.heading(42.0, "시간"))
            .child(ui.toggle_row(19.0, "24시간제", &self.use_24h))
            .child(ui.dropdown_row(7.0, "자리비움 타이머", &self.idle))
            .child(ui.heading(34.0, "고급"))
            .child(ui.toggle_row(19.0, "로그 기록", &self.log));
        // 로그를 켜야 입력 로그와 폴더 열기가 보인다.
        if s.log_enabled {
            body = body
                .child(ui.toggle_row(8.0, "입력 로그 기록", &self.input_log))
                .child(ui.end_row(16.0, BUTTON_RIGHT).child(self.open_logs.clone()));
        }
        body.child(ui.end_row(32.0, BUTTON_RIGHT).child(self.reset.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::idle_choice;

    #[core::prelude::v1::test]
    fn idle_minutes_fall_back_to_thirty() {
        assert_eq!(idle_choice(15), 15);
        assert_eq!(idle_choice(60), 60);
        assert_eq!(idle_choice(45), 30);
        assert_eq!(idle_choice(0), 30);
    }
}
