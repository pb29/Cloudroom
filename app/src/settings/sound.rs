//! 설정의 소리 탭: 스피커와 장치 음량, 소리 묶음, 듣기 옵션, 효과 (main.js L1665-1688, volumeMarkup, effectsMarkup).
use super::rows::{sync_dropdown, Toggle, Ui, ROW_W, WIDE_W};
use super::{Choices, Model, TabEvent};
use crate::theme::{rgba, Theme};
use crate::ui::button::Unit;
use crate::ui::dropdown::{Dropdown, DropdownEvent};
use crate::ui::icon::{icon, Icon};
use crate::ui::slider::{Slider, SliderEvent};
use cloudroom_logic::settings::Settings;
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;

/// 채널 밸런스의 범위 (main.js L33-34).
pub const BALANCE_MIN: f32 = 55.0;
pub const BALANCE_MAX: f32 = 90.0;
/// 밸런스 줄: 전체 폭, 사람 그림 폭과 높이, 간격 (css L114, L196).
const BALANCE_W: f32 = 385.0;
const PERSON_W: f32 = 46.0;
const PERSON_H: f32 = 62.0;
const BALANCE_GAP: f32 = 10.0;
/// 밸런스 슬라이더: 폭, 높이, 음표 손잡이 폭, 레일 두께 (css L197-203).
const RAIL_W: f32 = BALANCE_W - 2.0 * (PERSON_W + BALANCE_GAP);
const RAIL_H: f32 = 39.0;
const NOTE_W: f32 = 29.15;
const RAIL_THICK: f32 = 6.0;
/// 꺼진 밸런스의 투명도 (css L206).
const DISABLED_OPACITY: f32 = 0.42;

/// 밸런스 값의 진행도 0..1.
pub fn balance_ratio(v: f32) -> f32 {
    ((v - BALANCE_MIN) / (BALANCE_MAX - BALANCE_MIN)).clamp(0.0, 1.0)
}

/// 포인터 x(슬라이더 왼쪽 기준, 디자인 단위)에 해당하는 밸런스 값. grab은 음표를 잡은 자리의 어긋남.
pub fn balance_at(x: f32, grab: f32) -> f32 {
    let p = ((x - grab - NOTE_W / 2.0) / (RAIL_W - NOTE_W)).clamp(0.0, 1.0);
    (BALANCE_MIN + p * (BALANCE_MAX - BALANCE_MIN)).round()
}

/// 밸런스 비율 글자 (balanceLabel, main.js L1677).
pub fn balance_label(enabled: bool, v: u8) -> String {
    if enabled { format!("{v}:{}", 100 - v.min(100)) } else { "사용 안 함".to_owned() }
}

/// 음표를 끌어 좌우 비율을 정하는 슬라이더 (.balance-slider).
pub struct BalanceSlider {
    theme: Theme,
    value: f32,
    dragging: bool,
    grab: f32,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl EventEmitter<SliderEvent> for BalanceSlider {}

impl BalanceSlider {
    fn new(theme: Theme, value: f32) -> Self {
        Self { theme, value: value.clamp(BALANCE_MIN, BALANCE_MAX), dragging: false, grab: 0.0, bounds: Rc::default() }
    }

    fn note_left(&self) -> f32 {
        balance_ratio(self.value) * (RAIL_W - NOTE_W)
    }

    fn pointer_x(&self, pos: Point<Pixels>, window: &Window) -> f32 {
        f32::from(pos.x - self.bounds.get().origin.x) / Unit::Stage.k(window)
    }

