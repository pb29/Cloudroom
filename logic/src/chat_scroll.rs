//! 채팅 목록이 어디를 보고 있을지 정한다. (main.js chatScrollState/setChatScroll/receiveChat/showOlderChat, L2021-2026)
//!
//! 화면은 잰 값(`Measured`)과 일어난 일을 넘기고, 여기서 정한 대로 스크롤을 옮기고 알린다. 시계는 쓰지 않고 호출자가 `now_ms`를 넘긴다.
//! `now_ms`는 뒤로 가지 않는 시각이면 되고 기준점은 상관없다.

use crate::chat::{self, SCROLL_SUPPRESS_MS, ScrollPlan};

/// 맨 위에서 이만큼 안으로 올리면 이전 기록을 더 그린다. main.js L2024.
pub const OLDER_AT: f64 = 60.0;
/// 스크롤 위치가 이보다 많이 달라져야 움직인 것으로 본다.
const MOVED_PX: f64 = 0.01;

/// 화면이 잰 스크롤 값.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measured {
    /// 지금 스크롤 위치.
    pub top: f64,
    /// 가장 아래까지 내렸을 때의 스크롤 위치.
    pub max: f64,
}

impl Measured {
    /// 맨 아래를 보고 있는가. nearChatBottom, main.js L1077.
    pub fn at_bottom(self) -> bool {
        chat::near_bottom(self.max, self.top, 0.0)
    }
}

/// 그릴 때 알아야 하는 목록의 상태.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct List {
    /// 위로 더 그릴 이전 기록이 있다.
    pub has_older: bool,
    /// 읽지 않은 메시지가 있다.
    pub has_unread: bool,
}

/// 한 번 그릴 때 화면이 할 일.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Frame {
    /// 스크롤 위치가 달라졌다. 링크 안내처럼 자리에 묶인 것을 거둔다.
    pub moved: bool,
    /// 사용자가 맨 아래를 봤다. 읽지 않음 표시를 지워도 된다.
    pub seen: bool,
    /// 이전 기록을 더 그려 달라고 알린다.
    pub older: bool,
    /// 맨 아래로 내린다.
    pub to_bottom: bool,
    /// 다음 프레임에 구분선 자리를 재서 `marker_measured`로 알린다.
    pub measure_marker: bool,
}

/// 구분선 자리를 잰 뒤 화면이 할 일.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MarkerStep {
    /// 기다리던 것이 없다. 아무것도 하지 않는다.
    Idle,
    /// 이 스크롤 위치로 옮긴다.
    ScrollTo(f64),
    /// 구분선이 없다. 맨 아래에 붙는다.
    Bottom,
}

/// 다음에 그린 뒤 맞출 스크롤 위치.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Pending {
    /// 읽지 않은 구분선이 위에서 20% 자리에 올 때까지만 내린다.
    Marker,
    /// 이전 기록이 앞에 붙은 뒤에도 맨 아래에서 이만큼 떨어져 있게 한다.
    FromBottom(f64),
}

/// 채팅 목록의 스크롤 따라가기 상태.
#[derive(Debug, Clone, PartialEq)]
pub struct Follow {
    /// 맨 아래에 붙어 있다. 내용이나 창 크기가 바뀌어도 맨 아래를 지킨다 (chatScrollState.stick).
    stick: bool,
    /// 마지막으로 본 스크롤 위치.
    seen_top: f64,
    /// 이때까지의 스크롤은 사용자가 한 것으로 보지 않는다 (chatSuppressUntil).
    suppress_until: u64,
    pending: Option<Pending>,
    /// 구분선 자리를 재 달라고 이미 청했다.
    marker_armed: bool,
    /// 이전 기록을 청하고 기다리는 중이다.
    loading_older: bool,
}

impl Default for Follow {
    fn default() -> Self {
        Self::new()
    }
}

impl Follow {
    /// 맨 아래에 붙은 처음 상태.
    pub fn new() -> Self {
        Self { stick: true, seen_top: 0.0, suppress_until: 0, pending: None, marker_armed: false, loading_older: false }
    }

    /// 맨 아래에 붙어 있는가.
    pub fn stuck(&self) -> bool {
        self.stick
    }

