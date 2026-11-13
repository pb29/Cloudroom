//! 구름 안 멤버·자리·사용자 음량·말하는 중 표시·더보기 규칙. (main.js syncSeats/placementFor/announceEntries/logMemberChanges/orderedMembers 등)
//!
//! 시계, 난수, 전역 상태를 쓰지 않는다. 현재 시각(`now_ms`)과 난수(`Rand`)는 호출자가 넘긴다.
//! UI는 `RoomState::member_rows`가 돌려주는 줄 목록을 그대로 그리고, `diff_rows`로 들어옴/나감/이동 애니메이션을 정한다.

use crate::format::LocalDateTime;
use crate::layout::{MEMBER_ROWS_CAP, MEMBER_ROW_HEIGHT, member_rows};
use serde::{Deserialize, Serialize, Serializer};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// 기본 프로필 이모지. main.js L21.
pub const DEFAULT_EMOJI: &str = "1f4a7";
/// 내가 음소거한 사용자에게 보이는 이모지. main.js L22.
pub const MUTED_EMOJI: &str = "1f507";
/// 자리비움일 때 내 이모지. main.js L228.
pub const SLEEP_EMOJI: &str = "1f634";
/// 이름이 없을 때 쓰는 표시 이름. main.js L840 membersMarkup.
pub const GUEST_NAME: &str = "게스트";
/// 균형 설정 화면에서 내 쪽을 가리키는 글자. main.js L1687.
pub const ME_LABEL: &str = "나";
/// 자리 수 (0~15). main.js L2375 syncSeats.
pub const SEAT_COUNT: usize = 16;
/// 자리 열(0~3)의 좌우 위치. main.js L207.
pub const SEAT_X: [f64; 4] = [-1.0, -1.0 / 3.0, 1.0 / 3.0, 1.0];
/// 채널 밸런스 최솟값. main.js L33.
pub const BALANCE_MIN: f64 = 55.0;
/// 채널 밸런스 최댓값. main.js L34.
pub const BALANCE_MAX: f64 = 90.0;
/// 밸런스가 0이거나 숫자가 아닐 때 쓰는 값. main.js L2402.
pub const BALANCE_FALLBACK: f64 = 60.0;
/// 말하는 중 표시가 켜져 있는 시간(ms). main.js L772.
pub const SPEAKING_MS: i64 = 160;
/// 줄 이동 애니메이션 시간(ms). main.js L828 setMembersHtml.
pub const MEMBER_MOVE_MS: u32 = 300;
/// 새 멤버가 들어올 때 애니메이션 시간(ms). style.css L102 `.member.entering`.
pub const MEMBER_ENTER_MS: u32 = 300;
/// 채팅 잠금 타이머에 더하는 여유(ms). main.js L1393 scheduleChatLock.
pub const CHAT_LOCK_SLACK_MS: i64 = 50;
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

/// `js_num`의 Option 판. None은 null.
pub fn js_num_opt<S: Serializer>(value: &Option<f64>, serializer: S) -> Result<S::Ok, S::Error> {
    match value {
        Some(v) => js_num(v, serializer),
        None => serializer.serialize_none(),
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

/// 소리를 낸 쪽: 나(local) 또는 슬롯. main.js의 `"local"` | 숫자.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    /// 내 입력.
    Local,
    /// 다른 참가자(또는 내 슬롯 번호).
    Slot(i64),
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
        match self.nick.as_deref() {
            Some(nick) if !nick.is_empty() => nick,
            _ => GUEST_NAME,
        }
    }
}

/// `joined`/`members` 메시지에서 방 상태를 바꾸는 부분. `message.public`, `message.chat`은 `!!`로 읽는다.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RoomUpdate {
    /// 구름 코드 (joined에서만).
    pub code: Option<String>,
    /// 내 슬롯 (joined에서만, 없으면 -1).
    pub me: Option<i64>,
    /// 호스트 슬롯 (없으면 -1).
    pub host: Option<i64>,
    /// 전체 멤버.
    pub members: Vec<Member>,
    /// 공개 구름 여부.
    pub public: bool,
    /// 채팅 켜짐 여부.
    pub chat: bool,
    /// 채팅을 끌 수 없게 되기까지 남은 시간(ms).
    pub chat_lock: Option<f64>,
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

    /// 음소거 단추: 음소거 중이면 100(해제), 아니면 0(음소거)으로 바꾼다. main.js L2151.
    pub fn toggle_mute(&mut self, member: &Member, my_slot: i64) -> (f64, VolumeChange) {
        let target = if self.is_muted(Some(member), my_slot) { 100.0 } else { 0.0 };
        let change = self.set(member, target, my_slot);
        (target, change)
    }

    /// 예전 `mutedUsers` 목록을 음량 0으로 옮긴다. main.js L3185.
    pub fn migrate_muted_users(&mut self, uids: &[String]) {
        for uid in uids { self.persistent.insert(uid.clone(), 0.0); }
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

/// 말하는 중 표시. 슬롯 -> 꺼지는 시각(ms).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Speaking {
    until: HashMap<i64, i64>,
}

/// `Speaking::flash` 결과.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flash {
    /// 방금 켜졌다. (이미 켜져 있으면 false라서 끄는 시각만 뒤로 밀린다)
    pub turned_on: bool,
    /// 끄는 시각. 이 시각에 `expire`를 부른다.
    pub off_at_ms: i64,
}

impl Speaking {
    /// 지금 켜져 있는가. isSpeaking, main.js L773.
    pub fn is_speaking(&self, slot: i64, now_ms: i64) -> bool {
        self.until.get(&slot).copied().unwrap_or(0) > now_ms
    }

