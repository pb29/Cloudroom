//! 드롭다운. style.css의 .dropdown / .dd-button / .dd-list와 main.js bindDropdowns를 옮겼다.
//!
//! 목록은 `deferred`로 그려서 뒤따르는 형제보다 위에 나오고, 스크롤 영역에 잘리지 않는다.
//! 원본은 설정 내용 영역에 잘리지만 여기서는 잘리지 않으므로, 버튼이 움직이면(스크롤, 창 크기) 닫는다.
use crate::font::AppFont;
use crate::theme::{self, rgba, Theme};
use crate::ui::anim::{Easing, Transition};
use crate::ui::icon::{icon, Icon};
use crate::ui::style::{lerp_rgba, Unit};
use crate::ui::tip::{tip, TipState, TipStyle};
use gpui_kit::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

/// 버튼 높이 (css L178).
pub const BUTTON_H: f32 = 38.0;
/// 기본 폭 (css L178).
pub const WIDTH: f32 = 246.0;
/// 버튼과 목록 사이 간격을 더한 목록 위치 (css L182).
const LIST_TOP: f32 = 44.0;
/// 목록 최대 높이. 안쪽 여백을 포함한다 (css L182, border-box).
const LIST_MAX_H: f32 = 224.0;
/// 목록 안쪽 여백 (css L182).
const LIST_PAD: f32 = 6.0;
/// 항목 사이 간격 (css L516).
const ITEM_GAP: f32 = 4.0;
/// 위로 열지 정할 때 두는 여유 (main.js L2887).
const FLIP_MARGIN: f32 = 8.0;
/// 버튼 바탕색 전환 .15s (css L474).
const MS_BG: u64 = 150;
/// 목록을 그리는 순서. 팁(1)보다 위, 토스트(10000)보다 아래.
const LIST_PRIORITY: usize = 2;

/// 목록을 위로 열지 (main.js L2885-2887). below·above는 버튼 아래·위에 남은 높이.
pub fn opens_up(below: f32, above: f32, list_h: f32, margin: f32) -> bool {
    below < list_h + margin && above > below
}

/// 버튼에 보일 글자: 고른 항목, 없으면 첫 항목 (main.js L1805).
pub fn button_label<'a>(items: &'a [(SharedString, SharedString)], selected: Option<&str>) -> &'a str {
    selected
        .and_then(|id| items.iter().find(|(i, _)| i.as_ref() == id))
        .or_else(|| items.first())
        .map(|(_, name)| name.as_ref())
        .unwrap_or("")
}

/// 드롭다운이 알리는 일.
#[derive(Clone, Debug, PartialEq)]
pub enum DropdownEvent {
    /// 목록이 열림. 열 때 목록을 새로 채우는 쪽(출력 장치)이 쓴다.
    Opened,
    /// 항목을 고름. 항목의 id가 나간다.
    Selected(SharedString),
}

/// 드롭다운 엔티티. 항목은 (id, 보이는 이름)이다.
pub struct Dropdown {
    unit: Unit,
    theme: Theme,
    width: f32,
    items: Vec<(SharedString, SharedString)>,
    selected: Option<SharedString>,
    enabled: bool,
    open: bool,
    /// 목록 높이를 재고 방향을 정했는지. 그 전에는 목록을 보이지 않게 그린다.
    placed: bool,
    up: bool,
    /// 자리를 잡은 뒤 고른 항목으로 스크롤해야 하는지. 끝날 때까지 목록을 보이지 않게 그린다.
    scroll_pending: bool,
    hovered: bool,
    bg_from: Rgba,
    bg_to: Rgba,
    bg: Transition,
    focus: FocusHandle,
    scroll: ScrollHandle,
    smooth: crate::ui::scroll::Smooth,
    /// 고를 수 없는 항목(어둡게 보이고, 올리면 안내가 뜬다). 항목 순서와 같은 칸 수의 안내 상태를 따로 가진다.
    unavailable: Vec<SharedString>,
    unavailable_tip: SharedString,
    tips: Vec<TipState>,
    button_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// 열렸을 때의 버튼 위치. 달라지면 닫는다.
    opened_at: Option<Bounds<Pixels>>,
    /// 위로 열지 정할 때 기준이 되는 영역. 없으면 창 전체.
    clip: Option<Rc<Cell<Bounds<Pixels>>>>,
}

