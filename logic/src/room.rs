//! 구름 안 멤버·자리·사용자 음량·더보기 규칙. (main.js syncSeats/orderedMembers 등)
//!
//! 시계, 난수, 전역 상태를 쓰지 않는다. 현재 시각(`now_ms`)과 난수(`Rand`)는 호출자가 넘긴다.
//! UI는 `RoomState::member_rows`가 돌려주는 줄 목록을 그대로 그리고, `diff_rows`로 이동 애니메이션을 정한다.

use crate::format::LocalDateTime;
use crate::layout::{MEMBER_ROWS_CAP, MEMBER_ROW_HEIGHT, member_rows};
use serde::{Deserialize, Serializer};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// 기본 프로필 이모지. main.js L21.
pub const DEFAULT_EMOJI: &str = "1f4a7";
/// 내가 음소거한 사용자에게 보이는 이모지. main.js L22.
pub const MUTED_EMOJI: &str = "1f507";
/// 자리비움일 때 내 이모지. main.js L228.
pub const SLEEP_EMOJI: &str = "1f634";
/// 이름이 없을 때 쓰는 표시 이름. main.js L840 membersMarkup.
pub const GUEST_NAME: &str = "게스트";
/// 자리 수 (0~15). main.js L2375 syncSeats.
pub const SEAT_COUNT: usize = 16;
/// 말하는 중 표시가 켜져 있는 시간(ms). main.js L772.
pub const SPEAKING_MS: i64 = 160;

/// 이 입력으로 말하는 중 표시를 켜 둘 시간(ms). 펜을 긋는 동안(33, 34)에는 0.3초마다 오는 다음 소식까지 켜 둔다.
pub fn speaking_ms(kind: u8) -> i64 {
    if matches!(kind, 33 | 34) { 700 } else { SPEAKING_MS }
}
/// 줄 이동 애니메이션 시간(ms). main.js L828 setMembersHtml.
pub const MEMBER_MOVE_MS: u32 = 300;
/// 새 멤버가 들어올 때 애니메이션 시간(ms). style.css L102 `.member.entering`.
pub const MEMBER_ENTER_MS: u32 = 300;
/// 프로필 요청 응답을 기다리는 시간(ms). main.js L2113.
pub const PROFILE_TIMEOUT_MS: u32 = 4000;
/// 프로필 열려 있는 동안 다시 요청하는 간격(ms). main.js L1510.
pub const PROFILE_REFRESH_MS: u32 = 1000;
/// 개발 빌드의 최근 입력 집계 구간(ms). main.js L1464.
pub const INPUT_RATE_WINDOW_MS: i64 = 10_000;

/// 기본값 고정 때문에 조작할 수 없을 때 안내. main.js L1354.
pub const PIN_TIP_BLOCKED: &str = "우클릭하여 기본값 고정 해제 후\n조작할 수 있습니다.";
/// 채팅을 더는 끌 수 없을 때 안내. main.js L1355.
pub const CHAT_TIP_LOCKED: &str = "이 구름에서는 이제 채팅을\n비활성화 할 수 없습니다.";
/// 고정 해제 안내. main.js L1356 switchTipText.
pub const PIN_TIP_UNPIN: &str = "우클릭해 기본값 고정을 해제합니다.";
/// 고정 안내. main.js L1356 switchTipText.
pub const PIN_TIP_PIN: &str = "우클릭해 활성화 상태를\n기본값으로 고정합니다.";
/// 호스트가 아닐 때 토글 옆 안내. main.js L1405.
pub const HOST_ONLY_TIP: &str = "호스트만 조작할 수 있습니다.";
/// 채팅 활성화 확인 문구. main.js L1287 chatDialogMarkup.
pub const CHAT_DIALOG_MESSAGE: &str = "이 구름에서 채팅 기능을 활성화하려 합니다.\n서버는 채팅 기록을 기록하지 않습니다.\n채팅 기능 활성화 후 5분이 지나면\n다시 비활성화 할 수 없습니다.";
/// 공개 구름 전환 확인 문구. main.js L1312 publicDialogMarkup.
pub const PUBLIC_DIALOG_MESSAGE: &str = "이 구름을 공개 구름으로 전환합니다.\n메인 메뉴에서 누구나 이 구름에\n코드 없이 참여할 수 있습니다.";
/// 기본값 고정 안내 팝업 문구. main.js L1333 pinTipMarkup.
pub const PIN_TIP_DIALOG_MESSAGE: &str = "공개 구름 및 채팅 토글 스위치를\n우클릭하여 구름을 띄울 때\n기본값으로 고정할 수 있습니다.";
/// 채팅 켜기 실패 토스트. main.js L1309 sendChatEnabled.
pub const TOAST_CHAT_ENABLE_FAILED: &str = "채팅을 활성화하지 못했어요.";
/// 채팅 끄기 실패 토스트. main.js L1309 sendChatEnabled.
pub const TOAST_CHAT_DISABLE_FAILED: &str = "채팅을 비활성화하지 못했어요.";
/// 공개 설정 실패 토스트. main.js L1341 setRoomPublic.
pub const TOAST_PUBLIC_FAILED: &str = "공개 설정을 바꾸지 못했어요.";
/// 프로필 불러오기 실패 토스트. main.js L2112 requestProfile.
pub const TOAST_PROFILE_FAILED: &str = "프로필을 불러오지 못했어요.";

/// JS 숫자처럼 정수면 `30`, 아니면 `30.5`로 직렬화한다. (serde_json은 `30.0`으로 쓰므로 JSON 모양을 JS와 맞춘다)
pub fn js_num<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    if value.is_finite() && value.fract() == 0.0 && value.abs() < 9_007_199_254_740_992.0 {
        serializer.serialize_i64(*value as i64)
    } else {
        serializer.serialize_f64(*value)
    }
}

/// 난수 공급자. 테스트에서는 고정 값을 돌려주는 구현을 쓴다.
pub trait Rand {
    /// `0..n` 안의 값을 돌려준다. (n >= 1)
    fn below(&mut self, n: usize) -> usize;
}

/// 작은 xorshift64 난수. 시드는 호출자가 정한다. (soundcore.rs `Rng`와 같은 식)
#[derive(Debug, Clone)]
pub struct XorShift64(pub u64);

impl Rand for XorShift64 {
    fn below(&mut self, n: usize) -> usize {
        let mut x = if self.0 == 0 { 0x9E37_79B9_7F4A_7C15 } else { self.0 };
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        if n <= 1 { 0 } else { (x % n as u64) as usize }
    }
}

/// 난수 구현이 범위를 벗어나도 패닉하지 않도록 `0..n`으로 자른다.
pub(crate) fn pick(rng: &mut dyn Rand, n: usize) -> usize {
    if n == 0 { 0 } else { rng.below(n).min(n - 1) }
}

/// 서버가 보내는 멤버. (`members` 메시지의 한 항목)
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Member {
    /// 슬롯 번호.
    pub slot: i64,
    /// 접속 식별자. 없으면 `slot-N`으로 구분한다.
    pub cid: Option<String>,
    /// 계정 식별자. 있으면 음량이 계정에 저장된다.
    pub uid: Option<String>,
    /// 표시 이름.
    pub nick: Option<String>,
    /// @핸들.
    pub handle: Option<String>,
    /// 프로필 이모지 id.
    pub emoji: Option<String>,
    /// 키보드 소리 팩 id.
    pub key: Option<String>,
    /// 마우스 소리 팩 id.
    pub mouse: Option<String>,
    /// 펜 소리 팩 id.
    pub pen: Option<String>,
    /// 연결이 끊긴 채 자리만 남은 상태.
    pub offline: bool,
    /// 입장 순서. 없으면 슬롯으로 정렬한다.
    pub order: Option<i64>,
    /// 끊겼다가 다시 연결한 멤버.
    pub reconnected: bool,
}