    fn drag_to(&mut self, pos: Point<Pixels>, window: &Window, cx: &mut Context<Self>) {
        let v = balance_at(self.pointer_x(pos, window), self.grab);
        if v != self.value {
            self.value = v;
            cx.emit(SliderEvent::Changed(v));
            cx.notify();
        }
    }
}

impl Render for BalanceSlider {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let k = Unit::Stage.k(window);
        let u = |v: f32| px(v * k);
        let t = self.theme;
        let (bounds, dragging, me) = (self.bounds.clone(), self.dragging, cx.entity());
        // 끄는 동안에는 포인터가 상자를 벗어나도 창 단위로 따라간다.
        let hooks = canvas(
            move |b, _, _| bounds.set(b),
            move |_, _, window, _| {
                if !dragging {
                    return;
                }
                let e = me.clone();
                window.on_mouse_event(move |ev: &MouseMoveEvent, _, window, cx| e.update(cx, |this, cx| if this.dragging { this.drag_to(ev.position, window, cx) }));
                window.on_mouse_event(move |ev: &MouseUpEvent, _, _, cx| {
                    if ev.button == MouseButton::Left {
                        me.update(cx, |this, cx| {
                            if this.dragging {
                                this.dragging = false;
                                cx.emit(SliderEvent::Committed(this.value));
                                cx.notify();
                            }
                        });
                    }
                });
            },
        )
        .absolute()
        .size_full();
        div()
            .id("balance")
            .relative()
            .flex_none()
            .w(u(RAIL_W))
            .h(u(RAIL_H))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                // 음표를 잡았으면 잡은 자리를 유지하고, 레일을 누르면 음표가 포인터로 온다.
                let from_center = this.pointer_x(ev.position, window) - (this.note_left() + NOTE_W / 2.0);
                this.grab = if from_center.abs() <= NOTE_W / 2.0 { from_center } else { 0.0 };
                this.dragging = true;
                this.drag_to(ev.position, window, cx);
                cx.notify();
            }))
            // 레일은 음표 반 폭만큼 안쪽에서 시작하고, 고른 비율만큼 강조색으로 찬다.
            .child(
                div().absolute().left(u(NOTE_W / 2.0)).right(u(NOTE_W / 2.0)).top(u((RAIL_H - RAIL_THICK) / 2.0)).h(u(RAIL_THICK))
                    .rounded(u(RAIL_THICK / 2.0)).overflow_hidden().bg(rgba(t.pal.hl_pale_2))
                    .child(div().h_full().w(relative(balance_ratio(self.value))).bg(t.hl)),
            )
            .child(div().absolute().left(u(self.note_left())).top_0().child(icon(Icon::Note, NOTE_W * k, RAIL_H * k, t.hl)))
            .child(hooks)
    }
}

/// 사람 그림 (.balance-control .person). mark를 주면 몸통에 글자를 쓴다.
fn person(ui: &Ui, mark: Option<&'static str>) -> Div {
    let t = ui.t;
    div().relative().flex_none().w(ui.u(PERSON_W)).h(ui.u(PERSON_H))
        .child(div().absolute().left(ui.u(9.0)).top_0().size(ui.u(28.0)).rounded_full().bg(t.hl))
        .child(
            div().absolute().left_0().bottom_0().w(ui.u(PERSON_W)).h(ui.u(37.0)).rounded_t(ui.u(23.0)).rounded_b(ui.u(4.0)).bg(t.hl)
                .pt(ui.u(11.0)).flex().justify_center().text_color(t.on_accent).font_weight(FontWeight::BOLD).text_size(ui.u(16.0)).line_height(ui.u(20.0))
                .children(mark),
        )
}

/// 음량 한 묶음: 이름, 슬라이더, 오른쪽의 드롭다운.
struct Volume {
    label: &'static str,
    slider: Entity<Slider>,
    dropdown: Entity<Dropdown>,
    volume: fn(&Settings) -> u8,
    /// 드롭다운에서 고른 값.
    choice: fn(&Model) -> String,
}

/// 소리 탭.
pub struct SoundTab {
    model: Model,
    volumes: Vec<Volume>,
    /// 내 입력 소리 듣기부터 채널 밸런스까지, 화면 순서대로.
    toggles: Vec<Toggle>,
    balance: Entity<BalanceSlider>,
}

impl EventEmitter<TabEvent> for SoundTab {}

/// 저장된 값이 비었거나 목록에 없으면 첫 묶음을 고른 것으로 본다 (main.js L1801).
fn pack_choice(choices: &Choices, saved: &str) -> String {
    if !saved.is_empty() { saved.to_owned() } else { choices.first().map(|c| c.0.to_string()).unwrap_or_default() }
}

