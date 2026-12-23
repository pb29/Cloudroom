//! 설정의 디스플레이 탭: 테마 고르기와 채팅 글자 크기 (main.js L1603-1630, chatSampleMarkup).
use super::rows::{edit_on_select, sync_dropdown, Toggle, Ui, ROW_LEFT, WIDE_W};
use super::{Choices, Model, TabEvent};
use crate::emoji;
use crate::font;
use crate::home::clock_now;
use crate::theme::ThemeId;
use crate::ui::dropdown::{Dropdown, BUTTON_H};
use crate::ui::slider::{Slider, SliderEvent};
use crate::ui::style::Unit;
use cloudroom_logic::format::format_clock;
use cloudroom_logic::layout::{chat_percent, chat_zoom, CHAT_SCALE_MAX, CHAT_SCALE_MIN};
use cloudroom_logic::settings::Settings;
use gpui::*;
use std::cell::Cell;
use std::rc::Rc;

/// 채팅 예시 상자의 크기. 무대 배율과 상관없이 실제 채팅과 같은 px로 그린다 (css L341-343).
const SAMPLE_W: f32 = 450.0;
const SAMPLE_H: f32 = 116.0;

/// 라이트 테마로 고를 수 있는 값 (LIGHT_THEMES, main.js L316). 그 밖의 값은 구름으로 본다.
pub fn light_choice(saved: &str) -> ThemeId {
    if saved == "pastel" { ThemeId::Pastel } else { ThemeId::Cloudroom }
}

fn choices(ids: &[ThemeId]) -> Choices {
    ids.iter().map(|id| (id.setting().into(), id.name().into())).collect()
}

/// 디스플레이 탭.
pub struct DisplayTab {
    model: Model,
    sync: Toggle,
    /// 일반, 라이트, 다크 테마 순서.
    themes: [Entity<Dropdown>; 3],
    chat_scale: Entity<Slider>,
    font: Entity<Dropdown>,
}

impl EventEmitter<TabEvent> for DisplayTab {}

impl DisplayTab {
    pub fn new(model: Model, clip: Rc<Cell<Bounds<Pixels>>>, cx: &mut Context<Self>) -> Self {
        let theme = model.theme;
        let sync = Toggle::new(&model, |s| s.system_theme, |s, v| s.system_theme = v, cx);
        let mut dropdown = |ids: &[ThemeId], selected: ThemeId, set: fn(&mut Settings, String)| {
            let d = cx.new(|cx| Dropdown::new(Unit::Stage, theme, choices(ids), cx).with_selected(selected.setting()).with_clip(clip.clone()));
            edit_on_select(&d, move |s, id| set(s, id.to_owned()), cx);
            d
        };
        let s = &model.settings;
        let themes = [
            dropdown(&[ThemeId::Cloudroom, ThemeId::Pastel, ThemeId::Darkcloud], ThemeId::from_setting(&s.theme), |s, id| s.theme = id),
            dropdown(&[ThemeId::Cloudroom, ThemeId::Pastel], light_choice(&s.light_theme), |s, id| s.light_theme = id),
            dropdown(&[ThemeId::Darkcloud], ThemeId::Darkcloud, |s, id| s.dark_theme = id),
        ];
        let percent = chat_percent(s.chat_scale);
        let chat_scale = cx.new(|_| Slider::new(CHAT_SCALE_MIN, CHAT_SCALE_MAX, 1.0, Unit::Stage, theme).with_value(percent));
        // 끄는 동안에는 예시만 따라가고, 놓을 때 저장한다.
        cx.subscribe(&chat_scale, |_, _, ev: &SliderEvent, cx| cx.emit(TabEvent::slide(*ev, |s, v| s.chat_scale = v as u32))).detach();
        let installed = font::installed();
        let items: Choices = font::CHOICES.iter().map(|c| (c.id.into(), c.label.into())).collect();
        let missing = font::CHOICES.iter().filter(|c| !font::is_installed(c, installed)).map(|c| c.id.into()).collect();
        let selected = font::effective_choice(s.font.as_deref(), installed);
        let font = cx.new(|cx| {
            let d = Dropdown::new(Unit::Stage, theme, items, cx).with_clip(clip.clone()).with_unavailable(missing, "설치되어 있지 않습니다");
            match selected {
                Some(id) => d.with_selected(id),
                None => d,
            }
        });
        edit_on_select(&font, |s, id| s.font = Some(id.to_owned()), cx);
        Self { model, sync, themes, chat_scale, font }
    }

