//! 설정의 시스템 탭: 시작과 트레이, 시간, 로그, 설정 초기화 (main.js L1641-1662).
use super::rows::{action_button, edit_on_select, sync_dropdown, Toggle, Ui};
use super::{Choices, Model, TabEvent};
use crate::theme::Theme;
use crate::ui::button::{emitter, Button};
use crate::ui::dropdown::Dropdown;
use crate::ui::style::Unit;
use gpui::*;
use std::cell::Cell;
use std::rc::Rc;

/// 자리비움 타이머로 고를 수 있는 분 (IDLE_CHOICES, main.js L226).
const IDLE_CHOICES: [(u32, &str); 3] = [(15, "15분"), (30, "30분"), (60, "1시간")];
/// 버튼의 오른쪽 끝은 켜고 끄는 줄의 끝과 같다: 550 - (16 + 505) (css L223, L243).
const BUTTON_RIGHT: f32 = 29.0;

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
        Self {
            start: Toggle::new(&model, |s| s.start_with_system, |s, v| s.start_with_system = v, cx),
            auto_join: Toggle::new(&model, |s| s.auto_join, |s, v| s.auto_join = v, cx),
            admin: cfg!(windows).then(|| Toggle::new(&model, |s| s.run_as_admin, |s, v| s.run_as_admin = v, cx)),
            tray: Toggle::new(&model, |s| s.minimize_to_tray, |s, v| s.minimize_to_tray = v, cx),
            menu_bar_only: Toggle::new(&model, |s| s.menu_bar_only_on_close, |s, v| s.menu_bar_only_on_close = v, cx),
            alpha_rows: Toggle::new(&model, |s| s.random_alpha_rows, |s, v| s.random_alpha_rows = v, cx),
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

    /// 새 설정과 테마를 받아 컨트롤을 맞춘다.
    pub fn set_model(&mut self, model: Model, cx: &mut Context<Self>) {
        let theme = (model.theme.id != self.model.theme.id).then_some(model.theme);
        self.model = model;
        self.look.set(self.model.theme);
        let s = &self.model.settings;
        for t in [&self.start, &self.auto_join, &self.tray, &self.menu_bar_only, &self.alpha_rows, &self.use_24h, &self.log, &self.input_log].into_iter().chain(&self.admin) {
            t.sync(s, theme, cx);
        }
        sync_dropdown(&self.idle, &idle_choice(s.idle_minutes).to_string(), theme, cx);
        if theme.is_some() {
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
            .child(ui.hinted_toggle_row(8.0, "키보드 문자열 구분", "글자 키를 어느 열에서 눌렀는지 구분합니다.", &self.alpha_rows))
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