/// 빈 글자도 없는 것으로 보고 `fallback`을 쓴다 (JS `value || fallback`).
pub(crate) fn text_or<'a>(value: Option<&'a str>, fallback: &'a str) -> &'a str {
    value.filter(|v| !v.is_empty()).unwrap_or(fallback)
}

impl Member {
    /// 멤버를 구분하는 키: `cid`(비어 있지 않으면) 아니면 `slot-N`. memberMuteKey, main.js L792.
    pub fn key_id(&self) -> String {
        match self.cid.as_deref() {
            Some(cid) if !cid.is_empty() => cid.to_string(),
            _ => format!("slot-{}", self.slot),
        }
    }

    /// 표시 이름. 비어 있으면 "게스트". main.js L844.
    pub fn display_name(&self) -> &str {
        text_or(self.nick.as_deref(), GUEST_NAME)
    }
}

/// 사용자 음량(0~100). 계정이 있으면 `persistent`(설정 파일), 없으면 이번 구름 동안만 `session`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Volumes {
    /// settings.userVolumes: uid -> 음량. 100은 저장하지 않는다.
    pub persistent: BTreeMap<String, f64>,
    /// sessionVolumes: 멤버 키 -> 음량. 구름에 들어오거나 나갈 때 비운다.
    pub session: HashMap<String, f64>,
}

/// 음량 변경 결과.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VolumeChange {
    /// 음소거 여부가 바뀌어 멤버 목록을 다시 그려야 한다.
    pub muted_changed: bool,
    /// `persistent`가 바뀌었다. (저장은 호출자가 시점을 정한다)
    pub persistent_changed: bool,
}

impl Volumes {
    /// 사용자 음량 0~100. 멤버가 없거나 값이 유한하지 않으면 100. userVolume, main.js L795.
    pub fn of(&self, member: Option<&Member>) -> f64 {
        let Some(member) = member else { return 100.0 };
        let value = match member.uid.as_deref() {
            Some(uid) if !uid.is_empty() => self.persistent.get(uid),
            _ => self.session.get(&member.key_id()),
        };
        match value {
            Some(v) if v.is_finite() => v.clamp(0.0, 100.0),
            _ => 100.0,
        }
    }

    /// 내 클라이언트에서 음소거한 사용자인가 (음량 0, 나는 제외). isMuted, main.js L793.
    pub fn is_muted(&self, member: Option<&Member>, my_slot: i64) -> bool {
        member.is_some_and(|m| m.slot != my_slot && self.of(Some(m)) == 0.0)
    }

    /// 음량을 바꾼다. 반올림 후 0~100으로 자르고, 100이면 기록을 지운다. setUserVolume, main.js L800.
    // 숫자가 아닌 값(NaN)은 JS가 NaN을 저장했다가 100으로 읽으므로 아무것도 바꾸지 않는다.
    pub fn set(&mut self, member: &Member, value: f64, my_slot: i64) -> VolumeChange {
        let before = self.is_muted(Some(member), my_slot);
        if value.is_nan() {
            return VolumeChange { muted_changed: false, persistent_changed: false };
        }
        // Math.round는 .5를 위로 올린다.
        let volume = (value + 0.5).floor().clamp(0.0, 100.0);
        let mut persistent_changed = false;
        match member.uid.as_deref() {
            Some(uid) if !uid.is_empty() => {
                if volume == 100.0 { self.persistent.remove(uid); } else { self.persistent.insert(uid.to_string(), volume); }
                persistent_changed = true;
            }
            _ => {
                if volume == 100.0 { self.session.remove(&member.key_id()); } else { self.session.insert(member.key_id(), volume); }
            }
        }
        VolumeChange { muted_changed: self.is_muted(Some(member), my_slot) != before, persistent_changed }
    }
}

/// 멤버 우클릭 메뉴 모양. openMemberMenu L2128, updateMemberMenuMute L2120.
#[derive(Debug, Clone, PartialEq)]
pub struct MemberMenu {
    /// 사용자 음량 슬라이더를 보일지. 내 메뉴에는 없다.
    pub show_volume: bool,
    /// 슬라이더 값.
    pub volume: f64,
    /// 음소거 단추 글자: 음소거 중이면 "음소거 해제".
    pub mute_label: &'static str,
    /// 음소거 단추를 강조색으로 칠할지.
    pub mute_active: bool,
    /// 음소거 단추를 누를 수 없는지 (내 메뉴).
    pub mute_disabled: bool,
}

/// 멤버 메뉴 모양을 만든다. updateMemberMenuMute 포함.
pub fn member_menu(volumes: &Volumes, member: &Member, my_slot: i64) -> MemberMenu {
    let me = member.slot == my_slot;
    let muted = volumes.is_muted(Some(member), my_slot);
    MemberMenu {
        show_volume: !me,
        volume: volumes.of(Some(member)),
        mute_label: if muted { "음소거 해제" } else { "음소거" },
        mute_active: muted,
        mute_disabled: me,
    }
}

/// 개발 빌드에서 사용자별 최근 10초 입력 횟수를 센다. recordRecentInput, main.js L1466.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RecentInputs {
    times: HashMap<i64, Vec<i64>>,
}

impl RecentInputs {
    /// 입력 한 번을 기록한다. 개발 빌드(`dev_build`)가 아니면 아무것도 하지 않는다.
    pub fn record(&mut self, slot: i64, now_ms: i64, dev_build: bool) {
        if !dev_build { return; }
        let list = self.times.entry(slot).or_default();
        list.push(now_ms);
        while list.first().is_some_and(|first| now_ms - first > INPUT_RATE_WINDOW_MS) { list.remove(0); }
    }

    /// 최근 10초 안 입력 횟수. inputCountText, main.js L1474.
    pub fn recent(&self, slot: i64, now_ms: i64) -> usize {
        self.times.get(&slot).map_or(0, |list| list.iter().filter(|t| now_ms - **t <= INPUT_RATE_WINDOW_MS).count())
    }
}

/// 멤버 목록 순서: 오프라인은 맨 아래, 그 안에서는 입장 순서(없으면 슬롯). orderedMembers, main.js L815.
pub fn ordered_members(members: &[Member]) -> Vec<Member> {
    let mut out = members.to_vec();
    out.sort_by(|a, b| a.offline.cmp(&b.offline).then_with(|| a.order.unwrap_or(a.slot).cmp(&b.order.unwrap_or(b.slot))));
    out
}

/// 멤버 줄 하나. UI가 그대로 그린다.
#[derive(Debug, Clone, PartialEq)]
pub struct MemberRow {
    /// 목록 안 위치 (0부터).
    pub index: usize,
    /// 슬롯 번호.
    pub slot: i64,
    /// 구분 키 (cid 또는 `slot-N`).
    pub key: String,
    /// 표시 이름 (비면 "게스트").
    pub name: String,
    /// 보여 줄 이모지 id (음소거했으면 1f507).
    pub emoji: String,
    /// 오프라인(이름과 이모지를 흐리게).
    pub offline: bool,
    /// 나인가.
    pub is_me: bool,
    /// 호스트인가.
    pub is_host: bool,
    /// 내가 음소거한 사용자인가.
    pub muted: bool,
    /// 이번에 새로 나타난 줄 (들어오는 애니메이션).
    pub entering: bool,
    /// 마우스를 올리면 보이는 글: "이 구름의 호스트에요. · 오프라인". 없으면 None.
    pub tip: Option<String>,
}