    fn suppress(&mut self, now_ms: u64) {
        self.suppress_until = now_ms + u64::from(SCROLL_SUPPRESS_MS);
    }

    /// 채팅 한 줄이 붙었다. `at`은 새 줄을 그리기 전에 잰 값이다. receiveChat, main.js L1188-1197.
    pub fn received(&mut self, mine: bool, inactive: bool, at: Measured, now_ms: u64) {
        // 구분선이 정말 있는지는 그린 뒤에 안다. 없으면 `marker_measured`가 맨 아래로 보낸다.
        match chat::scroll_after_receive(mine, at.at_bottom(), inactive, true) {
            ScrollPlan::StickBottom => self.stick = true,
            ScrollPlan::Keep => self.stick = false,
            ScrollPlan::UpToUnreadMarker => {
                self.stick = false;
                self.pending = Some(Pending::Marker);
                self.marker_armed = false;
            }
        }
        self.suppress(now_ms);
    }

    /// 구름에 들어와 기록을 새로 받았다. 맨 아래에서 시작한다. restoreChat, main.js L1202.
    pub fn restored(&mut self, now_ms: u64) {
        (self.stick, self.pending, self.loading_older) = (true, None, false);
        self.suppress(now_ms);
    }

    /// 그릴 줄이 바뀌었다. `grew`는 줄이 늘었는지, `at`은 새 줄을 그리기 전에 잰 값이다.
    // 이전 기록을 기다리던 중에 줄이 늘었으면 앞에 붙은 것이므로 보던 자리를 지킨다. showOlderChat, main.js L1013.
    pub fn lines_changed(&mut self, grew: bool, at: Measured) {
        if !self.loading_older {
            return;
        }
        self.loading_older = false;
        if grew {
            self.pending = Some(Pending::FromBottom(at.max - at.top));
            self.stick = false;
        }
    }

    /// 앞에 붙은 줄의 높이를 재야 하는가. 참이면 화면이 새 높이를 재서 `placed`를 부른다.
    pub fn placing(&self) -> bool {
        matches!(self.pending, Some(Pending::FromBottom(_)))
    }

    /// 앞에 줄이 붙은 뒤의 `max`를 받아, 보던 자리를 지키는 스크롤 위치를 돌려준다. 잴 수 없었으면 None을 넘긴다.
    pub fn placed(&mut self, new_max: Option<f64>) -> Option<f64> {
        let Some(Pending::FromBottom(from_bottom)) = self.pending else { return None };
        self.pending = None;
        let max = new_max?.max(0.0);
        let top = (max - from_bottom).clamp(0.0, max);
        self.seen_top = top;
        Some(top)
    }

    /// 화면이 스스로 `top`으로 옮겼다. 사용자가 한 스크롤로 보지 않고, 맨 아래에서 뗀다.
    pub fn jumped(&mut self, top: f64) {
        (self.stick, self.seen_top) = (false, top);
    }

    /// 맨 아래에서 뗀다. 뒤따르는 스크롤은 사용자가 한 것처럼 본다.
    pub fn release(&mut self) {
        self.stick = false;
    }

    /// 그릴 때마다 부른다. 스크롤이 달라졌으면 붙어 있는지를 다시 정하고, 읽음과 이전 기록을 살핀다. main.js L2021-2025.
    pub fn frame(&mut self, at: Measured, list: List, now_ms: u64) -> Frame {
        let mut out = Frame::default();
        if (at.top - self.seen_top).abs() > MOVED_PX {
            self.seen_top = at.top;
            self.stick = at.at_bottom();
            out.moved = true;
            // 프로그램이 옮긴 직후의 스크롤은 읽은 것으로 치지 않는다.
            out.seen = now_ms >= self.suppress_until && list.has_unread && self.stick;
            if at.top < OLDER_AT && list.has_older && !self.loading_older && self.pending.is_none() {
                self.loading_older = true;
                out.older = true;
            }
        }
        out.to_bottom = self.stick;
        if self.pending == Some(Pending::Marker) && !self.marker_armed {
            self.marker_armed = true;
            out.measure_marker = true;
        }
        out
    }

