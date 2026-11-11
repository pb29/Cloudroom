//! 구름 채팅 목록 상태. (main.js receiveChat/restoreChat/chatGrouped/clearChatUnread/chatSeen/notifyChat/chatListMarkup)
//!
//! 시계와 DOM을 쓰지 않는다. 시각(`now_ms`)과 "창이 활성인지"는 호출자가 넘기고, 스크롤 위치가 필요한 결정은 계획(`ScrollPlan`)으로 돌려준다.
//!
//! 알아 둘 점 (JS 그대로):
//! - 날짜 구분선은 없다. 날짜가 바뀌면 묶음만 끊기고, 시각 문구가 "어제/그저께/날짜"로 달라질 뿐이다.
//! - 내 메시지와 남의 메시지는 같은 모양으로 그린다 (`mine`은 소리/알림/스크롤 결정에만 쓰인다).
//! - 목록 길이 상한 1000개만 JS가 한다. 18시간 보관은 백엔드 cachefile.rs의 일이며 JS는 하지 않는다.
//! - 읽지 않은 표시(`unread`)는 한 번에 하나만 생긴다 (첫 안 읽은 메시지 위에 구분선).

use crate::format::{LocalDateTime, format_chat_time};
use crate::links::{Segment, split_links};
use crate::room::{DEFAULT_EMOJI, GUEST_NAME, RoomState};
use serde::{Deserialize, Deserializer, Serialize};

/// 채팅 목록 최대 길이. main.js L168.
pub const CHAT_LOG_MAX: usize = 1000;
/// 읽지 않은 구분선이 채팅창 위에서 이 비율 위치에 올 때까지만 자동 스크롤한다. main.js L169.
pub const UNREAD_MARKER_RATIO: f64 = 0.2;
/// 한 번에 그리는 채팅 수. 위로 스크롤하면 이만큼씩 더 그린다. main.js L170.
pub const CHAT_PAGE: usize = 100;
/// 같은 사람의 연속 메시지를 한 묶음으로 보는 최대 간격(ms). main.js L171.
pub const CHAT_GROUP_MS: i64 = 5 * 60 * 1000;
/// 백엔드 채팅 캐시의 보관 시간(ms). JS는 쓰지 않고 cachefile.rs가 적용한다. (참고용)
pub const BACKEND_CHAT_TTL_MS: i64 = 18 * 60 * 60 * 1000;
/// 읽지 않은 구분선 글. main.js L995.
pub const UNREAD_LABEL: &str = "읽지 않은 메시지";
/// 맨 아래로 보는 허용 오차(px). nearChatBottom, main.js L1077.
pub const NEAR_BOTTOM_PX: f64 = 4.0;
/// 창이 다시 활성화된 뒤 "읽음"으로 확인하기까지 기다리는 시간(ms). main.js L1284.
pub const SEEN_DELAY_MS: u32 = 1500;
/// 프로그램이 스크롤한 직후 사용자 스크롤로 보지 않는 시간(ms). setChatScroll, main.js L1068.
pub const SCROLL_SUPPRESS_MS: u32 = 150;

/// 채팅 한 줄. 서버 메시지와 백엔드 캐시(history) 항목이 같은 모양이다.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ChatEntry {
    /// 보낸 사람 슬롯.
    pub slot: Option<i64>,
    /// 보낸 사람 접속 식별자.
    pub cid: Option<String>,
    /// 보낸 때의 별명 (비어 있을 수 있다).
    pub nick: String,
    /// 보낸 때의 이모지 id.
    pub emoji: Option<String>,
    /// 내용 (비어 있지 않다).
    pub text: String,
    /// 보낸 시각 (ms).
    #[serde(deserialize_with = "lenient_ms")]
    pub time: i64,
    /// 읽지 않은 메시지의 첫 줄 표시. 저장하지 않는다.
    #[serde(skip)]
    pub unread: bool,
}

fn lenient_ms<'de, D: Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    let value = Option::<f64>::deserialize(d)?;
    Ok(value.filter(|v| v.is_finite()).map_or(0, |v| v as i64))
}

/// 서버의 `chat` 메시지.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct IncomingChat {
    /// 보낸 사람 슬롯.
    pub slot: Option<i64>,
    /// 보낸 사람 접속 식별자.
    pub cid: Option<String>,
    /// 별명.
    pub nick: Option<String>,
    /// 이모지 id.
    pub emoji: Option<String>,
    /// 내용.
    pub text: Option<String>,
    /// 보낸 시각 (ms). 0이거나 없으면 받은 시각.
    pub time: Option<f64>,
}

/// 메시지를 받을 때의 환경.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReceiveCtx {
    /// 현재 시각 (ms).
    pub now_ms: i64,
    /// 창이 보이고 포커스가 있다 (isClientActive).
    pub client_active: bool,
    /// 채팅 알림음을 백엔드가 이미 냈다.
    pub notified: bool,
    /// 창이 숨겨진 동안 백엔드가 알림을 이미 띄웠다.
    pub toasted: bool,
    /// macOS인가 (작업표시줄 점멸 없음).
    pub is_mac: bool,
    /// 설정 chatTrayNotify !== false.
    pub tray_notify: bool,
    /// 설정 chatTaskbarFlash !== false.
    pub taskbar_flash: bool,
    /// 채팅 목록이 화면에 있는가 (구름 화면이고 목록이 그려져 있음).
    pub list_visible: bool,
}

