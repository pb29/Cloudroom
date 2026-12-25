//! 설정 탭들이 함께 쓰는 줄과 부품: 제목, 켜고 끄는 줄, 드롭다운 줄, 강조색 버튼.
//! 위에서 아래로 쌓는 flex 열이라서 줄마다 위 간격만 준다. 간격은 원본의 top 차이에서 나왔다.
use super::{Model, TabEvent};
use crate::font::AppFont;
use crate::theme::Theme;
use crate::ui::button::{accent_face, Button, ButtonSpec, Face, ACCENT_HOVER};
use crate::ui::dropdown::{Dropdown, DropdownEvent, BUTTON_H};
use crate::ui::help::Help;
use crate::ui::style::Unit;
use crate::ui::switch::{Switch, SwitchEvent, SwitchVariant};
use cloudroom_logic::layout;
use cloudroom_logic::settings::Settings;
use gpui::*;
use std::cell::Cell;
use std::rc::Rc;

/// 줄의 왼쪽 여백 (css L172, L189).
pub const ROW_LEFT: f32 = 16.0;
/// 켜고 끄는 줄의 폭과 높이 (css L189).
pub const ROW_W: f32 = 505.0;
pub const ROW_H: f32 = 36.0;
/// 드롭다운이 끝나는 곳까지의 폭: 드롭다운 left 285 + 폭 246 - 줄 왼쪽 16 (css L178).
pub const WIDE_W: f32 = 515.0;
/// 줄 글자 크기와 이름표 줄 높이 (css L172).
pub const ROW_FONT: f32 = 18.0;
pub const LABEL_LINE: f32 = 26.0;
/// 강조색 버튼의 높이 (css L223).
const ACTION_H: f32 = 38.0;

/// 한 번 그리는 동안 쓰는 배율과 테마.
#[derive(Clone, Copy)]
pub struct Ui {
    /// 무대 배율.
    pub k: f32,
    /// 테마.
    pub t: Theme,
}

impl Ui {
    pub fn new(window: &Window, t: Theme) -> Self {
        Self { k: Unit::Stage.k(window), t }
    }

    /// 디자인 단위를 px로.
    pub fn u(&self, v: f32) -> Pixels {
        px(v * self.k)
    }

    /// 탭 내용의 뿌리. 폭 550, 위아래 여백 25인 세로 열이다.
    pub fn body(&self) -> Div {
        div().w(self.u(layout::SETTINGS_INNER_WIDTH)).pt(self.u(layout::HEADING_TOP)).pb(self.u(layout::SETTINGS_BOTTOM_PAD))
            .flex().flex_col().app_font().text_color(self.t.hl_text).text_size(self.u(ROW_FONT)).line_height(self.u(LABEL_LINE))
    }

    /// 큰 제목 (.heading). gap은 위 요소와의 간격.
    pub fn heading(&self, gap: f32, text: &'static str) -> Div {
        div().flex_none().mt(self.u(gap)).ml(self.u(layout::HEADING_LEFT)).font_weight(FontWeight::BOLD)
            .text_size(self.u(layout::HEADING_FONT)).line_height(self.u(layout::HEADING_LINE)).child(text)
    }

    /// 작은 제목 (.subheading). 먹구름에서는 글자색이 다르다 (css L441).
    pub fn subheading(&self, gap: f32, text: &'static str) -> Div {
        let color = if self.t.pal.dark { crate::theme::rgba(self.t.pal.hl_text_dark) } else { self.t.hl };
        div().flex_none().mt(self.u(gap)).ml(self.u(layout::SUBHEADING_LEFT)).font_weight(FontWeight::BOLD).text_color(color)
            .text_size(self.u(layout::SUBHEADING_FONT)).line_height(self.u(layout::SUBHEADING_LINE)).child(text)
    }

    /// 왼쪽에 이름, 오른쪽에 컨트롤이 오는 줄. 세로 가운데는 flex가 맞춘다.
    pub fn row(&self, gap: f32, w: f32, h: f32) -> Div {
        div().flex_none().mt(self.u(gap)).ml(self.u(ROW_LEFT)).w(self.u(w)).min_h(self.u(h)).flex().items_center().justify_between()
    }

    /// 켜고 끄는 줄 (.toggle-row).
    pub fn toggle_row(&self, gap: f32, label: impl Into<SharedString>, toggle: &Toggle) -> Div {
        self.row(gap, ROW_W, ROW_H).child(label.into()).child(toggle.switch.clone())
    }

    /// 이름 옆에 도움말 버튼이 붙는 켜고 끄는 줄.
    pub fn helped_toggle_row(&self, gap: f32, label: &'static str, help: &Entity<Help>, toggle: &Toggle) -> Div {
        self.row(gap, ROW_W, ROW_H).child(div().flex().items_center().gap(self.u(8.0)).child(label).child(help.clone())).child(toggle.switch.clone())
    }

    /// 이름과 드롭다운이 있는 줄 (.volume-label + .dropdown).
    pub fn dropdown_row(&self, gap: f32, label: &'static str, dropdown: &Entity<Dropdown>) -> Div {
        self.row(gap, WIDE_W, BUTTON_H).child(label).child(dropdown.clone())
    }

