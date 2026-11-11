//! 구름 채팅: 메시지 목록, 입력 칸, 보내기 버튼, "진정하세요" 말풍선, 링크 안내.
//! main.js의 chatPanelMarkup / receiveChat / autosizeChatInput / showLinkTip과 style.css L338-416을 옮겼다.
//! 채팅 상태(`Model`)를 받아 그리고, 바꿀 일은 `ChatEvent`로 알린다. 크기는 창 배율과 상관없이 고정 px이고 글자 배율만 따른다.
use super::cloud;
use super::profile::local_time;
use crate::emoji;
use crate::home::FONT;
use crate::theme::{box_shadow, rgba, Theme};
use crate::ui::anim::{Easing, Transition};
use crate::ui::button::{Button, ButtonSpec, Face, Unit};
use crate::ui::field::{ChatField, FieldColors, FieldEvent};
use crate::ui::icon::{icon, Icon};
use crate::ui::scroll::{ScrollArea, ScrollSpec};
use crate::ui::style::{lerp_rgba, measure};
use cloudroom_logic::chat::{self, ChatState, MessageKind};
use cloudroom_logic::chat_rules::{self, fit_chat_nick, is_draft_empty, CHAT_MAX_LEN};
use cloudroom_logic::layout;
use cloudroom_logic::links::Segment;
use gpui_kit::*;
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// 머리글: 이모지, 별명, 시각.
#[derive(Clone, Debug, PartialEq)]
pub struct Head {
    pub emoji: String,
    pub nick: String,
    pub time: SharedString,
}

/// 채팅 한 줄.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    /// 위에 "읽지 않은 메시지" 구분선을 그릴지.
    pub divider: bool,
    /// 머리글. 앞 줄에 이어지는 줄에는 없다.
    pub head: Option<Head>,
    /// 내용.
    pub text: SharedString,
    /// 내용 안의 링크 자리 (바이트).
    pub links: Vec<Range<usize>>,
}

/// 채팅 기록에서 지금 그릴 줄을 만든다. 시각은 offset_seconds만큼 옮긴 지역 시각으로 적는다 (chatListMarkup, main.js L1000).
pub fn lines(chat: &ChatState, my_slot: i64, now_ms: i64, use_24h: bool, offset_seconds: i64) -> Vec<Line> {
    let to_local = |ms: i64| local_time(ms.div_euclid(1000), offset_seconds);
    let now = to_local(now_ms);
    chat.list_view(my_slot, &now, use_24h, &to_local)
        .into_iter()
        .map(|view| {
            let (head, divider, segments) = match view.kind {
                MessageKind::Continuation { segments } => (None, false, segments),
                MessageKind::Full { unread_divider, emoji, nick, time_text, segments } => (Some(Head { emoji, nick, time: time_text.into() }), unread_divider, segments),
            };
            let (mut text, mut links) = (String::new(), Vec::new());
            for segment in segments {
                match segment {
                    Segment::Text(t) => text.push_str(t),
                    Segment::Link(url) => {
                        links.push(text.len()..text.len() + url.len());
                        text.push_str(url);
                    }
                }
            }
            Line { divider, head, text: text.into(), links }
        })
        .collect()
}

/// 설정의 채팅 글자 배율(%)을 곱할 값으로 (chatScalePercent, main.js L344).
pub fn zoom(saved: u32) -> f32 {
    if saved == 0 { 1.0 } else { (saved as f32).clamp(layout::CHAT_SCALE_MIN, layout::CHAT_SCALE_MAX) / 100.0 }
}

/// 채팅 화면이 보는 값.
#[derive(Clone)]
pub struct Model {
    /// 그릴 줄.
    pub lines: Rc<Vec<Line>>,
    /// 줄이 바뀔 때마다 달라지는 번호. 줄을 하나하나 견주지 않으려고 둔다.
    pub rev: u64,
    /// 글자 배율.
    pub zoom: f32,
    /// 위로 올리면 더 그릴 이전 기록이 있는지.
    pub has_older: bool,
    /// 읽지 않은 메시지가 있는지.
    pub has_unread: bool,
    /// "진정하세요" 말풍선이 떠 있는지와 그 글.
    pub calm_on: bool,
    pub calm_text: String,
    /// 전송이 막혀 있는 동안인지.
    pub cooldown: bool,
}

impl Model {
    /// 채팅이 없는 처음 상태.
    pub fn empty() -> Self {
        Self { lines: Rc::new(Vec::new()), rev: 0, zoom: 1.0, has_older: false, has_unread: false, calm_on: false, calm_text: String::new(), cooldown: false }
    }

    /// 채팅 기록에서 바로 만든다. 호스트 없이 쓰는 갤러리용이다.
    pub fn from_state(chat: &ChatState, my_slot: i64, now_ms: i64, offset_seconds: i64, rev: u64) -> Self {
        Self { lines: Rc::new(lines(chat, my_slot, now_ms, false, offset_seconds)), rev, has_older: chat.shown() < chat.log().len(), has_unread: chat.has_unread(), ..Self::empty() }
    }

    /// 다시 그릴 만큼 달라졌는지.
    pub fn same(&self, other: &Self) -> bool {
        (self.rev, self.zoom, self.has_older, self.has_unread, self.calm_on, self.cooldown) == (other.rev, other.zoom, other.has_older, other.has_unread, other.calm_on, other.cooldown)
            && self.calm_text == other.calm_text
            && self.lines.len() == other.lines.len()
    }
}