/// 트레이/토스트 알림 요청. `show_chat_notification`의 인자와 같다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatNotification {
    /// 제목: 별명 → 보낸 사람 핸들 → "게스트".
    pub title: String,
    /// 본문.
    pub body: String,
    /// 이모지 id.
    pub emoji: String,
}

/// 목록 화면을 어떻게 고칠지.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListUpdate {
    /// 목록이 안 보여서 그리지 않는다.
    NotDrawn,
    /// 새 줄 하나만 끝에 붙인다.
    Append,
    /// 상한을 넘어 맨 앞이 지워졌으므로 목록 전체를 다시 그린다.
    RedrawAll,
}

/// 메시지 수신 결과.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReceiveOutcome {
    /// 목록에 추가했다. 내용이 비면 false.
    pub appended: bool,
    /// 채팅 알림음을 낼지 ("cloud_chat").
    pub play_chat_sound: bool,
    /// 작업표시줄을 깜박일지 (flash_taskbar on).
    pub flash_taskbar: bool,
    /// 띄울 알림.
    pub notification: Option<ChatNotification>,
    /// 이 메시지에 읽지 않음 표시를 달았다.
    pub marked_unread: bool,
    /// 내가 보낸 메시지인가.
    pub mine: bool,
    /// 창이 비활성이었는가 (스크롤 계획에 쓴다).
    pub inactive: bool,
    /// 목록 갱신 방법.
    pub update: ListUpdate,
}

/// 스크롤 계획.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ScrollPlan {
    /// 맨 아래로 내린다.
    StickBottom,
    /// 위치를 그대로 두고 가장자리 그림자만 갱신한다.
    Keep,
    /// 읽지 않은 구분선이 위에서 `UNREAD_MARKER_RATIO` 지점을 넘지 않도록 내린다 (`limited_scroll_top`).
    UpToUnreadMarker,
}

/// 새 메시지 뒤 스크롤 결정.
// 내 메시지는 항상 아래로, 위로 올려 읽는 중이면 그대로, 아니면 아래로(비활성이고 구분선이 있으면 구분선 앞까지만). main.js L1189.
pub fn scroll_after_receive(mine: bool, was_at_bottom: bool, inactive: bool, marker_present: bool) -> ScrollPlan {
    if mine { return ScrollPlan::StickBottom; }
    if !was_at_bottom { return ScrollPlan::Keep; }
    if inactive && marker_present { ScrollPlan::UpToUnreadMarker } else { ScrollPlan::StickBottom }
}

/// 구분선까지만 내리는 스크롤 값: `min(bottom, max(scrollTop, markerTop - clientHeight * 0.2))`.
// main.js L1196.
pub fn limited_scroll_top(bottom: f64, scroll_top: f64, marker_top: f64, client_height: f64) -> f64 {
    let limit = marker_top - client_height * UNREAD_MARKER_RATIO;
    bottom.min(scroll_top.max(limit))
}

/// 맨 아래 근처인가. nearChatBottom, main.js L1077.
pub fn near_bottom(scroll_height: f64, scroll_top: f64, client_height: f64) -> bool {
    scroll_height - scroll_top - client_height < NEAR_BOTTOM_PX
}

/// 읽음 처리 결과: 백엔드에 알릴 일.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClearUnread {
    /// 작업표시줄 점멸을 끈다 (macOS가 아닐 때).
    pub flash_off: bool,
    /// 백엔드가 남긴 알림을 지운다 (`clear_chat_notifications`).
    pub clear_notifications: bool,
}

/// 보여 줄 메시지 한 줄. 화면 밖(ms -> 지역 시각) 변환은 호출자가 한다.
#[derive(Debug, Clone, PartialEq)]
pub enum MessageKind<'a> {
    /// 앞 메시지에 이어지는 줄: 내용만.
    Continuation {
        /// 링크가 나뉜 내용.
        segments: Vec<Segment<'a>>,
    },
    /// 머리글이 있는 첫 줄.
    Full {
        /// 읽지 않은 구분선을 위에 그릴지.
        unread_divider: bool,
        /// 이모지 id.
        emoji: String,
        /// 별명 (비면 "게스트").
        nick: String,
        /// 시각 문구 ("오후 3:05", "어제 …").
        time_text: String,
        /// 링크가 나뉜 내용.
        segments: Vec<Segment<'a>>,
    },
}

/// 목록의 한 줄.
#[derive(Debug, Clone, PartialEq)]
pub struct MessageView<'a> {
    /// 전체 기록 안 위치.
    pub index: usize,
    /// 내가 보낸 메시지인가 (JS는 모양을 달리하지 않는다).
    pub mine: bool,
    /// 모양.
    pub kind: MessageKind<'a>,
}

