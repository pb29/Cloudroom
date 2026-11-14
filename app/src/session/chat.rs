//! 구름 채팅: 메시지 목록, 입력 칸, 보내기 버튼, "진정하세요" 말풍선, 링크 안내.
//! main.js의 chatPanelMarkup / receiveChat / autosizeChatInput / showLinkTip과 style.css L338-416을 옮겼다.
//! 채팅 상태(`Model`)를 받아 그리고, 바꿀 일은 `ChatEvent`로 알린다. 크기는 창 배율과 상관없이 고정 px이고 글자 배율만 따른다.
use super::cloud;
use crate::emoji;
use crate::font::AppFont;
use crate::theme::{box_shadow, rgba, Theme};
use crate::ui::anim::{Easing, Transition};
use crate::ui::button::{Button, ButtonSpec, Face};
use crate::ui::field::{ChatField, FieldColors, FieldEvent};
use crate::ui::icon::{icon, Icon};
use crate::ui::scroll::{ScrollArea, ScrollSpec};
use crate::ui::style::{lerp_rgba, measure, Unit};
use cloudroom_logic::chat::{self, ChatState, MessageKind};
use cloudroom_logic::chat_rules::{self, fit_chat_nick, is_draft_empty, CHAT_MAX_LEN};
use cloudroom_logic::chat_scroll::{Follow, List, MarkerStep, Measured};
use cloudroom_logic::format::local_time;
use cloudroom_logic::layout;
use cloudroom_logic::links::Segment;
use gpui_kit::*;
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;
use std::time::Instant;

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
            && Rc::ptr_eq(&self.lines, &other.lines)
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
    let run = TextRun { len: text.len(), font: crate::font::font(), color: black(), background_color: None, underline: None, strikethrough: None };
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

/// 포인터가 올라가 있는 링크.
#[derive(Clone, Copy, PartialEq)]
struct Hover {
    line: usize,
    link: usize,
}

/// 본문 안의 자리: (줄 번호, 그 줄 글의 바이트 위치).
type Spot = (usize, usize);

/// 끌어서 고른 본문. anchor에서 누르고 head까지 끌었다. 머리글(이모지, 별명, 시각)은 고를 수 없다.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Selection {
    anchor: Spot,
    head: Spot,
}

impl Selection {
    /// 앞과 뒤 (글에서의 순서).
    fn ordered(&self) -> (Spot, Spot) {
        if self.anchor <= self.head { (self.anchor, self.head) } else { (self.head, self.anchor) }
    }

    /// 아무것도 고르지 않았는지 (눌렀다가 그대로 뗐다).
    fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// line번째 줄(글 길이 len)에서 고른 바이트 범위.
    fn range_in(&self, line: usize, len: usize) -> Option<Range<usize>> {
        let (a, b) = self.ordered();
        if line < a.0 || line > b.0 {
            return None;
        }
        let start = if line == a.0 { a.1 } else { 0 };
        let end = if line == b.0 { b.1.min(len) } else { len };
        (start < end).then_some(start..end)
    }

    /// 새 줄 목록에서도 두 끝의 글이 그대로인지. 새 메시지가 아래에 붙은 것이면 고른 것이 유지된다.
    fn survives(&self, old: &[Line], new: &[Line]) -> bool {
        [self.anchor, self.head].iter().all(|&(line, _)| matches!((old.get(line), new.get(line)), (Some(a), Some(b)) if a.text == b.text))
    }

    /// 복사할 글. 줄마다 줄바꿈으로 잇는다.
    fn text(&self, lines: &[Line]) -> String {
        let (a, b) = self.ordered();
        let mut out = Vec::new();
        for line in a.0..=b.0 {
            if let Some(l) = lines.get(line)
                && let Some(range) = self.range_in(line, l.text.len())
                && let Some(part) = l.text.get(range)
            {
                out.push(part);
            }
        }
        out.join("\n")
    }
}

