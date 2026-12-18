//! 구름 화면: 큰 구름 위의 참가자 목록, 모서리의 떠나기·음소거·더보기 버튼과 그 팝업, 참가자 메뉴.
//! main.js의 sessionMarkup / sessionControlsMarkup / bindSession과 style.css L95-142, L269-291을 옮겼다.
//! 구름 상태(`Model`)를 받아 그리고, 바꿀 일은 `SessionEvent`로 알린다. 채팅이 켜진 구름은 참가자 한 줄 옆에 채팅(`chat::ChatPanel`)이 놓인다.
use crate::font::AppFont;
use crate::home::Stage;
use crate::theme::{box_shadow, rgba, Theme};
use crate::ui::anim::{Easing, Transition};
use crate::ui::button::{Button, ButtonSpec, Face, FaceFn};
use crate::ui::icon::{self, icon, Icon};
use crate::ui::scroll::{ScrollArea, ScrollSpec};
use crate::ui::slider::{Slider, SliderEvent};
use crate::ui::style::{hover_progress, lerp_rgba, measure, Unit};
use crate::ui::switch::{Switch, SwitchEvent, SwitchVariant};
use crate::ui::tip::{tip, Align, Side, TipState, TipStyle};
use crate::emoji;
use cloudroom_logic::layout;
use cloudroom_logic::room::{self, MemberRow, MemberRows, OptionsView, RoomState, SwitchKind};
use gpui::*;
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

pub mod chat;
pub mod cloud;
pub mod menu;
pub mod profile;

use chat::{ChatEvent, ChatPanel};
use menu::{MemberMenu, MenuEvent};

/// 구름 화면이 보는 값. 구름 상태나 설정이 바뀔 때마다 새로 만들어 `SessionScreen::set_model`로 넘긴다.
#[derive(Clone)]
pub struct Model {
    /// 지금 테마.
    pub theme: Theme,
    /// 참가자 줄.
    pub rows: MemberRows,
    /// 더보기 팝업의 내용.
    pub options: OptionsView,
    /// 참가자별 우클릭 메뉴의 내용 (자리 번호, 메뉴).
    pub menus: Vec<(i64, room::MemberMenu)>,
    /// 스피커 음량.
    pub volume: u8,
    /// 다른 사람의 소리를 모두 껐는지.
    pub mute_others: bool,
    /// 채팅. 채팅이 꺼진 구름에는 없다.
    pub chat: Option<chat::Model>,
}

impl Model {
    /// 구름 상태에서 만든다. 호스트(`Host::session_model`)와 갤러리가 같이 쓴다. pins는 (공개, 채팅)의 기본값 고정이다.
    /// 새로 들어온 줄의 기억을 고치므로 구름 상태를 바꿀 수 있게 받는다.
    pub fn build(room: &mut RoomState, theme: Theme, volume: u8, mute_others: bool, pins: (bool, bool), chat: Option<chat::Model>, now_ms: i64) -> Self {
        Self {
            theme,
            rows: room.member_rows(now_ms, mute_others),
            options: room.options_view(pins.0, pins.1, now_ms),
            menus: room.members.iter().map(|m| (m.slot, room::member_menu(&room.volumes, m, room.my_slot))).collect(),
            volume,
            mute_others,
            chat,
        }
    }

    fn same(&self, other: &Self) -> bool {
        let chat = match (&self.chat, &other.chat) {
            (Some(a), Some(b)) => a.same(b),
            (None, None) => true,
            _ => false,
        };
        chat && self.theme.id == other.theme.id && self.rows == other.rows && self.options == other.options && self.menus == other.menus && (self.volume, self.mute_others) == (other.volume, other.mute_others)
    }
}

/// 구름 화면이 알리는 일. 화면은 구름 상태나 설정을 직접 고치지 않는다.
#[derive(Clone, Debug, PartialEq)]
pub enum SessionEvent {
    /// 설정 열기.
    OpenSettings,
    /// 떠나기 버튼. 확인 창은 받는 쪽이 띄운다.
    Leave,
    /// 다른 사람의 소리를 모두 끄거나 켠다.
    ToggleMuteOthers,
    /// 스피커 음량. save가 거짓이면 끄는 중이다.
    Volume { value: u8, save: bool },
    /// 공개 구름이나 채팅 스위치를 눌렀다. 눌러도 되는지는 받는 쪽이 정한다.
    ToggleSwitch(SwitchKind),
    /// 스위치를 우클릭해 기본값 고정을 바꾼다.
    TogglePin(SwitchKind),
    /// 참가자의 프로필을 본다.
    Profile(i64),
    /// 참가자 한 명의 음량. save가 거짓이면 끄는 중이다.
    UserVolume { slot: i64, value: f64, save: bool },
    /// 참가자 한 명을 음소거하거나 푼다.
    ToggleUserMute(i64),
    /// 채팅에서 생긴 일.
    Chat(ChatEvent),
}

