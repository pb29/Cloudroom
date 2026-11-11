//! 설정의 알림 탭: 메시지 알림 방식과 알림음별 켜기, 미리 듣기 (main.js L1632-1639).
use super::rows::{Toggle, Ui, ROW_FONT, ROW_H, ROW_W};
use super::{Model, TabEvent};
use crate::ui::anim::{Easing, Transition};
use crate::ui::style::measure;
use crate::ui::tip::{tip, TipState, TipStyle};
use gpui_kit::*;
use std::time::Instant;

/// 알림음 이름의 호버 배율과 시간. 왼쪽 가운데를 기준으로 커진다 (css L406-407).
const NAME_HOVER: f32 = 1.07;
const NAME_MS: u64 = 140;

/// 알림음 한 줄.
struct Sound {
    id: SharedString,
    name: SharedString,
    toggle: Toggle,
    scale: Transition,
    tip: TipState,
}

/// 알림 탭.
pub struct NotifyTab {
    model: Model,
    tray: Toggle,
    /// 작업표시줄 깜빡임. macOS에는 없다.
    flash: Option<Toggle>,
    sounds: Vec<Sound>,
}

impl EventEmitter<TabEvent> for NotifyTab {}

impl NotifyTab {
    pub fn new(model: Model, cx: &mut Context<Self>) -> Self {
        let tray = Toggle::new(&model, |s| s.chat_tray_notify, |s, v| s.chat_tray_notify = v, cx);
        let flash = (!model.is_mac).then(|| Toggle::new(&model, |s| s.chat_taskbar_flash, |s, v| s.chat_taskbar_flash = v, cx));
        let sounds = model
            .notifications
            .iter()
            .map(|(id, name)| {
                // 기록이 없는 알림음은 켜진 것으로 본다.
                let (get_id, set_id) = (id.clone(), id.clone());
                let toggle = Toggle::new(
                    &model,
                    move |s| s.notification_sounds.get(get_id.as_ref()) != Some(&false),
                    move |s, v| {
                        s.notification_sounds.insert(set_id.to_string(), v);
                    },
                    cx,
                );
                Sound { id: id.clone(), name: name.clone(), toggle, scale: Transition::new(1.0, NAME_MS, Easing::EASE), tip: TipState::hover() }
            })
            .collect();
        Self { model, tray, flash, sounds }
    }

    /// 새 설정과 테마를 받아 컨트롤을 맞춘다.
    pub fn set_model(&mut self, model: Model, cx: &mut Context<Self>) {
        let theme = (model.theme.id != self.model.theme.id).then_some(model.theme);
        self.model = model;
        let s = &self.model.settings;
        for t in std::iter::once(&self.tray).chain(&self.flash).chain(self.sounds.iter().map(|s| &s.toggle)) {
            t.sync(s, theme, cx);
        }
        cx.notify();
    }
}

impl Render for NotifyTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = Ui::new(window, self.model.theme);
        let now = Instant::now();
        let mut running = false;
        for s in &mut self.sounds {
            s.tip.tick(now);
            running |= s.scale.running(now) || s.tip.running(now);
        }
        if running {
            window.request_animation_frame();
        }
        let tip_style = TipStyle::small(&ui.t);
        let mut body = ui.body()
            .child(ui.heading(0.0, "알림"))
            .child(ui.subheading(13.0, "메시지 수신 시"))
            .child(ui.toggle_row(12.0, "트레이 알림", &self.tray))
            .children(self.flash.as_ref().map(|flash| ui.toggle_row(8.0, "작업표시줄 아이콘 점멸", flash)))
            .child(ui.heading(14.0, "알림음"));
        for (i, s) in self.sounds.iter().enumerate() {
            let scale = s.scale.value(now);
            // 이름을 누르면 미리 듣는다. 글자만 커지므로 글자 크기에 배율을 곱한다.
            let width = measure(window, &s.name, ROW_FONT * ui.k * scale, FontWeight::NORMAL);
            let id = s.id.clone();
            let name = div()
                .id(("preview", i))
                .relative()
                .h(ui.u(ROW_H))
                .flex()
                .items_center()
                .cursor_pointer()
                .text_size(ui.u(ROW_FONT * scale))
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    let (s, now) = (&mut this.sounds[i], Instant::now());
                    s.scale.set(if *hovered { NAME_HOVER } else { 1.0 }, now);
                    s.tip.set_visible(*hovered, now);
                    cx.notify();
                }))
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(TabEvent::PreviewNotification(id.clone()))))
                .child(s.name.clone())
                .child(tip(&s.tip, &tip_style, "미리 듣기", (width, ROW_H * ui.k), ui.k, now));
            body = body.child(ui.row(if i == 0 { 19.0 } else { 8.0 }, ROW_W, ROW_H).child(name).child(s.toggle.switch().clone()));
        }
        body
    }
}