impl EventEmitter<DropdownEvent> for Dropdown {}

impl Dropdown {
    /// 새 드롭다운. 폭은 246, 고른 항목은 없다.
    pub fn new(unit: Unit, theme: Theme, items: Vec<(SharedString, SharedString)>, cx: &mut Context<Self>) -> Self {
        Self {
            unit,
            theme,
            width: WIDTH,
            items,
            selected: None,
            enabled: true,
            open: false,
            placed: false,
            up: false,
            scroll_pending: false,
            hovered: false,
            bg_from: theme.hl,
            bg_to: theme.hl,
            bg: Transition::new(1.0, MS_BG, Easing::EASE),
            focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            smooth: Default::default(),
            unavailable: Vec::new(),
            unavailable_tip: SharedString::default(),
            tips: Vec::new(),
            button_bounds: Rc::new(Cell::new(Bounds::default())),
            opened_at: None,
            clip: None,
        }
    }

    /// 고를 수 없는 항목과, 그 항목에 올렸을 때 뜨는 안내를 정한다.
    pub fn with_unavailable(mut self, ids: Vec<SharedString>, tip: impl Into<SharedString>) -> Self {
        self.unavailable = ids;
        self.unavailable_tip = tip.into();
        self
    }

    /// 폭을 바꾼다 (디자인 단위).
    pub fn with_width(mut self, w: f32) -> Self {
        self.width = w;
        self
    }

    /// 고른 항목을 정해 돌려준다.
    pub fn with_selected(mut self, id: impl Into<SharedString>) -> Self {
        self.selected = Some(id.into());
        self
    }

    /// 위로 열지 정할 때 쓸 영역을 정한다 (`ScrollArea::viewport`).
    pub fn with_clip(mut self, clip: Rc<Cell<Bounds<Pixels>>>) -> Self {
        self.clip = Some(clip);
        self
    }

    /// 고른 항목의 id.
    pub fn selected(&self) -> Option<&SharedString> {
        self.selected.as_ref()
    }

    /// 열려 있는지.
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// 항목을 바꾼다. 열려 있으면 다시 자리를 잡는다.
    pub fn set_items(&mut self, items: Vec<(SharedString, SharedString)>, cx: &mut Context<Self>) {
        self.items = items;
        self.placed = false;
        cx.notify();
    }

    /// 고른 항목을 바깥에서 정한다. 이벤트는 내보내지 않는다.
    pub fn set_selected(&mut self, id: Option<SharedString>, cx: &mut Context<Self>) {
        self.selected = id;
        cx.notify();
    }

