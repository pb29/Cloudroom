//! 홈 화면(구름 띄우기 / 구름 찾기). style.css의 .greeting, .create-cloud, .find-title, .code-entry, .search-button 좌표를 그대로 옮겼다.
use crate::font::AppFont;
use crate::ui::anim::{Easing, Transition};
use crate::ui::button::{emitter, Button, ButtonSpec, Face};
use crate::ui::style::{painted, Layout, Unit};
use crate::ui::field::{FieldColors, FieldEvent, FieldSpec, TextField};
use crate::ui::icon::{droplet_button, droplet_corner, icon, Icon};
use crate::ui::tip::{self, tip, Align, Side, TipState, TipStyle};
use crate::{sky, theme::{Theme, ThemeId}};
use cloudroom_logic::{fields, format, layout, session::NoticeAnchor};
use gpui::*;
use std::{cell::Cell, rc::Rc, time::Instant};

/// 설계 좌표(951x692)를 창 좌표로 바꾸는 배율과 위치. 가로세로 비율을 지킨 채 커진다.
#[derive(Clone, Copy)]
pub struct Stage { pub k: f32, pub ox: f32, pub oy: f32 }

impl Stage {
    pub fn fit(size: Size<Pixels>, cloud: layout::Rect) -> Self {
        crate::chrome::fit(size, cloud).into()
    }
    pub fn x(&self, v: f32) -> Pixels { px(self.ox + v * self.k) }
    pub fn y(&self, v: f32) -> Pixels { px(self.oy + v * self.k) }
    pub fn s(&self, v: f32) -> Pixels { px(v * self.k) }
}

impl From<layout::Stage> for Stage {
    fn from(s: layout::Stage) -> Self {
        Self { k: s.k, ox: s.ox, oy: s.oy }
    }
}

/// 무대 배경의 구름들을 그린다.
pub fn paint_clouds(window: &mut Window, t: &Theme, st: Stage, clouds: &[layout::CloudPaint]) {
    for c in clouds {
        sky::paint_cloud(window, t, st.ox + c.x * st.k, st.oy + c.y * st.k, st.k, c);
    }
}

/// 지금의 로컬 시각.
pub fn clock_now() -> format::LocalDateTime {
    use std::time::{SystemTime, UNIX_EPOCH};
    let secs = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    format::local_time(secs, cloudroom_core::local_utc_offset_seconds())
}

/// 홈에서 사용자가 고른 동작. 뿌리 화면이 받아 구름 접속 리듀서에 넣는다.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HomeEvent {
    /// 구름 띄우기.
    Create,
    /// 코드로 참가. 입력 원문을 넘긴다.
    Join(String),
    /// 공개된 구름 찾기.
    Find,
    /// 설정 열기.
    OpenSettings,
}

/// 코드 입력 상자(.code-entry)의 설계 좌표.
const ENTRY: layout::Rect = layout::Rect { x: 469.0, y: 522.0, w: 279.0, h: 80.0 };
/// 구름 띄우기 버튼의 클릭 상자(.cloud-hit) 크기.
const CREATE_HIT: (f32, f32) = (500.0, 330.0);
/// .create-cloud 상자의 위치(스테이지 좌표).
const CREATE_BOX: (f32, f32) = (0.0, 318.0);

/// 버튼들이 그릴 때 보는 값.
#[derive(Clone, Copy)]
struct Look {
    theme: Theme,
    /// 돌아갈 구름이 있어 찾기 버튼을 강조하는지 (.search-button.returning).
    returning: bool,
}

/// 내 소리 버튼의 크기(고정).
const HEARD: (f32, f32) = (196.0, 38.0);