/// 모서리 버튼의 크기, 가장자리 거리, 호버 배율 (css L120-124, L132).
const FAB: f32 = 42.0;
const FAB_EDGE: f32 = 18.0;
const FAB_MUTE_RIGHT: f32 = 68.0;
const FAB_HOVER: f32 = 1.08;
/// 팝업의 자리와 크기 (css L128, L134). 더보기 팝업의 높이는 위아래 여백 24에 줄 셋과 구분선을 더한 값이다.
const POPUP_RIGHT: f32 = 12.0;
const POPUP_BOTTOM: f32 = 72.0;
const OPTIONS_W: f32 = 251.0;
const OPTIONS_PAD: (f32, f32) = (25.0, 24.0);
const OPTION_ROW_H: f32 = 41.0;
const OPTIONS_H: f32 = 2.0 * OPTIONS_PAD.1 + 3.0 * OPTION_ROW_H + 12.0;
const MUTE_W: f32 = 200.0;
const MUTE_PAD: f32 = 14.0;
const MUTE_H: f32 = 2.0 * MUTE_PAD + 22.0;
/// 팝업이 열리고 닫히는 시간과 닫혔을 때 내려가 있는 거리 (css L128).
const POPUP_MS: u64 = 140;
const POPUP_SLIDE: f32 = 6.0;
/// 참가자 줄: 왼쪽·오른쪽 여백, 이모지 자리와 이모지 크기 (css L104-108).
const MEMBER_PAD: (f32, f32) = (6.0, 12.0);
const RING: f32 = 44.0;
const MEMBER_EMOJI: f32 = 36.0;
/// 말하는 중 표시가 켜져 있는 시간과 켜지고 꺼지는 시간 (main.js L772, css L107).
const SPEAKING: Duration = Duration::from_millis(room::SPEAKING_MS as u64);
const RING_MS: u64 = 100;
/// 복사한 뒤 "클릭해 복사" 안내를 숨겨 두는 시간과 복사 알림이 보이는 시간 (main.js L1924-1927).
const HINT_MUTED: Duration = Duration::from_secs(5);
const COPY_TIP_MS: u64 = 1000;

/// 모서리 버튼의 종류.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Fab {
    Leave,
    Mute,
    More,
}

/// 버튼 얼굴이 그릴 때 보는 값.
#[derive(Clone, Copy)]
struct Look {
    theme: Theme,
    volume: u8,
    mute_others: bool,
}

/// 더보기 팝업의 스위치 한 줄.
struct SwitchRow {
    kind: SwitchKind,
    switch: Entity<Switch>,
    /// 기본값 고정 안내. 막힌 스위치를 누르면 이유를 보이며 흔들린다.
    tip: TipState,
    /// "호스트만 조작할 수 있습니다."
    host_tip: TipState,
    /// 막힌 이유. 포인터가 벗어나 안내가 사라질 때까지 원래 안내 대신 보인다 (blockSwitch, main.js L1369).
    blocked: Option<&'static str>,
    hovered: bool,
}

/// 참가자 줄의 들어옴과 자리 옮김.
struct RowAnim {
    /// 0에서 1로: 투명도와 8px 올라옴 (css L102-103).
    enter: Transition,
    /// 옛 자리에서 새 자리까지 남은 거리(px).
    shift: Transition,
}

/// 말하는 중 표시.
struct Ring {
    on: Transition,
    until: Instant,
}

/// 구름 화면.
pub struct SessionScreen {
    model: Model,
    look: Rc<Cell<Look>>,
    scroll: Entity<ScrollArea>,
    chat: Entity<ChatPanel>,
    /// 창에 포커스가 있는지. 돌아온 뒤 1.5초가 지나면 채팅을 읽은 것으로 친다.
    window_active: bool,
    droplet: Entity<Button>,
    fabs: [Entity<Button>; 3],
    fab_tips: [TipState; 3],
    volume: Entity<Slider>,
    switches: [SwitchRow; 2],
    options: Transition,
    options_open: bool,
    mute_popup: Transition,
    mute_open: bool,
    /// 열려 있는 참가자 메뉴와 그 참가자의 자리 번호.
    menu: Option<(i64, Entity<MemberMenu>)>,
    rings: HashMap<i64, Ring>,
    /// 켜진 채 머무는 표시가 꺼질 때 깨우는 타이머.
    ring_wake: Option<Task<()>>,
    anims: HashMap<String, RowAnim>,
    row_tips: HashMap<String, TipState>,
    /// 세로 가운데 맞춤에 쓰는 줄 수. 바뀌면 .3s 동안 따라간다 (css L101).
    grid_rows: Transition,
    /// 모두 음소거했을 때의 작고 흑백인 모습으로 가는 정도 (css L110-111).
    muted_look: Transition,
    code_hint: TipState,
    copy_tip: TipState,
    code_hovered: bool,
    hint_muted_until: Option<Instant>,
    /// 모서리 버튼과 팝업을 그릴지. 설정이 열려 있으면 그리지 않는다 (main.js L424).
    controls: bool,
    focus: FocusHandle,
}

impl EventEmitter<SessionEvent> for SessionScreen {}

/// 모서리 버튼의 얼굴: 표면색 원에 옅은 강조색 아이콘, 호버하면 아이콘이 진해진다 (css L120-121, L537).
fn fab_face(look: Rc<Cell<Look>>, kind: Fab) -> FaceFn {
    Rc::new(move |f: &Face, _, _| {
        let l = look.get();
        let t = l.theme;
        let (bg, fg) = if kind == Fab::Mute && l.mute_others {
            (rgba(t.pal.fab_mute_bg), rgba(t.pal.fab_mute_fg))
        } else {
            (rgba(t.pal.fab_bg), lerp_rgba(t.hl_text_soft, t.hl_text, hover_progress(f.scale, FAB_HOVER)))
        };
        let inner = match kind {
            Fab::Leave => icon(Icon::Leave, 22.0 * f.u, 22.0 * f.u, fg).into_any_element(),
            Fab::Mute => icon(Icon::speaker(l.volume, l.mute_others), 24.0 * f.u, 24.0 * f.u, fg).into_any_element(),
            Fab::More => div().flex().items_center().gap(px(4.0 * f.u)).children((0..3).map(|_| div().size(px(6.0 * f.u)).rounded_full().bg(fg))).into_any_element(),
        };
        div().size_full().flex().items_center().justify_center().rounded_full().bg(bg).shadow(vec![box_shadow(t.pal.fab_shadow, f.u)]).child(inner).into_any_element()
    })
}