    /// 테마를 바꾼다.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        let c = self.target_bg();
        self.bg_from = c;
        self.bg_to = c;
        self.bg.jump(1.0);
        cx.notify();
    }

    /// 사용 여부를 바꾼다. 꺼지면 닫힌다.
    pub fn set_enabled(&mut self, enabled: bool, cx: &mut Context<Self>) {
        self.enabled = enabled;
        if !enabled {
            self.open = false;
        }
        self.retarget();
        cx.notify();
    }

    /// 목록을 연다.
    pub fn open(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.enabled || self.open {
            return;
        }
        self.open = true;
        self.placed = false;
        self.up = false;
        self.opened_at = None;
        window.focus(&self.focus, cx);
        self.retarget();
        cx.emit(DropdownEvent::Opened);
        cx.notify();
    }

    /// 목록을 닫는다.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        self.open = false;
        self.retarget();
        cx.notify();
    }

    /// 방향을 강제로 정해 연다 (갤러리 캡처용).
    pub fn force_open(&mut self, up: bool, cx: &mut Context<Self>) {
        self.open = true;
        self.placed = true;
        self.up = up;
        self.scroll_pending = true;
        self.opened_at = None;
        self.retarget();
        cx.notify();
    }

    fn selected_index(&self) -> Option<usize> {
        let id = self.selected.as_ref()?;
        self.items.iter().position(|(i, _)| i == id)
    }

    /// 고른 항목이 보이게 한다 (scrollIntoView nearest).
    /// GPUI는 앞 프레임의 목록 위치로 계산하므로, 목록이 제자리에 한 번 그려진 뒤에 불러야 한다.
    fn scroll_to_selected(&self) {
        if let Some(ix) = self.selected_index() {
            self.scroll.scroll_to_item(ix);
        }
    }

    /// 지금 상태의 버튼 바탕색 (css L181, L475, L500).
    fn target_bg(&self) -> Rgba {
        if self.open {
            rgba(self.theme.pal.hl_soft)
        } else if self.hovered && self.enabled {
            self.theme.hl_dark
        } else {
            self.theme.hl
        }
    }

    fn current_bg(&self, now: Instant) -> Rgba {
        lerp_rgba(self.bg_from, self.bg_to, self.bg.value(now))
    }

    fn retarget(&mut self) {
        let target = self.target_bg();
        if target == self.bg_to {
            return;
        }
        let now = Instant::now();
        self.bg_from = self.current_bg(now);
        self.bg_to = target;
        self.bg.jump(0.0);
        self.bg.set(1.0, now);
    }

    fn pick(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some((id, _)) = self.items.get(ix).cloned() else { return };
        if self.unavailable.contains(&id) {
            return;
        }
        self.selected = Some(id.clone());
        self.close(cx);
        cx.emit(DropdownEvent::Selected(id));
    }

    /// 잰 목록 높이로 방향을 정한다.
    fn place(&mut self, list_h: f32, k: f32, window: &Window, cx: &mut Context<Self>) {
        let b = self.button_bounds.get();
        let clip = self.clip.as_ref().map(|c| c.get()).unwrap_or(Bounds { origin: point(px(0.0), px(0.0)), size: window.viewport_size() });
        let below = f32::from(clip.origin.y + clip.size.height - (b.origin.y + b.size.height));
        let above = f32::from(b.origin.y - clip.origin.y);
        self.up = opens_up(below, above, list_h, FLIP_MARGIN * k);
        self.placed = true;
        self.scroll_pending = true;
        self.opened_at = Some(b);
        cx.notify();
    }
}

impl Render for Dropdown {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let k = self.unit.k(window);
        let t = self.theme;
        let pal = t.pal;
        let now = Instant::now();
        let bg = self.current_bg(now);
        if self.bg.running(now) {
            window.request_animation_frame();
        }
        let label: SharedString = button_label(&self.items, self.selected.as_deref()).to_owned().into();
        let (dark, on_accent) = (pal.dark, t.on_accent);
        // 라이트의 화살표는 svg에 박힌 흰색, 먹구름은 currentColor다. 모양은 거의 같아서 하나로 그린다 (css L179, L462).
        let chevron_color = if dark { on_accent } else { rgba(cloudroom_logic::palette::WHITE) };
        let bounds_cell = self.button_bounds.clone();
        // 열려 있는 동안 버튼이 움직이면(스크롤, 창 크기) 닫는다. 위치는 prepaint에서야 알 수 있다.
        let watch = if self.open { self.opened_at } else { None };
        let watcher = cx.entity();