    /// 이름 아래에 작은 설명이 붙는 줄 (css L402-405). h는 이름의 줄 높이이고, 컨트롤은 첫 줄에 맞춘다.
    pub fn hinted_row(&self, gap: f32, w: f32, h: f32, label: &'static str, hint: &'static str) -> Div {
        self.row(gap, w, h).items_start().child(
            div().flex().flex_col()
                .child(div().line_height(self.u(h)).child(label))
                .child(div().mt(self.u(-8.0)).text_color(self.t.hl_text_soft).text_size(self.u(14.0)).line_height(self.u(20.0)).child(hint)),
        )
    }

    /// 설명이 붙은 켜고 끄는 줄.
    pub fn hinted_toggle_row(&self, gap: f32, label: &'static str, hint: &'static str, toggle: &Toggle) -> Div {
        self.hinted_row(gap, ROW_W, ROW_H, label, hint).child(div().mt(self.u(5.0)).child(toggle.switch.clone()))
    }

    /// 오른쪽 끝에 버튼을 두는 줄. right는 내용 오른쪽 끝에서 띄우는 거리다.
    pub fn end_row(&self, gap: f32, right: f32) -> Div {
        div().flex_none().mt(self.u(gap)).mr(self.u(right)).flex().justify_end()
    }
}

/// 설정 값 하나에 묶인 스위치.
pub struct Toggle {
    switch: Entity<Switch>,
    get: Box<dyn Fn(&Settings) -> bool>,
}

impl Toggle {
    /// 스위치를 만들고, 누르면 `set`으로 설정을 고치는 `TabEvent::Edit`을 내보내게 한다.
    pub fn new<V: EventEmitter<TabEvent> + 'static>(
        model: &Model,
        get: impl Fn(&Settings) -> bool + 'static,
        set: impl Fn(&mut Settings, bool) + 'static,
        cx: &mut Context<V>,
    ) -> Self {
        let (theme, on) = (model.theme, get(&model.settings));
        let switch = cx.new(|cx| {
            let mut s = Switch::new(SwitchVariant::Toggle, Unit::Stage, theme);
            s.set_checked(on, false, cx);
            s
        });
        let set = Rc::new(set);
        cx.subscribe(&switch, move |_, _, ev: &SwitchEvent, cx| {
            if let SwitchEvent::Toggled(on) = *ev {
                let set = set.clone();
                cx.emit(TabEvent::edit(move |s| set(s, on)));
            }
        })
        .detach();
        Self { switch, get: Box::new(get) }
    }

    /// 스위치 요소. 줄을 직접 짜는 탭이 쓴다.
    pub fn switch(&self) -> &Entity<Switch> {
        &self.switch
    }

    /// 설정이 밖에서 바뀌었으면(초기화 등) 따라간다. 테마는 바뀌었을 때만 넘긴다.
    pub fn sync(&self, settings: &Settings, theme: Option<Theme>, cx: &mut App) {
        let on = (self.get)(settings);
        self.switch.update(cx, |s, cx| {
            if s.checked() != on {
                s.set_checked(on, true, cx);
            }
            if let Some(theme) = theme {
                s.set_theme(theme, cx);
            }
        });
    }
}

/// 강조색 버튼 (.account-buttons button, .logout-button, .reset-settings, .open-logs).
/// 호버하면 조금 커지고 진해진다. 테마는 `look`으로 따라간다.
pub fn action_button(w: f32, font: f32, label: &'static str, look: Rc<Cell<Theme>>, on_click: impl Fn(&mut Window, &mut App) + 'static, cx: &mut App) -> Entity<Button> {
    let face = Rc::new(move |f: &Face, _: &mut Window, _: &mut App| accent_face(&look.get(), f, 8.0, (font, font * 1.2, FontWeight::NORMAL), label));
    Button::entity(ButtonSpec::centered(w, ACTION_H, ACCENT_HOVER, 140, Unit::Stage), face, on_click, cx)
}

/// 드롭다운에서 고르면 `set`으로 설정을 고치는 `TabEvent::Edit`을 내보내게 한다.
pub fn edit_on_select<V: EventEmitter<TabEvent> + 'static>(dropdown: &Entity<Dropdown>, set: impl Fn(&mut Settings, &str) + Clone + 'static, cx: &mut Context<V>) {
    cx.subscribe(dropdown, move |_, _, ev: &DropdownEvent, cx| {
        if let DropdownEvent::Selected(id) = ev {
            let (set, id) = (set.clone(), id.clone());
            cx.emit(TabEvent::edit(move |s| set(s, &id)));
        }
    })
    .detach();
}

/// 드롭다운의 고른 값을 설정에 맞춘다. 테마는 바뀌었을 때만 넘긴다 (넘기면 바탕색 전환이 끊긴다).
pub fn sync_dropdown(dropdown: &Entity<Dropdown>, selected: &str, theme: Option<Theme>, cx: &mut App) {
    dropdown.update(cx, |d, cx| {
        if d.selected().map(|s| s.as_ref()) != Some(selected) {
            d.set_selected(Some(selected.to_owned().into()), cx);
        }
        if let Some(theme) = theme {
            d.set_theme(theme, cx);
        }
    });
}