/// 채팅 화면이 알리는 일.
#[derive(Clone, Debug, PartialEq)]
pub enum ChatEvent {
    /// 입력 칸의 글이 바뀌었다.
    Draft(String),
    /// 이 글을 보내려 한다. 보내도 되는지는 받는 쪽이 정한다.
    Send(String),
    /// 사용자가 맨 아래를 보고 있다. 읽지 않음 표시를 지워도 된다.
    Seen,
    /// 맨 위 가까이 올렸다. 이전 기록을 더 그려 달라.
    Older,
    /// 링크를 눌렀다.
    OpenLink(String),
}

/// 입력 칸의 좌우 바깥 여백, 아래 여백, 목록과의 간격 (css L339, L363).
const COMPOSE_LEFT: f32 = 5.0;
const COMPOSE_RIGHT: f32 = 6.0;
const COMPOSE_BOTTOM: f32 = 4.0;
/// 입력 칸의 안쪽 여백: 좌우 17, 버튼이 안에 있을 때의 오른쪽 36 (css L366, L398).
const INPUT_PAD: f32 = 17.0;
const INPUT_PAD_SEND: f32 = 36.0;
/// 입력 칸의 글자 크기 (css L366).
const INPUT_FONT: f32 = 17.0;
/// 보내기 버튼의 크기와 자리. 두 줄부터는 입력 칸 아래로 내려간다 (css L379, L385).
const SEND: f32 = 30.0;
const SEND_RIGHT: f32 = 12.0;
const SEND_BOTTOM: f32 = 10.0;
const SEND_BOTTOM_MULTI: f32 = -34.0;
/// 보내기 버튼이 흔들리는 시간 (css L412).
const SHAKE_MS: f32 = 420.0;
/// 이만큼 위로 올리면 이전 기록을 더 그린다 (main.js L2024).
const OLDER_AT: f32 = 60.0;
/// "링크 연결" 안내의 높이와, 링크나 패널 가장자리와의 간격 (css L373, main.js L1234).
const LINK_TIP_H: f32 = 32.0;
const LINK_TIP_GAP: f32 = 6.0;
const LINK_TIP_EDGE: f32 = 4.0;
const LINK_TIP: &str = "링크 연결";

/// 보내기 버튼이 흔들릴 때의 가로 이동 (chat-shake, css L411). 구간마다 ease로 움직인다.
pub fn shake_dx(elapsed_ms: f32) -> f32 {
    const KEYS: [(f32, f32); 8] = [(0.0, 0.0), (0.15, -7.0), (0.3, 7.0), (0.45, -5.0), (0.6, 5.0), (0.75, -3.0), (0.9, 3.0), (1.0, 0.0)];
    let p = elapsed_ms / SHAKE_MS;
    if !(0.0..1.0).contains(&p) {
        return 0.0;
    }
    KEYS.windows(2).find(|w| p <= w[1].0).map_or(0.0, |w| w[0].1 + (w[1].1 - w[0].1) * Easing::EASE.at((p - w[0].0) / (w[1].0 - w[0].0)))
}

/// "링크 연결" 안내의 왼쪽 위 자리. 링크 위 가운데에 두되 패널 밖으로 나가지 않고, 위에 자리가 없으면 아래에 둔다 (showLinkTip, main.js L1224).
/// link는 패널 안에서 잰 링크의 (x, y, w, h)다.
pub fn link_tip_place(link: (f32, f32, f32, f32), tip_w: f32, panel_w: f32) -> (f32, f32) {
    let left = (link.0 + link.2 / 2.0 - tip_w / 2.0).min(panel_w - tip_w - LINK_TIP_EDGE).max(LINK_TIP_EDGE);
    let above = link.1 - LINK_TIP_H - LINK_TIP_GAP;
    (left, if above < LINK_TIP_EDGE { link.1 + link.3 + LINK_TIP_GAP } else { above })
}

/// 글이 너비 width의 입력 칸에서 몇 줄이 되는지.
fn wrapped_rows(window: &Window, text: &str, width: f32) -> i32 {
    if text.is_empty() {
        return 1;
    }
    let run = TextRun { len: text.len(), font: Font { family: FONT.into(), ..Font::default() }, color: black(), background_color: None, underline: None, strikethrough: None };
    match window.text_system().shape_text(text.to_owned().into(), px(INPUT_FONT), &[run], Some(px(width.max(1.0))), None) {
        Ok(lines) => lines.iter().map(|line| line.wrap_boundaries().len() as i32 + 1).sum(),
        Err(_) => text.split('\n').count() as i32,
    }
}

/// 링크가 차지하는 사각형(창 좌표). 여러 줄에 걸치면 글 전체의 폭을 쓴다.
fn link_rect(layout: &TextLayout, range: &Range<usize>) -> Option<Bounds<Pixels>> {
    let (a, b) = (layout.position_for_index(range.start)?, layout.position_for_index(range.end)?);
    let line = layout.line_height();
    Some(if a.y == b.y {
        Bounds::from_corners(a, point(b.x, b.y + line))
    } else {
        let all = layout.bounds();
        Bounds::from_corners(point(all.left(), a.y), point(all.right(), b.y + line))
    })
}

/// 입력 칸의 색. 글자는 강조색 위의 색이고 다크 테마에서는 강조 글자색이다 (css L366, L375, L451).
fn field_colors(t: &Theme) -> FieldColors {
    let text = if t.pal.dark { t.hl_text } else { t.on_accent };
    FieldColors { text: text.into(), placeholder: Rgba { a: 0.85, ..text }.into(), caret: text.into(), selection: Rgba { a: 0.3, ..text }.into() }
}

