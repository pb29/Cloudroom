//! settings.json과 session.json에 저장되는 설정 전체. 로직과 백엔드(core)가 이 구조 하나를 함께 쓴다.
//! 키 이름은 예전 클라이언트가 쓰던 파일과 같다.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::seat_returns::SeatReturn;

/// 기본 서버 주소.
pub const DEFAULT_SERVER_URL: &str = "https://cr.nanliburusu.com/";

/// 서버가 다시 켜졌을 때 방을 되살리는 입장권.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomTicket {
    /// 입장권이 속한 구름 코드.
    pub code: String,
    /// 서버가 발급한 입장권 값.
    pub token: String,
}

/// 설정 전체.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    /// 서버 주소.
    pub server_url: String,
    /// 로그인한 ID.
    pub username: Option<String>,
    /// 로그인 토큰.
    pub token: Option<String>,
    /// 게스트 여부.
    pub is_guest: bool,
    /// 별명.
    pub nickname: String,
    /// 사용자명(@handle).
    pub handle: Option<String>,
    /// 계정으로 쓸 때의 내 이모지 코드.
    pub emoji: String,
    /// 게스트로 쓸 때의 내 이모지 코드. 계정과 따로 둔다.
    pub emoji_guest: String,
    /// 지금 테마.
    pub theme: String,
    /// 시스템 테마를 따를지 여부.
    pub system_theme: bool,
    /// 시스템이 밝을 때 쓸 테마.
    pub light_theme: String,
    /// 시스템이 어두울 때 쓸 테마.
    pub dark_theme: String,
    /// 전체 음량(0~100).
    pub volume: u8,
    /// 출력 장치 id.
    pub speaker_device: Option<String>,
    /// 출력 장치 이름.
    pub speaker_device_name: Option<String>,
    /// 지금 장치보다 먼저 직접 골랐던 출력 장치 id. 최근 것부터 둔다. 지금 장치가 빠지면 차례로 대신한다.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub speaker_history: Vec<String>,
    /// 키보드 음량.
    pub keyboard_volume: u8,
    /// 마우스 음량.
    pub mouse_volume: u8,
    /// 타블렛 음량.
    pub tablet_volume: u8,
    /// 키보드 소리 묶음.
    pub keyboard_sound: String,
    /// 마우스 소리 묶음.
    pub mouse_sound: String,
    /// 타블렛 소리 묶음.
    pub tablet_sound: String,
    /// 내 소리를 나도 들을지 여부.
    pub listen_self: bool,
    /// 닫을 때 트레이로 숨길지 여부.
    pub minimize_to_tray: bool,
    /// macOS: 닫으면 메뉴 막대에만 남길지 여부.
    pub menu_bar_only_on_close: bool,
    /// 자리비움으로 바뀌는 시간(분).
    pub idle_minutes: u32,
    /// 24시간제 표시.
    pub use_24h: bool,
    /// 알파 키를 열에 따라 다른 소리로 낼지 여부.
    pub random_alpha_rows: bool,
    /// 펜 움직임을 서버와 다른 사람에게 그대로 전송할지 여부.
    pub share_pen_motion: bool,
    /// 떠나기로 나간 시각(ms).
    pub left_at: Option<i64>,
    /// 마지막으로 본 앱 버전.
    pub last_seen_version: Option<String>,
    /// 알림 소리 종류별 사용 여부.
    pub notification_sounds: BTreeMap<String, bool>,
    /// 다시 들어갈 구름 코드.
    pub resume_code: Option<String>,
    /// 다시 들어갈 자리의 키.
    pub resume_key: Option<String>,
    /// 되돌아갈 자리 목록. 읽을 수 없는 항목은 버린다.
    #[serde(deserialize_with = "lenient_seats")]
    pub seat_returns: Vec<SeatReturn>,
    /// 사용자별 음량(uid -> 0~100).
    pub user_volumes: BTreeMap<String, u8>,
    /// 다른 사람 소리를 내 소리 묶음으로 들을지 여부.
    pub others_use_my_sounds: bool,
    /// 공간 음향.
    pub spatial_audio: bool,
    /// 채널 밸런스 사용.
    pub channel_balance_enabled: bool,
    /// 채널 밸런스 비율.
    pub channel_balance: u8,
    /// 창 너비.
    pub window_width: u32,
    /// 창 높이.
    pub window_height: u32,
    /// 진단 로그 사용 여부.
    pub log_enabled: bool,
    /// 입력 로그 사용 여부.
    pub input_log_enabled: bool,
    /// 예전 음소거 목록. 시작할 때 userVolumes로 옮기고 비운다.
    pub muted_users: Vec<String>,
    /// 입장권.
    pub room_ticket: Option<RoomTicket>,
    /// 마지막으로 있던 구름의 입장권. 나간 뒤에도 남겨 두었다가 같은 구름에 다시 들어갈 때 보내 누적 기록(머문 시간, 입력 횟수)을 잇는다.
    pub stats_ticket: Option<RoomTicket>,
    /// 서버가 서명해 발급한 게스트 식별 값.
    pub gid: Option<String>,
    /// 예전 공개 구름 안내 기록. 시작할 때 옮기고 지운다.
    #[serde(skip_serializing_if = "is_false")]
    pub public_notice_seen: bool,
    /// 예전 채팅 안내 기록.
    #[serde(skip_serializing_if = "is_false")]
    pub chat_notice_seen: bool,
    /// 예전 기본값 고정 안내 기록.
    #[serde(skip_serializing_if = "is_false")]
    pub pin_tip_seen: bool,
    /// 새 구름을 공개로 만들지 여부.
    pub pin_public: bool,
    /// 새 구름의 채팅을 켤지 여부.
    pub pin_chat: bool,
    /// 숨겨진 동안 채팅을 트레이 알림으로 알릴지 여부.
    pub chat_tray_notify: bool,
    /// 숨겨진 동안 채팅을 작업표시줄 깜빡임으로 알릴지 여부.
    pub chat_taskbar_flash: bool,
    /// 시스템과 함께 시작.
    pub start_with_system: bool,
    /// 앱을 켤 때 구름에 자동으로 참가한다. start_with_system도 켜져 있어야 한다.
    pub auto_join: bool,
    /// 관리자로 실행(Windows). 관리자 권한으로 도는 앱의 입력도 감지한다.
    pub run_as_admin: bool,
    /// 채팅 메시지 크기(%).
    pub chat_scale: u32,
    /// 고른 글꼴. 바꾼 적이 없으면 None이고, 그때는 설치된 첫 글꼴을 쓴다.
    pub font: Option<String>,
    /// 다른 참가자 소리를 모두 끈다.
    pub mute_others: bool,
    /// 자리비움일 때 모든 소리를 끈다.
    pub mute_on_idle: bool,
    /// 음소거 중에는 알림 소리도 끈다.
    pub mute_notifications_on_mute: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            server_url: DEFAULT_SERVER_URL.to_string(),
            username: None,
            token: None,
            is_guest: false,
            nickname: String::new(),
            handle: None,
            emoji: "1f4a7".to_string(),
            emoji_guest: "1f4a7".to_string(),
            theme: "cloudroom".to_string(),
            system_theme: false,
            light_theme: "cloudroom".to_string(),
            dark_theme: "darkcloud".to_string(),
            volume: 50,
            speaker_device: None,
            speaker_device_name: None,
            speaker_history: Vec::new(),
            keyboard_volume: 50,
            mouse_volume: 80,
            tablet_volume: 50,
            keyboard_sound: "plastic".to_string(),
            mouse_sound: "plastic".to_string(),
            tablet_sound: "paper".to_string(),
            listen_self: false,
            minimize_to_tray: true,
            menu_bar_only_on_close: false,
            idle_minutes: 30,
            use_24h: false,
            random_alpha_rows: true,
            share_pen_motion: false,
            left_at: None,
            last_seen_version: None,
            notification_sounds: BTreeMap::new(),
            resume_code: None,
            resume_key: None,
            seat_returns: Vec::new(),
            user_volumes: BTreeMap::new(),
            others_use_my_sounds: false,
            spatial_audio: true,
            channel_balance_enabled: true,
            channel_balance: 60,
            window_width: 951,
            window_height: 692,
            log_enabled: false,
            input_log_enabled: false,
            muted_users: Vec::new(),
            room_ticket: None,
            stats_ticket: None,
            gid: None,
            public_notice_seen: false,
            chat_notice_seen: false,
            pin_tip_seen: false,
            pin_public: false,
            pin_chat: false,
            chat_tray_notify: true,
            chat_taskbar_flash: true,
            start_with_system: false,
            auto_join: false,
            run_as_admin: false,
            chat_scale: 100,
            font: None,
            mute_others: false,
            mute_on_idle: false,
            mute_notifications_on_mute: false,
        }
    }
}