/// 한 줄의 글에 입힐 꾸밈: 고른 범위는 바탕색, 가리킨 링크는 밑줄. 겹치는 곳은 둘 다 입힌다.
fn highlights(len: usize, selected: Option<Range<usize>>, link: Option<Range<usize>>, selection_bg: Rgba) -> Vec<(Range<usize>, HighlightStyle)> {
    let mut cuts = vec![0, len];
    for r in selected.iter().chain(link.iter()) {
        cuts.extend([r.start.min(len), r.end.min(len)]);
    }
    cuts.sort_unstable();
    cuts.dedup();
    let inside = |r: &Option<Range<usize>>, at: usize| r.as_ref().is_some_and(|r| r.start <= at && at < r.end);
    cuts.windows(2)
        .filter_map(|w| {
            let (sel, lnk) = (inside(&selected, w[0]), inside(&link, w[0]));
            (sel || lnk).then(|| {
                let style = HighlightStyle {
                    background_color: sel.then(|| selection_bg.into()),
                    underline: lnk.then(|| UnderlineStyle { thickness: px(1.0), color: None, wavy: false }),
                    ..Default::default()
                };
                (w[0]..w[1], style)
            })
        })
        .collect()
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
    /// 어디를 보고 있을지 정하는 규칙. 여기서는 재서 넘기고 정한 대로 옮긴다.
    follow: Follow,
    /// 규칙에 넘기는 시각의 기준점.
    born: Instant,
    /// 읽지 않은 구분선의 창 좌표 y. 그릴 때마다 다시 잰다.
    marker_y: Rc<Cell<Option<f32>>>,
    hover: Option<Hover>,
    /// 링크 안내의 투명도와, 안내가 붙은 링크의 사각형(패널 안 좌표).
    link_tip: Transition,
    tip_link: (f32, f32, f32, f32),
    /// 지난번에 그린 줄마다의 글 배치. 끌어서 고를 때 자리를 찾고, 갤러리가 링크 안내를 띄울 때 쓴다.
    text_layouts: Vec<(usize, TextLayout)>,
    /// 끌어서 고른 본문과, 지금 끌고 있는지.
    selection: Option<Selection>,
    dragging: bool,
    /// 본문 칸이 키보드를 받는 곳. 고른 글을 복사하는 키를 듣는다.
    body_focus: FocusHandle,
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
            follow: Follow::new(),
            born: Instant::now(),
            marker_y: Rc::new(Cell::new(None)),
            hover: None,
            link_tip: Transition::new(0.0, 150, Easing::EASE),
            tip_link: (0.0, 0.0, 0.0, 0.0),
            text_layouts: Vec::new(),
            selection: None,
            dragging: false,
            body_focus: cx.focus_handle(),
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

    /// 지금 잰 스크롤 값.
    fn measured(&self) -> Measured {
        Measured { top: f64::from(self.scroll_top()), max: f64::from(self.max_scroll()) }
    }

    /// 규칙에 넘기는 시각(ms).
    fn now_ms(&self) -> u64 {
        self.born.elapsed().as_millis() as u64
    }

    /// 맨 아래를 보고 있는지 (nearChatBottom, main.js L1077).
    pub fn at_bottom(&self) -> bool {
        self.measured().at_bottom()
    }

    fn scroll_to(&self, top: f64) {
        self.handle.set_offset(point(px(0.0), px(-(top as f32))));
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
            self.selection = self.selection.filter(|s| s.survives(&self.model.lines, &model.lines));
            self.follow.lines_changed(model.lines.len() > self.model.lines.len(), self.measured());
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
        self.follow.received(mine, inactive, self.measured(), self.now_ms());
        cx.notify();
    }

    /// 구름에 들어와 기록을 새로 받았다. 맨 아래에서 시작하고 입력 칸에는 초안을 넣는다 (restoreChat, main.js L1202).
    pub fn restored(&mut self, draft: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.follow.restored(self.now_ms());
        self.shake_at = None;
        self.set_hover(None, cx);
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
        self.follow.release();
        self.scroll_to(0.0);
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

    /// 창 좌표 point에 가장 가까운 본문 자리. 글 위나 아래로 벗어나면 그 줄의 처음이나 끝이다.
    fn spot_at(&self, point: Point<Pixels>) -> Option<Spot> {
        let mut best: Option<(Pixels, usize, &TextLayout)> = None;
        for (line, layout) in &self.text_layouts {
            let b = layout.bounds();
            let gap = if point.y < b.top() { b.top() - point.y } else if point.y > b.bottom() { point.y - b.bottom() } else { px(0.0) };
            if best.is_none_or(|(d, ..)| gap < d) {
                best = Some((gap, *line, layout));
            }
        }
        let (_, line, layout) = best?;
        let len = self.model.lines.get(line)?.text.len();
        let b = layout.bounds();
        let index = if point.y < b.top() {
            0
        } else if point.y > b.bottom() {
            len
        } else {
            layout.index_for_position(point).unwrap_or_else(|nearest| nearest)
        };
        Some((line, index.min(len)))
    }

    /// 본문에서 눌렀다. 여기서부터 끌어서 고른다.
    fn press(&mut self, point: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.body_focus, cx);
        let spot = self.spot_at(point);
        self.selection = spot.map(|s| Selection { anchor: s, head: s });
        self.dragging = spot.is_some();
        cx.notify();
    }

    /// 누른 채로 움직였다. 목록 밖으로 나가면 그쪽으로 조금 굴린다.
    fn drag(&mut self, point: Point<Pixels>, cx: &mut Context<Self>) {
        if !self.dragging {
            return;
        }
        let view = self.view.get();
        let overshoot = if point.y < view.top() { f32::from(point.y - view.top()) } else if point.y > view.bottom() { f32::from(point.y - view.bottom()) } else { 0.0 };
        if overshoot != 0.0 {
            let top = f64::from((self.scroll_top() + overshoot.clamp(-24.0, 24.0)).clamp(0.0, self.max_scroll()));
            self.scroll_to(top);
            self.follow.jumped(top);
        }
        if let (Some(head), Some(selection)) = (self.spot_at(point), self.selection.as_mut())
            && selection.head != head
        {
            selection.head = head;
        }
        cx.notify();
    }

    /// 뗐다. 끌지 않고 눌렀다 뗀 것이면 고른 것을 지운다.
    fn release(&mut self, cx: &mut Context<Self>) {
        if !self.dragging {
            return;
        }
        self.dragging = false;
        if self.selection.is_some_and(|s| s.is_empty()) {
            self.selection = None;
        }
        cx.notify();
    }

    /// 고른 본문의 글. 고른 것이 없으면 None.
    fn selected_text(&self) -> Option<String> {
        self.selection.filter(|s| !s.is_empty()).map(|s| s.text(&self.model.lines)).filter(|t| !t.is_empty())
    }

    /// 읽지 않은 구분선의 자리를 재서 넘기고, 정해진 데까지 내린다 (main.js L1193-1197).
    fn apply_marker(&mut self, cx: &mut Context<Self>) {
        let (view, at) = (self.view.get(), self.measured());
        let marker_top = self.marker_y.get().map(|y| f64::from(y - f32::from(view.origin.y)) + at.top);
        match self.follow.marker_measured(marker_top, at, f64::from(f32::from(view.size.height)), self.now_ms()) {
            MarkerStep::Idle => return,
            MarkerStep::ScrollTo(top) => self.scroll_to(top),
            MarkerStep::Bottom => {}
        }
        cx.notify();
    }

    /// 스크롤 영역 안에 그릴 내용. 이전 기록이 앞에 붙은 첫 그림에서는 새 높이를 먼저 재서 보던 자리를 지킨다.
    fn content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.follow.placing() {
            let view = self.view.get();
            let mut new_max = None;
            if view.size.width > px(0.0) {
                let mut probe = self.list(true, window, cx);
                let content = probe.layout_as_root(size(AvailableSpace::Definite(view.size.width), AvailableSpace::MinContent), window, cx);
                new_max = Some(f64::from(f32::from(content.height - view.size.height)));
            }
            if let Some(top) = self.follow.placed(new_max) {
                self.scroll_to(top);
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
            self.text_layouts.clear();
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
            if probe {
                items.push(message.child(body.child(line.text.clone())).into_any_element());
                continue;
            }
            // 고른 범위는 바탕색, 가리킨 링크는 밑줄이 생기고 누르면 열린다 (css L358-359).
            let selected = self.selection.and_then(|s| s.range_in(i, line.text.len()));
            let hovered = self.hover.filter(|h| h.line == i).and_then(|h| line.links.get(h.link).cloned());
            let styled = StyledText::new(line.text.clone()).with_highlights(highlights(line.text.len(), selected, hovered, Rgba { a: 0.3, ..t.hl }));
            let text_layout = styled.layout().clone();
            self.text_layouts.push((i, text_layout.clone()));
            let body = body.cursor_text();
            if line.links.is_empty() {
                items.push(message.child(body.child(styled)).into_any_element());
                continue;
            }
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
        div().w_full().flex().flex_col().pt(zp(24.0)).pr(zp(21.0)).pb(zp(24.0)).pl(zp(17.0)).app_font().font_weight(FontWeight::NORMAL).text_color(t.hl_text).children(items).into_any_element()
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
                .app_font()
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
        let stage = crate::chrome::fit(f32::from(v.width), f32::from(v.height));
        let p = layout::SessionLayout::compute(f32::from(v.width), f32::from(v.height) - crate::chrome::height()).chat_rect(&stage);
        self.width = p.w;

        // 갤러리가 청한 링크 안내는 지난번에 그린 글 배치로 자리를 잡는다.
        if let Some(hover) = self.forced_hover
            && let Some((_, text_layout)) = self.text_layouts.iter().find(|(line, _)| *line == hover.line)
            && let Some(range) = self.model.lines.get(hover.line).and_then(|l| l.links.get(hover.link))
            && let Some(rect) = link_rect(text_layout, range)
        {
            let view = self.view.get();
            if !self.forced_scrolled && (rect.top() < view.top() + px(30.0) || rect.bottom() > view.bottom() - px(30.0)) {
                // 링크가 보이지 않으면 가운데로 옮기고, 다음에 그릴 때 자리를 잡는다.
                self.forced_scrolled = true;
                let top = (self.scroll_top() + f32::from(rect.center().y - view.center().y)).clamp(0.0, self.max_scroll());
                self.scroll_to(f64::from(top));
                self.follow.jumped(f64::from(top));
            } else {
                (self.forced_hover, self.forced_scrolled) = (None, false);
                self.set_hover(Some((hover, rect)), cx);
            }
        }

        // 잰 값을 넘기고, 규칙이 정한 대로 알리고 옮긴다 (main.js L2021-2025).
        let list = List { has_older: self.model.has_older, has_unread: self.model.has_unread };
        let step = self.follow.frame(self.measured(), list, self.now_ms());
        if step.moved && self.forced_hover.is_none() {
            self.set_hover(None, cx);
        }
        if step.seen {
            cx.emit(ChatEvent::Seen);
        }
        if step.older {
            cx.emit(ChatEvent::Older);
        }
        // 휠로 부드럽게 올라가는 동안에는 맨 아래로 되돌리지 않는다. (첫 걸음은 아직 맨 아래 근처라 붙어 있는 것으로 보이기 때문이다)
        if step.to_bottom && !self.scroll.read(cx).smooth_active() {
            self.handle.scroll_to_bottom();
        }
        if step.measure_marker {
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

        // 누른 채 목록 밖으로 나가도 끌기가 이어지도록 창 전체에서 움직임과 뗌을 듣는다.
        let me = cx.entity();
        let drag_listener = canvas(|_, _, _| (), move |_, _, window, _| {
            let moved = me.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && ev.pressed_button == Some(MouseButton::Left) {
                    moved.update(cx, |this, cx| this.drag(ev.position, cx));
                }
            });
            let released = me.clone();
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, _, cx| {
                if phase == DispatchPhase::Bubble && ev.button == MouseButton::Left {
                    released.update(cx, |this, cx| this.release(cx));
                }
            });
        })
        .absolute()
        .size_0();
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
            .track_focus(&self.body_focus)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, ev: &MouseDownEvent, window, cx| this.press(ev.position, window, cx)))
            // 고른 글은 Ctrl+C(macOS는 Cmd+C)로 복사한다.
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                if ev.keystroke.modifiers.secondary(cx) && ev.keystroke.key == "c"
                    && let Some(text) = this.selected_text()
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    cx.stop_propagation();
                }
            }))
            .child(self.scroll.clone())
            .child(drag_listener);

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
                    .app_font()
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
                .app_font()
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
    use super::{link_tip_place, lines, shake_dx};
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

    fn line(text: &str) -> super::Line {
        super::Line { divider: false, head: None, text: text.to_owned().into(), links: Vec::new() }
    }

    #[core::prelude::v1::test]
    fn a_selection_covers_the_tail_of_the_first_line_whole_middle_lines_and_the_head_of_the_last() {
        let lines = [line("첫째 줄"), line("둘째 줄"), line("셋째 줄")];
        let s = super::Selection { anchor: (0, 7), head: (2, 3) };
        assert_eq!(s.range_in(0, lines[0].text.len()), Some(7..lines[0].text.len()));
        assert_eq!(s.range_in(1, lines[1].text.len()), Some(0..lines[1].text.len()));
        assert_eq!(s.range_in(2, lines[2].text.len()), Some(0..3));
        assert_eq!(s.text(&lines), "줄\n둘째 줄\n셋");
        // 거꾸로 끌어도 같다.
        assert_eq!(super::Selection { anchor: s.head, head: s.anchor }.text(&lines), s.text(&lines));
        // 눌렀다 그대로 떼면 빈 선택이다.
        assert!(super::Selection { anchor: (1, 2), head: (1, 2) }.is_empty());
    }

    #[core::prelude::v1::test]
    fn a_selection_survives_new_messages_but_not_changed_lines() {
        let old = [line("가"), line("나")];
        let s = super::Selection { anchor: (0, 0), head: (1, 3) };
        assert!(s.survives(&old, &[line("가"), line("나"), line("다")]));
        assert!(!s.survives(&old, &[line("새로"), line("가"), line("나")]));
    }

    #[core::prelude::v1::test]
    fn selection_and_link_highlights_split_where_they_overlap() {
        let bg = gpui_kit::Rgba { r: 0.0, g: 0.0, b: 0.0, a: 0.3 };
        let h = super::highlights(10, Some(2..6), Some(4..8), bg);
        let kinds: Vec<_> = h.iter().map(|(r, s)| (r.clone(), s.background_color.is_some(), s.underline.is_some())).collect();
        assert_eq!(kinds, vec![(2..4, true, false), (4..6, true, true), (6..8, false, true)]);
        assert!(super::highlights(5, None, None, bg).is_empty());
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