/// 보내기 버튼이 그릴 때 보는 값.
#[derive(Clone, Copy)]
struct SendLook {
    theme: Theme,
    /// 입력 칸 아래로 내려간 정도 (0..1).
    multi: f32,
    /// 보낼 글이 없거나 전송이 막혀 흐린지.
    dim: bool,
}

/// 다음에 그린 뒤 맞출 스크롤 위치.
#[derive(Clone, Copy, PartialEq)]
enum Pending {
    /// 읽지 않은 구분선이 위에서 20% 자리에 올 때까지만 내린다.
    Marker,
    /// 이전 기록을 더 그린 뒤에도 맨 아래에서 이만큼 떨어져 있게 한다.
    FromBottom(f32),
}

/// 포인터가 올라가 있는 링크.
#[derive(Clone, Copy, PartialEq)]
struct Hover {
    line: usize,
    link: usize,
}

/// 채팅 화면.
pub struct ChatPanel {
    theme: Theme,
    model: Model,
    scroll: Entity<ScrollArea>,
    handle: ScrollHandle,
    view: Rc<Cell<Bounds<Pixels>>>,
    field: Entity<ChatField>,
    send: Entity<Button>,
    look: Rc<Cell<SendLook>>,
    /// 패널의 폭(px). 그릴 때 정해진다.
    width: f32,
    multi: bool,
    /// 보내기 버튼이 입력 칸 아래로 내려간 정도.
    anchor: Transition,
    /// 입력 중에 입력 칸이 아주 조금 커지는 배율 (css L365).
    focus: Transition,
    shake_at: Option<Instant>,
    /// 말풍선의 배율과 투명도, 마지막으로 보인 글.
    calm: Transition,
    calm_alpha: Transition,
    calm_text: String,
    /// 맨 아래에 붙어 있는지. 붙어 있으면 내용이나 창 크기가 바뀌어도 맨 아래를 지킨다 (chatScrollState.stick).
    stick: bool,
    /// 마지막으로 본 스크롤 위치. 달라졌으면 스크롤된 것이다.
    seen_top: f32,
    /// 이때까지의 스크롤은 사용자가 한 것으로 보지 않는다 (chatSuppressUntil).
    suppress_until: Instant,
    pending: Option<Pending>,
    marker_armed: bool,
    loading_older: bool,
    /// 읽지 않은 구분선의 창 좌표 y. 그릴 때마다 다시 잰다.
    marker_y: Rc<Cell<Option<f32>>>,
    hover: Option<Hover>,
    /// 링크 안내의 투명도와, 안내가 붙은 링크의 사각형(패널 안 좌표).
    link_tip: Transition,
    tip_link: (f32, f32, f32, f32),
    /// 지난번에 그린 링크 줄의 글 배치. 갤러리가 링크 안내를 띄울 때 쓴다.
    link_layouts: Vec<(usize, TextLayout)>,
    forced_hover: Option<Hover>,
    forced_scrolled: bool,
}

impl EventEmitter<ChatEvent> for ChatPanel {}

impl ChatPanel {
    pub fn new(theme: Theme, model: Model, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let me = cx.weak_entity();
        let owner = me.clone();
        let content = Rc::new(move |window: &mut Window, cx: &mut App| owner.update(cx, |this, cx| this.content(window, cx)).unwrap_or_else(|_| div().into_any_element()));
        let scroll = cx.new(|_| ScrollArea::new(ScrollSpec::plain(Unit::Fixed), theme, content).without_bar());
        let (handle, view) = (scroll.read(cx).handle(), scroll.read(cx).viewport());

        let field = cx.new(|cx| ChatField::new("메시지 입력...", CHAT_MAX_LEN, window, cx));
        field.update(cx, |f, cx| f.set_colors(field_colors(&theme), cx));
        cx.subscribe(&field, |this, _, event: &FieldEvent, cx| match event {
            FieldEvent::Changed(text) => {
                cx.emit(ChatEvent::Draft(text.clone()));
                cx.notify();
            }
            FieldEvent::Submit => this.submit(cx),
            FieldEvent::Focused | FieldEvent::Blurred => {
                this.focus.set(if *event == FieldEvent::Focused { 1.012 } else { 1.0 }, Instant::now());
                cx.notify();
            }
        })
        .detach();

        let look = Rc::new(Cell::new(SendLook { theme, multi: 0.0, dim: true }));
        let l = look.clone();
        let presser = me.clone();
        let send = cx.new(|_| {
            Button::new(
                ButtonSpec::centered(SEND, SEND, 1.08, 140, Unit::Fixed),
                Rc::new(move |f: &Face, _, _| {
                    let look = l.get();
                    let t = look.theme;
                    // 입력 칸 밖으로 나가면 강조색 바탕으로 바뀐다 (css L386).
                    let (bg, fg) = (lerp_rgba(t.surface, t.hl, look.multi), lerp_rgba(t.hl_text, t.on_accent, look.multi));
                    div().size_full().flex().items_center().justify_center().rounded_full().bg(bg).opacity(if look.dim { 0.55 } else { 1.0 }).child(icon(Icon::Send, 18.0 * f.u, 18.0 * f.u, fg)).into_any_element()
                }),
            )
            .on_click(move |window, cx| {
                // 눌러도 입력 칸의 포커스는 그대로 둔다 (main.js L2055).
                let _ = presser.update(cx, |this, cx| {
                    this.submit(cx);
                    this.field.update(cx, |f, cx| f.focus(window, cx));
                });
            })
        });

        let now = Instant::now();
        Self {
            theme,
            model,
            scroll,
            handle,
            view,
            field,
            send,
            look,
            width: layout::CHAT_MIN_WIDTH,
            multi: false,
            anchor: Transition::new(0.0, 240, Easing(0.22, 0.9, 0.3, 1.0)),
            focus: Transition::new(1.0, 150, Easing::EASE),
            shake_at: None,
            calm: Transition::new(0.05, 140, Easing::EASE),
            calm_alpha: Transition::new(0.0, 120, Easing::EASE),
            calm_text: String::new(),
            stick: true,
            seen_top: 0.0,
            suppress_until: now,
            pending: None,
            marker_armed: false,
            loading_older: false,
            marker_y: Rc::new(Cell::new(None)),
            hover: None,
            link_tip: Transition::new(0.0, 150, Easing::EASE),
            tip_link: (0.0, 0.0, 0.0, 0.0),
            link_layouts: Vec::new(),
            forced_hover: None,
            forced_scrolled: false,
        }
    }