impl SessionScreen {
    pub fn new(model: Model, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let theme = model.theme;
        let look = Rc::new(Cell::new(Look { theme, volume: model.volume, mute_others: model.mute_others }));
        let me = cx.weak_entity();
        let emit = |event: SessionEvent| {
            let me = me.clone();
            move |_: &mut Window, cx: &mut App| {
                let _ = me.update(cx, |_, cx| cx.emit(event.clone()));
            }
        };

        // 참가자 목록은 이 화면이 그린다. 스크롤 영역은 자리와 가장자리 페이드만 맡는다.
        let content_owner = me.clone();
        let content = Rc::new(move |window: &mut Window, cx: &mut App| content_owner.update(cx, |this, cx| this.members(window, cx)).unwrap_or_else(|_| div().into_any_element()));
        let scroll = cx.new(|_| ScrollArea::new(ScrollSpec::plain(Unit::Fixed), theme, content).without_bar());

        let l = look.clone();
        let droplet = cx.new(|_| {
            Button::new(ButtonSpec::centered(35.0, 49.0, 1.08, 140, Unit::Fixed), Rc::new(move |f: &Face, _, _| icon::droplet(f.u, l.get().theme.droplet, None).into_any_element()))
                .on_click(emit(SessionEvent::OpenSettings))
        });
        let spec = ButtonSpec::centered(FAB, FAB, FAB_HOVER, 140, Unit::Fixed);
        let leave = cx.new(|_| Button::new(spec, fab_face(look.clone(), Fab::Leave)).on_click(emit(SessionEvent::Leave)));
        let mute = cx.new(|_| Button::new(spec, fab_face(look.clone(), Fab::Mute)).on_click(emit(SessionEvent::ToggleMuteOthers)));
        let toggler = me.clone();
        let more = cx.new(|_| {
            Button::new(spec, fab_face(look.clone(), Fab::More)).on_click(move |_, cx| {
                let _ = toggler.update(cx, |this, cx| this.set_options_open(!this.options_open, cx));
            })
        });

        // 음소거 팝업의 스피커 음량. 값은 옆에 따로 적으므로 말풍선은 없다.
        let volume = cx.new(|cx| {
            let mut s = Slider::new(0.0, 100.0, 1.0, Unit::Fixed, theme).with_width(MUTE_W - 2.0 * MUTE_PAD - 42.0 - 8.0).without_tooltip();
            s.set_value(f32::from(model.volume), cx);
            s
        });
        cx.subscribe(&volume, |_, _, event: &SliderEvent, cx| {
            let (value, save) = match *event {
                SliderEvent::Changed(v) => (v, false),
                SliderEvent::Committed(v) => (v, true),
            };
            cx.emit(SessionEvent::Volume { value: value.round().clamp(0.0, 100.0) as u8, save });
        })
        .detach();

        let mut switch_row = |kind: SwitchKind| {
            // 스위치는 서버가 알려 준 값만 따른다. 누르면 바꿔 달라고 알리기만 한다.
            let switch = cx.new(|_| Switch::new(SwitchVariant::Session, Unit::Fixed, theme).controlled());
            cx.subscribe(&switch, move |this, _, event: &SwitchEvent, cx| match event {
                SwitchEvent::Toggled(_) => cx.emit(SessionEvent::ToggleSwitch(kind)),
                SwitchEvent::Hover(hovered) => {
                    this.row_mut(kind).hovered = *hovered;
                    this.refresh_switch_tips();
                    cx.notify();
                }
            })
            .detach();
            SwitchRow { kind, switch, tip: TipState::hover(), host_tip: TipState::hover(), blocked: None, hovered: false }
        };
        let switches = [switch_row(SwitchKind::Public), switch_row(SwitchKind::Chat)];

        let chat_model = model.chat.clone().unwrap_or_else(chat::Model::empty);
        let chat = cx.new(|cx| ChatPanel::new(theme, chat_model, window, cx));
        cx.subscribe(&chat, |_, _, event: &ChatEvent, cx| cx.emit(SessionEvent::Chat(event.clone()))).detach();

        // 창이 가려지거나 크기가 바뀌면 참가자 메뉴를 닫는다 (main.js L2201-2202).
        cx.observe_window_bounds(window, |this, _, cx| this.close_menu(cx)).detach();
        cx.observe_window_activation(window, |this, window, cx| {
            this.window_active = window.is_window_active();
            if !this.window_active {
                this.close_menu(cx);
                return;
            }
            // 창으로 돌아와 1.5초가 지나도록 맨 아래를 보고 있으면 읽은 것이다 (main.js L1284).
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_millis(u64::from(cloudroom_logic::chat::SEEN_DELAY_MS))).await;
                let _ = this.update(cx, |this, cx| {
                    if this.window_active {
                        this.chat.update(cx, |c, cx| c.check_seen(cx));
                    }
                });
            })
            .detach();
        })
        .detach();

        let grid_rows = Transition::new(model.rows.grid_rows as f32, u64::from(room::MEMBER_MOVE_MS), Easing::EASE);
        let muted_look = Transition::new(if model.mute_others { 1.0 } else { 0.0 }, 200, Easing::EASE);
        let mut this = Self {
            model,
            look,
            scroll,
            chat,
            window_active: window.is_window_active(),
            droplet,
            fabs: [leave, mute, more],
            fab_tips: [TipState::hover(); 3],
            volume,
            switches,
            options: Transition::new(0.0, POPUP_MS, Easing::EASE),
            options_open: false,
            mute_popup: Transition::new(0.0, POPUP_MS, Easing::EASE),
            mute_open: false,
            menu: None,
            rings: HashMap::new(),
            ring_wake: None,
            anims: HashMap::new(),
            row_tips: HashMap::new(),
            grid_rows,
            muted_look,
            code_hint: TipState::hover(),
            copy_tip: TipState::copy(),
            code_hovered: false,
            hint_muted_until: None,
            controls: true,
            focus: cx.focus_handle(),
        };
        this.sync_switches(false, cx);
        this
    }

    /// 채팅 화면. 뿌리 화면이 호스트의 채팅 소식을 넘길 때 쓴다.
    pub fn chat(&self) -> &Entity<ChatPanel> {
        &self.chat
    }

    /// 키보드 포커스를 가져온다. Esc가 팝업과 메뉴를 닫을 수 있게 한다.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }

    /// 키보드를 받는 곳. 위에 떴던 창이 닫힌 뒤 키보드를 돌려받을 때 쓴다.
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    fn row_mut(&mut self, kind: SwitchKind) -> &mut SwitchRow {
        &mut self.switches[if kind == SwitchKind::Public { 0 } else { 1 }]
    }

    /// 스위치를 구름 상태에 맞춘다.
    fn sync_switches(&mut self, animate: bool, cx: &mut Context<Self>) {
        let o = &self.model.options;
        let theme = self.model.theme;
        // 잠긴 채팅 스위치는 흐리지만 눌린다. 누르면 끌 수 없다는 안내가 뜬다 (main.js L1441).
        let states = [(o.public_on, o.public_pinned, !o.public_input_disabled, o.public_dimmed), (o.chat_on, o.chat_pinned, !o.chat_input_disabled, o.chat_dimmed)];
        for (row, (on, pinned, enabled, dimmed)) in self.switches.iter().zip(states) {
            row.switch.update(cx, |s, cx| {
                s.set_theme(theme, cx);
                if s.checked() != on {
                    s.set_checked(on, animate, cx);
                }
                s.set_pinned(pinned, cx);
                s.set_enabled(enabled, cx);
                s.set_dimmed(dimmed && enabled, cx);
            });
        }
        self.refresh_switch_tips();
    }

    /// 스위치 위의 안내를 지금 상태에 맞춘다. 고정 안내는 켜진 스위치에만, 호스트 안내는 호스트가 아닐 때만 뜬다 (css L287-289, L468).
    fn refresh_switch_tips(&mut self) {
        let now = Instant::now();
        let o = &self.model.options;
        let (locked, on) = (o.rows_locked, [o.public_on, o.chat_on]);
        for (row, on) in self.switches.iter_mut().zip(on) {
            row.tip.set_visible(row.hovered && on && !locked, now);
            row.host_tip.set_visible(row.hovered && locked, now);
        }
    }

    /// 막힌 스위치를 눌렀다. 이유를 안내 자리에 보이고 흔든다 (blockSwitch, main.js L1369).
    pub fn block_switch(&mut self, kind: SwitchKind, message: &'static str, cx: &mut Context<Self>) {
        let now = Instant::now();
        let row = self.row_mut(kind);
        row.blocked = Some(message);
        row.tip.show(now);
        row.tip.shake(now);
        cx.notify();
    }

    /// 새 구름 상태와 테마를 받는다. 새로 들어온 줄과 자리가 바뀐 줄은 움직이며 나타난다.
    pub fn set_model(&mut self, model: Model, cx: &mut Context<Self>) {
        if self.model.same(&model) {
            return;
        }
        let now = Instant::now();
        let move_ms = u64::from(room::MEMBER_MOVE_MS);
        for row in model.rows.rows.iter().filter(|r| r.entering) {
            let mut enter = Transition::new(0.0, u64::from(room::MEMBER_ENTER_MS), Easing::EASE);
            enter.set(1.0, now);
            self.anims.insert(row.key.clone(), RowAnim { enter, shift: Transition::new(0.0, move_ms, Easing::EASE) });
        }
        // 한 줄과 두 줄 사이를 오갈 때는 옛 자리와 새 자리를 견줄 수 없다.
        if model.rows.single_column == self.model.rows.single_column {
            for moved in room::diff_rows(&self.model.rows.rows, &model.rows.rows, model.rows.single_column).moved {
                let anim = self.anims.entry(moved.key).or_insert_with(|| RowAnim { enter: Transition::new(1.0, 0, Easing::EASE), shift: Transition::new(0.0, move_ms, Easing::EASE) });
                anim.shift.jump(moved.dy_px);
                anim.shift.set(0.0, now);
            }
        }
        self.grid_rows.set(model.rows.grid_rows as f32, now);
        self.muted_look.set(if model.mute_others { 1.0 } else { 0.0 }, now);

        let theme = model.theme;
        if theme.id != self.model.theme.id {
            self.scroll.update(cx, |s, cx| s.set_theme(theme, None, cx));
        }
        self.volume.update(cx, |s, cx| {
            s.set_theme(theme, cx);
            if s.value() != f32::from(model.volume) {
                s.set_value(f32::from(model.volume), cx);
            }
        });
        // 메뉴가 열린 참가자가 나갔으면 메뉴도 닫는다.
        if let Some((slot, menu)) = self.menu.take()
            && let Some((_, view)) = model.menus.iter().find(|(s, _)| *s == slot)
        {
            menu.update(cx, |m, cx| m.set_view(theme, view.clone(), cx));
            self.menu = Some((slot, menu));
        }
        self.look.set(Look { theme, volume: model.volume, mute_others: model.mute_others });
        for button in self.fabs.iter().chain([&self.droplet]) {
            button.update(cx, |_, cx| cx.notify());
        }
        if let Some(chat) = &model.chat {
            self.chat.update(cx, |c, cx| c.set_model(theme, chat.clone(), cx));
        }
        self.model = model;
        self.sync_switches(true, cx);
        cx.notify();
    }

    /// 참가자가 방금 입력했다. 말하는 중 표시를 켜고 160ms 뒤에 끈다 (flashSpeaking, main.js L774).
    pub fn spoke(&mut self, slot: i64, cx: &mut Context<Self>) {
        let now = Instant::now();
        let ring = self.rings.entry(slot).or_insert_with(|| Ring { on: Transition::new(0.0, RING_MS, Easing::EASE), until: now });
        let was_on = ring.until > now;
        ring.until = now + SPEAKING;
        ring.on.set(1.0, now);
        // 이미 켜져 있으면 그리는 중이라 끄는 시각만 미루면 된다.
        if !was_on {
            cx.notify();
        }
    }

    /// 켜진 채 머무는 표시는 달라지는 것이 없어 프레임마다 그리지 않는다. 가장 먼저 꺼질 시각에 한 번 깨운다.
    fn wake_for_rings(&mut self, now: Instant, cx: &mut Context<Self>) {
        if self.ring_wake.is_some() {
            return;
        }
        let Some(until) = self.rings.values().map(|ring| ring.until).filter(|until| *until > now).min() else { return };
        self.ring_wake = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(until.saturating_duration_since(Instant::now())).await;
            let _ = this.update(cx, |screen, cx| {
                screen.ring_wake = None;
                let now = Instant::now();
                // 그 사이 또 입력해서 미뤄졌으면 그리지 않고 다시 기다린다.
                if screen.rings.values().any(|ring| ring.until <= now) { cx.notify() } else { screen.wake_for_rings(now, cx) }
            });
        }));
    }

    /// 말하는 중 표시를 모두 끈다 (clearSpeaking).
    pub fn clear_speaking(&mut self, cx: &mut Context<Self>) {
        self.rings.clear();
        cx.notify();
    }

    /// 모서리 버튼과 팝업을 그릴지 정한다. 감추면 팝업과 메뉴도 닫힌다.
    pub fn set_controls(&mut self, shown: bool, cx: &mut Context<Self>) {
        if self.controls != shown {
            self.controls = shown;
            if !shown {
                self.close_panels(true, true, cx);
                self.close_menu(cx);
            }
            cx.notify();
        }
    }

    /// 더보기 팝업을 열거나 닫는다. 열면 음소거 팝업은 닫힌다 (setOptionsOpen, main.js L1931).
    pub fn set_options_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if open {
            self.set_mute_popup(false, cx);
        }
        if self.options_open != open {
            self.options_open = open;
            self.options.set(if open { 1.0 } else { 0.0 }, Instant::now());
            cx.notify();
        }
    }

    /// 음소거 팝업을 열거나 닫는다. 열면 더보기 팝업은 닫힌다 (setMutePopupOpen, main.js L921).
    pub fn set_mute_popup(&mut self, open: bool, cx: &mut Context<Self>) {
        if open {
            self.set_options_open(false, cx);
        }
        if self.mute_open != open {
            self.mute_open = open;
            self.mute_popup.set(if open { 1.0 } else { 0.0 }, Instant::now());
            cx.notify();
        }
    }

    /// 리듀서가 닫으라고 한 팝업을 닫는다.
    pub fn close_panels(&mut self, options: bool, mute_popup: bool, cx: &mut Context<Self>) {
        if options {
            self.set_options_open(false, cx);
        }
        if mute_popup {
            self.set_mute_popup(false, cx);
        }
    }

    /// 참가자 메뉴를 닫는다.
    pub fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            cx.notify();
        }
    }

    /// 참가자 메뉴를 창 좌표 at에서 연다. 더보기 팝업은 닫힌다 (openMemberMenu, main.js L2128).
    pub fn open_menu(&mut self, slot: i64, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((_, view)) = self.model.menus.iter().find(|(s, _)| *s == slot).cloned() else { return };
        self.close_panels(true, true, cx);
        let theme = self.model.theme;
        let menu = cx.new(|cx| MemberMenu::new(theme, view, (f32::from(at.x), f32::from(at.y)), cx));
        cx.subscribe(&menu, move |this, _, event: &MenuEvent, cx| match *event {
            MenuEvent::Profile => {
                this.close_menu(cx);
                cx.emit(SessionEvent::Profile(slot));
            }
            MenuEvent::Volume { value, save } => cx.emit(SessionEvent::UserVolume { slot, value, save }),
            MenuEvent::ToggleMute => cx.emit(SessionEvent::ToggleUserMute(slot)),
        })
        .detach();
        self.menu = Some((slot, menu));
        cx.notify();
    }

    /// 전환을 모두 끝난 상태로 건너뛴다 (갤러리 캡처용).
    pub fn settle(&mut self, cx: &mut Context<Self>) {
        self.options.jump(self.options.target());
        self.mute_popup.jump(self.mute_popup.target());
        self.grid_rows.jump(self.grid_rows.target());
        self.muted_look.jump(self.muted_look.target());
        self.anims.clear();
        self.chat.update(cx, |c, cx| c.settle(cx));
        cx.notify();
    }

    /// 안내 말풍선을 바로 보이게 한다 (갤러리 캡처용). 줄 안내는 줄의 키로, 스위치 안내는 종류로 고른다.
    pub fn force_tips(&mut self, row_key: Option<&str>, switch: Option<SwitchKind>, copied: bool, cx: &mut Context<Self>) {
        if let Some(key) = row_key {
            let mut state = TipState::hover();
            state.force(true);
            self.row_tips.insert(key.to_owned(), state);
        }
        if let Some(kind) = switch {
            let locked = self.model.options.rows_locked;
            let row = self.row_mut(kind);
            row.hovered = true;
            if locked { row.host_tip.force(true) } else { row.tip.force(true) }
        }
        if copied {
            self.copy_tip.force(true);
        }
        cx.notify();
    }

    /// 구름 코드를 클립보드에 넣고 알린다. 그 뒤 5초 동안은 "클릭해 복사" 안내를 보이지 않는다 (showCopyTip, main.js L1909).
    fn copy_code(&mut self, cx: &mut Context<Self>) {
        cx.write_to_clipboard(ClipboardItem::new_string(self.model.options.code.clone()));
        let now = Instant::now();
        self.copy_tip.notify(now, COPY_TIP_MS);
        self.code_hint.hide(now);
        self.hint_muted_until = Some(now + HINT_MUTED);
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HINT_MUTED).await;
            let _ = this.update(cx, |this, cx| {
                let now = Instant::now();
                if this.hint_muted_until.is_some_and(|until| until <= now) {
                    this.hint_muted_until = None;
                    this.code_hint.set_visible(this.code_hovered, now);
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    /// 화면 어디든 누르면 그 밖에 있는 팝업과 메뉴를 닫는다 (main.js L2182-2187).
    fn on_press(&mut self, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let v = window.viewport_size();
        // 오른쪽 아래 모서리에서 잰 사각형.
        let corner = |right: f32, bottom: f32, w: f32, h: f32| Bounds { origin: point(v.width - px(right + w), v.height - px(bottom + h)), size: size(px(w), px(h)) };
        if self.options_open && !corner(POPUP_RIGHT, POPUP_BOTTOM, OPTIONS_W, OPTIONS_H).contains(&at) && !corner(FAB_EDGE, FAB_EDGE, FAB, FAB).contains(&at) {
            self.set_options_open(false, cx);
        }
        if self.mute_open && !corner(POPUP_RIGHT, POPUP_BOTTOM, MUTE_W, MUTE_H).contains(&at) && !corner(FAB_MUTE_RIGHT, FAB_EDGE, FAB, FAB).contains(&at) {
            self.set_mute_popup(false, cx);
        }
        if self.menu.as_ref().is_some_and(|(_, menu)| !menu.read(cx).bounds(window).contains(&at)) {
            self.close_menu(cx);
        }
    }

    /// 참가자 목록. 스크롤 영역 안에 그려진다. 크기는 창 배율과 상관없이 고정 px이다 (css L333).
    fn members(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let now = Instant::now();
        let t = self.model.theme;
        let rows = &self.model.rows;
        let v = window.viewport_size();
        let vars = layout::SessionLayout::compute(f32::from(v.width), f32::from(v.height) - crate::chrome::height());
        // 줄이 적으면 가운데에 모인다. 줄 수가 바뀌면 위쪽 여백이 따라 움직인다.
        let pad_top = ((vars.m_ih - self.grid_rows.value(now) * layout::MEMBER_ROW_HEIGHT) / 2.0).max(0.0);
        let column = if rows.single_column { layout::MEMBERS_AREA_SINGLE_WIDTH } else { layout::MEMBER_COL_WIDTH };
        let muted = self.muted_look.value(now);
        let cells: Vec<AnyElement> = rows.rows.iter().map(|row| self.member(row, column, muted, rows.mute_others, t, now, cx)).collect();
        div()
            .pt(px(pad_top))
            .pb(px(layout::MEMBERS_PAD_BOTTOM))
            .grid()
            .grid_cols(if rows.single_column { 1 } else { 2 })
            .gap_x(px(layout::MEMBER_COL_GAP))
            .app_font()
            .children(cells)
            .into_any_element()
    }

    /// 참가자 한 줄: 말하는 중 표시가 깔리는 이모지와 이름.
    #[allow(clippy::too_many_arguments)]
    fn member(&self, row: &MemberRow, column: f32, muted: f32, mute_others: bool, t: Theme, now: Instant, cx: &mut Context<Self>) -> AnyElement {
        let slot = row.slot;
        let (enter, shift) = self.anims.get(&row.key).map_or((1.0, 0.0), |a| (a.enter.value(now), a.shift.value(now)));
        // 모두 음소거했으면 말하는 중 표시를 숨기고 이모지를 작고 흑백으로 그린다.
        let scale = 1.0 - 0.2 * muted;
        // 말하는 중 표시는 애니메이션 슬롯으로 그린다: 클로저를 한 번 등록해 두고,
        //프레임이 제때 돌아올 때만 quad를 제자리에서 교체한다 — 요소 트리를 다시
        //세우지 않고, 화면 전체가 아니라 디스크만큼만 다시 그린다 (0045 패치 메커니즘).
        let ring_on = self.rings.get(&slot).map_or(Transition::new(0.0, RING_MS, Easing::EASE), |r| r.on);
        let disc_color = t.hl;
        let ring = div()
            .relative()
            .flex_none()
            .size(px(RING))
            .flex()
            .items_center()
            .justify_center()
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        window.paint_animation_slot(bounds, Duration::from_micros(33_333), move |bounds, now, quads| {
                            let speaking = if mute_others { 0.0 } else { ring_on.value(now) };
                            let disc = RING * scale * (0.82 + 0.18 * speaking);
                            let offset = (RING - disc) / 2.0;
                            let mut color = disc_color;
                            color.a *= speaking;
                            let mut quad = fill(
                                Bounds { origin: point(bounds.origin.x + px(offset), bounds.origin.y + px(offset)), size: size(px(disc), px(disc)) },
                                color,
                            );
                            quad.corner_radii = Corners::all(px(disc / 2.0));
                            quads.push(quad);
                            !mute_others && ring_on.running(now)
                        });
                    },
                )
                .absolute()
                .left_0()
                .top_0()
                .size(px(RING)),
            )
            .child(emoji::emoji_styled(&row.emoji, MEMBER_EMOJI * scale, muted > 0.5, if row.offline { 0.55 } else { 1.0 }));
        let name_color = if row.offline { rgba(t.pal.member_offline_name) } else { t.hl_text };
        let name = div().min_w_0().truncate().text_size(px(21.0)).line_height(px(26.0)).font_weight(FontWeight::BOLD).text_color(name_color).child(row.name.clone());
        let tint = rgba(t.pal.hl_tint);
        let has_tip = row.tip.is_some();
        let key = row.key.clone();
        let mut cell = div()
            .id(("member", slot.max(0) as usize))
            .relative()
            .top(px(shift + 8.0 * (1.0 - enter)))
            .h(px(layout::MEMBER_CARD_HEIGHT))
            .my(px(1.0))
            .pl(px(MEMBER_PAD.0))
            .pr(px(MEMBER_PAD.1))
            .flex()
            .items_center()
            .gap(px(8.0))
            .rounded(px(14.0))
            .cursor_pointer()
            .hover(move |s| s.bg(tint))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if has_tip {
                    this.row_tips.entry(key.clone()).or_insert_with(TipState::hover).set_visible(*hovered, Instant::now());
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |_, _, _, cx| cx.emit(SessionEvent::Profile(slot))))
            .on_mouse_down(MouseButton::Right, cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                this.open_menu(slot, event.position, cx);
                // 방금 연 메뉴를 화면의 바깥 누름 처리가 다시 닫지 않게 한다.
                cx.stop_propagation();
            }))
            .child(ring)
            .child(name);
        if enter < 1.0 {
            cell = cell.opacity(enter);
        }
        // 호스트와 오프라인 안내는 줄의 왼쪽 위에 살짝 겹쳐 뜬다 (css L290).
        if let (Some(text), Some(state)) = (&row.tip, self.row_tips.get(&row.key)) {
            let style = TipStyle::hl(&t).place(Side::Above, Align::Start, -2.0).inset(6.0).font(15.0);
            cell = cell.child(tip(state, &style, text.clone(), (column, layout::MEMBER_CARD_HEIGHT), 1.0, now));
        }
        cell.into_any_element()
    }

    /// 더보기 팝업: 구름 코드, 공개 구름과 채팅 스위치 (sessionControlsMarkup, main.js L1399).
    fn options_popup(&self, v: f32, now: Instant, window: &Window, cx: &mut Context<Self>) -> Div {
        let t = self.model.theme;
        let o = &self.model.options;
        let hl_tip = TipStyle::hl(&t).place(Side::Above, Align::End, 8.0);
        let row = || div().relative().h(px(OPTION_ROW_H)).flex().items_center().justify_between();

        let code_color = if self.code_hovered { rgba(t.pal.hl_text_dark) } else { t.hl_text };
        let code_size = (measure(window, &o.code, 20.0, FontWeight::BOLD), 24.0);
        let code = div()
            .id("copy-code")
            .relative()
            .cursor_pointer()
            .line_height(px(code_size.1))
            .text_color(code_color)
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.code_hovered = *hovered;
                this.code_hint.set_visible(*hovered && this.hint_muted_until.is_none(), Instant::now());
                cx.notify();
            }))
            .on_click(cx.listener(|this, _, _, cx| this.copy_code(cx)))
            .child(o.code.clone())
            .child(tip(&self.code_hint, &hl_tip, "클릭해 복사", code_size, 1.0, now))
            .child(tip(&self.copy_tip, &hl_tip, "복사 완료 !", code_size, 1.0, now));

        let m = SwitchVariant::Session.metrics();
        let labels = ["공개 구름", "채팅"];
        let tips = [o.public_tip.clone(), o.chat_tip.clone()];
        let switch_rows = self.switches.iter().zip(labels).zip(tips).map(|((sw, label), text)| {
            let kind = sw.kind;
            let text = sw.blocked.map_or(text, str::to_owned);
            // 호스트가 아니면 이름이 흐리다 (css L279).
            let label = div().child(label).opacity(if o.rows_locked { 0.5 } else { 1.0 });
            let switch = div()
                .relative()
                .flex_none()
                .mr(px(6.0))
                // 우클릭은 기본값 고정을 바꾼다. 호스트가 아니어도 된다 (main.js L2070).
                .on_mouse_down(MouseButton::Right, cx.listener(move |_, _, _, cx| cx.emit(SessionEvent::TogglePin(kind))))
                .child(sw.switch.clone())
                .child(tip(&sw.tip, &hl_tip.pre(), text, (m.w, m.h), 1.0, now));
            // 호스트 안내는 줄 전체를 기준으로 뜬다. 줄의 양끝 정렬에 끼지 않게 겹쳐 놓는다.
            let host_tip = div().absolute().top_0().left_0().size_full().child(tip(&sw.host_tip, &hl_tip.inset(6.0).font(15.0), o.host_tip, (OPTIONS_W - 2.0 * OPTIONS_PAD.0, OPTION_ROW_H), 1.0, now));
            row().child(label).child(switch).child(host_tip)
        });
        div()
            .absolute()
            .right(px(POPUP_RIGHT))
            .bottom(px(POPUP_BOTTOM - POPUP_SLIDE * (1.0 - v)))
            .w(px(OPTIONS_W))
            .px(px(OPTIONS_PAD.0))
            .py(px(OPTIONS_PAD.1))
            .flex()
            .flex_col()
            .rounded(px(14.0))
            .bg(t.surface)
            .shadow(vec![box_shadow(t.pal.card_shadow, 1.0)])
            .app_font()
            .font_weight(FontWeight::BOLD)
            .text_size(px(20.0))
            .text_color(t.hl_text)
            .opacity(v)
            .occlude()
            .child(row().child("구름 코드").child(code))
            .child(div().h(px(2.0)).my(px(5.0)).rounded(px(1.0)).bg(rgba(t.pal.hl_pale_2)))
            .children(switch_rows)
    }

    /// 음소거 팝업: 스피커 음량 (css L128-131).
    fn mute_popup(&self, v: f32) -> Div {
        let t = self.model.theme;
        div()
            .absolute()
            .right(px(POPUP_RIGHT))
            .bottom(px(POPUP_BOTTOM - POPUP_SLIDE * (1.0 - v)))
            .w(px(MUTE_W))
            .p(px(MUTE_PAD))
            .flex()
            .items_center()
            .gap(px(8.0))
            .rounded(px(14.0))
            .bg(t.surface)
            .shadow(vec![box_shadow(t.pal.card_shadow, 1.0)])
            .opacity(v)
            .occlude()
            .child(div().flex_none().w(px(42.0)).app_font().font_weight(FontWeight::BOLD).text_size(px(16.0)).line_height(px(22.0)).text_color(t.hl_text).child(format!("{}%", self.model.volume)))
            .child(self.volume.clone())
    }
}