impl SoundTab {
    /// clip은 드롭다운이 위로 열지 정할 때 보는 영역이다.
    pub fn new(model: Model, clip: Rc<Cell<Bounds<Pixels>>>, cx: &mut Context<Self>) -> Self {
        let theme = model.theme;
        let mut volume = |label, items: Choices, volume: fn(&Settings) -> u8, set_volume: fn(&mut Settings, u8), choice: fn(&Model) -> String, choose: fn(&mut Settings, &Model, &str)| {
            let slider = cx.new(|cx| {
                let mut s = Slider::new(0.0, 100.0, 1.0, Unit::Stage, theme);
                s.set_value(f32::from(volume(&model.settings)), cx);
                s
            });
            // 끄는 동안에는 소리만 따라가고, 놓을 때 저장한다.
            cx.subscribe(&slider, move |_, _, ev: &SliderEvent, cx| {
                cx.emit(match *ev {
                    SliderEvent::Changed(v) => TabEvent::drag(move |s| set_volume(s, v as u8)),
                    SliderEvent::Committed(v) => TabEvent::edit(move |s| set_volume(s, v as u8)),
                });
            })
            .detach();
            let selected = choice(&model);
            let dropdown = cx.new(|cx| Dropdown::new(Unit::Stage, theme, items, cx).with_selected(selected).with_clip(clip.clone()));
            cx.subscribe(&dropdown, move |this: &mut Self, _, ev: &DropdownEvent, cx| match ev {
                // 스피커 목록은 열 때마다 새로 읽는다 (main.js L2877).
                DropdownEvent::Opened => cx.emit(TabEvent::RefreshDevices),
                DropdownEvent::Selected(id) => {
                    let (model, id) = (this.model.clone(), id.clone());
                    cx.emit(TabEvent::edit(move |s| choose(s, &model, &id)));
                }
            })
            .detach();
            Volume { label, slider, dropdown, volume, choice }
        };
        let volumes = vec![
            volume("스피커 음량", model.device_choices(), |s| s.volume, |s, v| s.volume = v, |m| m.settings.speaker_device.clone().unwrap_or_default(), |s, m, id| {
                // 기본 장치는 빈 id다. 이름은 목록에서 사라진 장치를 다시 보여 줄 때 쓴다 (main.js L2896).
                s.speaker_device = (!id.is_empty()).then(|| id.to_owned());
                s.speaker_device_name = s.speaker_device.as_ref().and_then(|_| m.devices.iter().find(|d| d.0.as_ref() == id).map(|d| d.1.to_string()));
            }),
            volume("키보드 음량", model.keyboard_packs.clone(), |s| s.keyboard_volume, |s, v| s.keyboard_volume = v, |m| pack_choice(&m.keyboard_packs, &m.settings.keyboard_sound), |s, _, id| s.keyboard_sound = id.to_owned()),
            volume("마우스 음량", model.mouse_packs.clone(), |s| s.mouse_volume, |s, v| s.mouse_volume = v, |m| pack_choice(&m.mouse_packs, &m.settings.mouse_sound), |s, _, id| s.mouse_sound = id.to_owned()),
        ];
        let toggles = vec![
            Toggle::new(&model, |s| s.listen_self, |s, v| s.listen_self = v, cx),
            Toggle::new(&model, |s| s.others_use_my_sounds, |s, v| s.others_use_my_sounds = v, cx),
            Toggle::new(&model, |s| s.mute_notifications_on_mute, |s, v| s.mute_notifications_on_mute = v, cx),
            Toggle::new(&model, |s| s.mute_on_idle, |s, v| s.mute_on_idle = v, cx),
            Toggle::new(&model, |s| s.spatial_audio, |s, v| s.spatial_audio = v, cx),
            Toggle::new(&model, |s| s.channel_balance_enabled, |s, v| s.channel_balance_enabled = v, cx),
        ];
        let balance = cx.new(|_| BalanceSlider::new(theme, f32::from(model.settings.channel_balance)));
        cx.subscribe(&balance, |_, _, ev: &SliderEvent, cx| {
            cx.emit(match *ev {
                SliderEvent::Changed(v) => TabEvent::drag(move |s| s.channel_balance = v as u8),
                SliderEvent::Committed(v) => TabEvent::edit(move |s| s.channel_balance = v as u8),
            });
        })
        .detach();
        Self { model, volumes, toggles, balance }
    }

    /// 스피커 드롭다운. 갤러리가 열어 볼 때 쓴다.
    pub fn device_dropdown(&self) -> &Entity<Dropdown> {
        &self.volumes[0].dropdown
    }