/// 멤버 목록 전체 모양.
#[derive(Debug, Clone, PartialEq)]
pub struct MemberRows {
    /// 순서대로 줄.
    pub rows: Vec<MemberRow>,
    /// 세로 위치를 정하는 줄 수 (`--rows`).
    pub grid_rows: u32,
    /// 채팅이 켜져 1열로 보이는가. 꺼져 있으면 2열.
    pub single_column: bool,
    /// 내가 다른 사람 소리를 모두 껐는가 (아바타를 작고 흑백으로, 말하는 중 표시 숨김). style.css L111.
    pub mute_others: bool,
}

/// 줄 하나의 호버 안내 글. memberTip, main.js L817.
pub fn member_tip(member: &Member, host: i64) -> Option<String> {
    let mut parts: Vec<&str> = Vec::new();
    if member.slot == host { parts.push("이 구름의 호스트에요."); }
    if member.offline { parts.push("오프라인"); }
    if parts.is_empty() { None } else { Some(parts.join(" · ")) }
}

/// 이동한 줄.
#[derive(Debug, Clone, PartialEq)]
pub struct MovedRow {
    /// 줄 키.
    pub key: String,
    /// 시작 위치 보정(화면 px): 이전 줄 - 새 줄 만큼 위/아래에서 출발해 0으로 간다. translateY(dy)에서 none으로.
    pub dy_px: f32,
}

/// 줄 목록 비교 결과.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RowsDiff {
    /// 격자 줄이 바뀐 줄. 같은 줄 안에서 열만 바뀐 것은 JS처럼 제외한다 (offsetTop 차이가 0).
    pub moved: Vec<MovedRow>,
}

/// 이전/새 줄 목록을 비교한다. setMembersHtml의 이동 애니메이션, main.js L828.
pub fn diff_rows(prev: &[MemberRow], next: &[MemberRow], single_column: bool) -> RowsDiff {
    let grid_row = |index: usize| if single_column { index } else { index / 2 };
    let moved = next
        .iter()
        .filter(|row| !row.entering)
        .filter_map(|row| {
            let old = prev.iter().find(|p| p.key == row.key)?;
            let (from, to) = (grid_row(old.index), grid_row(row.index));
            (from != to).then(|| MovedRow { key: row.key.clone(), dy_px: (from as f32 - to as f32) * MEMBER_ROW_HEIGHT })
        })
        .collect();
    RowsDiff { moved }
}

/// 더보기 팝업 모양. sessionControlsMarkup L1399 / syncSessionOptions L1429.
#[derive(Debug, Clone, PartialEq)]
pub struct OptionsView {
    /// 구름 코드.
    pub code: String,
    /// 내가 호스트인가.
    pub is_host: bool,
    /// 공개 구름 토글 켜짐.
    pub public_on: bool,
    /// 채팅 토글 켜짐.
    pub chat_on: bool,
    /// 공개/채팅 줄을 잠근 모양(`locked`)으로 그릴지. 호스트가 아니면 true.
    pub rows_locked: bool,
    /// 공개 스위치를 흐리게(`disabled` 클래스) 그릴지.
    pub public_dimmed: bool,
    /// 채팅 스위치를 흐리게 그릴지: 호스트가 아니거나 잠겼을 때.
    pub chat_dimmed: bool,
    /// 공개 입력 자체가 비활성인가 (호스트가 아닐 때).
    pub public_input_disabled: bool,
    /// 채팅 입력 자체가 비활성인가 (호스트가 아닐 때. 잠김은 흐리게만 하고 입력은 막지 않는다).
    pub chat_input_disabled: bool,
    /// 공개 스위치에 고정 표시.
    pub public_pinned: bool,
    /// 채팅 스위치에 고정 표시.
    pub chat_pinned: bool,
    /// 공개 스위치 호버 안내.
    pub public_tip: String,
    /// 채팅 스위치 호버 안내.
    pub chat_tip: String,
    /// 호스트가 아닐 때 줄 옆 안내.
    pub host_tip: &'static str,
}

/// 토글 종류.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchKind {
    /// 공개 구름.
    Public,
    /// 채팅.
    Chat,
}

/// 토글을 눌렀을 때 할 일.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToggleAction {
    /// 아무것도 하지 않는다. (호스트가 아님)
    Ignore,
    /// 안내를 보여 주고 흔든다 (blockSwitch).
    Blocked(&'static str),
    /// 처음이라 확인 팝업을 연다.
    OpenNotice(SwitchKind),
    /// 공개 설정을 보낸다.
    SetPublic(bool),
    /// 채팅 설정을 보낸다.
    SetChat(bool),
}

/// 호버 안내 글. switchTipText, main.js L1356. 채팅 잠김 안내는 호스트에게만 보인다.
pub fn switch_tip_text(kind: SwitchKind, is_host: bool, chat_locked: bool, pinned: bool) -> &'static str {
    if kind == SwitchKind::Chat && is_host && chat_locked { return CHAT_TIP_LOCKED; }
    if pinned { PIN_TIP_UNPIN } else { PIN_TIP_PIN }
}

/// 우클릭 고정: 꺼진 상태는 고정할 수 없고(이미 고정된 것을 푸는 것은 가능), 호스트가 아니어도 된다. togglePin, main.js L1380.
// 새 고정 값을 돌려준다. 바뀌지 않으면 None.
pub fn toggle_pin(pinned: bool, room_flag: bool) -> Option<bool> {
    if !pinned && !room_flag { return None; }
    Some(!pinned)
}

/// 확인 팝업을 이미 봤는지 기록. settings가 아니라 별도 저장소에 이름만 남긴다. noticeSeen L177 / markNoticeSeen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NoticeBook {
    seen: BTreeSet<String>,
}

impl NoticeBook {
    /// 이미 봤는가.
    pub fn seen(&self, name: &str) -> bool {
        self.seen.contains(name)
    }

    /// 봤다고 기록한다.
    pub fn mark(&mut self, name: &str) {
        self.seen.insert(name.to_string());
    }
}

/// 떠나기 팝업 모양. leaveDialogMarkup, main.js L1567.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaveDialog {
    /// 문구.
    pub message: &'static str,
    /// 호스트를 넘기는 경우 (카드를 넓게 그린다).
    pub wide: bool,
}

/// 서버가 구름 안에서 쓰는 세션 문구(JSON 문자열)를 만든다. JS의 `JSON.stringify` 키 순서와 같다.
pub fn chat_enabled_message(on: bool) -> &'static str {
    if on { r#"{"t":"chat_enable"}"# } else { r#"{"t":"chat_disable"}"# }
}

/// 공개 설정 메시지. main.js L1345.
pub fn visibility_message(public: bool) -> String {
    format!(r#"{{"t":"visibility","public":{public}}}"#)
}

/// 프로필 요청 메시지. main.js L2114.
pub fn profile_request_message(slot: i64) -> String {
    format!(r#"{{"t":"profile","slot":{slot}}}"#)
}

/// 서버의 프로필 응답.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct ProfileData {
    /// 대상 슬롯.
    pub slot: i64,
    /// 별명.
    pub nick: Option<String>,
    /// @핸들.
    pub handle: Option<String>,
    /// 이모지 id.
    pub emoji: Option<String>,
    /// 가입 시각(초). 0이거나 없으면 가입 시기 줄을 숨긴다.
    pub created: Option<f64>,
    /// 이 구름에서 머문 시간(초).
    pub stayed: Option<f64>,
    /// 이 구름에서 입력한 횟수.
    pub events: Option<f64>,
}

/// 프로필 응답이 왔을 때: 열려 있는 같은 사람의 팝업이면 숫자만 갱신하고, 아니면 팝업을 새로 연다. main.js L2303.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileArrival {
    /// 숫자(머문 시간, 입력 횟수)만 바꾼다.
    StatsOnly,
    /// 팝업을 새로 그리고 1초마다 다시 요청한다.
    ShowDialog,
}