    /// 입력 칸. 예제에서 글을 넣어 볼 때 쓴다.
    pub fn field(&self) -> &Entity<ChatField> {
        &self.field
    }

    fn scroll_top(&self) -> f32 {
        -f32::from(self.handle.offset().y)
    }

    fn max_scroll(&self) -> f32 {
        f32::from(self.handle.max_offset().y).max(0.0)
    }

    /// 맨 아래를 보고 있는지 (nearChatBottom, main.js L1077).
    pub fn at_bottom(&self) -> bool {
        chat::near_bottom(f64::from(self.max_scroll()), f64::from(self.scroll_top()), 0.0)
    }

    fn suppress(&mut self) {
        self.suppress_until = Instant::now() + Duration::from_millis(u64::from(chat::SCROLL_SUPPRESS_MS));
    }

    /// 새 채팅 상태와 테마를 받는다.
    pub fn set_model(&mut self, theme: Theme, model: Model, cx: &mut Context<Self>) {
        let now = Instant::now();
        let new_theme = theme.id != self.theme.id;
        if !new_theme && self.model.same(&model) {
            return;
        }
        if new_theme {
            self.theme = theme;
            self.scroll.update(cx, |s, cx| s.set_theme(theme, None, cx));
            self.field.update(cx, |f, cx| f.set_colors(field_colors(&theme), cx));
        }
        if model.calm_on {
            self.calm_text.clone_from(&model.calm_text);
        }
        if model.calm_on != self.model.calm_on {
            self.set_calm(model.calm_on, now);
        }
        if model.rev != self.model.rev {
            // 줄 번호가 달라지므로 링크 안내는 거둔다.
            self.set_hover(None, cx);
            // 이전 기록이 앞에 붙었으면 보던 자리를 지킨다 (showOlderChat, main.js L1013).
            if self.loading_older {
                self.loading_older = false;
                if model.lines.len() > self.model.lines.len() {
                    self.pending = Some(Pending::FromBottom(self.max_scroll() - self.scroll_top()));
                    self.stick = false;
                }
            }
        }
        self.model = model;
        cx.notify();
    }

    /// 말풍선을 띄우거나 거둔다. 튀어나올 때와 들어갈 때의 시간과 곡선이 다르다 (css L414-416).
    fn set_calm(&mut self, on: bool, now: Instant) {
        let (ms, easing, scale, alpha_ms) = if on { (420, Easing(0.3, 1.7, 0.5, 1.0), 1.0, 100) } else { (140, Easing(0.5, 0.0, 0.9, 0.6), 0.05, 120) };
        let mut calm = Transition::new(self.calm.value(now), ms, easing);
        calm.set(scale, now);
        let mut alpha = Transition::new(self.calm_alpha.value(now), alpha_ms, Easing::EASE);
        alpha.set(if on { 1.0 } else { 0.0 }, now);
        (self.calm, self.calm_alpha) = (calm, alpha);
    }

    /// 채팅 한 줄이 붙었다. 어디까지 내릴지 정한다 (receiveChat, main.js L1188-1197).
    pub fn received(&mut self, mine: bool, inactive: bool, cx: &mut Context<Self>) {
        // 구분선이 정말 있는지는 그린 뒤에 안다. 없으면 맨 아래로 내린다.
        match chat::scroll_after_receive(mine, self.at_bottom(), inactive, true) {
            chat::ScrollPlan::StickBottom => self.stick = true,
            chat::ScrollPlan::Keep => self.stick = false,
            chat::ScrollPlan::UpToUnreadMarker => {
                self.stick = false;
                self.pending = Some(Pending::Marker);
                self.marker_armed = false;
            }
        }
        self.suppress();
        cx.notify();
    }

    /// 구름에 들어와 기록을 새로 받았다. 맨 아래에서 시작하고 입력 칸에는 초안을 넣는다 (restoreChat, main.js L1202).
    pub fn restored(&mut self, draft: &str, window: &mut Window, cx: &mut Context<Self>) {
        (self.stick, self.pending, self.loading_older, self.shake_at) = (true, None, false, None);
        self.set_hover(None, cx);
        self.suppress();
        self.field.update(cx, |f, cx| f.set_value(draft, window, cx));
        cx.notify();
    }

    /// 입력 칸의 글을 바꿔 넣는다. 보내지 못한 글을 되돌릴 때 쓴다.
    pub fn set_input(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.field.update(cx, |f, cx| f.set_value(text, window, cx));
        cx.notify();
    }

    /// 보내기 버튼을 흔든다 (shakeChatSend, main.js L1975).
    pub fn shake(&mut self, cx: &mut Context<Self>) {
        self.shake_at = Some(Instant::now());
        cx.notify();
    }