impl Render for SessionScreen {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.model.theme;
        let now = Instant::now();
        let v = window.viewport_size();
        let st = Stage::fit(v);

        // 움직이는 것이 남아 있으면 다음 프레임을 청한다.
        for state in self.fab_tips.iter_mut().chain([&mut self.code_hint, &mut self.copy_tip]).chain(self.row_tips.values_mut()) {
            state.tick(now);
        }
        for row in &mut self.switches {
            row.tip.tick(now);
            row.host_tip.tick(now);
            if !row.hovered && row.blocked.is_some() && row.tip.visibility(now) <= 0.001 {
                row.blocked = None;
            }
        }
        for ring in self.rings.values_mut() {
            if ring.until <= now {
                ring.on.set(0.0, now);
            }
        }
        self.rings.retain(|_, ring| ring.until > now || ring.on.running(now));
        self.anims.retain(|_, a| a.enter.running(now) || a.shift.running(now));
        self.row_tips.retain(|_, state| state.is_shown() || state.running(now));
        let tips_running = self.fab_tips.iter().chain([&self.code_hint, &self.copy_tip]).chain(self.row_tips.values()).chain(self.switches.iter().flat_map(|r| [&r.tip, &r.host_tip])).any(|s| s.running(now));
        let moving = [&self.options, &self.mute_popup, &self.grid_rows, &self.muted_look].into_iter().any(|x| x.running(now));
        // 말하는 중 표시는 슬롯이 프레임을 주도한다 (request_animation_frame을 켜지 않는다).
        self.wake_for_rings(now, cx);
        if tips_running || moving || !self.anims.is_empty() {
            window.request_animation_frame();
        }