impl Settings {
    /// 표시 이름 (displayName, main.js L338).
    pub fn display_name(&self) -> String {
        let nickname = crate::fields::js_trim(&self.nickname);
        if !nickname.is_empty() {
            return nickname.to_string();
        }
        match self.handle.as_deref().filter(|h| !h.is_empty()) {
            Some(handle) => format!("@{handle}"),
            None => "게스트".to_string(),
        }
    }

    /// clearResume (L2328): 이어 들어갈 정보가 하나라도 있으면 모두 지우고 true. 호출자가 저장 효과를 낸다.
    pub fn clear_resume(&mut self) -> bool {
        let text = |v: &Option<String>| v.as_deref().is_some_and(|s| !s.is_empty());
        let any = text(&self.resume_code) || text(&self.resume_key) || self.left_at.is_some_and(|t| t != 0) || self.room_ticket.is_some();
        if !any {
            return false;
        }
        self.resume_code = None;
        self.resume_key = None;
        self.left_at = None;
        self.room_ticket = None;
        true
    }

    /// 지금 쓰는 내 이모지. 게스트면 게스트용, 계정이면 계정용이다.
    pub fn emoji(&self) -> &str {
        if self.is_guest { &self.emoji_guest } else { &self.emoji }
    }

    /// 지금 쓰는 쪽(게스트 또는 계정)의 이모지를 바꾼다.
    pub fn set_emoji(&mut self, id: String) {
        if self.is_guest { self.emoji_guest = id } else { self.emoji = id }
    }