    /// 새 설정과 테마를 받아 컨트롤을 맞춘다.
    pub fn set_model(&mut self, model: Model, cx: &mut Context<Self>) {
        let theme = (model.theme.id != self.model.theme.id).then_some(model.theme);
        let devices_changed = model.devices != self.model.devices;
        self.model = model;
        let m = &self.model;
        for (i, v) in self.volumes.iter().enumerate() {
            let value = f32::from((v.volume)(&m.settings));
            v.slider.update(cx, |s, cx| {
                if s.value() != value {
                    s.set_value(value, cx);
                }
                if let Some(theme) = theme {
                    s.set_theme(theme, cx);
                }
            });
            if i == 0 && devices_changed {
                v.dropdown.update(cx, |d, cx| d.set_items(m.device_choices(), cx));
            }
            sync_dropdown(&v.dropdown, &(v.choice)(m), theme, cx);
        }
        for t in &self.toggles {
            t.sync(&m.settings, theme, cx);
        }
        let value = f32::from(m.settings.channel_balance).clamp(BALANCE_MIN, BALANCE_MAX);
        let look = m.theme;
        self.balance.update(cx, |b, cx| {
            // 끄는 동안에는 손에 쥔 값을 그대로 둔다.
            if !b.dragging {
                b.value = value;
            }
            b.theme = look;
            cx.notify();
        });
        cx.notify();
    }
}

impl Render for SoundTab {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let ui = Ui::new(window, self.model.theme);
        let s = &self.model.settings;
        // 이름과 슬라이더를 왼쪽에 쌓고 드롭다운을 오른쪽에 둔다. 드롭다운은 원본에서 가운데보다 2 아래에 있다.
        let volume = |gap: f32, v: &Volume| {
            ui.row(gap, WIDE_W, 48.0)
                .child(div().flex().flex_col().child(v.label).child(div().mt(ui.u(8.0)).child(v.slider.clone())))
                .child(div().mt(ui.u(4.0)).child(v.dropdown.clone()))
        };
        let on = s.channel_balance_enabled;
        let dim = if on { 1.0 } else { DISABLED_OPACITY };
        // 꺼진 밸런스는 흐려지고 끌 수 없다 (css L206-207).
        let mut slider = div().child(self.balance.clone());
        if !on {
            slider = slider.child(div().absolute().inset_0().occlude());
        }
        ui.body()
            .child(ui.heading(0.0, "스피커"))
            .child(volume(11.0, &self.volumes[0]))
            .child(ui.heading(51.0, "장치"))
            .child(volume(15.0, &self.volumes[1]))
            .child(volume(21.0, &self.volumes[2]))
            .child(ui.toggle_row(24.0, "내 입력 소리 듣기", &self.toggles[0]))
            .child(ui.toggle_row(16.0, "다른 사용자의 소리도 내가 선택한 소리로 듣기", &self.toggles[1]))
            .child(ui.toggle_row(16.0, "음소거 시 알림 소리도 끄기", &self.toggles[2]))
            .child(ui.toggle_row(16.0, "자리비움 상태일 때 음소거 전환", &self.toggles[3]))
            .child(ui.heading(23.0, "효과"))
            .child(ui.toggle_row(14.0, "가상 서라운드", &self.toggles[4]))
            .child(ui.toggle_row(16.0, "채널 밸런스", &self.toggles[5]))
            .child(
                ui.row(18.0, ROW_W, 19.0).opacity(dim).text_size(ui.u(16.0)).line_height(ui.u(19.0))
                    .child("밸런스 비율")
                    .child(div().font_weight(FontWeight::BOLD).child(balance_label(on, s.channel_balance))),
            )
            .child(
                div().flex_none().mt(ui.u(19.0)).self_center().w(ui.u(BALANCE_W)).h(ui.u(60.0)).flex().items_center().gap(ui.u(BALANCE_GAP)).opacity(dim)
                    .child(person(&ui, Some("나")))
                    .child(slider.relative())
                    .child(person(&ui, None)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{balance_at, balance_label, balance_ratio, NOTE_W, RAIL_W};

    #[core::prelude::v1::test]
    fn balance_maps_between_pointer_and_value() {
        assert_eq!(balance_ratio(55.0), 0.0);
        assert_eq!(balance_ratio(90.0), 1.0);
        assert_eq!(balance_at(NOTE_W / 2.0, 0.0), 55.0);
        assert_eq!(balance_at(RAIL_W - NOTE_W / 2.0, 0.0), 90.0);
        assert_eq!(balance_at(-100.0, 0.0), 55.0);
        assert_eq!(balance_at(RAIL_W / 2.0, 0.0), 73.0);
        // 음표를 가장자리에서 잡았으면 어긋남만큼 보정한다.
        assert_eq!(balance_at(RAIL_W / 2.0 + 5.0, 5.0), 73.0);
    }

    #[core::prelude::v1::test]
    fn balance_label_shows_ratio_or_off() {
        assert_eq!(balance_label(true, 60), "60:40");
        assert_eq!(balance_label(false, 60), "사용 안 함");
    }
}