    /// 서버가 전송을 막았다. 버튼을 흔들고, 입력 칸이 비어 있으면 마지막으로 보낸 글을 되살린다 (restoreBlockedChat, main.js L1983).
    pub fn blocked(&mut self, restore: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.shake(cx);
        if !restore.is_empty() && self.field.read(cx).value(cx).is_empty() {
            self.set_input(restore, window, cx);
            cx.emit(ChatEvent::Draft(restore.to_owned()));
        }
    }

    /// 맨 아래를 보고 있고 읽지 않은 메시지가 있으면 봤다고 알린다 (chatSeen, main.js L1107).
    pub fn check_seen(&mut self, cx: &mut Context<Self>) {
        if self.model.has_unread && self.at_bottom() {
            cx.emit(ChatEvent::Seen);
        }
    }

    /// 입력 칸의 글을 보내 달라고 알린다. 비우는 것은 보낸 뒤에 받는 쪽이 `set_input`으로 한다.
    fn submit(&mut self, cx: &mut Context<Self>) {
        let text = self.field.read(cx).value(cx);
        if !is_draft_empty(&text) {
            cx.emit(ChatEvent::Send(text));
        }
    }

    /// 포인터가 올라간 링크를 바꾼다. 안내는 링크마다 한 번만 자리를 잡고 커서를 따라가지 않는다 (showLinkTip, main.js L1224).
    fn set_hover(&mut self, hover: Option<(Hover, Bounds<Pixels>)>, cx: &mut Context<Self>) {
        if hover.map(|(h, _)| h) == self.hover {
            return;
        }
        let now = Instant::now();
        self.hover = hover.map(|(h, _)| h);
        if let Some((_, rect)) = hover {
            // 패널의 왼쪽 위는 목록 영역의 왼쪽 위와 같다.
            let origin = self.view.get().origin;
            let link = (f32::from(rect.origin.x - origin.x), f32::from(rect.origin.y - origin.y), f32::from(rect.size.width), f32::from(rect.size.height));
            self.tip_link = link;
        }
        self.link_tip.set(if self.hover.is_some() { 1.0 } else { 0.0 }, now);
        cx.notify();
    }

    /// 맨 위로 올린다 (갤러리 캡처용).
    pub fn scroll_to_top(&mut self, cx: &mut Context<Self>) {
        self.stick = false;
        self.handle.set_offset(point(px(0.0), px(0.0)));
        cx.notify();
    }

    /// 줄 line의 link번째 링크에 포인터가 올라간 것처럼 안내를 띄운다 (갤러리 캡처용). 한 번 그린 뒤에 자리를 잡는다.
    pub fn force_hover(&mut self, line: usize, link: usize, cx: &mut Context<Self>) {
        self.forced_hover = Some(Hover { line, link });
        cx.notify();
    }

    /// 전환을 모두 끝난 상태로 건너뛴다 (갤러리 캡처용).
    pub fn settle(&mut self, cx: &mut Context<Self>) {
        for t in [&mut self.anchor, &mut self.focus, &mut self.calm, &mut self.calm_alpha, &mut self.link_tip] {
            t.jump(t.target());
        }
        self.shake_at = None;
        cx.notify();
    }

    /// 읽지 않은 구분선이 위에서 20% 자리를 넘지 않게 내린다. 구분선이 없으면 맨 아래로 간다 (main.js L1193-1197).
    fn apply_marker(&mut self, cx: &mut Context<Self>) {
        if self.pending.take() != Some(Pending::Marker) {
            return;
        }
        let view = self.view.get();
        match self.marker_y.get() {
            Some(y) => {
                let (top, max) = (f64::from(self.scroll_top()), f64::from(self.max_scroll()));
                let marker_top = f64::from(y - f32::from(view.origin.y)) + top;
                let target = chat::limited_scroll_top(max, top, marker_top, f64::from(f32::from(view.size.height)));
                self.handle.set_offset(point(px(0.0), px(-(target as f32))));
            }
            None => self.stick = true,
        }
        self.suppress();
        cx.notify();
    }