/// 프로필 응답 처리 방식을 고른다.
pub fn profile_arrival(current_slot: Option<i64>, incoming_slot: i64, dialog_open: bool) -> ProfileArrival {
    if current_slot == Some(incoming_slot) && dialog_open { ProfileArrival::StatsOnly } else { ProfileArrival::ShowDialog }
}

/// 이름 영역.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileNames {
    /// 큰 글씨 한 줄 (핸들이 없거나, 별명이 `@핸들`과 같을 때).
    Big(String),
    /// 별명과 `@핸들`을 따로.
    WithHandle {
        /// 별명.
        nick: String,
        /// `@핸들` 글.
        handle: String,
    },
}

/// 프로필 통계 한 줄.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileRow {
    /// 라벨 (콜론 포함).
    pub label: &'static str,
    /// 값.
    pub value: String,
}

/// 프로필 팝업 모양.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileView {
    /// 이름.
    pub names: ProfileNames,
    /// 이모지 id.
    pub emoji: String,
    /// 내 프로필이라 아이콘을 바꿀 수 있는가.
    pub can_change_emoji: bool,
    /// 통계 줄.
    pub rows: Vec<ProfileRow>,
}

/// `YYYY.MM.DD` (formatDate, main.js L1449). 연도는 0을 채우지 않는다.
pub fn format_date(dt: &LocalDateTime) -> String {
    format!("{}.{:02}.{:02}", dt.year, dt.month, dt.day)
}

/// 머문 시간 문구: 년/개월/일/시간/분, 1분 미만이면 "1분 미만". 24시간마다 일로 센다.
// formatStay, main.js L1454. (1년 = 525600분, 1개월 = 43200분 고정. 일은 옛 앱에 없던 단위이다)
pub fn format_stay(seconds: f64) -> String {
    // NaN도 max에서 0이 된다.
    let mut minutes = (seconds / 60.0).floor().max(0.0);
    let mut parts = Vec::new();
    for (size, unit) in [(525_600.0, "년"), (43_200.0, "개월"), (1_440.0, "일"), (60.0, "시간"), (1.0, "분")] {
        let count = (minutes / size).floor();
        if count > 0.0 { parts.push(format!("{count}{unit}")); }
        minutes %= size;
    }
    if parts.is_empty() { "1분 미만".to_string() } else { parts.join(" ") }
}

/// `toLocaleString("ko-KR")` 비슷하게 천 단위 쉼표를 넣는다. 소수는 최대 3자리. 정수가 아닌 값은 근사다.
pub fn locale_number_ko(value: f64) -> String {
    if value.is_nan() { return "NaN".to_string(); }
    if value.is_infinite() { return if value > 0.0 { "∞".to_string() } else { "-∞".to_string() }; }
    let text = format!("{:.3}", value.abs());
    let (int_part, frac) = text.split_once('.').unwrap_or((text.as_str(), ""));
    let frac = frac.trim_end_matches('0');
    let mut grouped = String::new();
    for (i, ch) in int_part.chars().enumerate() {
        if i > 0 && (int_part.len() - i) % 3 == 0 { grouped.push(','); }
        grouped.push(ch);
    }
    let negative = value < 0.0 && (grouped != "0" || !frac.is_empty());
    let sign = if negative { "-" } else { "" };
    if frac.is_empty() { format!("{sign}{grouped}") } else { format!("{sign}{grouped}.{frac}") }
}

/// 입력 횟수 문구. 개발 빌드면 `1,234회 / 5회`처럼 최근 10초 횟수를 붙인다. inputCountText, main.js L1474.
pub fn input_count_text(events: f64, dev_recent: Option<usize>) -> String {
    let events = if events.is_nan() { 0.0 } else { events };
    let total = format!("{}회", locale_number_ko(events));
    match dev_recent {
        Some(recent) => format!("{total} / {recent}회"),
        None => total,
    }
}

/// 프로필 팝업 모양을 만든다.
// `created_local`은 `created`(초)를 사용자 시간대로 바꾼 값. profileDialogMarkup, main.js L1482.
pub fn profile_view(data: &ProfileData, my_slot: i64, created_local: Option<&LocalDateTime>, dev_recent: Option<usize>) -> ProfileView {
    let nick = text_or(data.nick.as_deref(), GUEST_NAME).to_string();
    let handle = data.handle.as_deref().filter(|h| !h.is_empty());
    let names = match handle {
        Some(h) if nick != format!("@{h}") => ProfileNames::WithHandle { nick, handle: format!("@{h}") },
        _ => ProfileNames::Big(nick),
    };
    let mut rows = Vec::new();
    let created_truthy = data.created.is_some_and(|c| c != 0.0 && !c.is_nan());
    if let (true, Some(dt)) = (created_truthy, created_local) {
        rows.push(ProfileRow { label: "가입 시기:", value: format_date(dt) });
    }
    rows.push(ProfileRow { label: "이 구름에서 머무른 시간:", value: format_stay(data.stayed.unwrap_or(0.0)) });
    rows.push(ProfileRow { label: "이 구름에서 입력한 횟수:", value: input_count_text(data.events.unwrap_or(0.0), dev_recent) });
    let emoji = text_or(data.emoji.as_deref(), DEFAULT_EMOJI).to_string();
    ProfileView { names, emoji, can_change_emoji: data.slot == my_slot, rows }
}

/// 구름 안 상태 전체. main.js의 sessionMembers/mySlot/roomHost/roomPublic/roomChat/chatLockAt/seatBySlot/sessionVolumes/shownMembers.
#[derive(Debug, Clone, PartialEq)]
pub struct RoomState {
    /// 구름에 들어와 있는가 (sessionJoined).
    pub joined: bool,
    /// 구름 코드.
    pub code: String,
    /// 내 슬롯 (없으면 -1).
    pub my_slot: i64,
    /// 호스트 슬롯 (없으면 -1).
    pub host: i64,
    /// 공개 구름.
    pub public: bool,
    /// 채팅 켜짐.
    pub chat: bool,
    /// 이 시각(ms)이 지나면 채팅을 끌 수 없다. 채팅이 꺼져 있으면 0.
    pub chat_lock_at: i64,
    /// 서버가 준 멤버 (정렬 전).
    pub members: Vec<Member>,
    /// 슬롯 -> 자리 (내 슬롯 제외).
    pub seats: BTreeMap<i64, usize>,
    /// 사용자 음량.
    pub volumes: Volumes,
    shown: HashSet<String>,
}

impl Default for RoomState {
    fn default() -> Self {
        Self {
            joined: false,
            code: String::new(),
            my_slot: -1,
            host: -1,
            public: false,
            chat: false,
            chat_lock_at: 0,
            members: Vec::new(),
            seats: BTreeMap::new(),
            volumes: Volumes::default(),
            shown: HashSet::new(),
        }
    }
}

impl RoomState {
    /// 빈 상태.
    pub fn new() -> Self {
        Self::default()
    }

    /// 내가 호스트인가. main.js L1400 `roomHost === mySlot`.
    pub fn is_host(&self) -> bool {
        self.host == self.my_slot
    }

    /// 슬롯으로 멤버를 찾는다.
    pub fn member(&self, slot: i64) -> Option<&Member> {
        self.members.iter().find(|m| m.slot == slot)
    }

    /// 음소거한 사용자인가 (isMuted).
    pub fn is_muted(&self, member: Option<&Member>) -> bool {
        self.volumes.is_muted(member, self.my_slot)
    }

    /// 슬롯의 사용자 음량을 바꾼다. 멤버가 없으면 None. (멤버 메뉴가 열린 채 나간 멤버는 `Volumes::set`에 복사본을 넘긴다)
    pub fn set_user_volume(&mut self, slot: i64, value: f64) -> Option<VolumeChange> {
        let member = self.member(slot)?.clone();
        Some(self.volumes.set(&member, value, self.my_slot))
    }

