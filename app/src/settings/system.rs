//! 설정의 시스템 탭: 시작과 트레이, 시간, 로그, 설정 초기화 (main.js L1641-1662).
use super::rows::{action_button, sync_dropdown, Toggle, Ui, ROW_H, ROW_W};
use super::{Choices, Model, TabEvent};
use crate::theme::Theme;
use crate::ui::button::Button;
use crate::ui::style::Unit;
use crate::ui::dropdown::{Dropdown, DropdownEvent};
use gpui_kit::*;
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
    tray: Toggle,
    menu_bar_only: Toggle,
    sleep: Toggle,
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
        cx.subscribe(&idle, |_, _, ev: &DropdownEvent, cx| {
            if let DropdownEvent::Selected(id) = ev
                && let Ok(minutes) = id.parse::<u32>()
            {
                cx.emit(TabEvent::edit(move |s| s.idle_minutes = minutes));
            }
        })
        .detach();
        let me = cx.weak_entity();
        let mut button = |label, event: TabEvent| {
            let me = me.clone();
            cx.new(|_| {
                action_button(140.0, 16.0, label, look.clone(), move |_, cx| {
                    let _ = me.update(cx, |_, cx| cx.emit(event.clone()));
                })
            })
        };
        let (open_logs, reset) = (button("로그 폴더 열기", TabEvent::OpenLogs), button("설정 초기화", TabEvent::Reset));
        Self {
            start: Toggle::new(&model, |s| s.start_with_system, |s, v| s.start_with_system = v, cx),
            tray: Toggle::new(&model, |s| s.minimize_to_tray, |s, v| s.minimize_to_tray = v, cx),
            menu_bar_only: Toggle::new(&model, |s| s.menu_bar_only_on_close, |s, v| s.menu_bar_only_on_close = v, cx),
            sleep: Toggle::new(&model, |s| s.sleep_on_minimize, |s, v| s.sleep_on_minimize = v, cx),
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
        for t in [&self.start, &self.tray, &self.menu_bar_only, &self.sleep, &self.alpha_rows, &self.use_24h, &self.log, &self.input_log] {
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
        // 설명이 붙은 줄은 이름 아래에 작은 글씨가 오고, 스위치는 첫 줄에 맞춘다 (css L402-405).
        let hint_row = ui.row(8.0, ROW_W, ROW_H).items_start()
            .child(
                div().flex().flex_col()
                    .child(div().line_height(ui.u(ROW_H)).child("키보드 문자열 구분"))
                    .child(div().mt(ui.u(-8.0)).text_color(ui.t.hl_text_soft).text_size(ui.u(14.0)).line_height(ui.u(20.0)).child("글자 키를 어느 열에서 눌렀는지 구분합니다.")),
            )
            .child(div().mt(ui.u(5.0)).child(self.alpha_rows.switch().clone()));
        let mut body = ui.body()
            .child(ui.heading(0.0, "시스템"))
            .child(ui.toggle_row(19.0, "시스템과 함께 자동 실행", &self.start))
            .child(ui.toggle_row(8.0, if mac { "메뉴 막대에서 보기" } else { "시스템 트레이에 최소화" }, &self.tray));
        // 맥에서 메뉴 막대 표시를 켜면 한 줄이 더 생긴다.
        if mac && s.minimize_to_tray {
            body = body.child(ui.toggle_row(8.0, "앱을 닫으면 메뉴 막대에서만 표시", &self.menu_bar_only));
        }
        body = body
            .child(ui.toggle_row(8.0, "최소화 시 절전 모드 사용", &self.sleep))
            .child(hint_row)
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