    /// 새 설정과 테마를 받아 컨트롤을 맞춘다.
    pub fn set_model(&mut self, model: Model, cx: &mut Context<Self>) {
        let theme = (model.theme.id != self.model.theme.id).then_some(model.theme);
        self.model = model;
        let s = &self.model.settings;
        self.sync.sync(s, theme, cx);
        let selected = [ThemeId::from_setting(&s.theme), light_choice(&s.light_theme), ThemeId::Darkcloud];
        for (d, id) in self.themes.iter().zip(selected) {
            sync_dropdown(d, id.setting(), theme, cx);
        }
        if let Some(id) = font::effective_choice(s.font.as_deref(), font::installed()) {
            sync_dropdown(&self.font, id, theme, cx);
        }
        self.chat_scale.update(cx, |slider, cx| slider.sync(chat_percent(s.chat_scale), theme, cx));
        cx.notify();
    }

    /// 채팅 메시지 하나를 실제 채팅과 같은 크기로 보여 주는 예시 (css L351-362).
    fn chat_sample(&self, ui: &Ui) -> Div {
        let (s, t) = (&self.model.settings, ui.t);
        // z는 채팅 글자 배율이다. 상자는 무대 배율을 따르지 않는다.
        let z = chat_zoom(s.chat_scale);
        let z = |v: f32| px(v * z);
        div().flex_none().w(px(SAMPLE_W)).h(px(SAMPLE_H)).overflow_hidden().rounded(ui.u(14.0)).bg(Rgba { a: 0.1, ..t.hl })
            .child(
                div().px(z(18.0)).py(z(14.0)).flex().flex_col()
                    .child(
                        div().h(z(25.0)).flex().items_center().gap(z(7.0)).line_height(z(20.0))
                            .child(emoji::emoji(s.emoji(), 25.0 * chat_percent(s.chat_scale) / 100.0))
                            .child(div().min_w_0().truncate().font_weight(FontWeight::BOLD).text_size(z(15.0)).child(s.display_name()))
                            .child(div().flex_none().ml_auto().text_size(z(14.0)).child(format_clock(&clock_now(), s.use_24h))),
                    )
                    .child(div().mt(z(2.0)).whitespace_nowrap().text_size(z(17.0)).line_height(z(19.0)).child("채팅 메시지는 이런 크기로 보여요...")),
            )
    }
}

impl Render for DisplayTab {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let ui = Ui::new(window, self.model.theme);
        let mut body = ui.body().child(ui.heading(0.0, "테마")).child(ui.toggle_row(19.0, "시스템 연동", &self.sync));
        // 시스템 연동을 끄면 일반 테마, 켜면 라이트와 다크 테마를 따로 고른다.
        body = if self.model.settings.system_theme {
            body.child(ui.dropdown_row(15.0, "라이트 테마", &self.themes[1])).child(ui.dropdown_row(14.0, "다크 테마", &self.themes[2]))
        } else {
            body.child(ui.dropdown_row(15.0, "일반 테마", &self.themes[0]))
        };
        body.child(ui.heading(25.0, "채팅"))
            .child(div().flex_none().mt(ui.u(19.0)).ml(ui.u(8.0)).child(self.chat_sample(&ui)))
            .child(div().flex_none().mt(ui.u(14.0)).ml(ui.u(ROW_LEFT)).child("채팅 메시지 크기"))
            .child(div().flex_none().mt(ui.u(8.0)).ml(ui.u(ROW_LEFT)).child(self.chat_scale.clone()))
            // Linux에는 고를 글꼴이 하나도 없는 일이 흔하다.
            .children((!cfg!(target_os = "linux") || font::effective_choice(None, font::installed()).is_some()).then(|| {
                ui.hinted_row(25.0, WIDE_W, BUTTON_H, "글꼴", "Cloudroom에서 사용할 글꼴을 선택합니다.").child(self.font.clone())
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::light_choice;
    use crate::theme::ThemeId;

    #[core::prelude::v1::test]
    fn light_theme_falls_back_to_cloudroom() {
        assert_eq!(light_choice("pastel"), ThemeId::Pastel);
        assert_eq!(light_choice("darkcloud"), ThemeId::Cloudroom);
        assert_eq!(light_choice(""), ThemeId::Cloudroom);
    }
}