    /// 표시를 160ms 동안 켠다. 슬롯이 음수면 무시. flashSpeaking, main.js L774.
    pub fn flash(&mut self, slot: i64, now_ms: i64) -> Option<Flash> {
        if slot < 0 { return None; }
        let turned_on = !self.is_speaking(slot, now_ms);
        let off_at_ms = now_ms + SPEAKING_MS;
        self.until.insert(slot, off_at_ms);
        Some(Flash { turned_on, off_at_ms })
    }

    /// 꺼질 때가 된 슬롯을 지우고 돌려준다. (JS의 슬롯별 타이머)
    pub fn expire(&mut self, now_ms: i64) -> Vec<i64> {
        let mut due: Vec<i64> = self.until.iter().filter(|(_, until)| **until <= now_ms).map(|(slot, _)| *slot).collect();
        due.sort_unstable();
        for slot in &due { self.until.remove(slot); }
        due
    }

    /// 모두 끈다. clearSpeaking, main.js L786.
    pub fn clear(&mut self) {
        self.until.clear();
    }

    /// 다음에 꺼질 시각 (타이머를 맞출 때 쓴다).
    pub fn next_off_ms(&self) -> Option<i64> {
        self.until.values().copied().min()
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

/// 공간 음향 설정(placementFor가 읽는 값).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpatialSettings {
    /// 공간 음향(저역 통과 EQ) 사용.
    pub spatial_audio: bool,
    /// 채널 밸런스 사용.
    pub channel_balance_enabled: bool,
    /// 밸런스 값 (내 쪽 비율, 55~90).
    pub channel_balance: f64,
}

/// 소리를 놓을 위치. 재생 호출에 그대로 펼쳐 넣는다 (`play_sound`의 left/right/azimuth/depth/spread/eq).
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Placement {
    /// 왼쪽 채널 이득.
    #[serde(serialize_with = "js_num")]
    pub left: f64,
    /// 오른쪽 채널 이득.
    #[serde(serialize_with = "js_num")]
    pub right: f64,
    /// 좌우 위치 (-1~1).
    #[serde(serialize_with = "js_num")]
    pub azimuth: f64,
    /// 깊이 (0~1).
    #[serde(serialize_with = "js_num")]
    pub depth: f64,
    /// 퍼짐 (0~1).
    #[serde(serialize_with = "js_num")]
    pub spread: f64,
    /// 깊이에 따른 저역 통과 EQ 사용.
    pub eq: bool,
}

/// 내 소리의 자리. main.js L2393.
pub fn local_placement(settings: &SpatialSettings) -> Placement {
    Placement { left: 1.0, right: 1.0, azimuth: 0.0, depth: 0.3, spread: 0.3, eq: settings.spatial_audio }
}

/// 자리 번호(0~15)에 따른 위치. 열 = seat%4, 줄 = seat/4. main.js L2397.
pub fn seat_placement(seat: usize, settings: &SpatialSettings) -> Placement {
    let x = SEAT_X[seat % 4];
    let depth = (seat / 4) as f64 / 3.0;
    let mut left = 1.0;
    let mut right = 1.0;
    if settings.channel_balance_enabled {
        // Number(x) || 60 후 55~90으로 자른다. (0과 NaN은 60)
        let raw = if settings.channel_balance.is_nan() || settings.channel_balance == 0.0 { BALANCE_FALLBACK } else { settings.channel_balance };
        let balance = raw.clamp(BALANCE_MIN, BALANCE_MAX);
        let far = (100.0 - balance) / balance;
        let strength = if x.abs() > 0.5 { 1.0 } else { 0.5 };
        let far_gain = 1.0 - strength * (1.0 - far);
        if x < 0.0 { right = far_gain; } else { left = far_gain; }
    }
    Placement {
        left,
        right,
        azimuth: if settings.channel_balance_enabled { x } else { 0.0 },
        depth,
        spread: x.abs(),
        eq: settings.spatial_audio,
    }
}

/// 입장 알림음을 낼지. 이전 목록이 비어 있지 않고, 나/재연결/이전에 있던/음소거한 사람이 아닌 새 멤버가 있을 때.
// announceEntries, main.js L2440.
pub fn announce_entries(previous: &[Member], next: &[Member], my_slot: i64, volumes: &Volumes) -> bool {
    if previous.is_empty() { return false; }
    let known: HashSet<String> = previous.iter().map(Member::key_id).collect();
    next.iter().any(|m| m.slot != my_slot && !m.reconnected && !known.contains(&m.key_id()) && !volumes.is_muted(Some(m), my_slot))
}

fn keyed(members: &[Member]) -> Vec<(String, &Member)> {
    // JS Map: 같은 키가 또 나오면 처음 자리에 마지막 값이 남는다.
    let mut out: Vec<(String, &Member)> = Vec::new();
    for m in members {
        let key = m.key_id();
        match out.iter_mut().find(|(k, _)| *k == key) {
            Some(entry) => entry.1 = m,
            None => out.push((key, m)),
        }
    }
    out
}

fn js_nick(member: &Member) -> &str {
    member.nick.as_deref().unwrap_or("undefined")
}

/// 멤버 변화를 진단 로그 줄로 만든다.
// host는 새 호스트 슬롯, old_host는 지금(바뀌기 전) 호스트 슬롯. logMemberChanges, main.js L2447.
// 호스트 변경은 슬롯이 아니라 별명을 비교한다 (JS 그대로: 별명이 같은 사람끼리 바뀌면 기록되지 않는다).
pub fn log_member_changes(previous: &[Member], next: &[Member], host: i64, old_host: i64) -> Vec<String> {
    let before = keyed(previous);
    let after = keyed(next);
    let mut lines = Vec::new();
    for (key, member) in &after {
        let old = before.iter().find(|(k, _)| k == key).map(|(_, m)| *m);
        match old {
            None => lines.push(format!("session: member joined: {} (slot {})", js_nick(member), member.slot)),
            Some(old) if !old.offline && member.offline => lines.push(format!("session: member went offline (connection lost): {} (slot {})", js_nick(member), member.slot)),
            Some(old) if old.offline && !member.offline => lines.push(format!("session: member came back online: {} (slot {})", js_nick(member), member.slot)),
            _ => {}
        }
    }
    for (key, member) in &before {
        if after.iter().any(|(k, _)| k == key) { continue; }
        if member.offline {
            lines.push(format!("session: member removed after staying offline (grace expired): {} (slot {})", js_nick(member), member.slot));
        } else {
            lines.push(format!("session: member left: {} (slot {})", js_nick(member), member.slot));
        }
    }
    let old_nick = previous.iter().find(|m| m.slot == old_host).map(|m| m.nick.as_deref());
    let new_nick = next.iter().find(|m| m.slot == host).map(|m| m.nick.as_deref());
    // JS: find(...)?.nick -> 못 찾으면 undefined, 별명이 없어도 undefined. 둘 다 같은 "없음"으로 비교한다.
    let old_nick = old_nick.flatten();
    let new_nick = new_nick.flatten();
    if !previous.is_empty() && old_nick != new_nick {
        lines.push(format!("session: host changed: {} -> {}", old_nick.unwrap_or("-"), new_nick.unwrap_or("-")));
    }
    lines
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
    /// 지금 말하는 중 표시를 켤지.
    pub speaking: bool,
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
    /// 이전 위치.
    pub from_index: usize,
    /// 새 위치.
    pub to_index: usize,
    /// 이전 격자 줄 번호.
    pub from_row: usize,
    /// 새 격자 줄 번호.
    pub to_row: usize,
    /// 시작 위치 보정(화면 px): 이전 줄 - 새 줄 만큼 위/아래에서 출발해 0으로 간다. translateY(dy)에서 none으로.
    pub dy_px: f32,
}

/// 줄 목록 비교 결과.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RowsDiff {
    /// 새로 생긴 줄 키.
    pub entered: Vec<String>,
    /// 사라진 줄 키. (JS에는 나가는 애니메이션이 없다)
    pub left: Vec<String>,
    /// 격자 줄이 바뀐 줄. 같은 줄 안에서 열만 바뀐 것은 JS처럼 제외한다 (offsetTop 차이가 0).
    pub moved: Vec<MovedRow>,
}