pub struct Home {
    look: Rc<Cell<Look>>,
    nickname: String,
    /// 찾기 버튼과 설정 물방울의 호버 안내.
    search_tip: TipState,
    droplet_tip: TipState,
    /// 내 소리를 나에게만 들리는 대로 들을지, 남에게 들리는 대로 들을지 바꾸는 버튼과 안내.
    heard: Entity<Button>,
    heard_tip: TipState,
    /// 버튼 위에 붙인 알림(.btn-notice)과 그 자리, 문구.
    notice_tip: TipState,
    notice: Option<(NoticeAnchor, SharedString)>,
    create: Entity<Button>,
    search: Entity<Button>,
    settings: Entity<Button>,
    code: Entity<TextField>,
    /// 코드 입력에 포커스가 있을 때의 배율(.code-entry:focus-within).
    entry_scale: Transition,
}

impl EventEmitter<HomeEvent> for Home {}

fn field_colors(t: &Theme) -> FieldColors {
    let mut selection: Hsla = t.code_input.into();
    selection.a = 0.35;
    FieldColors { text: t.code_input.into(), placeholder: t.home_idle_fg.into(), caret: t.code_input.into(), selection }
}

impl Home {
    pub fn new(theme: Theme, nickname: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let look = Rc::new(Cell::new(Look { theme, returning: false }));
        // 구름 띄우기: 작은 구름 그림과 글자가 함께 커진다. 클릭 상자는 구름을 감싸는 사각형이다.
        let cloud = layout::CLOUD_ART_CLOUDS[0];
        let cloud_at = (layout::CLOUD_ART_LEFT + layout::CLOUD_ART_CLOUD_X, layout::CLOUD_ART_TOP + cloud.y);
        let label_at = (CREATE_BOX.0 - cloud_at.0, CREATE_BOX.1 - cloud_at.1);
        let create_spec = ButtonSpec::centered(CREATE_HIT.0, CREATE_HIT.1, 1.03, 160, Unit::Stage).with_origin(label_at.0 + 182.0, label_at.1 - 58.0);
        let l = look.clone();
        let create = Button::entity(create_spec, Rc::new(move |f: &Face, _, _| {
            let (t, u) = (l.get().theme, f.u);
            div().size_full().relative()
                .child(painted(move |b, window| sky::paint_cloud(window, &t, f32::from(b.origin.x), f32::from(b.origin.y), u, &cloud)).absolute().size_full())
                .child(div().absolute().left(px(label_at.0 * u)).top(px(label_at.1 * u)).w(px(458.0 * u)).h(px(110.0 * u)).centered()
                    .app_font().text_size(px(44.0 * u)).text_color(t.hl_text).child("구름 띄우기"))
                .into_any_element()
        }), emitter(cx, HomeEvent::Create), cx);
        // 찾기 버튼.
        let l = look.clone();
        let search = Button::entity(ButtonSpec::centered(92.0, 80.0, 1.05, 140, Unit::Stage), Rc::new(move |f: &Face, _, _| {
            let (Look { theme: t, returning }, u) = (l.get(), f.u);
            // 돌아갈 구름이 있으면 강조색으로 칠한다. 먹구름에서는 아이콘도 밝게 한다 (css L73, L450).
            let (bg, color) = if f.hovered {
                (t.hl_dark, t.on_accent)
            } else if returning {
                (t.hl, if t.id == ThemeId::Darkcloud { t.on_accent } else { t.home_idle_fg })
            } else {
                (t.entry, t.home_idle_fg)
            };
            div().size_full().centered().rounded(px(18.0 * u)).bg(bg)
                .child(icon(Icon::Search, 42.0 * u, 42.0 * u, color)).into_any_element()
        }), emitter(cx, HomeEvent::Find), cx);
        // 설정 물방울. 고정 크기다.
        let l = look.clone();
        let settings = droplet_button(move |_| (l.get().theme.droplet, None), emitter(cx, HomeEvent::OpenSettings), cx);
        // 내 소리 바꿔 듣기. 고정 크기다.
        let l = look.clone();
        let this = cx.weak_entity();
        let heard = Button::entity(ButtonSpec::centered(HEARD.0, HEARD.1, 1.03, 140, Unit::Fixed), Rc::new(move |f: &Face, _, _| {
            let (t, u, on) = (l.get().theme, f.u, cloudroom_core::soundcore::heard_by_others());
            let (bg, color) = if on { (t.surface, t.hl_text) } else { (t.hl_dark, t.on_accent) };
            div().size_full().flex().items_center().justify_center().gap(px(7.0 * u)).rounded(px(HEARD.1 / 2.0 * u)).bg(bg)
                .child(icon(if on { Icon::Speaker3 } else { Icon::Speaker1 }, 18.0 * u, 18.0 * u, color))
                .child(div().app_font().text_size(px(15.0 * u)).text_color(color).child(if on { "남에게 들리는 내 소리" } else { "내게만 들리는 소리" }))
                .into_any_element()
        }), move |_: &mut Window, cx: &mut App| {
            cloudroom_core::soundcore::set_heard_by_others(!cloudroom_core::soundcore::heard_by_others());
            // 지금은 버튼이 눌림을 처리하는 중이라, 끝난 뒤에 다시 그린다.
            let this = this.clone();
            cx.defer(move |cx| { this.update(cx, |this, cx| { this.heard.update(cx, |_, cx| cx.notify()); cx.notify(); }).ok(); });
        }, cx);
        // 코드 입력: 대문자로 바꾸고 6자에서 자른다.
        let spec = FieldSpec::new("코드 입력").normalize(|s| fields::clamp_utf16(&fields::normalize_room_code(s), fields::ROOM_CODE_LEN).to_string());
        let code = cx.new(|cx| TextField::new(spec, window, cx));
        code.update(cx, |c, cx| c.set_colors(field_colors(&theme), cx));
        cx.subscribe(&code, |this, code, ev: &FieldEvent, cx| match ev {
            FieldEvent::Submit => { let text = code.read(cx).value(cx); cx.emit(HomeEvent::Join(text)); }
            FieldEvent::Focused => this.set_entry_focus(true, cx),
            FieldEvent::Blurred => this.set_entry_focus(false, cx),
            FieldEvent::Changed(_) => cx.notify(),
        })
        .detach();
        Self {
            look, nickname, search_tip: TipState::hover(), droplet_tip: TipState::hover(), heard, heard_tip: TipState::hover(), notice_tip: TipState::hover(), notice: None,
            create, search, settings, code, entry_scale: Transition::new(1.0, 150, Easing::EASE),
        }
    }