        // 참가자 영역의 자리. 가장자리 페이드는 그 높이의 구름 색으로 덮는다.
        let frame = layout::SessionFrame::new(f32::from(v.width), f32::from(v.height) - crate::chrome::height(), self.model.rows.single_column, self.model.rows.rows.len() as u32);
        // 배치는 표시줄 아래 영역 기준으로 계산되므로 창 좌표로는 표시줄 높이만큼 내린다.
        let bar = crate::chrome::height();
        let mut m = frame.members;
        m.y += bar;
        let chat_rect = frame.chat.map(|mut c| { c.y += bar; c });
        let design_y = |y: f32| (y - st.oy) / st.k;
        let fades = (cloud::color_at(&t, design_y(m.y)), cloud::color_at(&t, design_y(m.y + m.h)));
        self.scroll.update(cx, |s, _| s.set_fades(fades.0, fades.1));

        let cloud_layer = canvas(|_, _, _| (), move |_, _, window, _| cloud::paint(window, st, &t)).absolute().top_0().left_0().size_full();
        let mut root = div()
            .id("session")
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(t.sky)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                // Esc는 참가자 메뉴와 음소거 팝업을 닫는다 (main.js L2190-2191).
                if event.keystroke.key == "escape" {
                    this.close_menu(cx);
                    this.set_mute_popup(false, cx);
                }
            }))
            .on_any_mouse_down(cx.listener(|this, event: &MouseDownEvent, window, cx| this.on_press(event.position, window, cx)))
            .child(cloud_layer)
            .child(div().absolute().left(px(m.x)).top(px(m.y)).w(px(m.w)).h(px(m.h)).child(self.scroll.clone()))
            // 채팅은 따로 캐시해서, 말하는 중 표시 때문에 이 화면을 매 프레임 다시 그려도 채팅 줄은 다시 배치하지 않는다.
            .children(chat_rect.filter(|_| self.model.chat.is_some()).map(|c| {
                div().absolute().left(px(c.x)).top(px(c.y)).w(px(c.w)).h(px(c.h)).child(AnyView::from(self.chat.clone()).cached(StyleRefinement::default().size_full()))
            }))
            .child(div().absolute().right(px(18.0)).top(px(16.0 + crate::chrome::height())).child(self.droplet.clone()));
        if !self.controls {
            return root;
        }

        // 모서리 버튼. 안내는 버튼 쪽 가장자리에 맞추고, 팝업이 열려 있으면 감춘다 (css L269-274, L309).
        let surface_tip = TipStyle::surface(&t);
        let mute_label = if self.model.mute_others { "음소거 해제" } else { "음소거" };
        let fab_tips = [
            (Some("구름에서 떠나기"), surface_tip.place(Side::Above, Align::Start, 8.0)),
            ((!self.mute_open).then_some(mute_label), surface_tip),
            ((!self.options_open).then_some("더보기"), surface_tip.place(Side::Above, Align::End, 8.0)),
        ];
        let fabs = self.fabs.iter().zip(fab_tips).enumerate().map(|(i, (button, (text, style)))| {
            let mut wrap = div()
                .id(("fab", i))
                .absolute()
                .bottom(px(FAB_EDGE))
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    this.fab_tips[i].set_visible(*hovered, Instant::now());
                    cx.notify();
                }))
                .child(button.clone())
                .children(text.map(|text| tip(&self.fab_tips[i], &style, text, (FAB, FAB), 1.0, now)));
            wrap = match i {
                0 => wrap.left(px(FAB_EDGE)),
                // 음소거 버튼의 우클릭은 스피커 음량을 연다 (main.js L1998).
                1 => wrap.right(px(FAB_MUTE_RIGHT)).on_mouse_down(MouseButton::Right, cx.listener(|this, _, _, cx| this.set_mute_popup(!this.mute_open, cx))),
                _ => wrap.right(px(FAB_EDGE)),
            };
            wrap
        });
        root = root.children(fabs.collect::<Vec<_>>());
        let options = self.options.value(now);
        if options > 0.001 {
            root = root.child(self.options_popup(options, now, window, cx));
        }
        let mute = self.mute_popup.value(now);
        if mute > 0.001 {
            root = root.child(self.mute_popup(mute));
        }
        root.children(self.menu.as_ref().map(|(_, menu)| menu.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::{MUTE_H, OPTIONS_H};

    #[core::prelude::v1::test]
    fn popups_match_the_old_sizes() {
        // 기준 화면에서 더보기 팝업은 251x183, 음소거 팝업은 200x50이다.
        assert_eq!(OPTIONS_H, 183.0);
        assert_eq!(MUTE_H, 50.0);
    }
}