    /// 스크롤 영역 안에 그릴 내용. 이전 기록이 앞에 붙은 첫 그림에서는 새 높이를 먼저 재서 보던 자리를 지킨다.
    fn content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(Pending::FromBottom(from_bottom)) = self.pending {
            self.pending = None;
            let view = self.view.get();
            if view.size.width > px(0.0) {
                let mut probe = self.list(true, window, cx);
                let content = probe.layout_as_root(size(AvailableSpace::Definite(view.size.width), AvailableSpace::MinContent), window, cx);
                let max = f32::from(content.height - view.size.height).max(0.0);
                let top = (max - from_bottom).clamp(0.0, max);
                self.handle.set_offset(point(px(0.0), px(-top)));
                self.seen_top = top;
            }
        }
        self.list(false, window, cx)
    }

    /// 메시지 목록 (css L351-362). probe이면 높이만 잴 것이라 누르거나 가리킬 수 없는 모양으로 만든다.
    fn list(&mut self, probe: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let (t, z) = (self.theme, self.model.zoom);
        let zp = |v: f32| px(v * z);
        let lines = self.model.lines.clone();
        let content_w = self.width - 38.0 * z;
        let me = cx.weak_entity();
        if !probe {
            self.marker_y.set(None);
            self.link_layouts.clear();
        }
        let mut items: Vec<AnyElement> = Vec::with_capacity(lines.len() + 1);
        for (i, line) in lines.iter().enumerate() {
            // 줄 사이는 14, 앞 줄에 이어지는 줄은 4만큼 띈다 (css L351, L356).
            let gap = |items: &Vec<AnyElement>, v: f32| if items.is_empty() { px(0.0) } else { zp(v) };
            if line.divider {
                let bar = || div().flex_1().h(zp(2.0)).rounded(zp(1.0)).bg(rgba(t.pal.hl_pale_2));
                let mut row = div().relative().flex_none().mt(gap(&items, 14.0)).h(zp(20.0)).flex().items_center().gap(zp(10.0)).whitespace_nowrap().font_weight(FontWeight::BOLD).text_size(zp(14.0)).line_height(zp(20.0)).child(bar()).child(chat::UNREAD_LABEL).child(bar());
                if !probe {
                    let marker = self.marker_y.clone();
                    row = row.child(canvas(move |b, _, _| marker.set(Some(f32::from(b.origin.y))), |_, _, _, _| ()).absolute().top_0().left_0().size_0());
                }
                items.push(row.into_any_element());
            }
            let mut message = div().flex_none().mt(gap(&items, if line.head.is_some() { 14.0 } else { 4.0 })).flex().flex_col();
            if let Some(head) = &line.head {
                // 별명은 시각을 뺀 자리에 맞춰 줄이고 끝에 ..을 붙인다 (fitChatNicks, main.js L1016).
                let room = content_w - 39.0 * z - measure(window, &head.time, 14.0 * z, FontWeight::NORMAL);
                let nick = fit_chat_nick(&head.nick, |s| measure(window, s, 15.0 * z, FontWeight::BOLD) <= room + 0.5);
                message = message.child(
                    div().h(zp(25.0)).mb(zp(2.0)).flex().items_center().gap(zp(7.0)).line_height(zp(20.0))
                        .child(emoji::emoji(&head.emoji, 25.0 * z))
                        .child(div().min_w_0().overflow_hidden().whitespace_nowrap().font_weight(FontWeight::BOLD).text_size(zp(15.0)).child(nick))
                        .child(div().flex_none().ml_auto().text_size(zp(14.0)).child(head.time.clone())),
                );
            }
            let body = div().text_size(zp(17.0)).line_height(zp(19.0));
            if probe || line.links.is_empty() {
                items.push(message.child(body.child(line.text.clone())).into_any_element());
                continue;
            }
            // 링크는 가리키면 밑줄이 생기고 누르면 열린다 (css L358-359).
            let hovered = self.hover.filter(|h| h.line == i).and_then(|h| line.links.get(h.link).cloned());
            let underline = HighlightStyle { underline: Some(UnderlineStyle { thickness: px(1.0), color: None, wavy: false }), ..Default::default() };
            let styled = StyledText::new(line.text.clone()).with_highlights(hovered.map(|range| (range, underline)));
            let text_layout = styled.layout().clone();
            self.link_layouts.push((i, text_layout.clone()));
            let urls: Vec<String> = line.links.iter().map(|r| line.text[r.clone()].to_owned()).collect();
            let (ranges, opener, pointer) = (line.links.clone(), me.clone(), me.clone());
            let text = InteractiveText::new(("chat-text", i), styled)
                .on_click(line.links.clone(), move |link, _, cx| {
                    let _ = opener.update(cx, |_, cx| cx.emit(ChatEvent::OpenLink(urls[link].clone())));
                })
                .on_hover(move |index, _, _, cx| {
                    let hover = index.and_then(|ix| ranges.iter().position(|r| r.contains(&ix))).and_then(|link| Some((Hover { line: i, link }, link_rect(&text_layout, &ranges[link])?)));
                    let _ = pointer.update(cx, |this, cx| this.set_hover(hover, cx));
                });
            let wrap = div().id(("chat-links", i)).on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered {
                    this.set_hover(None, cx);
                }
            }));
            items.push(message.child(body.child(wrap.child(text))).into_any_element());
        }
        div().w_full().flex().flex_col().pt(zp(24.0)).pr(zp(21.0)).pb(zp(24.0)).pl(zp(17.0)).font_family(FONT).font_weight(FontWeight::NORMAL).text_color(t.hl_text).children(items).into_any_element()
    }

    /// "진정하세요" 말풍선. 보내기 버튼의 가운데에서 튀어나온다 (css L414-416).
    fn calm_bubble(&self, now: Instant, window: &Window) -> Option<Div> {
        let (s, alpha) = (self.calm.value(now), self.calm_alpha.value(now));
        if alpha <= 0.001 {
            return None;
        }
        let t = self.theme;
        // 글자 34px, 줄 높이 1.35, 안쪽 여백 12x28. 변환 기준점은 버튼의 가운데(오른쪽에서 15, 아래로 39)다.
        let (w, h) = (measure(window, &self.calm_text, 34.0, FontWeight::EXTRA_BOLD) + 56.0, 34.0 * 1.35 + 24.0);
        let tail = div().absolute().right(px(10.0 * s)).bottom(px(-20.0 * s)).child(icon(Icon::CalmTail, 36.0 * s, 36.0 * s, t.hl));
        Some(
            div()
                .absolute()
                .right(px(15.0 * (1.0 - s)))
                .bottom(px(15.0 + 39.0 * s))
                .w(px(w * s))
                .h(px(h * s))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(28.0 * s))
                .bg(t.hl)
                .shadow(vec![box_shadow(t.pal.calm_bubble_shadow, s)])
                .opacity(alpha)
                .whitespace_nowrap()
                .font_family(FONT)
                .font_weight(FontWeight::EXTRA_BOLD)
                .text_size(px(34.0 * s))
                .line_height(px(34.0 * 1.35 * s))
                .text_color(t.on_accent)
                .child(tail)
                .child(self.calm_text.clone()),
        )
    }
}