    /// 버튼 위에 알림을 붙인다. duration_ms가 0이면 다음 알림이나 `clear_notice`까지 남는다 (showButtonNotice, main.js L1881).
    pub fn notice(&mut self, anchor: NoticeAnchor, text: impl Into<SharedString>, duration_ms: u32, cx: &mut Context<Self>) {
        self.notice = Some((anchor, text.into()));
        self.notice_tip = TipState::hover();
        self.notice_tip.notify(Instant::now(), u64::from(duration_ms));
        cx.notify();
    }

    /// 버튼 위의 알림을 거둔다.
    pub fn clear_notice(&mut self, cx: &mut Context<Self>) {
        if self.notice_tip.is_shown() {
            self.notice_tip.hide(Instant::now());
            cx.notify();
        }
    }

    /// 버튼 위에 지금 떠 있는 알림. 예제에서 확인할 때 쓴다.
    pub fn notice_text(&self) -> Option<(NoticeAnchor, SharedString)> {
        self.notice.clone().filter(|_| self.notice_tip.is_shown())
    }

    /// 돌아갈 구름이 있는지 알린다. 있으면 찾기 버튼이 강조된다.
    pub fn set_returning(&mut self, returning: bool, cx: &mut Context<Self>) {
        let mut look = self.look.get();
        if look.returning != returning {
            look.returning = returning;
            self.look.set(look);
            self.search.update(cx, |_, cx| cx.notify());
        }
    }