/// 같은 사람이 5분 안에 같은 날 이어서 보낸 메시지인가. 읽지 않은 표시가 붙은 줄은 묶지 않는다. chatGrouped, main.js L986.
pub fn chat_grouped(entry: &ChatEntry, prev: Option<&ChatEntry>, to_local: &dyn Fn(i64) -> LocalDateTime) -> bool {
    let Some(prev) = prev else { return false };
    if entry.unread { return false; }
    if prev.slot != entry.slot || prev.cid != entry.cid { return false; }
    let gap = entry.time - prev.time;
    if !(0..=CHAT_GROUP_MS).contains(&gap) { return false; }
    let (a, b) = (to_local(prev.time), to_local(entry.time));
    (a.year, a.month, a.day) == (b.year, b.month, b.day)
}

/// 서버로 보낼 알림 호출 인자 (`show_chat_notification`).
pub type ShowChatNotificationArgs = ChatNotification;

/// `set_chat_alerts` 인자. 창이 숨겨진 동안 백엔드가 직접 알림을 띄우므로 설정을 미리 알려 준다. main.js L1157.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ChatAlertsArgs {
    /// 트레이 알림.
    pub tray: bool,
    /// 작업표시줄 점멸.
    pub flash: bool,
}

/// 백엔드 채팅 캐시 호출.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatCacheCommand {
    /// 캐시를 모두 지운다 (`clear_chat_cache`). 로그아웃할 때. main.js L2840.
    Clear,
    /// 예전 WebView 저장소의 기록을 옮긴다 (`import_chat_cache { cache }`). main.js L1213.
    Import(String),
}

impl ChatCacheCommand {
    /// invoke 명령 이름.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Clear => "clear_chat_cache",
            Self::Import(_) => "import_chat_cache",
        }
    }

    /// invoke 인자 JSON.
    pub fn args(&self) -> serde_json::Value {
        match self {
            Self::Clear => serde_json::json!({}),
            Self::Import(cache) => serde_json::json!({ "cache": cache }),
        }
    }
}

/// 예전 저장소에 남은 기록이 있으면 옮기는 호출을 돌려준다.
// 비어 있으면 아무것도 하지 않는다. 성공하면 호출자가 예전 항목을 지운다. migrateLegacyChatCache, main.js L1213.
pub fn migrate_legacy_cache(legacy: Option<&str>) -> Option<ChatCacheCommand> {
    legacy.filter(|text| !text.is_empty()).map(|text| ChatCacheCommand::Import(text.to_string()))
}

/// 채팅 기록과 화면에 그리는 개수. main.js의 chatLog/chatShown.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatState {
    log: Vec<ChatEntry>,
    shown: usize,
}

impl Default for ChatState {
    fn default() -> Self {
        Self { log: Vec::new(), shown: CHAT_PAGE }
    }
}

impl ChatState {
    /// 빈 기록.
    pub fn new() -> Self {
        Self::default()
    }

    /// 전체 기록.
    pub fn log(&self) -> &[ChatEntry] {
        &self.log
    }

    /// 지금 그리는 개수 (`chatShown`).
    pub fn shown(&self) -> usize {
        self.shown
    }

    /// 읽지 않은 메시지가 있는가.
    pub fn has_unread(&self) -> bool {
        self.log.iter().any(|e| e.unread)
    }

    /// 구름에 (다시) 들어올 때 백엔드가 준 기록으로 시작한다.
    // 읽지 않음 표시는 지우고, 개수는 100으로 되돌린다. 상한은 여기서 적용하지 않는다 (JS 그대로). restoreChat, main.js L1202.
    // 배열이 아니면 빈 기록. 읽을 수 없는 항목은 건너뛴다 (JS는 빈 객체로 남기지만 그릴 수 없다).
    pub fn restore(&mut self, history: Option<&serde_json::Value>) {
        self.log = match history.and_then(|v| v.as_array()) {
            Some(items) => items.iter().filter_map(|item| serde_json::from_value::<ChatEntry>(item.clone()).ok()).collect(),
            None => Vec::new(),
        };
        self.shown = CHAT_PAGE;
    }

    /// 떠나거나 닫혔을 때 기록을 비운다. 그리는 개수는 그대로 둔다 (JS는 다음 입장 때 `restore`로 되돌린다). main.js L2480/L2504.
    pub fn clear(&mut self) {
        self.log.clear();
    }

    /// 위로 스크롤해 이전 기록을 100개 더 그린다. 더 그릴 것이 없으면 false. showOlderChat, main.js L1005.
    pub fn show_older(&mut self) -> bool {
        if self.shown >= self.log.len() { return false; }
        self.shown = self.log.len().min(self.shown + CHAT_PAGE);
        true
    }

    /// 화면에 그리는 첫 기록 위치. main.js L1001.
    pub fn visible_start(&self) -> usize {
        self.log.len().saturating_sub(self.shown)
    }