        let mut button = div()
            .id("dd-button")
            .relative()
            .w(px(self.width * k))
            .h(px(BUTTON_H * k))
            .pl(px(12.0 * k))
            .pr(px(36.0 * k))
            .flex()
            .items_center()
            .rounded(px(10.0 * k))
            .bg(bg)
            .text_color(on_accent)
            .app_font()
            .font_weight(FontWeight::BOLD)
            .text_size(px(17.0 * k))
            .line_height(px(22.0 * k))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                this.hovered = *hovered;
                this.retarget();
                cx.notify();
            }))
            .on_click(cx.listener(|this, _, window, cx| if this.open { this.close(cx) } else { this.open(window, cx) }))
            .child(div().flex_1().min_w_0().truncate().child(label))
            .child(div().absolute().right(px(13.0 * k)).top(px(15.0 * k)).child(icon(Icon::Chevron, 14.0 * k, 8.0 * k, chevron_color)))
            .child(
                canvas(
                    move |b, window, _| {
                        bounds_cell.set(b);
                        if watch.is_some_and(|at| at != b) {
                            window.on_next_frame(move |_, cx| watcher.update(cx, |this, cx| this.close(cx)));
                        }
                    },
                    |_, _, _, _| (),
                )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full(),
            );
        if self.enabled {
            button = button.cursor_pointer();
        } else {
            button = button.opacity(0.5);
        }

        let mut root = div()
            .relative()
            .flex_none()
            .w(px(self.width * k))
            .h(px(BUTTON_H * k))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                if this.open && ev.keystroke.key == "escape" {
                    this.close(cx);
                    cx.stop_propagation();
                }
            }))
            .child(button);
        if !self.open {
            return root;
        }

        let selected = self.selected_index();
        self.tips.resize_with(self.items.len(), TipState::hover);
        let item_w = self.width * k - LIST_PAD * 2.0 * k;
        let tip_style = TipStyle::hl(&t);
        let mut items = Vec::with_capacity(self.items.len());
        for (ix, (id, name)) in self.items.iter().enumerate() {
            let missing = self.unavailable.contains(id);
            let mut item = div()
                .id(("dd-item", ix))
                .px(px(12.0 * k))
                .py(px(9.0 * k))
                .rounded(px(9.0 * k))
                .child(name.clone());
            if missing {
                // 설치되어 있지 않은 항목: 어둡게 보이고, 눌러도 아무 일이 없다.
                item = item.opacity(0.4);
            } else {
                item = item.cursor_pointer().on_click(cx.listener(move |this, _, _, cx| this.pick(ix, cx)));
                if selected == Some(ix) {
                    item = item.bg(t.hl).text_color(on_accent).font_weight(FontWeight::BOLD);
                } else {
                    let hover_bg = rgba(pal.hl_soft);
                    item = item.hover(move |s| s.bg(hover_bg).text_color(on_accent));
                }
            }
            let gap = if ix > 0 { px(ITEM_GAP * k) } else { px(0.0) };
            let holder = if missing {
                if self.tips[ix].running(now) {
                    window.request_animation_frame();
                }
                div()
                    .id(("dd-missing", ix))
                    .relative()
                    .w_full()
                    .mt(gap)
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if let Some(state) = this.tips.get_mut(ix) {
                            if *hovered { state.show(Instant::now()) } else { state.hide(Instant::now()) }
                        }
                        cx.notify();
                    }))
                    .child(item)
                    .child(tip(&self.tips[ix], &tip_style, self.unavailable_tip.clone(), (item_w, 38.0 * k), k, now))
                    .into_any_element()
            } else {
                div().relative().w_full().mt(gap).child(item).into_any_element()
            };
            items.push(holder);
        }
        // 둥근 모서리 밖으로 항목이 비치지 않게, 위아래 여백은 바깥 상자가 갖고 안쪽만 스크롤한다.
        let scroller = div()
            .id("dd-scroll")
            .w_full()
            .max_h(px((LIST_MAX_H - LIST_PAD * 2.0) * k))
            .px(px(LIST_PAD * k))
            .overflow_x_hidden()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .children(items);

        if self.smooth.step(&self.scroll, std::time::Instant::now()) {
            window.request_animation_frame();
        }
        let (placed, pending, scroll, entity) = (self.placed, self.scroll_pending, self.scroll.clone(), cx.entity());
        let for_wheel = entity.clone();
        let wheel_handle = self.scroll.clone();
        let thumb_color = rgba(pal.hl_pale_2);
        // 목록 높이를 재고, 넘칠 때는 가는 손잡이를 그린다 (scrollbar-width: thin).
        let measure = canvas(
            move |b, window, _| {
                let hitbox = window.insert_hitbox(b, HitboxBehavior::Normal);
                if !placed {
                    let h = f32::from(b.size.height);
                    window.on_next_frame(move |window, cx| entity.update(cx, |this, cx| this.place(h, k, window, cx)));
                } else if pending {
                    window.on_next_frame(move |_, cx| {
                        entity.update(cx, |this, cx| {
                            this.scroll_pending = false;
                            this.scroll_to_selected();
                            cx.notify();
                        })
                    });
                }
                hitbox
            },
            move |b, hitbox, window, _| {
                window.on_mouse_event(move |ev: &ScrollEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble && hitbox.should_handle_scroll(window) {
                        let dy = f32::from(ev.delta.pixel_delta(window.line_height()).y);
                        if dy != 0.0 {
                            let precise = ev.delta.precise();
                            let max = crate::ui::scroll::scroll_range(&wheel_handle);
                            for_wheel.update(cx, |this, cx| {
                                this.smooth.wheel(&wheel_handle, dy, precise, max);
                                cx.notify();
                            });
                            cx.stop_propagation();
                        }
                    }
                });
                let max = f32::from(scroll.max_offset().y);
                if max <= 0.0 {
                    return;
                }
                let track = f32::from(b.size.height) - LIST_PAD * 2.0 * k;
                let th = (track * track / (track + max)).max(16.0 * k);
                let top = (track - th) * (-f32::from(scroll.offset().y) / max).clamp(0.0, 1.0);
                let r = Bounds {
                    origin: point(b.origin.x + b.size.width - px(5.0 * k), b.origin.y + px(LIST_PAD * k + top)),
                    size: size(px(3.0 * k), px(th)),
                };
                window.paint_quad(fill(r, thumb_color).corner_radii(px(1.5 * k)));
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let button_bounds = self.button_bounds.clone();
        let mut list = div()
            .id("dd-list")
            .relative()
            .w_full()
            .py(px(LIST_PAD * k))
            .rounded(px(14.0 * k))
            .bg(t.surface)
            .shadow(vec![theme::box_shadow(pal.card_shadow, k)])
            .text_color(t.hl_text)
            .app_font()
            .text_size(px(16.0 * k))
            .line_height(px(20.0 * k))
            // 뒤에 있는 줄이 호버·클릭을 받지 않게 한다.
            .occlude()
            .on_mouse_down_out(cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                // 버튼을 누른 것은 버튼의 클릭이 닫는다.
                if !button_bounds.get().contains(&ev.position) {
                    this.close(cx);
                }
            }))
            .child(scroller)
            .child(measure);
        if !placed || pending {
            list = list.opacity(0.0);
        }
        let mut holder = div().absolute().left_0().w(px(self.width * k));
        holder = if self.up { holder.bottom(px(LIST_TOP * k)) } else { holder.top(px(LIST_TOP * k)) };
        root = root.child(deferred(holder.child(list)).with_priority(LIST_PRIORITY));
        root
    }
}