    /// 전환을 건너뛰고 호버 안내와 알림을 보이거나 감춘다 (캡처용).
    pub fn force_tips(&mut self, search: bool, notice: bool, cx: &mut Context<Self>) {
        self.search_tip.force(search);
        self.notice_tip.force(notice && self.notice.is_some());
        cx.notify();
    }

    /// 코드 입력 칸. 예제와 시험에서 글자를 넣어 볼 때 쓴다.
    pub fn code_field(&self) -> &Entity<TextField> {
        &self.code
    }

    /// 테마와 별명을 바꾼다.
    pub fn set_look(&mut self, theme: Theme, nickname: String, cx: &mut Context<Self>) {
        self.look.set(Look { theme, ..self.look.get() });
        self.nickname = nickname;
        self.code.update(cx, |c, cx| c.set_colors(field_colors(&theme), cx));
        cx.notify();
    }

    fn set_entry_focus(&mut self, focused: bool, cx: &mut Context<Self>) {
        if self.entry_scale.set(if focused { 1.012 } else { 1.0 }, Instant::now()) { cx.notify(); }
    }
}

impl Render for Home {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.look.get().theme;
        let st = Stage::fit(window.viewport_size(), layout::HOME_CLOUD_RECT);
        let now = Instant::now();
        let f = self.entry_scale.value(now);
        let mut running = self.entry_scale.running(now);
        for state in [&mut self.search_tip, &mut self.droplet_tip, &mut self.heard_tip, &mut self.notice_tip] {
            running |= state.advance(now);
        }
        if running {
            window.request_animation_frame();
        }
        // 버튼 위의 알림. 떠 있는 동안에는 그 버튼의 호버 안내를 감춘다 (css L313-316).
        let (find_style, hl_style) = (TipStyle::notice(&t), TipStyle::hl(&t));
        let join_style = find_style.place(Side::Above, Align::End, 18.0);
        let droplet_style = TipStyle::surface(&t).place(Side::Below, Align::End, 8.0);
        let notice_on = |anchor: NoticeAnchor| self.notice.as_ref().filter(|(at, _)| *at == anchor).map(|(_, text)| text.clone());
        let join_notice = notice_on(NoticeAnchor::Join).map(|text| tip(&self.notice_tip, &join_style, text, (52.0 * st.k * f, 60.0 * st.k * f), st.k, now).into_any_element());
        let find_notice = notice_on(NoticeAnchor::Find).map(|text| tip(&self.notice_tip, &find_style, text, (92.0 * st.k, 80.0 * st.k), st.k, now).into_any_element());
        let find_notifying = find_notice.is_some() && self.notice_tip.visibility(now) > 0.0;
        let search_tip = (!find_notifying).then(|| tip(&self.search_tip, &hl_style, "공개된 구름 찾기", (92.0 * st.k, 80.0 * st.k), st.k, now).into_any_element());
        let droplet_tip = tip(&self.droplet_tip, &droplet_style, "설정", (35.0, 49.0), 1.0, now).into_any_element();
        // 소리를 다듬을 때 쓰는 버튼이라 디버그 빌드에만 보인다.
        let heard = cfg!(debug_assertions).then(|| {
            let style = TipStyle::surface(&t).place(Side::Above, Align::Start, 8.0);
            let text = if cloudroom_core::soundcore::listening() { "눌러서 바꿔 듣기" } else { "설정에서 내 입력 소리 듣기를 켜야 들립니다" };
            div().id("heard").absolute().left(px(18.0)).bottom(px(18.0))
                .on_hover(tip::on_hover(cx, |this: &mut Self| &mut this.heard_tip))
                .child(self.heard.clone())
                .child(tip(&self.heard_tip, &style, text, HEARD, 1.0, now))
        });
        // 코드 입력 상자 안의 점을 상자 가운데 기준으로 f배 한다.
        let (ecx, ecy) = (ENTRY.x + ENTRY.w / 2.0, ENTRY.y + ENTRY.h / 2.0);
        let ex = |x: f32| st.x(ecx + (ENTRY.x + x - ecx) * f);
        let ey = |y: f32| st.y(ecy + (ENTRY.y + y - ecy) * f);
        let text = |v: &str, size: f32, color: Rgba| div().app_font().text_size(st.s(size)).text_color(color).child(v.to_owned());
        // 홈 배경 캔버스의 큰 구름. 작은 구름은 구름 띄우기 버튼이 그린다.
        let sky_layer = painted(move |_, window| paint_clouds(window, &t, st, &layout::HOME_BACKGROUND_CANVAS_CLOUDS)).absolute().size_full();
        let cloud = layout::CLOUD_ART_CLOUDS[0];
        let entry = div().absolute().left(ex(0.0)).top(ey(0.0)).w(st.s(ENTRY.w * f)).h(st.s(ENTRY.h * f)).rounded(st.s(18.0 * f)).bg(t.entry);
        // 안내 문구는 26px, 입력한 글자는 34px이다.
        let empty = self.code.read(cx).value(cx).is_empty();
        let code_size = if empty { 26.0 } else { 34.0 };
        // 브라우저는 안내 문구를 34px 글줄의 기준선에 맞추므로 조금 내려 그린다.
        let code_drop = if empty { 6.0 } else { 0.0 };
        let code = div().absolute().left(ex(18.0)).top(ey(10.0)).w(st.s(205.0 * f)).h(st.s(60.0 * f)).pt(st.s(code_drop * f)).flex().items_center()
            .app_font().text_size(st.s(code_size * f)).line_height(st.s(code_size * f * 1.2)).child(self.code.clone());
        // 참가 버튼: 커지지 않고 호버 때 배경과 아이콘 색만 바뀐다.
        let (hover_bg, hover_fg) = (t.enter_hover_bg, t.enter_hover_fg);
        let enter = div().id("enter").group("enter").absolute().left(ex(221.0)).top(ey(10.0)).w(st.s(52.0 * f)).h(st.s(60.0 * f))
            .centered().rounded(st.s(13.0 * f)).cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .on_click(cx.listener(|this, _, _, cx| {
                let text = this.code.read(cx).value(cx);
                cx.emit(HomeEvent::Join(text));
            }))
            .child(icon(Icon::Arrow, 32.0 * st.k * f, 32.0 * st.k * f, t.home_idle_fg).group_hover("enter", move |s| s.text_color(hover_fg)))
            .children(join_notice);
        div().size_full().relative().overflow_hidden().bg(t.sky)
            .child(sky_layer)
            .child(div().absolute().left(st.x(440.0)).top(st.y(108.0)).w(st.s(420.0)).flex().flex_col().items_center().gap(st.s(13.0))
                .child(text(format::greeting(clock_now().hour), 44.0, t.greeting).line_height(st.s(44.0)))
                .child(text(&format!("{} 님!", self.nickname), 44.0, t.greeting).line_height(st.s(44.0))))
            .child(div().absolute().left(st.x(layout::CLOUD_ART_LEFT + layout::CLOUD_ART_CLOUD_X)).top(st.y(layout::CLOUD_ART_TOP + cloud.y)).child(self.create.clone()))
            .child(div().absolute().left(st.x(470.0)).top(st.y(452.0)).h(st.s(60.0)).flex().items_center().child(text("구름 찾기", 40.0, t.hl_text)))
            .child(entry)
            .child(code)
            .child(enter)
            .child(div().id("find").absolute().left(st.x(759.0)).top(st.y(522.0))
                .on_hover(tip::on_hover(cx, |this: &mut Self| &mut this.search_tip))
                .child(self.search.clone())
                .children(search_tip)
                .children(find_notice))
            .child(droplet_corner().id("droplet")
                .on_hover(tip::on_hover(cx, |this: &mut Self| &mut this.droplet_tip))
                .child(self.settings.clone())
                .child(droplet_tip))
            .children(heard)
    }
}