    /// 메시지를 받는다. 소리, 읽지 않음, 작업표시줄 점멸, 알림을 정한다. receiveChat, main.js L1165.
    pub fn receive(&mut self, room: &RoomState, message: &IncomingChat, ctx: &ReceiveCtx) -> ReceiveOutcome {
        let text = message.text.clone().unwrap_or_default();
        let time = match message.time {
            Some(t) if t.is_finite() && t != 0.0 => t as i64,
            _ => ctx.now_ms,
        };
        let mut entry = ChatEntry {
            slot: message.slot,
            cid: message.cid.clone(),
            nick: message.nick.clone().unwrap_or_default(),
            emoji: message.emoji.clone(),
            text,
            time,
            unread: false,
        };
        let inactive = !ctx.client_active;
        let mine = entry.slot.is_some() && entry.slot == Some(room.my_slot);
        let mut outcome = ReceiveOutcome {
            appended: false,
            play_chat_sound: false,
            flash_taskbar: false,
            notification: None,
            marked_unread: false,
            mine,
            inactive,
            update: ListUpdate::NotDrawn,
        };
        if entry.text.is_empty() { return outcome; }
        let sender = entry.slot.and_then(|slot| room.member(slot));
        let sender_muted = room.is_muted(sender);
        // 알림음: 백엔드가 이미 냈거나 내 메시지면 없음. 보낸 사람을 모르면 낸다. main.js L1170.
        if !mine && !ctx.notified && (sender.is_none() || !sender_muted) { outcome.play_chat_sound = true; }
        // 읽지 않음: 창이 비활성이거나 백엔드가 알림을 띄웠고, 내 것이 아니며, 아직 안 읽은 것이 없을 때만 첫 하나. main.js L1175.
        if (inactive || ctx.toasted) && !mine && !self.has_unread() {
            entry.unread = true;
            outcome.marked_unread = true;
            if inactive && !ctx.toasted && !ctx.is_mac && ctx.taskbar_flash { outcome.flash_taskbar = true; }
        }
        // 알림: 창이 비활성이고 백엔드가 띄우지 않았을 때. 설정이 꺼졌거나 음소거한 사람이면 없음. notifyChat, main.js L1141.
        if inactive && !mine && !ctx.toasted && ctx.tray_notify && !(sender.is_some() && sender_muted) {
            let title = if !entry.nick.is_empty() {
                entry.nick.clone()
            } else {
                match sender.and_then(|m| m.handle.as_deref()).filter(|h| !h.is_empty()) {
                    Some(handle) => handle.to_string(),
                    None => GUEST_NAME.to_string(),
                }
            };
            let emoji = entry.emoji.clone().filter(|e| !e.is_empty()).unwrap_or_else(|| DEFAULT_EMOJI.to_string());
            outcome.notification = Some(ChatNotification { title, body: entry.text.clone(), emoji });
        }
        self.log.push(entry);
        self.shown += 1;
        let overflow = self.log.len() > CHAT_LOG_MAX;
        if overflow { self.log.remove(0); }
        outcome.appended = true;
        outcome.update = if !ctx.list_visible {
            ListUpdate::NotDrawn
        } else if overflow {
            ListUpdate::RedrawAll
        } else {
            ListUpdate::Append
        };
        outcome
    }

    /// 읽음 처리: 읽지 않음 표시를 모두 지운다.
    // 읽지 않은 것이 없으면 None. 화면에서는 구분선을 지우고, 지우기 전에 맨 아래였다면 맨 아래로 다시 맞춘다. clearChatUnread, main.js L1094.
    pub fn clear_unread(&mut self, is_mac: bool) -> Option<ClearUnread> {
        if !self.has_unread() { return None; }
        for entry in &mut self.log { entry.unread = false; }
        Some(ClearUnread { flash_off: !is_mac, clear_notifications: true })
    }

    /// 사용자가 채팅을 봤을 때(스크롤, 포커스 후 1.5초): 창이 활성이고 맨 아래일 때만 읽음 처리. chatSeen, main.js L1107.
    pub fn seen(&mut self, client_active: bool, at_bottom: bool, is_mac: bool) -> Option<ClearUnread> {
        if client_active && at_bottom { self.clear_unread(is_mac) } else { None }
    }