#[cfg(test)]
mod tests {
    use super::{button_label, opens_up};
    use gpui_kit::SharedString;

    fn items() -> Vec<(SharedString, SharedString)> {
        vec![("".into(), "기본 출력 장치".into()), ("a".into(), "헤드폰".into())]
    }

    #[core::prelude::v1::test]
    fn opens_down_when_there_is_room() {
        assert!(!opens_up(300.0, 100.0, 154.0, 8.0));
        // 여유 8을 포함해 딱 맞으면 아래로 연다.
        assert!(!opens_up(162.0, 400.0, 154.0, 8.0));
    }

    #[core::prelude::v1::test]
    fn opens_up_only_when_above_has_more_room() {
        assert!(opens_up(100.0, 300.0, 154.0, 8.0));
        // 아래가 모자라도 위가 더 좁으면 아래로 연다.
        assert!(!opens_up(100.0, 60.0, 154.0, 8.0));
    }

    #[core::prelude::v1::test]
    fn label_falls_back_to_first_item() {
        let items = items();
        assert_eq!(button_label(&items, Some("a")), "헤드폰");
        assert_eq!(button_label(&items, Some("gone")), "기본 출력 장치");
        assert_eq!(button_label(&items, None), "기본 출력 장치");
        assert_eq!(button_label(&[], None), "");
    }
}
