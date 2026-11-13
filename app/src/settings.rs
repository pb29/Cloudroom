//! 설정 화면의 틀: 가림막, 뒤집힌 구름, 왼쪽 탭, 스크롤되는 내용 영역, 버전, 닫기 물방울.
//! style.css의 .settings-* (L154-170, L227)와 main.js settingsMarkup / bindSettings를 옮겼다.
//! 탭의 내용은 `settings/` 아래의 다섯 화면이다. 설정 값(`Model`)을 받아 그리고, 바꿀 일은 `TabEvent`로 알린다.
use crate::emoji_picker::{EmojiPicker, PickerEvent};
use crate::font::AppFont;
use crate::home::Stage;
use crate::svgpath::{self, Seg};
use crate::theme::{rgba, Theme};
use crate::ui::button::{Button, ButtonSpec, Face};
use crate::ui::icon;
use crate::ui::style::{hover_progress, lerp_rgba, Unit};
use crate::ui::scroll::{ScrollArea, ScrollSpec};
use crate::ui::tip::{tip, Align, Side, TipState, TipStyle};
use crate::sky;
use cloudroom_logic::layout;
use cloudroom_logic::settings::Settings;
use cloudroom_logic::sounds::{Category, SoundCatalog};
use cloudroom_logic::startup::OutputDevice;
use gpui_kit::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::Instant;

pub mod account;
pub mod display;
pub mod notify;
mod rows;
pub mod sound;
pub mod system;

/// 드롭다운 선택지 (id, 보이는 이름).
pub type Choices = Vec<(SharedString, SharedString)>;

/// 탭 내용이 보는 값. 설정이 바뀔 때마다 새로 만들어 `SettingsPanel::set_model`로 넘긴다.
#[derive(Clone)]
pub struct Model {
    /// 지금 테마.
    pub theme: Theme,
    /// 설정 전체.
    pub settings: Settings,
    /// 출력 장치. 기본 장치는 넣지 않는다.
    pub devices: Choices,
    /// 키보드 소리 묶음.
    pub keyboard_packs: Choices,
    /// 마우스 소리 묶음.
    pub mouse_packs: Choices,
    /// 알림음.
    pub notifications: Choices,
    /// macOS인지. 몇몇 줄의 이름과 유무가 달라진다.
    pub is_mac: bool,
    /// 개발 빌드의 해시와 빌드 시각(초). 정식 빌드에서는 없다.
    pub build: Option<(SharedString, Option<u64>)>,
}

impl Model {
    /// 설정과 출력 장치, 소리 목록에서 만든다. 호스트(`Host::settings_model`)와 갤러리가 같이 쓴다.
    pub fn build(theme: Theme, settings: Settings, devices: &[OutputDevice], catalog: &SoundCatalog) -> Self {
        let pair = |(id, name): (String, String)| (SharedString::from(id), SharedString::from(name));
        Self {
            theme,
            settings,
            devices: devices.iter().map(|d| pair((d.id.clone(), d.name.clone()))).collect(),
            keyboard_packs: catalog.pack_choices(Category::Key).into_iter().map(pair).collect(),
            mouse_packs: catalog.pack_choices(Category::Mouse).into_iter().map(pair).collect(),
            notifications: catalog.notifications().iter().map(|n| pair((n.id.clone(), n.name.clone()))).collect(),
            is_mac: cfg!(target_os = "macos"),
            build: cloudroom_core::app_build().map(|b| (b.hash.into(), b.built_at)),
        }
    }

    /// 스피커 드롭다운의 선택지. 맨 앞은 기본 출력 장치다 (main.js L1798).
    pub fn device_choices(&self) -> Choices {
        std::iter::once(("".into(), "기본 출력 장치".into())).chain(self.devices.iter().cloned()).collect()
    }
}