impl Render for ChatPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = Instant::now();
        let t = self.theme;
        let v = window.viewport_size();
        let stage = layout::Stage::fit(f32::from(v.width), f32::from(v.height));
        let p = layout::SessionLayout::compute(f32::from(v.width), f32::from(v.height)).chat_rect(&stage);
        self.width = p.w;

        // 갤러리가 청한 링크 안내는 지난번에 그린 글 배치로 자리를 잡는다.
        if let Some(hover) = self.forced_hover
            && let Some((_, text_layout)) = self.link_layouts.iter().find(|(line, _)| *line == hover.line)
            && let Some(range) = self.model.lines.get(hover.line).and_then(|l| l.links.get(hover.link))
            && let Some(rect) = link_rect(text_layout, range)
        {
            let view = self.view.get();
            if !self.forced_scrolled && (rect.top() < view.top() + px(30.0) || rect.bottom() > view.bottom() - px(30.0)) {
                // 링크가 보이지 않으면 가운데로 옮기고, 다음에 그릴 때 자리를 잡는다.
                self.forced_scrolled = true;
                let top = (self.scroll_top() + f32::from(rect.center().y - view.center().y)).clamp(0.0, self.max_scroll());
                self.handle.set_offset(point(px(0.0), px(-top)));
                (self.stick, self.seen_top) = (false, top);
            } else {
                (self.forced_hover, self.forced_scrolled) = (None, false);
                self.set_hover(Some((hover, rect)), cx);
            }
        }

        // 스크롤 위치가 달라졌으면 붙어 있는지를 다시 정하고, 사용자가 한 것이면 읽음과 이전 기록을 살핀다 (main.js L2021-2025).
        let (top, max) = (self.scroll_top(), self.max_scroll());
        if (top - self.seen_top).abs() > 0.01 {
            self.seen_top = top;
            self.stick = chat::near_bottom(f64::from(max), f64::from(top), 0.0);
            if self.forced_hover.is_none() {
                self.set_hover(None, cx);
            }
            if now >= self.suppress_until {
                self.check_seen(cx);
            }
            if top < OLDER_AT && self.model.has_older && !self.loading_older && self.pending.is_none() {
                self.loading_older = true;
                cx.emit(ChatEvent::Older);
            }
        }
        if self.stick {
            self.handle.scroll_to_bottom();
        }
        if self.pending == Some(Pending::Marker) && !self.marker_armed {
            self.marker_armed = true;
            cx.on_next_frame(window, |this, _, cx| this.apply_marker(cx));
        }

        // 버튼이 안에 있는 폭에서 두 줄이 넘으면 버튼이 아래로 나가고 글이 폭을 다 쓴다. 늘 좁은 폭으로 재므로 오락가락하지 않는다 (autosizeChatInput, main.js L1264).
        let value = self.field.read(cx).value(cx);
        let wide = p.w - COMPOSE_LEFT - COMPOSE_RIGHT - 2.0 * INPUT_PAD;
        let multi = wrapped_rows(window, &value, wide - (INPUT_PAD_SEND - INPUT_PAD)) > 1;
        if multi != self.multi {
            self.multi = multi;
            self.anchor.set(if multi { 1.0 } else { 0.0 }, now);
        }
        let rows = if multi { wrapped_rows(window, &value, wide) } else { 1 };
        let input_h = chat_rules::height_for_lines(rows) as f32;
        let down = self.anchor.value(now);
        self.look.set(SendLook { theme: t, multi: down, dim: is_draft_empty(&value) || self.model.cooldown });

        let shake = self.shake_at.map_or(0.0, |at| shake_dx(now.saturating_duration_since(at).as_secs_f32() * 1000.0));
        if self.shake_at.is_some_and(|at| now.saturating_duration_since(at).as_secs_f32() * 1000.0 >= SHAKE_MS) {
            self.shake_at = None;
        }
        if self.shake_at.is_some() || self.forced_hover.is_some() || [&self.anchor, &self.focus, &self.calm, &self.calm_alpha, &self.link_tip].into_iter().any(|x| x.running(now)) {
            window.request_animation_frame();
        }

        // 목록의 가장자리 페이드는 그 높이의 구름 색으로 덮는다.
        let design_y = |y: f32| (y - stage.oy) / stage.k;
        let list_bottom = p.y + p.h - layout::CHAT_AREA_INPUT_GAP - input_h;
        let fades = (cloud::color_at(&t, design_y(p.y)), cloud::color_at(&t, design_y(list_bottom)));
        self.scroll.update(cx, |s, _| s.set_fades(fades.0, fades.1));

        let list = div()
            .id("chat-area")
            .flex_1()
            .min_h_0()
            // 맨 아래에서 더 굴려도 읽은 것으로 친다 (main.js L2026).
            .on_scroll(cx.listener(|this, _, _, cx| this.check_seen(cx)))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered {
                    this.set_hover(None, cx);
                }
            }))
            .child(self.scroll.clone());

        // 입력 중에는 바탕만 아주 조금 커진다. 글자는 그대로 둔다.
        let grow = self.focus.value(now) - 1.0;
        let (dx, dy) = (grow * (p.w - COMPOSE_LEFT - COMPOSE_RIGHT) / 2.0, grow * input_h / 2.0);
        let compose = div()
            .id("chat-compose")
            .relative()
            .flex_none()
            .mt(px(layout::CHAT_AREA_INPUT_GAP - COMPOSE_BOTTOM))
            .ml(px(COMPOSE_LEFT))
            .mr(px(COMPOSE_RIGHT))
            .mb(px(COMPOSE_BOTTOM))
            .cursor_text()
            .on_click(cx.listener(|this, _, window, cx| this.field.update(cx, |f, cx| f.focus(window, cx))))
            .child(div().absolute().left(px(-dx)).right(px(-dx)).top(px(-dy)).bottom(px(-dy)).rounded(px(8.0)).bg(rgba(t.pal.hl_mid)))
            .child(
                div()
                    .relative()
                    .min_h(px(layout::CHAT_INPUT_HEIGHT))
                    .py(px(10.0))
                    .pl(px(INPUT_PAD))
                    .pr(px(if multi { INPUT_PAD } else { INPUT_PAD_SEND }))
                    .font_family(FONT)
                    .text_size(px(INPUT_FONT))
                    .line_height(px(chat_rules::CHAT_LINE_HEIGHT as f32))
                    .child(self.field.clone()),
            );

        let anchor = div()
            .absolute()
            .right(px(SEND_RIGHT - shake))
            .bottom(px(SEND_BOTTOM + (SEND_BOTTOM_MULTI - SEND_BOTTOM) * down))
            .size(px(SEND))
            .child(self.send.clone())
            .children(self.calm_bubble(now, window));

        let tip_alpha = self.link_tip.value(now);
        let link_tip = (tip_alpha > 0.001).then(|| {
            let (left, top) = link_tip_place(self.tip_link, measure(window, LINK_TIP, 16.0, FontWeight::BOLD) + 30.0, p.w);
            div()
                .absolute()
                .left(px(left))
                .top(px(top))
                .px(px(15.0))
                .py(px(5.0))
                .rounded(px(11.0))
                .bg(t.hl)
                .opacity(tip_alpha)
                .whitespace_nowrap()
                .font_family(FONT)
                .font_weight(FontWeight::BOLD)
                .text_size(px(16.0))
                .line_height(px(22.0))
                .text_color(t.on_accent)
                .child(LINK_TIP)
        });

        div().size_full().relative().flex().flex_col().child(list).child(compose).child(anchor).children(link_tip)
    }
}