    /// 채팅이 잠겼는가: 채팅이 켜져 있고 잠금 시각이 지났다. chatLocked, main.js L1391.
    pub fn chat_locked(&self, now_ms: i64) -> bool {
        self.chat && now_ms >= self.chat_lock_at
    }

    /// 자리를 맞춘다: 없는 슬롯과 내 슬롯은 지우고, 새 멤버에게 빈 자리를 무작위로 준다 (빈 자리가 없으면 아무 자리나).
    // syncSeats, main.js L2375.
    pub fn sync_seats(&mut self, rng: &mut dyn Rand) {
        if !self.joined {
            self.seats.clear();
            return;
        }
        let present: HashSet<i64> = self.members.iter().map(|m| m.slot).collect();
        let my_slot = self.my_slot;
        self.seats.retain(|slot, _| present.contains(slot) && *slot != my_slot);
        let mut used: HashSet<usize> = self.seats.values().copied().collect();
        let all: Vec<usize> = (0..SEAT_COUNT).collect();
        for member in &self.members {
            if member.slot == my_slot || self.seats.contains_key(&member.slot) { continue; }
            let free: Vec<usize> = all.iter().copied().filter(|seat| !used.contains(seat)).collect();
            let pool = if free.is_empty() { &all } else { &free };
            let seat = pool[pick(rng, pool.len())];
            self.seats.insert(member.slot, seat);
            used.insert(seat);
        }
    }

    /// 구름을 떠나거나 복구 없이 닫혔을 때 비운다.
    // leaveSession/handleSessionClosed, main.js L2480 / leaveSession L2504.
    pub fn leave(&mut self) {
        // 구름 코드와 계정에 저장되는 음량만 남긴다.
        let volumes = Volumes { persistent: std::mem::take(&mut self.volumes.persistent), ..Volumes::default() };
        *self = Self { code: std::mem::take(&mut self.code), volumes, ..Self::default() };
    }

    /// 내 이모지를 현재 상태에 맞춘다: 자리비움이면 잠자는 이모지. refreshMembers L1772 / effectiveEmoji L1770.
    pub fn apply_my_emoji(&mut self, sleeping: bool, settings_emoji: Option<&str>) {
        let emoji = if sleeping { SLEEP_EMOJI } else { text_or(settings_emoji, DEFAULT_EMOJI) };
        let my_slot = self.my_slot;
        if let Some(mine) = self.members.iter_mut().find(|m| m.slot == my_slot) { mine.emoji = Some(emoji.to_string()); }
    }

    /// 멤버 목록을 그릴 모양으로 만든다.
    // 새로 나타난 줄(`entering`)을 정하며 "이미 보여 준 멤버" 기억을 갱신한다. membersMarkup, main.js L840.
    pub fn member_rows(&mut self, mute_others: bool) -> MemberRows {
        let ordered = ordered_members(&self.members);
        let first = self.shown.is_empty();
        let rows: Vec<MemberRow> = ordered
            .iter()
            .enumerate()
            .map(|(index, m)| {
                let key = m.key_id();
                let muted = self.volumes.is_muted(Some(m), self.my_slot);
                let emoji = if muted { MUTED_EMOJI } else { text_or(m.emoji.as_deref(), DEFAULT_EMOJI) };
                MemberRow {
                    index,
                    slot: m.slot,
                    entering: !first && !self.shown.contains(&key),
                    key,
                    name: m.display_name().to_string(),
                    emoji: emoji.to_string(),
                    offline: m.offline,
                    is_me: m.slot == self.my_slot,
                    is_host: m.slot == self.host,
                    muted,
                    tip: member_tip(m, self.host),
                }
            })
            .collect();
        self.shown = rows.iter().map(|r| r.key.clone()).collect();
        let count = u32::try_from(self.members.len()).unwrap_or(u32::MAX);
        MemberRows { rows, grid_rows: member_rows(count, self.chat).min(MEMBER_ROWS_CAP), single_column: self.chat, mute_others }
    }

    /// 더보기 팝업 모양. `pin_public`/`pin_chat`은 설정의 기본값 고정.
    pub fn options_view(&self, pin_public: bool, pin_chat: bool, now_ms: i64) -> OptionsView {
        let is_host = self.is_host();
        let locked = self.chat_locked(now_ms);
        OptionsView {
            code: self.code.clone(),
            is_host,
            public_on: self.public,
            chat_on: self.chat,
            rows_locked: !is_host,
            public_dimmed: !is_host,
            chat_dimmed: !is_host || locked,
            public_input_disabled: !is_host,
            chat_input_disabled: !is_host,
            public_pinned: pin_public,
            chat_pinned: pin_chat,
            public_tip: switch_tip_text(SwitchKind::Public, is_host, locked, pin_public).to_string(),
            chat_tip: switch_tip_text(SwitchKind::Chat, is_host, locked, pin_chat).to_string(),
            host_tip: HOST_ONLY_TIP,
        }
    }

    /// 공개 구름 토글을 눌렀을 때. main.js L2099.
    pub fn public_toggle_click(&self, pin_public: bool, notices: &NoticeBook) -> ToggleAction {
        if !self.is_host() { return ToggleAction::Ignore; }
        if pin_public && self.public { return ToggleAction::Blocked(PIN_TIP_BLOCKED); }
        if !self.public && !notices.seen("public") { return ToggleAction::OpenNotice(SwitchKind::Public); }
        ToggleAction::SetPublic(!self.public)
    }

    /// 채팅 토글을 눌렀을 때. 잠김 검사가 고정 검사보다 먼저다. main.js L2058.
    pub fn chat_toggle_click(&self, pin_chat: bool, notices: &NoticeBook, now_ms: i64) -> ToggleAction {
        if !self.is_host() { return ToggleAction::Ignore; }
        if self.chat_locked(now_ms) { return ToggleAction::Blocked(CHAT_TIP_LOCKED); }
        if pin_chat && self.chat { return ToggleAction::Blocked(PIN_TIP_BLOCKED); }
        if self.chat { return ToggleAction::SetChat(false); }
        if !notices.seen("chat") { return ToggleAction::OpenNotice(SwitchKind::Chat); }
        ToggleAction::SetChat(true)
    }

    /// 스위치를 눌렀을 때. 종류에 맞는 판단으로 넘긴다. pins는 (공개, 채팅)의 기본값 고정이다.
    pub fn toggle_click(&self, kind: SwitchKind, pins: (bool, bool), notices: &NoticeBook, now_ms: i64) -> ToggleAction {
        match kind {
            SwitchKind::Public => self.public_toggle_click(pins.0, notices),
            SwitchKind::Chat => self.chat_toggle_click(pins.1, notices, now_ms),
        }
    }