/// 이전/새 줄 목록을 비교한다. setMembersHtml의 이동 애니메이션(L828)과 `entering` 판단을 합쳤다.
// 이전 목록이 비어 있으면(첫 그리기) 아무것도 들어온 것으로 치지 않는다 (JS의 `shownMembers.size ? ... : []`).
pub fn diff_rows(prev: &[MemberRow], next: &[MemberRow], single_column: bool) -> RowsDiff {
    let grid_row = |index: usize| if single_column { index } else { index / 2 };
    let mut diff = RowsDiff::default();
    for row in next {
        match prev.iter().find(|p| p.key == row.key) {
            None => {
                if !prev.is_empty() { diff.entered.push(row.key.clone()); }
            }
            Some(old) => {
                if row.entering { continue; }
                let (from_row, to_row) = (grid_row(old.index), grid_row(row.index));
                if from_row != to_row {
                    diff.moved.push(MovedRow {
                        key: row.key.clone(),
                        from_index: old.index,
                        to_index: row.index,
                        from_row,
                        to_row,
                        dy_px: (from_row as f32 - to_row as f32) * MEMBER_ROW_HEIGHT,
                    });
                }
            }
        }
    }
    for old in prev {
        if !next.iter().any(|r| r.key == old.key) { diff.left.push(old.key.clone()); }
    }
    diff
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
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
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

    /// 확인/취소로 답했다. 답한 안내를 기록하고, 기본값 고정 안내(`pinTip`)를 아직 안 봤으면 보여 주도록 true를 돌려준다.
    // 취소해도 기록되므로 팝업은 다시 뜨지 않는다 (JS 그대로). noticeAnswered, main.js L1328.
    pub fn answered(&mut self, name: &str) -> bool {
        self.mark(name);
        if self.seen("pinTip") { return false; }
        self.mark("pinTip");
        true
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

/// 프로필 요청이 가능한 슬롯인가 (`Number.isInteger`). 음수도 JS는 보낸다.
pub fn can_request_profile(slot: Option<i64>) -> bool {
    slot.is_some()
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
    /// 주기적으로 갱신되는 줄이면 `stayed`/`events`.
    pub key: Option<&'static str>,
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
    let secs = if seconds.is_nan() { f64::NAN } else { seconds };
    let mut minutes = (secs / 60.0).floor().max(0.0);
    if minutes.is_nan() { minutes = 0.0; }
    let years = (minutes / 525_600.0).floor();
    minutes %= 525_600.0;
    let months = (minutes / 43_200.0).floor();
    minutes %= 43_200.0;
    let days = (minutes / 1_440.0).floor();
    minutes %= 1_440.0;
    let hours = (minutes / 60.0).floor();
    minutes %= 60.0;
    let mut parts = Vec::new();
    if years > 0.0 { parts.push(format!("{years}년")); }
    if months > 0.0 { parts.push(format!("{months}개월")); }
    if days > 0.0 { parts.push(format!("{days}일")); }
    if hours > 0.0 { parts.push(format!("{hours}시간")); }
    if minutes > 0.0 { parts.push(format!("{minutes}분")); }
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
    let nick = match data.nick.as_deref() {
        Some(n) if !n.is_empty() => n.to_string(),
        _ => GUEST_NAME.to_string(),
    };
    let handle = data.handle.as_deref().filter(|h| !h.is_empty());
    let names = match handle {
        Some(h) if nick == format!("@{h}") => ProfileNames::Big(nick),
        Some(h) => ProfileNames::WithHandle { nick, handle: format!("@{h}") },
        None => ProfileNames::Big(nick),
    };
    let mut rows = Vec::new();
    let created_truthy = data.created.is_some_and(|c| c != 0.0 && !c.is_nan());
    if let (true, Some(dt)) = (created_truthy, created_local) {
        rows.push(ProfileRow { label: "가입 시기:", value: format_date(dt), key: None });
    }
    rows.push(ProfileRow { label: "이 구름에서 머무른 시간:", value: format_stay(data.stayed.unwrap_or(0.0)), key: Some("stayed") });
    rows.push(ProfileRow { label: "이 구름에서 입력한 횟수:", value: input_count_text(data.events.unwrap_or(0.0), dev_recent), key: Some("events") });
    let emoji = match data.emoji.as_deref() {
        Some(e) if !e.is_empty() => e.to_string(),
        _ => DEFAULT_EMOJI.to_string(),
    };
    ProfileView { names, emoji, can_change_emoji: data.slot == my_slot, rows }
}

/// `joined` 처리 결과.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JoinedOutcome {
    /// 입장 알림음을 낼지. 이어 접속(resume)이 아닐 때. main.js L2280.
    pub play_enter_sound: bool,
}

/// `members` 처리 결과.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MembersOutcome {
    /// 새 멤버가 들어와 입장 알림음을 낼지. (백엔드가 이미 냈다면 false)
    pub play_enter_sound: bool,
    /// 남길 진단 로그 줄.
    pub log: Vec<String>,
    /// 채팅이 켜졌으므로 열려 있는 채팅 확인 팝업을 닫아야 한다. main.js L2287.
    pub close_chat_dialog: bool,
    /// 이 시간(ms) 뒤에 채팅 잠금 상태를 다시 그린다.
    pub chat_lock_timer_ms: Option<i64>,
}