/// 탭 내용이 알리는 일. 탭은 설정을 직접 고치지 않는다.
#[derive(Clone)]
pub enum TabEvent {
    /// 설정을 고친다. save가 거짓이면 슬라이더를 끄는 중이라 저장하지 않는다.
    Edit { apply: Rc<dyn Fn(&mut Settings)>, save: bool },
    /// 출력 장치 목록을 새로 읽는다.
    RefreshDevices,
    /// 알림음을 미리 듣는다.
    PreviewNotification(SharedString),
    /// 로그 폴더를 연다.
    OpenLogs,
    /// 설정 초기화를 묻는다.
    Reset,
    /// 프로필 이모지를 고른다. 설정 화면이 받아 고르는 창을 열고, 밖으로는 내보내지 않는다.
    PickEmoji,
    /// 별명을 바꾼다.
    ChangeNickname,
    /// 사용자명을 바꾼다.
    ChangeHandle,
    /// 로그아웃을 묻는다.
    Logout,
}

impl TabEvent {
    /// 고치고 저장한다.
    pub fn edit(apply: impl Fn(&mut Settings) + 'static) -> Self {
        Self::Edit { apply: Rc::new(apply), save: true }
    }

    /// 끄는 동안의 값. 저장은 놓을 때 한다.
    pub fn drag(apply: impl Fn(&mut Settings) + 'static) -> Self {
        Self::Edit { apply: Rc::new(apply), save: false }
    }
}

/// 설정의 탭. 순서는 왼쪽 메뉴와 같다 (main.js L1580).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SettingsTab {
    /// 소리.
    #[default]
    Sound,
    /// 디스플레이.
    Display,
    /// 알림.
    Notify,
    /// 시스템.
    System,
    /// 계정.
    Account,
}

impl SettingsTab {
    /// 메뉴 순서대로.
    pub const ALL: [Self; 5] = [Self::Sound, Self::Display, Self::Notify, Self::System, Self::Account];

    /// 메뉴에서의 순서.
    pub fn index(self) -> usize {
        self as usize
    }

    /// 메뉴 글자.
    pub fn label(self) -> &'static str {
        match self {
            Self::Sound => "소리",
            Self::Display => "디스플레이",
            Self::Notify => "알림",
            Self::System => "시스템",
            Self::Account => "계정",
        }
    }
}

/// 설정 화면이 알리는 일.
#[derive(Clone)]
pub enum SettingsEvent {
    /// 닫기 (물방울, 구름 밖 클릭, Esc).
    Close,
    /// 버전을 눌러 변경사항을 보려 함.
    OpenChangelog,
    /// 탭 내용에서 생긴 일.
    Tab(TabEvent),
}

/// 버전 글자 크기와 줄 높이 (css L227, line-height normal).
const VERSION_FONT: f32 = 14.0;
const VERSION_LINE: f32 = 17.0;
/// 개발 빌드 해시 줄의 글자 크기, 줄 높이, 버전 글자보다 위로 올라간 거리 (css L231: top 604, 버전은 624).
const BUILD_FONT: f32 = 13.0;
const BUILD_LINE: f32 = 16.0;
const BUILD_ABOVE: f32 = 20.0;
/// 탭 호버 배율과 시간 (css L506-507).
const TAB_HOVER: f32 = 1.04;
const TAB_MS: u64 = 140;
/// 3차 곡선 하나를 나누는 조각 수 (클릭 판정용 윤곽).
const FLATTEN_STEPS: usize = 12;

/// 구름 경로의 점을 무대 좌표로 옮긴다. viewBox 496x330을 1091x733으로 늘리고 좌우를 뒤집는다 (main.js L1582).
pub fn cloud_point(x: f32, y: f32) -> (f32, f32) {
    let r = layout::SETTINGS_CLOUD_RECT;
    let (vw, vh) = layout::SETTINGS_CLOUD_VIEWBOX;
    (r.x + (vw - x) * r.w / vw, r.y + y * r.h / vh)
}

fn cloud_segs() -> &'static [Seg] {
    static SEGS: OnceLock<Vec<Seg>> = OnceLock::new();
    SEGS.get_or_init(|| svgpath::parse(sky::CLOUD_PATH))
}