    /// 떠나기 팝업. 호스트이고 다른 멤버가 남아 있으면 호스트를 넘긴다는 문구. 오프라인 멤버도 "남아 있는" 것으로 센다 (JS 그대로). main.js L1567.
    pub fn leave_dialog(&self) -> LeaveDialog {
        let others_remain = self.members.iter().any(|m| m.slot != self.my_slot);
        let delegates = self.is_host() && others_remain;
        LeaveDialog {
            message: if delegates { "이 구름에서 떠날까요?\n호스트를 무작위로 다른 사람에게 위임합니다." } else { "이 구름에서 떠날까요?" },
            wide: delegates,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 항상 같은 번호를 돌려주는 난수. 범위를 넘으면 `pick`이 자른다.
    struct Fixed(Vec<usize>, usize);
    impl Rand for Fixed {
        fn below(&mut self, _n: usize) -> usize {
            let v = self.0.get(self.1).copied().unwrap_or(0);
            self.1 += 1;
            v
        }
    }

    fn m(slot: i64, nick: &str) -> Member {
        Member { slot, cid: Some(format!("c{slot}")), nick: Some(nick.to_string()), ..Member::default() }
    }

    fn joined_room(me: i64, host: i64, members: Vec<Member>) -> RoomState {
        let mut room = RoomState { joined: true, code: "ABCD".into(), my_slot: me, host, members, ..RoomState::default() };
        room.sync_seats(&mut XorShift64(1));
        room
    }

    #[test]
    fn speaking_stays_on_while_a_pen_strokes() {
        // 긋는 중이라는 소식은 0.3초마다 온다. 하나쯤 늦어도 꺼지지 않아야 한다.
        assert!([33, 34].iter().all(|kind| speaking_ms(*kind) > 600));
        assert!([0, 2, 32, 35].iter().all(|kind| speaking_ms(*kind) == SPEAKING_MS));
    }

    #[test]
    fn seats_skip_me_and_use_free_seats() {
        // 난수가 항상 0번째 후보를 고른다 -> 0,1,2 순서로 배정
        let mut room = joined_room(5, 5, vec![m(5, "나"), m(1, "a"), m(2, "b"), m(3, "c")]);
        room.seats.clear();
        room.sync_seats(&mut Fixed(vec![], 0));
        assert_eq!(room.seats.get(&1), Some(&0));
        assert_eq!(room.seats.get(&2), Some(&1));
        assert_eq!(room.seats.get(&3), Some(&2));
        assert!(!room.seats.contains_key(&5));
    }

    #[test]
    fn seats_keep_existing_and_drop_gone() {
        let mut room = joined_room(0, 0, vec![m(0, "me"), m(1, "a"), m(2, "b")]);
        let seat1 = room.seats[&1];
        room.members = vec![m(0, "me"), m(1, "a"), m(4, "d")];
        room.sync_seats(&mut XorShift64(9));
        assert_eq!(room.seats[&1], seat1);
        assert!(!room.seats.contains_key(&2));
        assert!(room.seats.contains_key(&4));
        assert_ne!(room.seats[&4], seat1);
    }

    #[test]
    fn seats_reuse_when_full() {
        // 내가 아닌 17명이면 빈 자리가 없어 아무 자리나 쓴다 (패닉 없음)
        let mut members: Vec<Member> = (0..18).map(|i| m(i, "x")).collect();
        members[0].slot = 100;
        let room = joined_room(100, 100, members);
        assert_eq!(room.seats.len(), 17);
        assert!(room.seats.values().all(|s| *s < SEAT_COUNT));
    }

    #[test]
    fn seats_cleared_when_not_joined() {
        let mut room = RoomState::new();
        room.seats.insert(3, 4);
        room.sync_seats(&mut XorShift64(1));
        assert!(room.seats.is_empty());
    }

    #[test]
    fn rand_out_of_range_is_clamped() {
        struct Bad;
        impl Rand for Bad {
            fn below(&mut self, _n: usize) -> usize {
                usize::MAX
            }
        }
        assert_eq!(pick(&mut Bad, 4), 3);
        assert_eq!(pick(&mut Bad, 0), 0);
    }

    #[test]
    fn ordering_offline_last_then_order_then_slot() {
        let mut a = m(0, "a");
        a.order = Some(5);
        let mut b = m(1, "b");
        b.order = Some(2);
        let mut c = m(2, "c");
        c.offline = true;
        c.order = Some(0);
        let d = m(3, "d"); // order 없음 -> slot 3
        let names: Vec<_> = ordered_members(&[a, c, d, b]).into_iter().map(|x| x.nick.unwrap()).collect();
        assert_eq!(names, ["b", "d", "a", "c"]);
    }

    #[test]
    fn rows_flags_tip_and_emoji() {
        let mut host = m(1, "호스트");
        host.emoji = Some("1f600".into());
        let mut off = m(2, "");
        off.offline = true;
        let mut room = joined_room(0, 1, vec![m(0, "나"), host, off]);
        room.apply_my_emoji(true, Some("1f4a9"));
        let rows = room.member_rows(false);
        let me = &rows.rows[0];
        assert!(me.is_me && !me.is_host && me.emoji == SLEEP_EMOJI);
        let h = &rows.rows[1];
        assert!(h.is_host && h.emoji == "1f600" && h.tip.as_deref() == Some("이 구름의 호스트에요."));
        let o = &rows.rows[2];
        assert!(o.offline && o.name == "게스트" && o.emoji == DEFAULT_EMOJI && o.tip.as_deref() == Some("오프라인"));
        // 호스트이면서 오프라인
        let mut both = m(1, "x");
        both.offline = true;
        assert_eq!(member_tip(&both, 1).as_deref(), Some("이 구름의 호스트에요. · 오프라인"));
        assert_eq!(member_tip(&m(3, "y"), 1), None);
        // 열 수에 따른 줄 수
        assert_eq!(rows.grid_rows, 2);
        assert!(!rows.single_column);
    }

    #[test]
    fn rows_entering_uses_shown_memory() {
        let mut room = joined_room(0, 0, vec![m(0, "me"), m(1, "a")]);
        let first = room.member_rows(false);
        assert!(first.rows.iter().all(|r| !r.entering));
        room.members.push(m(2, "b"));
        let second = room.member_rows(false);
        let entering: Vec<_> = second.rows.iter().filter(|r| r.entering).map(|r| r.slot).collect();
        assert_eq!(entering, [2]);
        let third = room.member_rows(false);
        assert!(third.rows.iter().all(|r| !r.entering));
        room.leave();
        room.members = vec![m(0, "me"), m(1, "a")];
        assert!(room.member_rows(false).rows.iter().all(|r| !r.entering));
    }

    #[test]
    fn rows_mute() {
        let mut room = joined_room(0, 0, vec![m(0, "me"), m(1, "a")]);
        room.set_user_volume(1, 0.0);
        let rows = room.member_rows(true);
        assert!(rows.mute_others);
        assert!(rows.rows[1].muted && rows.rows[1].emoji == MUTED_EMOJI);
    }

    #[test]
    fn grid_rows_cap_and_chat_column() {
        let members: Vec<Member> = (0..20).map(|i| m(i, "x")).collect();
        let mut room = joined_room(0, 0, members);
        assert_eq!(room.member_rows(false).grid_rows, 8);
        room.chat = true;
        let rows = room.member_rows(false);
        assert!(rows.single_column && rows.grid_rows == 8);
        room.members.clear();
        assert_eq!(room.member_rows(false).grid_rows, 1);
    }

    #[test]
    fn diff_move_with_enter_and_leave() {
        let mut room = joined_room(0, 0, vec![m(0, "me"), m(1, "a"), m(2, "b"), m(3, "c"), m(4, "d")]);
        let before = room.member_rows(false);
        // b가 오프라인이 되어 맨 아래로, e가 들어오고 c가 나간다 -> [me, a, d, e, b]
        room.members = vec![m(0, "me"), m(1, "a"), { let mut b = m(2, "b"); b.offline = true; b }, m(4, "d"), m(5, "e")];
        let after = room.member_rows(false);
        let diff = diff_rows(&before.rows, &after.rows, false);
        let moved: Vec<_> = diff.moved.iter().map(|x| (x.key.as_str(), x.dy_px)).collect();
        assert_eq!(moved, [("c4", MEMBER_ROW_HEIGHT), ("c2", -MEMBER_ROW_HEIGHT)]);
    }

    #[test]
    fn diff_moves_only_when_grid_row_changes() {
        let row = |index: usize, key: &str| MemberRow {
            index, slot: index as i64, key: key.into(), name: key.into(), emoji: DEFAULT_EMOJI.into(), offline: false, is_me: false,
            is_host: false, muted: false, entering: false, tip: None,
        };
        let prev = [row(0, "a"), row(1, "b"), row(2, "c"), row(3, "d")];
        let next = [row(0, "b"), row(1, "a"), row(2, "d"), row(3, "c")];
        // 2열: 같은 줄 안에서 열만 바뀜 -> 이동 없음
        assert!(diff_rows(&prev, &next, false).moved.is_empty());
        // 1열: 모두 줄이 바뀜
        let single = diff_rows(&prev, &next, true);
        assert_eq!(single.moved.len(), 4);
        assert_eq!(single.moved[0].dy_px, MEMBER_ROW_HEIGHT);
    }

    #[test]
    fn volumes_uid_vs_session_and_clamp() {
        let mut vol = Volumes::default();
        let mut with_uid = m(1, "a");
        with_uid.uid = Some("u1".into());
        let guest = m(2, "g");
        assert_eq!(vol.of(None), 100.0);
        assert_eq!(vol.of(Some(&with_uid)), 100.0);
        let c = vol.set(&with_uid, 30.4, 0);
        assert!(c.persistent_changed && !c.muted_changed);
        assert_eq!(vol.persistent["u1"], 30.0);
        assert_eq!(vol.of(Some(&with_uid)), 30.0);
        vol.set(&with_uid, 100.0, 0);
        assert!(vol.persistent.is_empty());
        let c = vol.set(&guest, 0.0, 0);
        assert!(c.muted_changed && !c.persistent_changed);
        assert_eq!(vol.session["c2"], 0.0);
        assert!(vol.is_muted(Some(&guest), 0));
        assert!(!vol.is_muted(Some(&guest), 2), "나는 음소거되지 않는다");
        // 반올림은 .5를 올림, 범위 밖은 자름
        vol.set(&guest, 49.5, 0);
        assert_eq!(vol.of(Some(&guest)), 50.0);
        vol.set(&guest, -20.0, 0);
        assert_eq!(vol.of(Some(&guest)), 0.0);
        vol.set(&guest, 250.0, 0);
        assert!(vol.session.is_empty());
        // NaN은 아무것도 바꾸지 않는다
        assert_eq!(vol.set(&guest, f64::NAN, 0), VolumeChange { muted_changed: false, persistent_changed: false });
        // 저장된 값이 유한하지 않으면 100
        vol.persistent.insert("u1".into(), f64::INFINITY);
        assert_eq!(vol.of(Some(&with_uid)), 100.0);
        // 빈 uid는 세션 음량을 쓴다
        let empty_uid = Member { uid: Some(String::new()), ..m(3, "e") };
        vol.set(&empty_uid, 10.0, 0);
        assert_eq!(vol.session["c3"], 10.0);
    }

    #[test]
    fn mute_and_menu() {
        let mut room = joined_room(0, 0, vec![m(0, "me"), m(1, "a")]);
        let a = room.member(1).cloned().unwrap();
        assert!(room.volumes.set(&a, 0.0, 0).muted_changed);
        let menu = member_menu(&room.volumes, &a, 0);
        assert_eq!((menu.mute_label, menu.mute_active, menu.show_volume, menu.mute_disabled), ("음소거 해제", true, true, false));
        let me = room.member(0).cloned().unwrap();
        let menu = member_menu(&room.volumes, &me, 0);
        assert!(!menu.show_volume && menu.mute_disabled && menu.mute_label == "음소거");
        assert_eq!(room.set_user_volume(42, 0.0), None);
    }

    #[test]
    fn leave_resets_everything() {
        let mut room = joined_room(0, 0, vec![m(0, "me"), m(1, "a")]);
        room.chat = true;
        room.chat_lock_at = 5;
        room.volumes = Volumes { persistent: BTreeMap::from([("u1".into(), 30.0)]), session: HashMap::from([("c1".into(), 0.0)]) };
        room.leave();
        assert_eq!((room.code.as_str(), room.volumes.persistent.len(), room.volumes.session.len()), ("ABCD", 1, 0), "코드와 저장되는 음량은 남는다");
        assert_eq!((room.joined, room.my_slot, room.host, room.chat, room.public, room.chat_lock_at), (false, -1, -1, false, false, 0));
        assert!(room.members.is_empty() && room.seats.is_empty());
    }

    #[test]
    fn recent_inputs_only_in_dev_build() {
        let mut r = RecentInputs::default();
        r.record(1, 0, false);
        assert_eq!(r.recent(1, 0), 0);
        r.record(1, 0, true);
        r.record(1, 5000, true);
        r.record(1, 10_001, true);
        assert_eq!(r.recent(1, 10_001), 2, "0ms 항목은 10초를 넘어 빠진다");
        assert_eq!(r.recent(2, 0), 0);
    }

    #[test]
    fn chat_lock_math() {
        let mut room = RoomState { chat: true, chat_lock_at: 301_000, ..RoomState::default() };
        assert!(!room.chat_locked(300_999) && room.chat_locked(301_000));
        // 채팅이 꺼져 있으면 잠긴 것으로 보지 않는다
        (room.chat, room.chat_lock_at) = (false, 0);
        assert!(!room.chat_locked(10));
    }

    #[test]
    fn toggles_follow_js_order() {
        let mut room = joined_room(1, 1, vec![m(1, "me"), m(2, "a")]);
        let mut notices = NoticeBook::default();
        // 호스트가 아니면 무시
        let guest = joined_room(2, 1, vec![m(1, "h"), m(2, "me")]);
        assert_eq!(guest.public_toggle_click(false, &notices), ToggleAction::Ignore);
        assert_eq!(guest.chat_toggle_click(false, &notices, 0), ToggleAction::Ignore);
        // 공개: 처음엔 확인 팝업, 본 뒤엔 바로 전환
        assert_eq!(room.public_toggle_click(false, &notices), ToggleAction::OpenNotice(SwitchKind::Public));
        notices.mark("public");
        assert_eq!(room.public_toggle_click(false, &notices), ToggleAction::SetPublic(true));
        room.public = true;
        assert_eq!(room.public_toggle_click(false, &notices), ToggleAction::SetPublic(false), "끌 때는 팝업 없음");
        assert_eq!(room.public_toggle_click(true, &notices), ToggleAction::Blocked(PIN_TIP_BLOCKED));
        // 채팅
        assert_eq!(room.chat_toggle_click(false, &notices, 0), ToggleAction::OpenNotice(SwitchKind::Chat));
        notices.mark("chat");
        assert_eq!(room.chat_toggle_click(false, &notices, 0), ToggleAction::SetChat(true));
        room.chat = true;
        room.chat_lock_at = 1000;
        assert_eq!(room.chat_toggle_click(false, &notices, 999), ToggleAction::SetChat(false));
        assert_eq!(room.chat_toggle_click(true, &notices, 999), ToggleAction::Blocked(PIN_TIP_BLOCKED));
        assert_eq!(room.chat_toggle_click(true, &notices, 1000), ToggleAction::Blocked(CHAT_TIP_LOCKED), "잠김이 고정보다 먼저");
        // 종류로 부르면 그 종류의 고정만 본다
        assert_eq!(room.toggle_click(SwitchKind::Public, (true, false), &notices, 999), ToggleAction::Blocked(PIN_TIP_BLOCKED));
        assert_eq!(room.toggle_click(SwitchKind::Chat, (true, false), &notices, 999), ToggleAction::SetChat(false));
    }

    #[test]
    fn pin_rules_and_notices() {
        assert_eq!(toggle_pin(false, false), None);
        assert_eq!(toggle_pin(false, true), Some(true));
        assert_eq!(toggle_pin(true, false), Some(false), "꺼져 있어도 고정 해제는 가능");
        assert_eq!(toggle_pin(true, true), Some(false));
        let mut book = NoticeBook::default();
        book.mark("public");
        assert!(book.seen("public") && !book.seen("chat"));
    }

    #[test]
    fn options_view_flags() {
        let mut room = joined_room(1, 1, vec![m(1, "me")]);
        room.chat = true;
        room.chat_lock_at = 100;
        let early = room.options_view(false, true, 50);
        assert!(early.is_host && !early.chat_dimmed && !early.public_dimmed && early.chat_pinned && !early.public_pinned);
        assert_eq!(early.chat_tip, PIN_TIP_UNPIN);
        assert_eq!(early.public_tip, PIN_TIP_PIN);
        let late = room.options_view(false, false, 100);
        assert!(late.chat_dimmed && !late.chat_input_disabled, "잠겨도 입력은 막지 않고 흐리게만");
        assert_eq!(late.chat_tip, CHAT_TIP_LOCKED);
        let guest = joined_room(2, 1, vec![m(1, "h"), m(2, "me")]);
        let view = guest.options_view(false, false, 0);
        assert!(view.rows_locked && view.public_dimmed && view.chat_dimmed && view.public_input_disabled && view.chat_input_disabled);
        assert_eq!(view.chat_tip, PIN_TIP_PIN, "잠김 안내는 호스트에게만");
        assert_eq!(view.host_tip, HOST_ONLY_TIP);
    }

    #[test]
    fn leave_dialog_wording() {
        let host_alone = joined_room(1, 1, vec![m(1, "me")]);
        assert_eq!(host_alone.leave_dialog(), LeaveDialog { message: "이 구름에서 떠날까요?", wide: false });
        let host_with_others = joined_room(1, 1, vec![m(1, "me"), m(2, "a")]);
        let d = host_with_others.leave_dialog();
        assert!(d.wide && d.message == "이 구름에서 떠날까요?\n호스트를 무작위로 다른 사람에게 위임합니다.");
        let guest = joined_room(2, 1, vec![m(1, "h"), m(2, "me")]);
        assert!(!guest.leave_dialog().wide);
        // 다른 멤버가 모두 오프라인이어도 위임 문구가 나온다 (JS 그대로)
        let mut off = m(2, "a");
        off.offline = true;
        assert!(joined_room(1, 1, vec![m(1, "me"), off]).leave_dialog().wide);
    }

    #[test]
    fn stay_formatting() {
        assert_eq!(format_stay(0.0), "1분 미만");
        assert_eq!(format_stay(59.0), "1분 미만");
        assert_eq!(format_stay(60.0), "1분");
        assert_eq!(format_stay(3600.0 + 120.0), "1시간 2분");
        assert_eq!(format_stay(-30.0), "1분 미만");
        assert_eq!(format_stay(f64::NAN), "1분 미만");
        assert_eq!(format_stay(43_200.0 * 60.0), "1개월");
        assert_eq!(format_stay((525_600.0 + 43_200.0 + 60.0 + 1.0) * 60.0), "1년 1개월 1시간 1분");
        assert_eq!(format_stay(86_400.0 * 2.0 + 5.0 * 60.0), "2일 5분");
        assert_eq!(format_stay(23.0 * 3600.0 + 59.0 * 60.0), "23시간 59분");
        assert_eq!(format_stay(86_400.0), "1일");
        assert_eq!(format_stay(86_400.0 + 3.0 * 3600.0), "1일 3시간");
        assert_eq!(format_stay((43_200.0 + 1_440.0 + 60.0) * 60.0), "1개월 1일 1시간");
    }

    #[test]
    fn number_formatting() {
        assert_eq!(locale_number_ko(0.0), "0");
        assert_eq!(locale_number_ko(999.0), "999");
        assert_eq!(locale_number_ko(1000.0), "1,000");
        assert_eq!(locale_number_ko(1_234_567.0), "1,234,567");
        assert_eq!(locale_number_ko(-4321.0), "-4,321");
        assert_eq!(locale_number_ko(1234.5), "1,234.5");
        assert_eq!(locale_number_ko(f64::NAN), "NaN");
        assert_eq!(input_count_text(1234.0, None), "1,234회");
        assert_eq!(input_count_text(1234.0, Some(7)), "1,234회 / 7회");
        assert_eq!(input_count_text(f64::NAN, None), "0회");
    }

    #[test]
    fn profile_shapes() {
        let dt = LocalDateTime { year: 2024, month: 3, day: 9, hour: 0, minute: 0 };
        assert_eq!(format_date(&dt), "2024.03.09");
        let data = ProfileData { slot: 2, nick: Some("고양이".into()), created: Some(1.7e9), stayed: Some(7260.0), events: Some(12_345.0), ..ProfileData::default() };
        let view = profile_view(&data, 2, Some(&dt), None);
        assert_eq!(view.names, ProfileNames::Big("고양이".into()));
        assert!(view.can_change_emoji);
        assert_eq!(view.emoji, DEFAULT_EMOJI);
        let rows: Vec<_> = view.rows.iter().map(|r| (r.label, r.value.as_str())).collect();
        assert_eq!(
            rows,
            [
                ("가입 시기:", "2024.03.09"),
                ("이 구름에서 머무른 시간:", "2시간 1분"),
                ("이 구름에서 입력한 횟수:", "12,345회"),
            ]
        );
        // 가입 시각이 없거나 0이면 줄을 숨긴다
        let none = ProfileData { created: Some(0.0), ..data.clone() };
        assert_eq!(profile_view(&none, 9, Some(&dt), None).rows.len(), 2);
        assert!(!profile_view(&none, 9, Some(&dt), None).can_change_emoji);
        // 핸들
        let with_handle = ProfileData { nick: Some("별명".into()), handle: Some("abc".into()), ..data.clone() };
        assert_eq!(profile_view(&with_handle, 0, None, None).names, ProfileNames::WithHandle { nick: "별명".into(), handle: "@abc".into() });
        let same = ProfileData { nick: Some("@abc".into()), handle: Some("abc".into()), ..data.clone() };
        assert_eq!(profile_view(&same, 0, None, None).names, ProfileNames::Big("@abc".into()));
        let empty = ProfileData { nick: None, handle: Some(String::new()), ..data };
        assert_eq!(profile_view(&empty, 0, None, None).names, ProfileNames::Big("게스트".into()));
    }

    #[test]
    fn profile_arrival_and_messages() {
        assert_eq!(profile_arrival(Some(3), 3, true), ProfileArrival::StatsOnly);
        assert_eq!(profile_arrival(Some(3), 3, false), ProfileArrival::ShowDialog);
        assert_eq!(profile_arrival(Some(2), 3, true), ProfileArrival::ShowDialog);
        assert_eq!(profile_arrival(None, 3, true), ProfileArrival::ShowDialog);
        assert_eq!(profile_request_message(4), r#"{"t":"profile","slot":4}"#);
        assert_eq!(visibility_message(true), r#"{"t":"visibility","public":true}"#);
        assert_eq!(chat_enabled_message(false), r#"{"t":"chat_disable"}"#);
    }

    #[test]
    fn members_deserialize_like_server_json() {
        let json = r#"[{"slot":1,"cid":"x","nick":"a","offline":true,"order":4},{"slot":2}]"#;
        let members: Vec<Member> = serde_json::from_str(json).unwrap();
        assert!(members[0].offline && members[0].order == Some(4));
        assert_eq!(members[1].display_name(), GUEST_NAME);
    }

    #[test]
    fn effective_emoji_only_touches_me() {
        let mut room = joined_room(0, 0, vec![m(0, "me"), m(1, "a")]);
        room.apply_my_emoji(false, Some(""));
        assert_eq!(room.member(0).unwrap().emoji.as_deref(), Some(DEFAULT_EMOJI));
        room.apply_my_emoji(false, Some("1f600"));
        assert_eq!(room.member(0).unwrap().emoji.as_deref(), Some("1f600"));
        assert_eq!(room.member(1).unwrap().emoji, None);
    }
}
