//! 설정의 소리 탭: 스피커와 장치 음량, 소리 묶음, 듣기 옵션, 효과 (main.js L1665-1688, volumeMarkup, effectsMarkup).
use super::rows::{sync_dropdown, Toggle, Ui, ROW_H, ROW_W, WIDE_W};
use super::{Choices, Model, TabEvent};
use crate::ui::style::Unit;
use crate::ui::dropdown::{Dropdown, DropdownEvent};
use crate::ui::slider::{Slider, SliderEvent};
use cloudroom_logic::settings::Settings;
use cloudroom_logic::startup::{BALANCE_MAX, BALANCE_MIN};
use gpui::*;
use std::cell::Cell;
use std::rc::Rc;

/// 거리 줄의 투명도. 채널 밸런스가 꺼지면 흐려진다 (css L206).
fn distance_opacity(settings: &Settings) -> f32 {
    if settings.channel_balance_enabled { 1.0 } else { 0.42 }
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
    /// 다른 사용자와의 최대 거리. 값은 채널 밸런스 비율이고, 클수록 좌우로 더 멀리 들린다.
    distance: Entity<Slider>,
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
            let slider = cx.new(|_| Slider::new(0.0, 100.0, 1.0, Unit::Stage, theme).with_value(f32::from(volume(&model.settings))));
            // 끄는 동안에는 소리만 따라가고, 놓을 때 저장한다.
            cx.subscribe(&slider, move |_, _, ev: &SliderEvent, cx| cx.emit(TabEvent::slide(*ev, move |s, v| set_volume(s, v as u8)))).detach();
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
                let name = m.devices.iter().find(|d| d.0.as_ref() == id).map(|d| d.1.to_string());
                s.choose_speaker((!id.is_empty()).then(|| (id.to_owned(), name)));
            }),
            volume("키보드 음량", model.keyboard_packs.clone(), |s| s.keyboard_volume, |s, v| s.keyboard_volume = v, |m| pack_choice(&m.keyboard_packs, &m.settings.keyboard_sound), |s, _, id| s.keyboard_sound = id.to_owned()),
            volume("마우스 음량", model.mouse_packs.clone(), |s| s.mouse_volume, |s, v| s.mouse_volume = v, |m| pack_choice(&m.mouse_packs, &m.settings.mouse_sound), |s, _, id| s.mouse_sound = id.to_owned()),
            volume("타블렛 음량", model.tablet_packs.clone(), |s| s.tablet_volume, |s, v| s.tablet_volume = v, |m| pack_choice(&m.tablet_packs, &m.settings.tablet_sound), |s, _, id| s.tablet_sound = id.to_owned()),
        ];
        let toggles = vec![
            Toggle::new(&model, |s| s.listen_self, |s, v| s.listen_self = v, cx),
            Toggle::new(&model, |s| s.others_use_my_sounds, |s, v| s.others_use_my_sounds = v, cx),
            Toggle::new(&model, |s| s.mute_notifications_on_mute, |s, v| s.mute_notifications_on_mute = v, cx),
            Toggle::new(&model, |s| s.mute_on_idle, |s, v| s.mute_on_idle = v, cx),
            Toggle::new(&model, |s| s.spatial_audio, |s, v| s.spatial_audio = v, cx),
            Toggle::new(&model, |s| s.channel_balance_enabled, |s, v| s.channel_balance_enabled = v, cx),
        ];
        let distance = cx.new(|cx| {
            let mut slider = Slider::new(BALANCE_MIN as f32, BALANCE_MAX as f32, 1.0, Unit::Stage, theme).without_tooltip().with_value(f32::from(model.settings.channel_balance));
            slider.set_strength(distance_opacity(&model.settings), cx);
            slider
        });
        cx.subscribe(&distance, |_, _, ev: &SliderEvent, cx| cx.emit(TabEvent::slide(*ev, |s, v| s.channel_balance = v as u8))).detach();
        Self { model, volumes, toggles, distance }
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
            v.slider.update(cx, |s, cx| s.sync(f32::from((v.volume)(&m.settings)), theme, cx));
            if i == 0 && devices_changed {
                v.dropdown.update(cx, |d, cx| d.set_items(m.device_choices(), cx));
            }
            sync_dropdown(&v.dropdown, &(v.choice)(m), theme, cx);
        }
        for t in &self.toggles {
            t.sync(&m.settings, theme, cx);
        }
        self.distance.update(cx, |s, cx| {
            s.sync(f32::from(m.settings.channel_balance), theme, cx);
            s.set_strength(distance_opacity(&m.settings), cx);
        });
        cx.notify();
    }
}

impl Render for SoundTab {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let ui = Ui::new(window, self.model.theme);
        // 이름과 슬라이더를 왼쪽에 쌓고 드롭다운을 오른쪽에 둔다. 드롭다운은 원본에서 가운데보다 2 아래에 있다.
        let volume = |gap: f32, v: &Volume| {
            ui.row(gap, WIDE_W, 48.0)
                .child(div().flex().flex_col().child(v.label).child(div().mt(ui.u(8.0)).child(v.slider.clone())))
                .child(div().mt(ui.u(4.0)).child(v.dropdown.clone()))
        };
        // 채널 밸런스가 꺼져 있으면 흐려지고 끌 수 없다 (css L206-207).
        let (on, opacity) = (self.model.settings.channel_balance_enabled, distance_opacity(&self.model.settings));
        // 가까이/멀리는 줄 높이에 넣지 않아서 이름과 슬라이더가 나란하고, 대신 아래에 그만큼(15) 띄운다.
        let distance = ui.row(16.0, ROW_W, ROW_H).relative().mb(ui.u(15.0))
            .child(div().opacity(opacity).child("다른 사용자와의 최대 거리"))
            .child(
                div().relative().child(self.distance.clone())
                    .child(div().absolute().left_0().right_0().top(ui.u(20.0)).opacity(opacity).flex().justify_between().text_size(ui.u(14.0)).line_height(ui.u(20.0)).child("가까이").child("멀리")),
            )
            .children((!on).then(|| div().absolute().inset_0().occlude()));
        ui.body()
            .child(ui.heading(0.0, "스피커"))
            .child(volume(11.0, &self.volumes[0]))
            .child(ui.heading(51.0, "장치"))
            .child(volume(15.0, &self.volumes[1]))
            .child(volume(21.0, &self.volumes[2]))
            .child(volume(21.0, &self.volumes[3]))
            .child(ui.toggle_row(24.0, "내 입력 소리 듣기", &self.toggles[0]))
            .child(ui.toggle_row(16.0, "다른 사용자의 소리도 내가 선택한 소리로 듣기", &self.toggles[1]))
            .child(ui.toggle_row(16.0, "음소거 시 알림 소리도 끄기", &self.toggles[2]))
            .child(ui.toggle_row(16.0, "자리비움 상태일 때 음소거 전환", &self.toggles[3]))
            .child(ui.heading(23.0, "효과"))
            .child(ui.toggle_row(14.0, "가상 서라운드", &self.toggles[4]))
            .child(ui.toggle_row(16.0, "채널 밸런스", &self.toggles[5]))
            .child(distance)
    }
}