/// 설정 구름의 윤곽을 무대 좌표의 다각형으로 편다.
pub fn cloud_outline() -> &'static [(f32, f32)] {
    static OUTLINE: OnceLock<Vec<(f32, f32)>> = OnceLock::new();
    OUTLINE.get_or_init(|| {
        let mut out = Vec::new();
        let mut at = (0.0f32, 0.0f32);
        for seg in cloud_segs() {
            match *seg {
                Seg::Move(x, y) | Seg::Line(x, y) => {
                    at = (x, y);
                    out.push(cloud_point(x, y));
                }
                Seg::Cubic(v) => {
                    for i in 1..=FLATTEN_STEPS {
                        let t = i as f32 / FLATTEN_STEPS as f32;
                        let m = 1.0 - t;
                        let b = |p0: f32, p1: f32, p2: f32, p3: f32| m * m * m * p0 + 3.0 * m * m * t * p1 + 3.0 * m * t * t * p2 + t * t * t * p3;
                        out.push(cloud_point(b(at.0, v[0], v[2], v[4]), b(at.1, v[1], v[3], v[5])));
                    }
                    at = (v[4], v[5]);
                }
                Seg::Close => {}
            }
        }
        out
    })
}

/// 무대 좌표의 점이 설정 구름 안인지. 구름 밖 가림막을 누르면 닫히는 판정에 쓴다 (main.js L2820).
pub fn in_cloud(x: f32, y: f32) -> bool {
    let poly = cloud_outline();
    let mut inside = false;
    let mut j = poly.len().wrapping_sub(1);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[j]);
        if (a.1 > y) != (b.1 > y) && x < (b.0 - a.0) * (y - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// 구름을 그린다.
fn paint_cloud(window: &mut Window, st: Stage, color: Rgba) {
    let p = |x: f32, y: f32| {
        let (x, y) = cloud_point(x, y);
        point(st.x(x), st.y(y))
    };
    let mut b = PathBuilder::fill();
    for seg in cloud_segs() {
        match *seg {
            Seg::Move(x, y) => b.move_to(p(x, y)),
            Seg::Line(x, y) => b.line_to(p(x, y)),
            Seg::Cubic(v) => b.cubic_bezier_to(p(v[4], v[5]), p(v[0], v[1]), p(v[2], v[3])),
            Seg::Close => b.close(),
        }
    }
    if let Ok(path) = b.build() {
        window.paint_path(path, color);
    }
}

/// 탭 버튼과 내용이 함께 보는 모습.
#[derive(Clone, Copy)]
struct Look {
    theme: Theme,
    tab: SettingsTab,
}

/// 다섯 탭의 내용.
pub struct Tabs {
    pub sound: Entity<sound::SoundTab>,
    pub display: Entity<display::DisplayTab>,
    pub notify: Entity<notify::NotifyTab>,
    pub system: Entity<system::SystemTab>,
    pub account: Entity<account::AccountTab>,
}

/// 설정 화면. 소유 화면이 다른 화면 위에 그리고, `Close`를 받으면 버린다.
pub struct SettingsPanel {
    look: Rc<Cell<Look>>,
    contents: Tabs,
    tabs: Vec<Entity<Button>>,
    close: Entity<Button>,
    scroll: Entity<ScrollArea>,
    /// 열려 있는 이모지 고르는 창.
    picker: Option<Entity<EmojiPicker>>,
    /// 지금 쓰는 이모지. 고르는 창에서 표시한다.
    emoji: String,
    focus: FocusHandle,
    version_tip: TipState,
    version_hovered: bool,
    /// 개발 빌드의 해시 줄: 해시와 빌드 시각, 말풍선과 그 문구.
    build: Option<(SharedString, Option<u64>)>,
    build_tip: TipState,
    build_tip_text: SharedString,
    build_hovered: bool,
}

impl EventEmitter<SettingsEvent> for SettingsPanel {}

impl SettingsPanel {
    /// 설정 화면을 만들고 키보드 포커스를 가져온다.
    pub fn new(model: Model, tab: SettingsTab, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let theme = model.theme;
        let emoji = model.settings.emoji().to_owned();
        let build = model.build.clone();
        let look = Rc::new(Cell::new(Look { theme, tab }));
        let bodies: Rc<RefCell<[Option<AnyView>; 5]>> = Rc::default();
        let me = cx.weak_entity();

        let (tab_w, tab_h) = (layout::SETTINGS_TABS_BOX.1, layout::SETTINGS_TABS_BOX.2);
        let tabs = SettingsTab::ALL
            .into_iter()
            .map(|id| {
                let (l, me) = (look.clone(), me.clone());
                cx.new(|_| {
                    Button::new(ButtonSpec::centered(tab_w, tab_h, TAB_HOVER, TAB_MS, Unit::Stage), Rc::new(move |f: &Face, _, _| {
                        let Look { theme: t, tab } = l.get();
                        let soft = rgba(t.pal.hl_soft);
                        // 고른 탭은 강조색과 굵은 글씨, 나머지는 호버할 때만 옅은 강조색이 된다 (css L158-160, L512).
                        let (bg, fg, weight) = if tab == id {
                            (t.hl, t.on_accent, FontWeight::BOLD)
                        } else {
                            let v = hover_progress(f.scale, TAB_HOVER);
                            (lerp_rgba(Rgba { a: 0.0, ..soft }, soft, v), lerp_rgba(t.hl_text_soft, t.on_accent, v), FontWeight::NORMAL)
                        };
                        div().size_full().px(px(10.0 * f.u)).flex().items_center().rounded(px(9.0 * f.u)).bg(bg).text_color(fg)
                            .app_font().font_weight(weight).text_size(px(layout::SETTINGS_TAB_FONT * f.u)).line_height(px(layout::SETTINGS_TAB_FONT * f.u * 1.2))
                            .child(id.label()).into_any_element()
                    }))
                    .on_click(move |_, cx| {
                        let _ = me.update(cx, |this, cx| this.set_tab(id, cx));
                    })
                })
            })
            .collect();

        // 닫기 물방울. 홈의 설정 물방울과 같은 자리, 같은 크기다 (css L78).
        let (l, closer) = (look.clone(), me.clone());
        let close = cx.new(|_| {
            Button::new(ButtonSpec::centered(35.0, 49.0, 1.08, 140, Unit::Fixed), Rc::new(move |f: &Face, _, _| {
                let t = l.get().theme;
                // X는 호버하면 진해진다 (css L88).
                let x = if f.hovered { rgba(t.pal.hl_text_dark) } else { t.hl_text };
                icon::droplet(f.u, t.droplet, Some(x)).into_any_element()
            }))
            .on_click(move |_, cx| {
                let _ = closer.update(cx, |_, cx| cx.emit(SettingsEvent::Close));
            })
        });

        // 탭 내용은 스크롤 영역보다 나중에 만들어지므로 빈 채로 시작한다.
        let (l, b) = (look.clone(), bodies.clone());
        let content = Rc::new(move |_: &mut Window, _: &mut App| div().children(b.borrow()[l.get().tab.index()].clone()).into_any_element());
        let scroll = cx.new(|_| ScrollArea::new(ScrollSpec::SETTINGS, theme, content).with_fade(rgba(theme.pal.settings_cloud_fill)));

        // 드롭다운은 내용 영역을 기준으로 위로 열지 정한다.
        let clip = scroll.read(cx).viewport();
        let contents = Tabs {
            sound: cx.new(|cx| sound::SoundTab::new(model.clone(), clip.clone(), cx)),
            display: cx.new(|cx| display::DisplayTab::new(model.clone(), clip.clone(), cx)),
            notify: cx.new(|cx| notify::NotifyTab::new(model.clone(), cx)),
            system: cx.new(|cx| system::SystemTab::new(model.clone(), clip, cx)),
            account: cx.new(|cx| account::AccountTab::new(model, cx)),
        };
        fn forward<T: EventEmitter<TabEvent> + 'static>(tab: &Entity<T>, cx: &mut Context<SettingsPanel>) {
            cx.subscribe(tab, |_, _, event: &TabEvent, cx| cx.emit(SettingsEvent::Tab(event.clone()))).detach();
        }
        forward(&contents.sound, cx);
        forward(&contents.display, cx);
        forward(&contents.notify, cx);
        forward(&contents.system, cx);
        // 이모지 고르기는 이 화면이 맡는다.
        cx.subscribe(&contents.account, |this, _, event: &TabEvent, cx| match event {
            TabEvent::PickEmoji => this.open_emoji_picker(cx),
            other => cx.emit(SettingsEvent::Tab(other.clone())),
        })
        .detach();
        *bodies.borrow_mut() = [
            Some(contents.sound.clone().into()),
            Some(contents.display.clone().into()),
            Some(contents.notify.clone().into()),
            Some(contents.system.clone().into()),
            Some(contents.account.clone().into()),
        ];

        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self { look, contents, tabs, close, scroll, picker: None, emoji, focus, version_tip: TipState::hover(), version_hovered: false, build, build_tip: TipState::hover(), build_tip_text: SharedString::default(), build_hovered: false }
    }

    /// 키보드 포커스를 다시 가져온다. 갤러리가 위에 띄운 창을 닫은 뒤에 쓴다.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.focus, cx);
    }

    /// 키보드를 받는 곳. 위에 떴던 확인 창이 닫힌 뒤에 Esc가 다시 듣게 할 때 쓴다.
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// 지금 탭.
    pub fn tab(&self) -> SettingsTab {
        self.look.get().tab
    }

    /// 내용 스크롤 영역.
    pub fn scroll(&self) -> &Entity<ScrollArea> {
        &self.scroll
    }

    /// 탭 내용들. 갤러리가 드롭다운을 열어 볼 때 쓴다.
    pub fn contents(&self) -> &Tabs {
        &self.contents
    }

    /// 열려 있는 이모지 고르는 창.
    pub fn picker(&self) -> Option<&Entity<EmojiPicker>> {
        self.picker.as_ref()
    }

    /// 이모지 고르는 창을 연다 (main.js L2830). 고르면 설정을 고치는 일로 알리고 닫는다.
    pub fn open_emoji_picker(&mut self, cx: &mut Context<Self>) {
        if self.picker.is_some() {
            return;
        }
        let (theme, emoji) = (self.look.get().theme, self.emoji.clone());
        let picker = cx.new(|cx| EmojiPicker::new(theme, emoji, Unit::Stage, cx));
        cx.subscribe(&picker, |this, _, event: &PickerEvent, cx| {
            if let PickerEvent::Chosen(id) = event {
                let id = id.clone();
                cx.emit(SettingsEvent::Tab(TabEvent::edit(move |s| s.set_emoji(id.clone()))));
            }
            this.picker = None;
            cx.notify();
        })
        .detach();
        self.picker = Some(picker);
        cx.notify();
    }

    /// 탭을 바꾸고 내용을 맨 위로 되돌린다 (main.js L2751).
    pub fn set_tab(&mut self, tab: SettingsTab, cx: &mut Context<Self>) {
        let mut look = self.look.get();
        if look.tab == tab {
            return;
        }
        look.tab = tab;
        self.look.set(look);
        self.scroll.update(cx, |s, cx| s.reset(cx));
        cx.notify();
    }

    /// 새 설정과 테마를 탭 내용과 틀에 옮긴다.
    pub fn set_model(&mut self, model: Model, cx: &mut Context<Self>) {
        let theme = model.theme;
        let mut look = self.look.get();
        if look.theme.id != theme.id {
            look.theme = theme;
            self.look.set(look);
            self.scroll.update(cx, |s, cx| s.set_theme(theme, Some(rgba(theme.pal.settings_cloud_fill)), cx));
            for tab in self.tabs.iter().chain([&self.close]) {
                tab.update(cx, |_, cx| cx.notify());
            }
        }
        self.emoji = model.settings.emoji().to_owned();
        self.build = model.build.clone();
        if let Some(picker) = &self.picker {
            picker.update(cx, |p, cx| p.set_look(theme, model.settings.emoji().to_owned(), cx));
        }
        let c = &self.contents;
        c.sound.update(cx, |t, cx| t.set_model(model.clone(), cx));
        c.display.update(cx, |t, cx| t.set_model(model.clone(), cx));
        c.notify.update(cx, |t, cx| t.set_model(model.clone(), cx));
        c.system.update(cx, |t, cx| t.set_model(model.clone(), cx));
        c.account.update(cx, |t, cx| t.set_model(model, cx));
        cx.notify();
    }
}