    /// 채팅 기록을 나눠 보관할 때 쓰는 주인. 계정이면 계정 이름, 계정 없이 쓰는 게스트는 하나로 묶는다.
    /// 로그인도 게스트도 아니면 None이라 기록을 남기지도 보여 주지도 않는다.
    pub fn chat_owner(&self) -> Option<String> {
        match self.username.as_deref().filter(|name| !name.is_empty()) {
            Some(name) => Some(format!("user:{name}")),
            None if self.is_guest => Some("guest".to_owned()),
            None => None,
        }
    }

    /// 로그인 정보와 자리 기록을 모두 지우고, 저장이 필요한지 돌려준다 (로그아웃 L2843, 만료 L3312).
    pub fn clear_credentials(&mut self) -> bool {
        self.username = None;
        self.token = None;
        self.nickname = String::new();
        self.handle = None;
        self.is_guest = false;
        self.seat_returns.clear();
        self.clear_resume()
    }

    /// 출력 장치를 직접 고른다. None은 기본 출력 장치이고, 고르면 이전 기록도 지운다.
    pub fn choose_speaker(&mut self, device: Option<(String, Option<String>)>) {
        let (id, name) = device.map_or((None, None), |(id, name)| (Some(id), name));
        let before = std::mem::replace(&mut self.speaker_device, id);
        self.speaker_device_name = name;
        match &self.speaker_device {
            None => self.speaker_history.clear(),
            Some(id) => {
                self.speaker_history.splice(0..0, before);
                self.speaker_history.retain(|old| !old.is_empty() && old != id);
                self.speaker_history.truncate(SPEAKER_HISTORY);
            }
        }
    }

    /// 소리를 낼 장치 id를 우선하는 순서로. 비었거나 모두 없으면 기본 출력 장치다.
    pub fn speaker_order(&self) -> Vec<String> {
        self.speaker_device.iter().filter(|id| !id.is_empty()).chain(&self.speaker_history).cloned().collect()
    }

    /// 설정 창에서 바꿀 수 있는 값을 모두 기본값으로 되돌린다 (defaultPreferences, main.js L104-114).
    /// 계정과 구름 기록은 그대로 둔다. 소리 묶음의 기본값은 카탈로그에서 오므로 호출자가 넘긴다.
    pub fn reset_preferences(&mut self, keyboard_sound: String, mouse_sound: String, tablet_sound: String) {
        let d = Self::default();
        *self = Self {
            theme: d.theme,
            system_theme: d.system_theme,
            light_theme: d.light_theme,
            dark_theme: d.dark_theme,
            // 소리 기본값은 파일 기본값(50/50)과 다르다. JS의 defaultSoundSettings를 따른다.
            volume: 30,
            keyboard_volume: 100,
            mouse_volume: 80,
            tablet_volume: 50,
            speaker_device: None,
            speaker_device_name: None,
            speaker_history: Vec::new(),
            keyboard_sound,
            mouse_sound,
            tablet_sound,
            listen_self: false,
            others_use_my_sounds: false,
            mute_on_idle: false,
            mute_notifications_on_mute: false,
            spatial_audio: true,
            channel_balance_enabled: true,
            channel_balance: 60,
            minimize_to_tray: true,
            menu_bar_only_on_close: false,
            notification_sounds: BTreeMap::new(),
            chat_tray_notify: true,
            chat_taskbar_flash: true,
            start_with_system: false,
            auto_join: false,
            run_as_admin: false,
            idle_minutes: 30,
            chat_scale: 100,
            font: None,
            use_24h: false,
            random_alpha_rows: true,
            share_pen_motion: false,
            log_enabled: false,
            input_log_enabled: false,
            ..std::mem::take(self)
        };
    }