    /// 기록 안 한 줄의 화면 모양. 앞 줄과 이어지는지(`chat_grouped`)에 따라 달라진다. chatMessageMarkup, main.js L993.
    pub fn message_view_at(&self, index: usize, my_slot: i64, now: &LocalDateTime, use_24h: bool, to_local: &dyn Fn(i64) -> LocalDateTime) -> Option<MessageView<'_>> {
        let entry = self.log.get(index)?;
        let prev = index.checked_sub(1).and_then(|i| self.log.get(i));
        Some(Self::view_of(index, entry, prev, my_slot, now, use_24h, to_local))
    }

    /// 지금 그려야 할 줄 전체 (최근 `shown`개). 첫 줄은 앞 줄이 없는 것으로 친다. chatListMarkup, main.js L1000.
    pub fn list_view(&self, my_slot: i64, now: &LocalDateTime, use_24h: bool, to_local: &dyn Fn(i64) -> LocalDateTime) -> Vec<MessageView<'_>> {
        let start = self.visible_start();
        (start..self.log.len())
            .map(|index| {
                let prev = if index > start { self.log.get(index - 1) } else { None };
                Self::view_of(index, &self.log[index], prev, my_slot, now, use_24h, to_local)
            })
            .collect()
    }

    fn view_of<'a>(index: usize, entry: &'a ChatEntry, prev: Option<&ChatEntry>, my_slot: i64, now: &LocalDateTime, use_24h: bool, to_local: &dyn Fn(i64) -> LocalDateTime) -> MessageView<'a> {
        let segments = split_links(&entry.text);
        let mine = entry.slot.is_some() && entry.slot == Some(my_slot);
        let kind = if chat_grouped(entry, prev, to_local) {
            MessageKind::Continuation { segments }
        } else {
            MessageKind::Full {
                unread_divider: entry.unread,
                emoji: entry.emoji.clone().filter(|e| !e.is_empty()).unwrap_or_else(|| DEFAULT_EMOJI.to_string()),
                nick: if entry.nick.is_empty() { GUEST_NAME.to_string() } else { entry.nick.clone() },
                time_text: format_chat_time(&to_local(entry.time), now, use_24h),
                segments,
            }
        };
        MessageView { index, mine, kind }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::room::{Member, RoomUpdate, XorShift64};

    /// 테스트용 UTC 변환. ms -> 지역 시각 조각.
    fn utc(ms: i64) -> LocalDateTime {
        let secs = ms.div_euclid(1000);
        let days = secs.div_euclid(86_400);
        let rem = secs.rem_euclid(86_400);
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = doy - (153 * mp + 2) / 5 + 1;
        let month = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = yoe + era * 400 + i64::from(month <= 2);
        LocalDateTime { year: year as i32, month: month as u32, day: day as u32, hour: (rem / 3600) as u32, minute: (rem % 3600 / 60) as u32 }
    }

    const T0: i64 = 1_700_000_000_000; // 2023-11-14 22:13:20 UTC

    fn room() -> RoomState {
        let mut room = RoomState::new();
        let member = |slot: i64, nick: &str| Member { slot, cid: Some(format!("c{slot}")), nick: Some(nick.into()), ..Member::default() };
        let update = RoomUpdate { me: Some(0), host: Some(0), members: vec![member(0, "me"), member(1, "a"), member(2, "b")], ..RoomUpdate::default() };
        room.on_joined(&update, false, 0, &mut XorShift64(1));
        room
    }

    fn ctx() -> ReceiveCtx {
        ReceiveCtx { now_ms: T0, client_active: true, notified: false, toasted: false, is_mac: false, tray_notify: true, taskbar_flash: true, list_visible: true }
    }

    fn msg(slot: i64, text: &str) -> IncomingChat {
        IncomingChat { slot: Some(slot), cid: Some(format!("c{slot}")), nick: Some(format!("n{slot}")), emoji: None, text: Some(text.into()), time: Some(T0 as f64) }
    }

    fn entry(slot: i64, time: i64) -> ChatEntry {
        ChatEntry { slot: Some(slot), cid: Some(format!("c{slot}")), nick: "n".into(), emoji: None, text: "t".into(), time, unread: false }
    }

    #[test]
    fn active_other_message_plays_sound_only() {
        let mut chat = ChatState::new();
        let out = chat.receive(&room(), &msg(1, "안녕"), &ctx());
        assert!(out.appended && out.play_chat_sound && !out.mine && !out.inactive);
        assert!(!out.marked_unread && !out.flash_taskbar && out.notification.is_none());
        assert_eq!(out.update, ListUpdate::Append);
        assert_eq!(chat.log().len(), 1);
        assert_eq!(chat.shown(), CHAT_PAGE + 1);
    }

    #[test]
    fn own_message_is_silent_and_never_unread() {
        let mut chat = ChatState::new();
        let c = ReceiveCtx { client_active: false, ..ctx() };
        let out = chat.receive(&room(), &msg(0, "내 글"), &c);
        assert!(out.mine && out.appended);
        assert!(!out.play_chat_sound && !out.marked_unread && !out.flash_taskbar && out.notification.is_none());
        assert_eq!(scroll_after_receive(true, false, true, true), ScrollPlan::StickBottom);
    }

    #[test]
    fn inactive_marks_first_unread_flashes_once_and_notifies() {
        let mut chat = ChatState::new();
        let c = ReceiveCtx { client_active: false, ..ctx() };
        let first = chat.receive(&room(), &msg(1, "하나"), &c);
        assert!(first.marked_unread && first.flash_taskbar);
        let note = first.notification.unwrap();
        assert_eq!((note.title.as_str(), note.body.as_str(), note.emoji.as_str()), ("n1", "하나", DEFAULT_EMOJI));
        let second = chat.receive(&room(), &msg(2, "둘"), &c);
        assert!(!second.marked_unread && !second.flash_taskbar, "이미 안 읽은 것이 있으면 새로 표시하지 않는다");
        assert!(second.notification.is_some(), "알림은 계속 띄운다");
        assert!(chat.log()[0].unread && !chat.log()[1].unread);
    }

    #[test]
    fn toasted_marks_unread_without_own_notification() {
        let mut chat = ChatState::new();
        let c = ReceiveCtx { client_active: false, toasted: true, notified: true, ..ctx() };
        let out = chat.receive(&room(), &msg(1, "숨김"), &c);
        assert!(out.marked_unread && !out.flash_taskbar && out.notification.is_none() && !out.play_chat_sound);
        // 창이 활성이어도 toasted면 안 읽음으로 표시한다 (JS 그대로)
        let mut chat = ChatState::new();
        let c = ReceiveCtx { toasted: true, ..ctx() };
        assert!(chat.receive(&room(), &msg(1, "x"), &c).marked_unread);
    }

    #[test]
    fn mac_and_settings_suppress_flash_and_tray() {
        let mut chat = ChatState::new();
        let c = ReceiveCtx { client_active: false, is_mac: true, tray_notify: false, ..ctx() };
        let out = chat.receive(&room(), &msg(1, "x"), &c);
        assert!(out.marked_unread && !out.flash_taskbar && out.notification.is_none());
        let mut chat = ChatState::new();
        let c = ReceiveCtx { client_active: false, taskbar_flash: false, ..ctx() };
        let out = chat.receive(&room(), &msg(1, "x"), &c);
        assert!(!out.flash_taskbar && out.notification.is_some());
    }

    #[test]
    fn muted_sender_is_silent_but_still_listed_and_unread() {
        let mut room = room();
        room.set_user_volume(1, 0.0);
        let mut chat = ChatState::new();
        let c = ReceiveCtx { client_active: false, ..ctx() };
        let out = chat.receive(&room, &msg(1, "조용히"), &c);
        assert!(out.appended && !out.play_chat_sound && out.notification.is_none());
        assert!(out.marked_unread, "음소거해도 읽지 않음 표시는 달린다 (JS 그대로)");
        // 보낸 사람이 목록에 없으면 소리를 낸다
        let out = ChatState::new().receive(&room, &msg(9, "낯선 사람"), &ctx());
        assert!(out.play_chat_sound);
    }

    #[test]
    fn notified_flag_skips_sound() {
        let c = ReceiveCtx { notified: true, ..ctx() };
        assert!(!ChatState::new().receive(&room(), &msg(1, "x"), &c).play_chat_sound);
    }

    #[test]
    fn notification_title_fallbacks() {
        let mut room = room();
        room.members[1].handle = Some("h1".into());
        let c = ReceiveCtx { client_active: false, ..ctx() };
        let mut m = msg(1, "x");
        m.nick = Some(String::new());
        m.emoji = Some("1f600".into());
        let note = ChatState::new().receive(&room, &m, &c).notification.unwrap();
        assert_eq!((note.title.as_str(), note.emoji.as_str()), ("h1", "1f600"));
        let mut m = msg(7, "x");
        m.nick = None;
        let note = ChatState::new().receive(&room, &m, &c).notification.unwrap();
        assert_eq!(note.title, "게스트");
    }

    #[test]
    fn empty_text_is_dropped_and_time_falls_back() {
        let mut chat = ChatState::new();
        let out = chat.receive(&room(), &IncomingChat { text: Some(String::new()), ..msg(1, "") }, &ctx());
        assert!(!out.appended && chat.log().is_empty() && chat.shown() == CHAT_PAGE);
        assert!(!chat.receive(&room(), &IncomingChat { text: None, ..msg(1, "") }, &ctx()).appended);
        let mut m = msg(1, "x");
        m.time = Some(0.0);
        chat.receive(&room(), &m, &ctx());
        m.time = None;
        chat.receive(&room(), &m, &ctx());
        m.time = Some(f64::NAN);
        chat.receive(&room(), &m, &ctx());
        assert!(chat.log().iter().all(|e| e.time == T0));
    }

    #[test]
    fn log_is_capped_at_1000_and_redraws() {
        let mut chat = ChatState::new();
        for i in 0..CHAT_LOG_MAX {
            let mut m = msg(1, &format!("m{i}"));
            m.time = Some((T0 + i as i64) as f64);
            assert_eq!(chat.receive(&room(), &m, &ctx()).update, ListUpdate::Append);
        }
        assert_eq!(chat.log().len(), 1000);
        let out = chat.receive(&room(), &msg(1, "마지막"), &ctx());
        assert_eq!(out.update, ListUpdate::RedrawAll);
        assert_eq!(chat.log().len(), 1000);
        assert_eq!(chat.log()[0].text, "m1");
        assert_eq!(chat.log()[999].text, "마지막");
        // chatShown은 계속 늘지만 그리는 시작은 0
        assert_eq!(chat.visible_start(), 0);
        let hidden = ReceiveCtx { list_visible: false, ..ctx() };
        assert_eq!(chat.receive(&room(), &msg(1, "x"), &hidden).update, ListUpdate::NotDrawn);
    }

    #[test]
    fn grouping_rules() {
        let a = entry(1, T0);
        let b = entry(1, T0 + CHAT_GROUP_MS);
        assert!(chat_grouped(&b, Some(&a), &utc), "정확히 5분은 묶는다");
        assert!(!chat_grouped(&entry(1, T0 + CHAT_GROUP_MS + 1), Some(&a), &utc));
        assert!(!chat_grouped(&entry(2, T0 + 1), Some(&a), &utc), "다른 사람");
        let mut other_cid = entry(1, T0 + 1);
        other_cid.cid = Some("zzz".into());
        assert!(!chat_grouped(&other_cid, Some(&a), &utc), "같은 슬롯이라도 cid가 다르면 다른 사람");
        assert!(!chat_grouped(&entry(1, T0 - 1), Some(&a), &utc), "시간이 거꾸로면 묶지 않는다");
        assert!(!chat_grouped(&a, None, &utc));
        let mut unread = entry(1, T0 + 1);
        unread.unread = true;
        assert!(!chat_grouped(&unread, Some(&a), &utc), "읽지 않은 줄은 묶지 않는다");
        // 자정을 넘기면 5분 안이어도 끊는다 (23:59:00 기준 +2분은 다음 날, +30초는 같은 날)
        let before_midnight = 1_700_006_340_000; // 2023-11-14 23:59:00 UTC
        assert!(!chat_grouped(&entry(1, before_midnight + 120_000), Some(&entry(1, before_midnight)), &utc));
        assert!(chat_grouped(&entry(1, before_midnight + 30_000), Some(&entry(1, before_midnight)), &utc));
    }

    #[test]
    fn list_view_models() {
        let mut chat = ChatState::new();
        let mut m1 = msg(1, "첫 글 https://example.com/a, 끝");
        m1.time = Some(T0 as f64);
        chat.receive(&room(), &m1, &ctx());
        let mut m2 = msg(1, "이어서");
        m2.time = Some((T0 + 1000) as f64);
        chat.receive(&room(), &m2, &ctx());
        let mut m3 = msg(0, "내 글");
        m3.time = Some((T0 + 2000) as f64);
        m3.nick = Some(String::new());
        chat.receive(&room(), &m3, &ctx());
        let now = utc(T0 + 3000);
        let view = chat.list_view(0, &now, false, &utc);
        assert_eq!(view.len(), 3);
        match &view[0].kind {
            MessageKind::Full { unread_divider, emoji, nick, time_text, segments } => {
                assert!(!unread_divider);
                assert_eq!((emoji.as_str(), nick.as_str(), time_text.as_str()), (DEFAULT_EMOJI, "n1", "오후 10:13"));
                assert_eq!(segments.as_slice(), [Segment::Text("첫 글 "), Segment::Link("https://example.com/a"), Segment::Text(", 끝")]);
            }
            other => panic!("full expected, got {other:?}"),
        }
        assert!(matches!(&view[1].kind, MessageKind::Continuation { segments } if segments.as_slice() == [Segment::Text("이어서")]));
        assert!(view[2].mine && !view[0].mine);
        match &view[2].kind {
            MessageKind::Full { nick, .. } => assert_eq!(nick, "게스트"),
            other => panic!("full expected, got {other:?}"),
        }
        // 한 줄만 뽑아도 같은 모양
        assert_eq!(chat.message_view_at(1, 0, &now, false, &utc).unwrap(), view[1]);
        assert_eq!(chat.message_view_at(9, 0, &now, false, &utc), None);
    }

    #[test]
    fn list_view_window_and_show_older() {
        let mut chat = ChatState::new();
        let items: Vec<serde_json::Value> = (0..250).map(|i| serde_json::json!({"slot":1,"cid":"c1","nick":"n","text":format!("t{i}"),"time":T0 + i})).collect();
        chat.restore(Some(&serde_json::Value::Array(items)));
        assert_eq!((chat.log().len(), chat.shown(), chat.visible_start()), (250, 100, 150));
        let now = utc(T0);
        let view = chat.list_view(0, &now, true, &utc);
        assert_eq!(view.len(), 100);
        // 그리는 첫 줄은 앞 줄이 없는 것으로 쳐서 머리글이 붙는다
        assert!(matches!(view[0].kind, MessageKind::Full { .. }) && view[0].index == 150);
        assert!(matches!(view[1].kind, MessageKind::Continuation { .. }));
        assert!(chat.show_older());
        assert_eq!(chat.shown(), 200);
        assert!(chat.show_older());
        assert_eq!(chat.shown(), 250);
        assert!(!chat.show_older());
    }

    #[test]
    fn restore_strips_unread_and_resets_page() {
        let mut chat = ChatState::new();
        chat.shown = 5;
        let history = serde_json::json!([
            {"slot": 1, "cid": null, "nick": "a", "emoji": null, "text": "x", "time": 1700000000000u64, "unread": true},
            {"slot": 2, "nick": "b", "text": "y", "time": 1700000000500.0},
            "이상한 항목"
        ]);
        chat.restore(Some(&history));
        assert_eq!(chat.log().len(), 2);
        assert!(!chat.has_unread());
        assert_eq!((chat.shown(), chat.log()[1].time, chat.log()[1].cid.clone()), (CHAT_PAGE, 1_700_000_000_500, None));
        chat.restore(None);
        assert!(chat.log().is_empty());
        chat.restore(Some(&serde_json::json!({"not": "array"})));
        assert!(chat.log().is_empty());
        // 상한은 restore에서 적용하지 않는다
        let big: Vec<serde_json::Value> = (0..1200).map(|i| serde_json::json!({"text": "t", "time": i})).collect();
        chat.restore(Some(&serde_json::Value::Array(big)));
        assert_eq!(chat.log().len(), 1200);
        chat.clear();
        assert!(chat.log().is_empty());
    }

    #[test]
    fn unread_divider_and_clearing() {
        let mut chat = ChatState::new();
        let c = ReceiveCtx { client_active: false, ..ctx() };
        let mut first = msg(1, "a");
        first.time = Some(T0 as f64);
        chat.receive(&room(), &first, &ctx());
        let mut second = msg(1, "b");
        second.time = Some((T0 + 1000) as f64);
        chat.receive(&room(), &second, &c);
        let now = utc(T0);
        let view = chat.list_view(0, &now, false, &utc);
        assert!(matches!(&view[1].kind, MessageKind::Full { unread_divider: true, .. }), "읽지 않은 줄은 같은 사람이라도 머리글과 구분선");
        assert_eq!(UNREAD_LABEL, "읽지 않은 메시지");
        // 활성이어도 맨 아래가 아니면 읽음 처리하지 않는다
        assert_eq!(chat.seen(true, false, false), None);
        assert_eq!(chat.seen(false, true, false), None);
        assert_eq!(chat.seen(true, true, false), Some(ClearUnread { flash_off: true, clear_notifications: true }));
        assert!(!chat.has_unread());
        assert_eq!(chat.clear_unread(false), None);
        // 맥에서는 점멸을 끌 필요가 없다
        chat.receive(&room(), &msg(2, "c"), &c);
        assert_eq!(chat.clear_unread(true), Some(ClearUnread { flash_off: false, clear_notifications: true }));
    }

    #[test]
    fn scroll_decisions() {
        assert_eq!(scroll_after_receive(false, false, true, true), ScrollPlan::Keep);
        assert_eq!(scroll_after_receive(false, true, false, true), ScrollPlan::StickBottom);
        assert_eq!(scroll_after_receive(false, true, true, false), ScrollPlan::StickBottom);
        assert_eq!(scroll_after_receive(false, true, true, true), ScrollPlan::UpToUnreadMarker);
        // 구분선이 화면 위 20% 지점에 오도록: 높이 500, 구분선 y=900 -> 목표 800
        assert_eq!(limited_scroll_top(1000.0, 100.0, 900.0, 500.0), 800.0);
        assert_eq!(limited_scroll_top(700.0, 100.0, 900.0, 500.0), 700.0, "맨 아래를 넘지 않는다");
        assert_eq!(limited_scroll_top(1000.0, 850.0, 900.0, 500.0), 850.0, "뒤로 가지 않는다");
        assert!(near_bottom(1000.0, 497.0, 500.0));
        assert!(!near_bottom(1000.0, 496.0, 500.0));
    }

    #[test]
    fn backend_calls_and_json() {
        assert_eq!(migrate_legacy_cache(None), None);
        assert_eq!(migrate_legacy_cache(Some("")), None);
        let cmd = migrate_legacy_cache(Some("{\"A\":{}}")).unwrap();
        assert_eq!((cmd.name(), cmd.args()), ("import_chat_cache", serde_json::json!({"cache": "{\"A\":{}}"})));
        assert_eq!((ChatCacheCommand::Clear.name(), ChatCacheCommand::Clear.args()), ("clear_chat_cache", serde_json::json!({})));
        let note = ChatNotification { title: "t".into(), body: "b".into(), emoji: "e".into() };
        assert_eq!(serde_json::to_value(&note).unwrap(), serde_json::json!({"title":"t","body":"b","emoji":"e"}));
        assert_eq!(serde_json::to_value(ChatAlertsArgs { tray: true, flash: false }).unwrap(), serde_json::json!({"tray":true,"flash":false}));
        // 항목 직렬화에는 unread가 없다
        let json = serde_json::to_value(entry(1, 5)).unwrap();
        assert!(json.get("unread").is_none());
        assert_eq!(BACKEND_CHAT_TTL_MS, 64_800_000);
    }

    #[test]
    fn time_text_uses_relative_days() {
        let mut chat = ChatState::new();
        for (i, offset) in [0i64, 86_400_000, 2 * 86_400_000, 5 * 86_400_000].iter().enumerate() {
            let mut m = msg(i as i64 + 1, "t");
            m.time = Some((T0 - offset) as f64);
            chat.receive(&room(), &m, &ctx());
        }
        let now = utc(T0);
        let texts: Vec<String> = chat
            .list_view(0, &now, true, &utc)
            .into_iter()
            .map(|v| match v.kind {
                MessageKind::Full { time_text, .. } => time_text,
                MessageKind::Continuation { .. } => String::new(),
            })
            .collect();
        assert_eq!(texts, ["22:13", "어제 22:13", "그저께 22:13", "2023-11-09 22:13"]);
    }
}