    /// 구분선 자리를 쟀다. `marker_top`은 내용 맨 위에서 구분선까지의 거리이고, 구분선이 없으면 None이다. main.js L1193-1197.
    pub fn marker_measured(&mut self, marker_top: Option<f64>, at: Measured, view_height: f64, now_ms: u64) -> MarkerStep {
        if self.pending.take() != Some(Pending::Marker) {
            return MarkerStep::Idle;
        }
        self.suppress(now_ms);
        match marker_top {
            Some(marker_top) => MarkerStep::ScrollTo(chat::limited_scroll_top(at.max, at.top, marker_top, view_height)),
            None => {
                self.stick = true;
                MarkerStep::Bottom
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const QUIET: List = List { has_older: false, has_unread: false };
    const UNREAD: List = List { has_older: false, has_unread: true };
    const OLDER: List = List { has_older: true, has_unread: false };

    fn at(top: f64, max: f64) -> Measured {
        Measured { top, max }
    }

    /// 맨 아래(1000)를 보고 있는 상태.
    fn at_bottom() -> Follow {
        let mut follow = Follow::new();
        follow.frame(at(1000.0, 1000.0), QUIET, 0);
        follow
    }

    /// 사용자가 400까지 올려 읽고 있는 상태.
    fn scrolled_up() -> Follow {
        let mut follow = at_bottom();
        follow.frame(at(400.0, 1000.0), QUIET, 0);
        follow
    }

    #[test]
    fn starts_stuck_and_keeps_asking_for_the_bottom() {
        let mut follow = Follow::new();
        // 아직 아무것도 그리지 않아 잰 값이 0이어도 맨 아래를 청한다.
        assert_eq!(follow.frame(at(0.0, 0.0), QUIET, 0), Frame { to_bottom: true, ..Frame::default() });
        // 내용이 늘어 max가 커져도, 화면이 맨 아래로 내린 뒤에는 그대로 붙어 있다.
        let step = follow.frame(at(1000.0, 1000.0), QUIET, 0);
        assert!(step.moved && step.to_bottom && follow.stuck());
    }

    #[test]
    fn scrolling_up_releases_and_coming_back_sticks_again() {
        let mut follow = at_bottom();
        let step = follow.frame(at(400.0, 1000.0), QUIET, 1000);
        assert!(step.moved && !step.to_bottom && !follow.stuck());
        // 움직이지 않은 그림에서는 아무 일도 없다.
        assert_eq!(follow.frame(at(400.0, 1000.0), UNREAD, 2000), Frame::default());
        // 맨 아래에서 4px 안이면 붙은 것이다.
        let step = follow.frame(at(997.0, 1000.0), QUIET, 3000);
        assert!(step.to_bottom && follow.stuck());
    }

    #[test]
    fn reaching_the_bottom_with_unread_reports_seen() {
        let mut follow = scrolled_up();
        assert!(!follow.frame(at(700.0, 1000.0), UNREAD, 1000).seen, "맨 아래가 아니면 읽은 것이 아니다");
        assert!(follow.frame(at(1000.0, 1000.0), UNREAD, 2000).seen);
        // 읽지 않은 것이 없으면 알리지 않는다.
        let mut follow = scrolled_up();
        assert!(!follow.frame(at(1000.0, 1000.0), QUIET, 2000).seen);
    }

    #[test]
    fn a_scroll_right_after_a_program_move_is_not_seen() {
        // 다른 사람의 글이 붙어 맨 아래로 따라 내려간 직후다.
        let mut follow = at_bottom();
        follow.received(false, false, at(1000.0, 1000.0), 5000);
        let step = follow.frame(at(1040.0, 1040.0), UNREAD, 5000 + u64::from(SCROLL_SUPPRESS_MS) - 1);
        assert!(step.moved && step.to_bottom && !step.seen);
        // 막는 시간이 지난 뒤의 스크롤은 사용자가 한 것으로 본다.
        follow.frame(at(900.0, 1040.0), UNREAD, 6000);
        assert!(follow.frame(at(1040.0, 1040.0), UNREAD, 6100).seen);
    }

    #[test]
    fn own_message_always_goes_to_the_bottom() {
        let mut follow = scrolled_up();
        follow.received(true, false, at(400.0, 1000.0), 0);
        assert!(follow.frame(at(400.0, 1040.0), QUIET, 0).to_bottom);
    }

    #[test]
    fn others_message_keeps_the_place_while_reading_above() {
        let mut follow = scrolled_up();
        follow.received(false, false, at(400.0, 1000.0), 0);
        assert_eq!(follow.frame(at(400.0, 1040.0), UNREAD, 1000), Frame::default());
        // 창이 뒤에 있어도 올려 읽던 중이면 구분선을 재지 않는다.
        follow.received(false, true, at(400.0, 1040.0), 2000);
        assert_eq!(follow.frame(at(400.0, 1080.0), UNREAD, 3000), Frame::default());
    }

    #[test]
    fn inactive_message_at_the_bottom_stops_at_the_unread_marker() {
        let mut follow = at_bottom();
        follow.received(false, true, at(1000.0, 1000.0), 0);
        let step = follow.frame(at(1000.0, 1600.0), UNREAD, 0);
        assert_eq!(step, Frame { measure_marker: true, ..Frame::default() });
        // 재 달라는 청은 한 번만 한다.
        assert!(!follow.frame(at(1000.0, 1600.0), UNREAD, 10).measure_marker);
        // 구분선이 1500에 있고 창이 500이면 1400까지만 내린다.
        assert_eq!(follow.marker_measured(Some(1500.0), at(1000.0, 1600.0), 500.0, 20), MarkerStep::ScrollTo(1400.0));
        // 그 이동은 사용자가 한 것이 아니고, 맨 아래가 아니므로 붙지도 않는다.
        let step = follow.frame(at(1400.0, 1600.0), UNREAD, 30);
        assert!(step.moved && !step.seen && !step.to_bottom);
        // 두 번 재지 않는다.
        assert_eq!(follow.marker_measured(Some(1500.0), at(1400.0, 1600.0), 500.0, 40), MarkerStep::Idle);
    }

    #[test]
    fn marker_near_the_end_scrolls_to_the_bottom_without_seen() {
        let mut follow = at_bottom();
        follow.received(false, true, at(1000.0, 1000.0), 0);
        follow.frame(at(1000.0, 1040.0), UNREAD, 0);
        // 구분선이 창 위 20% 아래에 있으면 맨 아래까지 간다.
        assert_eq!(follow.marker_measured(Some(1400.0), at(1000.0, 1040.0), 500.0, 20), MarkerStep::ScrollTo(1040.0));
        let step = follow.frame(at(1040.0, 1040.0), UNREAD, 30);
        assert!(step.to_bottom && !step.seen, "창이 뒤에 있는 동안 내려간 것은 읽은 것이 아니다");
    }

    #[test]
    fn missing_marker_falls_back_to_the_bottom() {
        let mut follow = at_bottom();
        follow.received(false, true, at(1000.0, 1000.0), 0);
        assert!(!follow.frame(at(1000.0, 1040.0), QUIET, 0).to_bottom);
        assert_eq!(follow.marker_measured(None, at(1000.0, 1040.0), 500.0, 20), MarkerStep::Bottom);
        assert!(follow.frame(at(1000.0, 1040.0), QUIET, 30).to_bottom);
    }

    #[test]
    fn marker_measured_without_a_request_does_nothing() {
        let mut follow = scrolled_up();
        let before = follow.clone();
        assert_eq!(follow.marker_measured(Some(100.0), at(400.0, 1000.0), 500.0, 9000), MarkerStep::Idle);
        assert_eq!(follow, before);
    }

    #[test]
    fn older_is_asked_once_near_the_top() {
        let mut follow = scrolled_up();
        assert!(!follow.frame(at(60.0, 1000.0), OLDER, 1000).older, "60px부터는 아직 아니다");
        assert!(follow.frame(at(59.0, 1000.0), OLDER, 1100).older);
        // 답이 오기 전에는 더 올려도 다시 청하지 않는다.
        assert!(!follow.frame(at(10.0, 1000.0), OLDER, 1200).older);
        // 더 그릴 기록이 없으면 청하지 않는다.
        let mut follow = scrolled_up();
        assert!(!follow.frame(at(0.0, 1000.0), QUIET, 1000).older);
    }

    #[test]
    fn older_lines_keep_the_place_from_the_bottom() {
        let mut follow = scrolled_up();
        assert!(follow.frame(at(20.0, 1000.0), OLDER, 1000).older);
        assert!(!follow.placing());
        follow.lines_changed(true, at(20.0, 1000.0));
        assert!(follow.placing() && !follow.stuck());
        // 앞에 2000px이 붙으면 맨 아래에서 980 떨어진 2020에 선다.
        assert_eq!(follow.placed(Some(3000.0)), Some(2020.0));
        assert!(!follow.placing());
        // 그 이동은 스크롤로 보지 않으므로 아무 일도 없다.
        assert_eq!(follow.frame(at(2020.0, 3000.0), OLDER, 1100), Frame::default());
        // 다시 맨 위로 올리면 또 청한다.
        assert!(follow.frame(at(30.0, 3000.0), OLDER, 1200).older);
    }

    #[test]
    fn older_is_not_asked_while_a_place_is_pending() {
        let mut follow = scrolled_up();
        assert!(follow.frame(at(20.0, 1000.0), OLDER, 1000).older);
        follow.lines_changed(true, at(20.0, 1000.0));
        // 새 줄을 재기 전의 그림에서 위치가 달라져도 청하지 않는다.
        assert!(!follow.frame(at(10.0, 1000.0), OLDER, 1100).older);
    }

    #[test]
    fn placed_clamps_and_survives_a_failed_measure() {
        let mut follow = scrolled_up();
        follow.frame(at(20.0, 1000.0), OLDER, 1000);
        follow.lines_changed(true, at(20.0, 1000.0));
        // 내용이 줄어 있으면 맨 위에 선다.
        assert_eq!(follow.placed(Some(500.0)), Some(0.0));
        // 잴 수 없었으면 옮기지 않고, 기다리던 것만 지운다.
        let mut follow = scrolled_up();
        follow.frame(at(20.0, 1000.0), OLDER, 1000);
        follow.lines_changed(true, at(20.0, 1000.0));
        assert_eq!(follow.placed(None), None);
        assert!(!follow.placing());
        // 기다리던 것이 없으면 아무것도 하지 않는다.
        assert_eq!(scrolled_up().placed(Some(3000.0)), None);
    }

    #[test]
    fn a_change_without_new_lines_ends_the_wait_for_older() {
        let mut follow = scrolled_up();
        assert!(follow.frame(at(20.0, 1000.0), OLDER, 1000).older);
        follow.lines_changed(false, at(20.0, 1000.0));
        assert!(!follow.placing());
        assert!(follow.frame(at(10.0, 1000.0), OLDER, 1100).older, "다시 청할 수 있다");
        // 이전 기록을 청하지 않았으면 줄이 늘어도 자리를 따로 잡지 않는다.
        let mut follow = at_bottom();
        follow.lines_changed(true, at(1000.0, 1000.0));
        assert!(!follow.placing() && follow.stuck());
    }

    #[test]
    fn restored_starts_over_at_the_bottom() {
        let mut follow = scrolled_up();
        follow.frame(at(20.0, 1000.0), OLDER, 1000);
        follow.lines_changed(true, at(20.0, 1000.0));
        follow.restored(2000);
        assert!(follow.stuck() && !follow.placing());
        // 새 기록의 맨 아래로 내려간 것은 읽은 것으로 치지 않는다.
        let step = follow.frame(at(700.0, 700.0), UNREAD, 2100);
        assert!(step.to_bottom && !step.seen);
        // 이전 기록도 다시 청할 수 있다.
        assert!(follow.frame(at(10.0, 700.0), OLDER, 3000).older);
    }

    #[test]
    fn jumped_is_not_a_scroll_but_release_is() {
        // 화면이 스스로 옮긴 자리는 스크롤로 보지 않는다.
        let mut follow = at_bottom();
        follow.jumped(30.0);
        assert_eq!(follow.frame(at(30.0, 1000.0), OLDER, 1000), Frame::default());
        // 떼기만 했으면 뒤따르는 이동을 사용자가 한 것으로 본다.
        let mut follow = at_bottom();
        follow.release();
        let step = follow.frame(at(0.0, 1000.0), OLDER, 1000);
        assert!(step.moved && step.older && !step.to_bottom);
    }
}