#[cfg(test)]
mod tests {
    use super::{link_tip_place, lines, shake_dx, zoom};
    use cloudroom_logic::chat::ChatState;
    use serde_json::json;

    fn near(a: f32, b: f32) {
        assert!((a - b).abs() < 1e-3, "{a} != {b}");
    }

    #[core::prelude::v1::test]
    fn shake_hits_the_css_keyframes() {
        near(shake_dx(0.0), 0.0);
        near(shake_dx(63.0), -7.0);
        near(shake_dx(126.0), 7.0);
        near(shake_dx(189.0), -5.0);
        near(shake_dx(252.0), 5.0);
        near(shake_dx(378.0), 3.0);
        near(shake_dx(420.0), 0.0);
        near(shake_dx(-1.0), 0.0);
    }

    #[core::prelude::v1::test]
    fn link_tip_sits_above_the_link_inside_the_panel() {
        // 가운데 위: 링크 (100, 200, 80x19), 안내 폭 90, 패널 416.
        assert_eq!(link_tip_place((100.0, 200.0, 80.0, 19.0), 90.0, 416.0), (95.0, 162.0));
        // 왼쪽과 오른쪽 가장자리에서는 4만큼 안으로 들어온다.
        assert_eq!(link_tip_place((0.0, 200.0, 20.0, 19.0), 90.0, 416.0).0, 4.0);
        assert_eq!(link_tip_place((400.0, 200.0, 16.0, 19.0), 90.0, 416.0).0, 322.0);
        // 위에 자리가 없으면 링크 아래에 둔다.
        assert_eq!(link_tip_place((100.0, 20.0, 80.0, 19.0), 90.0, 416.0).1, 45.0);
    }

    #[core::prelude::v1::test]
    fn zoom_stays_in_range() {
        assert_eq!(zoom(0), 1.0);
        assert_eq!(zoom(50), 0.8);
        assert_eq!(zoom(130), 1.3);
        assert_eq!(zoom(999), 1.5);
    }

    #[core::prelude::v1::test]
    fn lines_keep_link_ranges_and_group_follow_ups() {
        // 2026-11-11 14:00 KST에 같은 사람이 이어서 두 번 말하고, 다른 사람이 한 번 말했다.
        let t0 = 1_794_373_200_000i64;
        let mut chat = ChatState::new();
        chat.restore(Some(&json!([
            { "slot": 1, "cid": "c-1", "nick": "푸른 고래", "emoji": "1f433", "text": "이거 보세요 https://example.com/a. 재밌어요", "time": t0 },
            { "slot": 1, "cid": "c-1", "nick": "푸른 고래", "emoji": "1f433", "text": "둘째 줄", "time": t0 + 60_000 },
            { "slot": 0, "cid": "c-0", "nick": "", "text": "네", "time": t0 + 120_000 },
        ])));
        let out = lines(&chat, 0, t0 + 600_000, false, 9 * 3600);
        assert_eq!(out.len(), 3);
        let first = &out[0];
        assert_eq!(first.head.as_ref().map(|h| (h.nick.as_str(), h.emoji.as_str(), h.time.as_ref())), Some(("푸른 고래", "1f433", "오후 2:00")));
        assert_eq!(first.links.len(), 1);
        assert_eq!(&first.text[first.links[0].clone()], "https://example.com/a");
        assert!(out[1].head.is_none() && out[1].links.is_empty());
        // 별명이 비면 게스트, 이모지가 없으면 기본 이모지다.
        assert_eq!(out[2].head.as_ref().map(|h| (h.nick.as_str(), h.emoji.as_str())), Some(("게스트", "1f4a7")));
    }
}