/// 구름 안 상태 전체. main.js의 sessionMembers/mySlot/roomHost/roomPublic/roomChat/chatLockAt/seatBySlot/sessionVolumes/speaking*/shownMembers.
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
    /// 말하는 중 표시.
    pub speaking: Speaking,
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
            speaking: Speaking::default(),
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

    /// 슬롯의 사용자 음량. 멤버가 없으면 100.
    pub fn user_volume(&self, slot: i64) -> f64 {
        self.volumes.of(self.member(slot))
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

    /// 서버가 알려 준 남은 시간으로 잠금 시각을 정한다.
    // 반환값은 다시 그릴 타이머(ms). setChatLock L2341 / scheduleChatLock L1393.
    // 5분이라는 값은 서버가 정하고 JS는 남은 시간만 받는다. 값이 없으면 바로 잠긴다 (JS 그대로).
    pub fn set_chat_lock(&mut self, chat_lock: Option<f64>, now_ms: i64) -> Option<i64> {
        let remaining = match chat_lock {
            Some(v) if v.is_finite() && v > 0.0 => v as i64,
            _ => 0,
        };
        self.chat_lock_at = if self.chat { now_ms + remaining } else { 0 };
        if self.chat && self.chat_lock_at > now_ms { Some(self.chat_lock_at - now_ms + CHAT_LOCK_SLACK_MS) } else { None }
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

    /// 소리 위치. 자리가 아직 없으면 자리를 먼저 맞춘다(부작용). 자리를 못 구하면 None. placementFor, main.js L2392.
    pub fn placement_for(&mut self, who: Who, settings: &SpatialSettings, rng: &mut dyn Rand) -> Option<Placement> {
        let slot = match who {
            Who::Local => return Some(local_placement(settings)),
            Who::Slot(slot) => slot,
        };
        if !self.seats.contains_key(&slot) { self.sync_seats(rng); }
        let seat = *self.seats.get(&slot)?;
        Some(seat_placement(seat, settings))
    }

    /// `joined` 메시지를 반영한다.
    // 사용자 음량(세션)과 자리를 새로 정한다. `shown`(들어옴 애니메이션 기억)은 비우지 않는다 (JS 그대로). main.js L2269 handleSessionMessage(joined).
    pub fn on_joined(&mut self, update: &RoomUpdate, intent_is_resume: bool, now_ms: i64, rng: &mut dyn Rand) -> JoinedOutcome {
        self.volumes.session.clear();
        self.joined = true;
        if let Some(code) = update.code.as_deref().filter(|c| !c.is_empty()) { self.code = code.to_string(); }
        self.my_slot = update.me.unwrap_or(-1);
        self.members = update.members.clone();
        self.seats.clear();
        self.sync_seats(rng);
        self.public = update.public;
        self.chat = update.chat;
        self.set_chat_lock(update.chat_lock, now_ms);
        self.host = update.host.unwrap_or(-1);
        JoinedOutcome { play_enter_sound: !intent_is_resume }
    }

    /// `members` 메시지를 반영한다.
    // `notified`는 입장 알림음을 백엔드가 이미 냈다는 표시. main.js L2284 handleSessionMessage(members).
    pub fn on_members(&mut self, update: &RoomUpdate, notified: bool, now_ms: i64, rng: &mut dyn Rand) -> MembersOutcome {
        let new_host = update.host.unwrap_or(-1);
        let log = log_member_changes(&self.members, &update.members, new_host, self.host);
        let play_enter_sound = !notified && announce_entries(&self.members, &update.members, self.my_slot, &self.volumes);
        self.members = update.members.clone();
        self.public = update.public;
        self.chat = update.chat;
        let chat_lock_timer_ms = self.set_chat_lock(update.chat_lock, now_ms);
        self.host = new_host;
        self.sync_seats(rng);
        MembersOutcome { play_enter_sound, log, close_chat_dialog: self.chat, chat_lock_timer_ms }
    }

    /// 구름을 떠나거나 복구 없이 닫혔을 때 비운다.
    // leaveSession/handleSessionClosed, main.js L2480 / leaveSession L2504.
    pub fn leave(&mut self) {
        self.volumes.session.clear();
        self.speaking.clear();
        self.joined = false;
        self.members.clear();
        self.shown.clear();
        self.seats.clear();
        self.my_slot = -1;
        self.public = false;
        self.chat = false;
        self.chat_lock_at = 0;
        self.host = -1;
    }

    /// 연결이 끊겼지만 같은 자리로 다시 연결할 때: 화면(멤버)은 두고 말하는 표시만 끄고 `joined`를 내린다.
    // main.js L2473 handleSessionClosed.
    pub fn connection_lost_keep_view(&mut self) {
        self.speaking.clear();
        self.joined = false;
    }

    /// 내 이모지를 현재 상태에 맞춘다: 자리비움이면 잠자는 이모지. refreshMembers L1772 / effectiveEmoji L1770.
    pub fn apply_my_emoji(&mut self, sleeping: bool, settings_emoji: Option<&str>) {
        let emoji = if sleeping {
            SLEEP_EMOJI.to_string()
        } else {
            match settings_emoji {
                Some(e) if !e.is_empty() => e.to_string(),
                _ => DEFAULT_EMOJI.to_string(),
            }
        };
        let my_slot = self.my_slot;
        if let Some(mine) = self.members.iter_mut().find(|m| m.slot == my_slot) { mine.emoji = Some(emoji); }
    }

    /// 멤버 목록을 그릴 모양으로 만든다.
    // 새로 나타난 줄(`entering`)을 정하며 "이미 보여 준 멤버" 기억을 갱신한다. membersMarkup, main.js L840.
    pub fn member_rows(&mut self, now_ms: i64, mute_others: bool) -> MemberRows {
        let ordered = ordered_members(&self.members);
        let first = self.shown.is_empty();
        let rows: Vec<MemberRow> = ordered
            .iter()
            .enumerate()
            .map(|(index, m)| {
                let key = m.key_id();
                let muted = self.volumes.is_muted(Some(m), self.my_slot);
                let emoji = if muted {
                    MUTED_EMOJI.to_string()
                } else {
                    match m.emoji.as_deref() {
                        Some(e) if !e.is_empty() => e.to_string(),
                        _ => DEFAULT_EMOJI.to_string(),
                    }
                };
                MemberRow {
                    index,
                    slot: m.slot,
                    entering: !first && !self.shown.contains(&key),
                    key,
                    name: m.display_name().to_string(),
                    emoji,
                    offline: m.offline,
                    is_me: m.slot == self.my_slot,
                    is_host: m.slot == self.host,
                    muted,
                    speaking: self.speaking.is_speaking(m.slot, now_ms),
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
        let mut room = RoomState::new();
        let update = RoomUpdate { code: Some("ABCD".into()), me: Some(me), host: Some(host), members, ..RoomUpdate::default() };
        room.on_joined(&update, false, 0, &mut XorShift64(1));
        room
    }

    fn spatial(enabled: bool, balance: f64) -> SpatialSettings {
        SpatialSettings { spatial_audio: true, channel_balance_enabled: enabled, channel_balance: balance }
    }

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-12
    }

    #[test]
    fn placement_numbers_for_every_column() {
        // seat 0: x=-1 (강함) -> 오른쪽이 far. balance 60 -> far=40/60
        let p = seat_placement(0, &spatial(true, 60.0));
        assert!(close(p.right, 1.0 - (1.0 - 40.0 / 60.0)) && p.left == 1.0);
        assert_eq!((p.azimuth, p.depth, p.spread, p.eq), (-1.0, 0.0, 1.0, true));
        // seat 1: x=-1/3 (약함 0.5)
        let p = seat_placement(1, &spatial(true, 60.0));
        assert!(close(p.right, 1.0 - 0.5 * (1.0 - 40.0 / 60.0)) && p.left == 1.0);
        assert!(close(p.azimuth, -1.0 / 3.0) && close(p.spread, 1.0 / 3.0));
        // seat 2, 3: 왼쪽이 far
        let p = seat_placement(2, &spatial(true, 60.0));
        assert!(p.right == 1.0 && close(p.left, 1.0 - 0.5 * (1.0 - 40.0 / 60.0)));
        let p = seat_placement(3, &spatial(true, 60.0));
        assert!(p.right == 1.0 && close(p.left, 40.0 / 60.0));
        // 깊이: 줄 = seat/4, /3
        assert!(close(seat_placement(7, &spatial(true, 60.0)).depth, 1.0 / 3.0));
        assert!(close(seat_placement(15, &spatial(true, 60.0)).depth, 1.0));
        assert!(close(seat_placement(8, &spatial(true, 60.0)).depth, 2.0 / 3.0));
    }

    #[test]
    fn placement_balance_edges() {
        // 밸런스 끔: left=right=1, azimuth 0, spread는 자리 기준
        let p = seat_placement(0, &spatial(false, 60.0));
        assert_eq!((p.left, p.right, p.azimuth, p.spread), (1.0, 1.0, 0.0, 1.0));
        // 0과 NaN은 60, 범위 밖은 55~90으로
        assert_eq!(seat_placement(0, &spatial(true, 0.0)), seat_placement(0, &spatial(true, 60.0)));
        assert_eq!(seat_placement(0, &spatial(true, f64::NAN)), seat_placement(0, &spatial(true, 60.0)));
        assert_eq!(seat_placement(0, &spatial(true, 10.0)), seat_placement(0, &spatial(true, 55.0)));
        assert_eq!(seat_placement(0, &spatial(true, 500.0)), seat_placement(0, &spatial(true, 90.0)));
        assert_eq!(seat_placement(0, &spatial(true, -5.0)), seat_placement(0, &spatial(true, 55.0)));
        // 공간 음향 끔 -> eq false
        let off = SpatialSettings { spatial_audio: false, ..spatial(true, 60.0) };
        assert!(!seat_placement(0, &off).eq && !local_placement(&off).eq);
        let l = local_placement(&spatial(true, 60.0));
        assert_eq!((l.left, l.right, l.azimuth, l.depth, l.spread), (1.0, 1.0, 0.0, 0.3, 0.3));
    }

    #[test]
    fn placement_json_matches_js_number_format() {
        let json = serde_json::to_value(local_placement(&spatial(true, 60.0))).unwrap();
        // 키 순서는 serde_json 빌드 옵션에 따라 달라지므로 정렬해서 비교한다.
        let sorted: std::collections::BTreeMap<String, serde_json::Value> = serde_json::from_value(json).unwrap();
        assert_eq!(serde_json::to_string(&sorted).unwrap(), r#"{"azimuth":0,"depth":0.3,"eq":true,"left":1,"right":1,"spread":0.3}"#);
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
    fn seats_cleared_when_not_joined_and_placement_none() {
        let mut room = RoomState::new();
        room.seats.insert(3, 4);
        room.sync_seats(&mut XorShift64(1));
        assert!(room.seats.is_empty());
        assert_eq!(room.placement_for(Who::Slot(3), &spatial(true, 60.0), &mut XorShift64(1)), None);
        assert!(room.placement_for(Who::Local, &spatial(true, 60.0), &mut XorShift64(1)).is_some());
    }

    #[test]
    fn placement_for_syncs_missing_seat() {
        let mut room = joined_room(0, 0, vec![m(0, "me"), m(1, "a")]);
        room.seats.clear();
        let p = room.placement_for(Who::Slot(1), &spatial(true, 60.0), &mut Fixed(vec![6], 0));
        assert_eq!(p, Some(seat_placement(6, &spatial(true, 60.0))));
        assert_eq!(room.placement_for(Who::Slot(9), &spatial(true, 60.0), &mut XorShift64(1)), None);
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
        let rows = room.member_rows(1000, false);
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
        let first = room.member_rows(0, false);
        assert!(first.rows.iter().all(|r| !r.entering));
        room.members.push(m(2, "b"));
        let second = room.member_rows(0, false);
        let entering: Vec<_> = second.rows.iter().filter(|r| r.entering).map(|r| r.slot).collect();
        assert_eq!(entering, [2]);
        let third = room.member_rows(0, false);
        assert!(third.rows.iter().all(|r| !r.entering));
        room.leave();
        room.members = vec![m(0, "me"), m(1, "a")];
        assert!(room.member_rows(0, false).rows.iter().all(|r| !r.entering));
    }

    #[test]
    fn rows_speaking_and_mute() {
        let mut room = joined_room(0, 0, vec![m(0, "me"), m(1, "a")]);
        room.set_user_volume(1, 0.0);
        room.speaking.flash(1, 100);
        let rows = room.member_rows(150, true);
        assert!(rows.mute_others);
        assert!(rows.rows[1].muted && rows.rows[1].emoji == MUTED_EMOJI && rows.rows[1].speaking);
        assert!(!room.member_rows(260, false).rows[1].speaking);
    }

    #[test]
    fn grid_rows_cap_and_chat_column() {
        let members: Vec<Member> = (0..20).map(|i| m(i, "x")).collect();
        let mut room = joined_room(0, 0, members);
        assert_eq!(room.member_rows(0, false).grid_rows, 8);
        room.chat = true;
        let rows = room.member_rows(0, false);
        assert!(rows.single_column && rows.grid_rows == 8);
        room.members.clear();
        assert_eq!(room.member_rows(0, false).grid_rows, 1);
    }

    #[test]
    fn diff_enter_leave_move() {
        let mut room = joined_room(0, 0, vec![m(0, "me"), m(1, "a"), m(2, "b"), m(3, "c"), m(4, "d")]);
        let before = room.member_rows(0, false);
        // b가 오프라인이 되어 맨 아래로, e가 들어오고 c가 나간다 -> [me, a, d, e, b]
        room.members = vec![m(0, "me"), m(1, "a"), { let mut b = m(2, "b"); b.offline = true; b }, m(4, "d"), m(5, "e")];
        let after = room.member_rows(0, false);
        let diff = diff_rows(&before.rows, &after.rows, false);
        assert_eq!(diff.entered, ["c5"]);
        assert_eq!(diff.left, ["c3"]);
        let moved: Vec<_> = diff.moved.iter().map(|x| (x.key.as_str(), x.from_row, x.to_row)).collect();
        assert_eq!(moved, [("c4", 2, 1), ("c2", 1, 2)]);
    }

    #[test]
    fn diff_moves_only_when_grid_row_changes() {
        let row = |index: usize, key: &str| MemberRow {
            index, slot: index as i64, key: key.into(), name: key.into(), emoji: DEFAULT_EMOJI.into(), offline: false, is_me: false,
            is_host: false, muted: false, speaking: false, entering: false, tip: None,
        };
        let prev = [row(0, "a"), row(1, "b"), row(2, "c"), row(3, "d")];
        let next = [row(0, "b"), row(1, "a"), row(2, "d"), row(3, "c")];
        // 2열: 같은 줄 안에서 열만 바뀜 -> 이동 없음
        assert!(diff_rows(&prev, &next, false).moved.is_empty());
        // 1열: 모두 줄이 바뀜
        let single = diff_rows(&prev, &next, true);
        assert_eq!(single.moved.len(), 4);
        assert_eq!(single.moved[0].dy_px, MEMBER_ROW_HEIGHT);
        // 첫 그리기에서는 들어온 것이 없다
        assert!(diff_rows(&[], &next, false).entered.is_empty());
    }

    #[test]
    fn announce_rules() {
        let vol = Volumes::default();
        let prev = vec![m(0, "me"), m(1, "a")];
        let mut next = prev.clone();
        assert!(!announce_entries(&prev, &next, 0, &vol));
        next.push(m(2, "b"));
        assert!(announce_entries(&prev, &next, 0, &vol));
        assert!(!announce_entries(&[], &next, 0, &vol), "첫 목록은 알리지 않는다");
        // 재연결, 나, 음소거
        let mut again = prev.clone();
        let mut r = m(2, "b");
        r.reconnected = true;
        again.push(r);
        assert!(!announce_entries(&prev, &again, 0, &vol));
        assert!(!announce_entries(&prev, &next, 2, &vol));
        let mut muted = Volumes::default();
        muted.session.insert("c2".into(), 0.0);
        assert!(!announce_entries(&prev, &next, 0, &muted));
        // cid가 없으면 slot-N 키: 같은 슬롯이면 알려진 사람
        let a = Member { slot: 7, ..Member::default() };
        assert!(!announce_entries(std::slice::from_ref(&a), &[a.clone(), Member { slot: 7, ..Member::default() }], 0, &vol));
    }

    #[test]
    fn on_members_flow_and_notified() {
        let mut room = joined_room(0, 0, vec![m(0, "me"), m(1, "a")]);
        let update = RoomUpdate { host: Some(1), members: vec![m(0, "me"), m(1, "a"), m(2, "b")], chat: true, chat_lock: Some(1000.0), ..RoomUpdate::default() };
        let out = room.on_members(&update, false, 10_000, &mut XorShift64(3));
        assert!(out.play_enter_sound && out.close_chat_dialog);
        assert_eq!(out.chat_lock_timer_ms, Some(1050));
        assert_eq!(room.chat_lock_at, 11_000);
        assert!(out.log.contains(&"session: member joined: b (slot 2)".to_string()));
        assert!(out.log.contains(&"session: host changed: me -> a".to_string()));
        assert_eq!(room.host, 1);
        assert!(room.seats.contains_key(&2));
        let again = RoomUpdate { host: Some(1), members: vec![m(0, "me"), m(1, "a"), m(2, "b"), m(3, "c")], chat: true, ..RoomUpdate::default() };
        assert!(!room.on_members(&again, true, 20_000, &mut XorShift64(3)).play_enter_sound);
    }

    #[test]
    fn log_lines() {
        let mut off = m(2, "b");
        off.offline = true;
        let prev = vec![m(1, "a"), m(2, "b"), { let mut x = m(3, "c"); x.offline = true; x }, m(4, "d")];
        let next = vec![m(1, "a"), off, m(3, "c"), m(5, "e")];
        let log = log_member_changes(&prev, &next, 1, 1);
        assert_eq!(
            log,
            [
                "session: member went offline (connection lost): b (slot 2)",
                "session: member came back online: c (slot 3)",
                "session: member joined: e (slot 5)",
                "session: member left: d (slot 4)",
            ]
        );
        // 오프라인 상태로 남아 있다가 정리됨
        let gone = log_member_changes(&[{ let mut x = m(9, "z"); x.offline = true; x }], &[], -1, -1);
        assert_eq!(gone, ["session: member removed after staying offline (grace expired): z (slot 9)"]);
        // 별명 없는 멤버는 JS처럼 undefined로 찍힌다
        let nameless = log_member_changes(&[], &[Member { slot: 1, ..Member::default() }], -1, -1);
        assert_eq!(nameless, ["session: member joined: undefined (slot 1)"]);
    }

    #[test]
    fn host_change_compares_nicks_not_slots() {
        let prev = vec![m(1, "same"), m(2, "same")];
        // 호스트가 1 -> 2로 바뀌었지만 별명이 같아 기록되지 않는다 (JS 그대로)
        assert!(log_member_changes(&prev, &prev, 2, 1).is_empty());
        let prev = vec![m(1, "a"), m(2, "b")];
        assert_eq!(log_member_changes(&prev, &prev, 2, 1), ["session: host changed: a -> b"]);
        // 호스트가 사라졌다
        assert_eq!(log_member_changes(&prev, &[m(2, "b")], 2, 1), ["session: member left: a (slot 1)", "session: host changed: a -> b"]);
        // 이전 목록이 비어 있으면 기록하지 않는다
        assert!(log_member_changes(&[], &prev, 2, 1).iter().all(|l| !l.contains("host changed")));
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
    fn toggle_mute_and_menu() {
        let mut room = joined_room(0, 0, vec![m(0, "me"), m(1, "a")]);
        let a = room.member(1).cloned().unwrap();
        let (v, change) = room.volumes.toggle_mute(&a, 0);
        assert_eq!(v, 0.0);
        assert!(change.muted_changed);
        let menu = member_menu(&room.volumes, &a, 0);
        assert_eq!((menu.mute_label, menu.mute_active, menu.show_volume, menu.mute_disabled), ("음소거 해제", true, true, false));
        let (v, _) = room.volumes.toggle_mute(&a, 0);
        assert_eq!(v, 100.0);
        let me = room.member(0).cloned().unwrap();
        let menu = member_menu(&room.volumes, &me, 0);
        assert!(!menu.show_volume && menu.mute_disabled && menu.mute_label == "음소거");
        let mut vol = Volumes::default();
        vol.migrate_muted_users(&["u9".to_string()]);
        assert_eq!(vol.persistent["u9"], 0.0);
        assert_eq!(room.set_user_volume(42, 0.0), None);
    }

    #[test]
    fn joined_clears_session_volumes_not_shown() {
        let mut room = joined_room(0, 0, vec![m(0, "me"), m(1, "a")]);
        room.volumes.session.insert("c1".into(), 0.0);
        room.member_rows(0, false);
        let update = RoomUpdate { me: Some(0), host: Some(0), members: vec![m(0, "me"), m(1, "a"), m(2, "b")], ..RoomUpdate::default() };
        let out = room.on_joined(&update, true, 0, &mut XorShift64(1));
        assert!(!out.play_enter_sound, "resume이면 입장 알림음 없음");
        assert!(room.volumes.session.is_empty());
        // 다시 입장해도 shown은 남아 있어 b만 entering
        let rows = room.member_rows(0, false);
        assert_eq!(rows.rows.iter().filter(|r| r.entering).count(), 1);
    }

    #[test]
    fn leave_resets_everything() {
        let mut room = joined_room(0, 0, vec![m(0, "me"), m(1, "a")]);
        room.chat = true;
        room.chat_lock_at = 5;
        room.speaking.flash(1, 0);
        room.leave();
        assert_eq!((room.joined, room.my_slot, room.host, room.chat, room.public, room.chat_lock_at), (false, -1, -1, false, false, 0));
        assert!(room.members.is_empty() && room.seats.is_empty());
        assert!(!room.speaking.is_speaking(1, 10));
        let mut keep = joined_room(0, 0, vec![m(0, "me")]);
        keep.connection_lost_keep_view();
        assert!(!keep.joined && keep.members.len() == 1 && keep.my_slot == 0);
    }

    #[test]
    fn speaking_timing() {
        let mut s = Speaking::default();
        assert_eq!(s.flash(-1, 0), None);
        let f = s.flash(3, 1000).unwrap();
        assert!(f.turned_on && f.off_at_ms == 1160);
        assert!(s.is_speaking(3, 1159) && !s.is_speaking(3, 1160));
        // 이미 켜져 있으면 끄는 시각만 뒤로
        let f2 = s.flash(3, 1100).unwrap();
        assert!(!f2.turned_on && f2.off_at_ms == 1260);
        assert!(s.expire(1200).is_empty());
        assert_eq!(s.next_off_ms(), Some(1260));
        assert_eq!(s.expire(1260), [3]);
        assert!(s.flash(3, 2000).unwrap().turned_on);
        s.clear();
        assert!(!s.is_speaking(3, 2001));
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
        let mut room = RoomState::new();
        room.chat = true;
        assert_eq!(room.set_chat_lock(Some(300_000.0), 1000), Some(300_050));
        assert!(!room.chat_locked(300_999) && room.chat_locked(301_000));
        // 값이 없거나 음수면 바로 잠긴다
        assert_eq!(room.set_chat_lock(None, 1000), None);
        assert!(room.chat_locked(1000));
        assert_eq!(room.set_chat_lock(Some(-5.0), 1000), None);
        assert_eq!(room.set_chat_lock(Some(f64::NAN), 1000), None);
        // 채팅이 꺼져 있으면 0, 잠긴 것으로 보지 않는다
        room.chat = false;
        assert_eq!(room.set_chat_lock(Some(1000.0), 1000), None);
        assert_eq!(room.chat_lock_at, 0);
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
        assert!(book.answered("public"), "처음 답하면 고정 안내가 뜬다");
        assert!(book.seen("public") && book.seen("pinTip"));
        assert!(!book.answered("chat"));
        assert_eq!(serde_json::to_string(&book).unwrap(), r#"{"seen":["chat","pinTip","public"]}"#);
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
        let rows: Vec<_> = view.rows.iter().map(|r| (r.label, r.value.as_str(), r.key)).collect();
        assert_eq!(
            rows,
            [
                ("가입 시기:", "2024.03.09", None),
                ("이 구름에서 머무른 시간:", "2시간 1분", Some("stayed")),
                ("이 구름에서 입력한 횟수:", "12,345회", Some("events")),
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
        assert!(can_request_profile(Some(0)) && !can_request_profile(None));
    }

    #[test]
    fn messages_deserialize_like_server_json() {
        let json = r#"{"t":"members","host":2,"public":true,"chat":false,"chatLock":1500,"members":[{"slot":1,"cid":"x","nick":"a","offline":true,"order":4},{"slot":2}]}"#;
        let update: RoomUpdate = serde_json::from_str(json).unwrap();
        assert_eq!(update.host, Some(2));
        assert!(update.public && !update.chat);
        assert_eq!(update.chat_lock, Some(1500.0));
        assert!(update.members[0].offline && update.members[0].order == Some(4));
        assert_eq!(update.members[1].display_name(), GUEST_NAME);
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