    /// 파일에서 읽은 JSON으로 만든다. 형식이 틀린 키는 기본값으로 두고 그 이름을 함께 돌려준다.
    pub fn from_json(value: Value) -> (Self, Vec<String>) {
        if let Ok(settings) = Self::deserialize(&value) {
            return (settings, Vec::new());
        }
        let Value::Object(input) = value else {
            return (Self::default(), vec!["(전체)".to_string()]);
        };
        // 키를 하나씩 얹어 보고, 읽히지 않는 키만 뺀다.
        let mut good = serde_json::Map::new();
        let mut rejected = Vec::new();
        for (key, item) in input {
            good.insert(key.clone(), item);
            if Self::deserialize(&Value::Object(good.clone())).is_err() {
                good.remove(&key);
                rejected.push(key);
            }
        }
        (Self::deserialize(&Value::Object(good)).unwrap_or_default(), rejected)
    }
}

/// 기억해 두는 이전 출력 장치의 수.
const SPEAKER_HISTORY: usize = 8;

/// 거짓이면 파일에 쓰지 않는 항목용.
fn is_false(value: &bool) -> bool {
    !*value
}

/// 읽을 수 없는 항목은 버리고 나머지 자리만 읽는다.
fn lenient_seats<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<SeatReturn>, D::Error> {
    let raw = Option::<Vec<Value>>::deserialize(deserializer)?;
    Ok(raw.unwrap_or_default().into_iter().filter_map(|value| serde_json::from_value(value).ok()).collect())
}

#[cfg(test)]
mod tests {
    #[test]
    fn guests_and_accounts_keep_their_own_emoji() {
        use super::Settings;
        let mut s = Settings { emoji: "1f9a6".into(), is_guest: true, ..Settings::default() };
        assert_eq!(s.emoji(), "1f4a7", "게스트는 계정 이모지를 물려받지 않는다");
        s.set_emoji("1f98a".into());
        assert_eq!((s.emoji(), s.emoji.as_str()), ("1f98a", "1f9a6"));
        s.is_guest = false;
        assert_eq!(s.emoji(), "1f9a6");
        s.set_emoji("1f43b".into());
        assert_eq!((s.emoji.as_str(), s.emoji_guest.as_str()), ("1f43b", "1f98a"));
    }

    #[test]
    fn chat_owner_separates_accounts_and_groups_guests() {
        use super::Settings;
        let mut s = Settings::default();
        assert_eq!(s.chat_owner(), None, "로그인도 게스트도 아니면 주인이 없다");
        s.is_guest = true;
        assert_eq!(s.chat_owner().as_deref(), Some("guest"));
        s.username = Some("alice".into());
        s.is_guest = false;
        assert_eq!(s.chat_owner().as_deref(), Some("user:alice"));
        s.username = Some(String::new());
        assert_eq!(s.chat_owner(), None);
    }

    use super::*;
    use serde_json::json;

    #[test]
    fn earlier_speakers_are_remembered_until_the_default_is_chosen() {
        let mut s = Settings::default();
        let choose = |s: &mut Settings, id: &str| s.choose_speaker(Some((id.to_owned(), Some(id.to_uppercase()))));
        assert!(s.speaker_order().is_empty());
        choose(&mut s, "a");
        choose(&mut s, "b");
        choose(&mut s, "c");
        assert_eq!(s.speaker_order(), ["c", "b", "a"]);
        // 다시 고른 장치는 맨 앞으로 오고 겹치지 않는다.
        choose(&mut s, "a");
        choose(&mut s, "a");
        assert_eq!((s.speaker_order(), s.speaker_device_name.as_deref()), (vec!["a".into(), "c".into(), "b".into()], Some("A")));
        assert_eq!(Settings::from_json(serde_json::to_value(&s).unwrap()).0, s);
        s.choose_speaker(None);
        assert!(s.speaker_order().is_empty() && s.speaker_device_name.is_none());
        choose(&mut s, "b");
        assert_eq!(s.speaker_order(), ["b"]);
    }