impl Render for SettingsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.look.get().theme;
        let st = Stage::fit(window.viewport_size());
        let now = Instant::now();
        self.version_tip.tick(now);
        self.build_tip.tick(now);
        if self.version_tip.running(now) || self.build_tip.running(now) {
            window.request_animation_frame();
        }
        let fill = rgba(t.pal.settings_cloud_fill);
        let cloud = canvas(|_, _, _| (), move |_, _, window, _| paint_cloud(window, st, fill)).absolute().top_0().left_0().size_full();

        let (tabs_left, _, _) = layout::SETTINGS_TABS_BOX;
        let content = layout::SETTINGS_CONTENT_RECT;
        let (v_left, v_top, v_w) = layout::VERSION_BOX;
        let version_color = if self.version_hovered { t.hl_text } else { rgba(t.pal.muted_note) };
        let tip_style = TipStyle::hl(&t).place(Side::Above, Align::End, 8.0).font(15.0);
        let version_tip = tip(
            &self.version_tip,
            &tip_style,
            "변경사항 확인",
            (v_w * st.k, VERSION_LINE * st.k),
            st.k,
            now,
        );
        let version = div()
            .id("version")
            .absolute()
            .left(st.x(v_left))
            .top(st.y(v_top))
            .w(st.s(v_w))
            .h(st.s(VERSION_LINE))
            .flex()
            .justify_end()
            .items_center()
            .cursor_pointer()
            .app_font()
            .text_size(st.s(VERSION_FONT))
            .line_height(st.s(VERSION_LINE))
            .text_color(version_color)
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.version_hovered = *hovered;
                this.version_tip.set_visible(*hovered, Instant::now());
                cx.notify();
            }))
            .on_click(cx.listener(|_, _, _, cx| cx.emit(SettingsEvent::OpenChangelog)))
            .child(env!("CARGO_PKG_VERSION"))
            .child(version_tip);

        // 개발 빌드에서는 버전 위에 해시를 적는다. 커서를 올리면 언제 빌드했는지 보인다 (css L231-236).
        let build = self.build.clone().map(|(hash, _)| {
            let style = TipStyle::hl(&t).place(Side::Above, Align::End, 6.0).font(15.0).pre();
            let bubble = (!self.build_tip_text.is_empty()).then(|| tip(&self.build_tip, &style, self.build_tip_text.clone(), (v_w * st.k, BUILD_LINE * st.k), st.k, now));
            div()
                .id("build-hash")
                .absolute()
                .left(st.x(v_left))
                .top(st.y(v_top - BUILD_ABOVE))
                .w(st.s(v_w))
                .h(st.s(BUILD_LINE))
                .flex()
                .justify_end()
                .items_center()
                .app_font()
                .text_size(st.s(BUILD_FONT))
                .line_height(st.s(BUILD_LINE))
                .text_color(if self.build_hovered { t.hl_text } else { rgba(t.pal.muted_note) })
                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                    this.build_hovered = *hovered;
                    if *hovered {
                        this.build_tip_text = crate::overlay::build_tip(this.build.as_ref().and_then(|b| b.1)).into();
                    }
                    this.build_tip.set_visible(*hovered, Instant::now());
                    cx.notify();
                }))
                .child(hash)
                .children(bubble)
        });

        let mut root = div()
            .id("settings")
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .overflow_hidden()
            .bg(rgba(t.pal.scrim_settings))
            // 뒤 화면이 호버·클릭을 받지 못하게 막는다.
            .occlude()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    // 이모지 고르는 창이 열려 있으면 그것만 닫는다 (main.js L2194).
                    if this.picker.take().is_some() {
                        cx.notify();
                    } else {
                        cx.emit(SettingsEvent::Close);
                    }
                    cx.stop_propagation();
                }
            }))
            // 구름 밖 가림막을 누르면 닫는다. 구름 안의 빈 곳은 닫지 않는다.
            .on_mouse_down(MouseButton::Left, cx.listener(move |_, ev: &MouseDownEvent, _, cx| {
                let (x, y) = ((f32::from(ev.position.x) - st.ox) / st.k, (f32::from(ev.position.y) - st.oy) / st.k);
                if !in_cloud(x, y) {
                    cx.emit(SettingsEvent::Close);
                }
            }))
            .child(cloud);
        // 탭은 첫 탭 자리에서 아래로 쌓는다. 간격은 원본의 top 차이(46)에서 버튼 높이를 뺀 값이다.
        let tops = layout::SETTINGS_TAB_TOPS;
        let tab_gap = tops[1] - tops[0] - layout::SETTINGS_TABS_BOX.2;
        root = root.child(div().absolute().left(st.x(tabs_left)).top(st.y(tops[0])).flex().flex_col().gap(st.s(tab_gap)).children(self.tabs.iter().cloned()));
        root.child(div().absolute().left(st.x(content.x)).top(st.y(content.y)).w(st.s(content.w)).h(st.s(content.h)).child(self.scroll.clone()))
            .children(build)
            .child(version)
            // 고르는 창은 구름을 덮고, 닫기 물방울은 그 위에 남는다.
            .children(self.picker.clone())
            .child(div().absolute().right(px(18.0)).top(px(16.0 + crate::chrome::height())).child(self.close.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::{cloud_outline, cloud_point, in_cloud, SettingsTab};
    use cloudroom_logic::layout;

    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-3, "{a} != {b}");
    }

    #[core::prelude::v1::test]
    fn cloud_is_stretched_and_mirrored() {
        // viewBox의 왼쪽 위는 구름 상자의 오른쪽 위로 간다.
        let (x, y) = cloud_point(0.0, 0.0);
        near(x, 15.0 + 1091.0);
        near(y, -35.0);
        let (x, y) = cloud_point(496.0, 330.0);
        near(x, 15.0);
        near(y, -35.0 + 733.0);
    }

    #[core::prelude::v1::test]
    fn controls_sit_inside_the_cloud() {
        assert!(cloud_outline().len() > 50);
        let c = layout::SETTINGS_CONTENT_RECT;
        // 내용 영역 가운데와 탭, 버전 글자는 구름 안이다.
        assert!(in_cloud(c.x + c.w / 2.0, c.y + c.h / 2.0));
        for top in layout::SETTINGS_TAB_TOPS {
            assert!(in_cloud(layout::SETTINGS_TABS_BOX.0 + 10.0, top + 18.0));
        }
        assert!(in_cloud(layout::VERSION_BOX.0 + layout::VERSION_BOX.2 - 5.0, layout::VERSION_BOX.1 + 8.0));
    }

    #[core::prelude::v1::test]
    fn corners_of_the_stage_are_outside() {
        assert!(!in_cloud(5.0, 5.0));
        assert!(!in_cloud(5.0, 400.0));
        // 닫기 물방울 근처(오른쪽 위)도 구름 밖이다.
        assert!(!in_cloud(915.0, 40.0));
    }

    #[core::prelude::v1::test]
    fn tabs_keep_menu_order() {
        let labels: Vec<_> = SettingsTab::ALL.iter().map(|t| t.label()).collect();
        assert_eq!(labels, ["소리", "디스플레이", "알림", "시스템", "계정"]);
        assert_eq!(SettingsTab::Account.index(), 4);
        assert_eq!(SettingsTab::default(), SettingsTab::Sound);
    }
}