    #[test]
    fn reset_preferences_keeps_account_and_room_records() {
        let mut s = Settings { token: Some("tok".into()), nickname: "수달".into(), emoji: "1f9a6".into(), resume_code: Some("ABC123".into()), theme: "pastel".into(), volume: 77, log_enabled: true, chat_scale: 140, pin_chat: true, ..Settings::default() };
        s.notification_sounds.insert("join".into(), false);
        s.reset_preferences("k".into(), "m".into(), "p".into());
        // 계정, 이모지, 구름 기록, 고정 표시는 그대로다.
        assert_eq!((s.token.as_deref(), s.nickname.as_str(), s.emoji.as_str(), s.resume_code.as_deref(), s.pin_chat), (Some("tok"), "수달", "1f9a6", Some("ABC123"), true));
        // 설정 창의 값은 JS 기본값으로 돌아간다.
        assert_eq!((s.theme.as_str(), s.volume, s.keyboard_volume, s.log_enabled, s.chat_scale), ("cloudroom", 30, 100, false, 100));
        assert_eq!((s.keyboard_sound.as_str(), s.mouse_sound.as_str(), s.tablet_sound.as_str()), ("k", "m", "p"));
        assert!(s.notification_sounds.is_empty());
    }

    #[test]
    fn empty_object_gives_defaults_and_legacy_flags_are_not_written() {
        let (settings, rejected) = Settings::from_json(json!({}));
        assert_eq!(settings, Settings::default());
        assert!(rejected.is_empty());
        let value = serde_json::to_value(&settings).unwrap();
        for key in ["publicNoticeSeen", "chatNoticeSeen", "pinTipSeen"] {
            assert!(value.get(key).is_none(), "{key}");
        }
        let (old, _) = Settings::from_json(json!({"chatNoticeSeen": true}));
        assert_eq!(serde_json::to_value(&old).unwrap().get("chatNoticeSeen"), Some(&json!(true)));
    }

    #[test]
    fn key_names_match_the_file_the_old_client_wrote() {
        let value = serde_json::to_value(Settings::default()).unwrap();
        let mut keys: Vec<&str> = value.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        let mut expected = vec![
            "serverUrl", "username", "token", "isGuest", "nickname", "handle", "emoji", "emojiGuest", "theme", "systemTheme", "lightTheme", "darkTheme",
            "volume", "speakerDevice", "speakerDeviceName", "keyboardVolume", "mouseVolume", "tabletVolume", "keyboardSound", "mouseSound",
            "tabletSound", "listenSelf", "minimizeToTray", "menuBarOnlyOnClose", "idleMinutes", "use24h", "randomAlphaRows", "sharePenMotion",
            "leftAt", "lastSeenVersion", "notificationSounds", "resumeCode", "resumeKey", "seatReturns", "userVolumes", "othersUseMySounds",
            "spatialAudio", "channelBalanceEnabled", "channelBalance", "windowWidth", "windowHeight", "logEnabled", "inputLogEnabled",
            "mutedUsers", "roomTicket", "statsTicket", "gid", "pinPublic", "pinChat", "chatTrayNotify", "chatTaskbarFlash", "startWithSystem", "autoJoin", "runAsAdmin", "chatScale", "font",
            "muteOthers", "muteOnIdle", "muteNotificationsOnMute",
        ];
        expected.sort_unstable();
        assert_eq!(keys, expected);
    }

    #[test]
    fn a_bad_key_falls_back_alone_and_the_rest_survive() {
        let (settings, rejected) = Settings::from_json(json!({
            "nickname": "구름이", "volume": 300, "keyboardSound": null, "userVolumes": {"u1": 0}, "roomTicket": {"token": "t"},
        }));
        assert_eq!(settings.nickname, "구름이");
        assert_eq!(settings.volume, 50);
        assert_eq!(settings.keyboard_sound, "plastic");
        assert_eq!(settings.user_volumes.get("u1"), Some(&0));
        assert_eq!(settings.room_ticket, None);
        let mut rejected = rejected;
        rejected.sort();
        assert_eq!(rejected, ["keyboardSound", "roomTicket", "volume"]);
        assert_eq!(Settings::from_json(json!("x")).0, Settings::default());
    }

    #[test]
    fn unreadable_seats_are_dropped_one_by_one() {
        let (settings, rejected) = Settings::from_json(json!({"seatReturns": [
            {"server": "s", "owner": "guest", "code": "ABCDEF", "key": "k", "leftAt": 1, "expiresAt": 2},
            {"server": "s"},
            7,
        ]}));
        assert!(rejected.is_empty());
        assert_eq!(settings.seat_returns.len(), 1);
        assert!(!settings.seat_returns[0].public);
        assert!(Settings::from_json(json!({"seatReturns": null})).0.seat_returns.is_empty());
    }
}
