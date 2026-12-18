//! 소리 팩 목록 만들기와 백엔드로 보낼 소리 상태. (main.js discoverSoundPacks/discoverNotifications/sendSoundCatalog/syncSoundState)
//!
//! 시계와 파일을 쓰지 않는다. 파일 목록과 pack.json 내용은 호출자가 `(경로, 내용)` 쌍으로 넘긴다.
//! 카탈로그 주소는 `snd:<resources/sounds 기준 상대 경로>` 이다. `files[].path`는 백엔드(soundcore.rs)가 `/sounds/<폴더>/<팩>/`을 포함하는지로
//! 찾으므로 JS와 같이 `../resources/sounds/<상대 경로>` 모양으로 보낸다.

use crate::room::{DEFAULT_EMOJI, RoomState, js_num};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BTreeMap;

/// 카탈로그 파일 주소의 접두사. 새 백엔드가 이 접두사로 내장 파일을 찾는다.
pub const SND_SCHEME: &str = "snd:";
/// 백엔드에 보내는 `files[].path`의 접두사. JS의 Vite 글롭 키 모양. main.js L26.
pub const JS_PATH_PREFIX: &str = "../resources/sounds/";
/// 알림음 폴더 이름. main.js L35.
pub const NOTIFICATION_FOLDER: &str = "Notifications";
/// 안내음(음소거/해제) 폴더 이름. 알림음 목록에는 나오지 않는다. main.js L90.
pub const SYSTEM_FOLDER: &str = "System";
/// 폴더 이름에 순서 번호가 없을 때의 순서. `Number.MAX_SAFE_INTEGER`. main.js L47.
pub const NO_ORDER: f64 = 9_007_199_254_740_991.0;
/// 자리비움 판단 시간 선택지(분). IDLE_CHOICES, main.js L223.
pub const IDLE_CHOICES: [u32; 3] = [15, 30, 60];
/// 자리비움 기본 시간(분).
pub const IDLE_DEFAULT: u32 = 30;

/// 입력 장치 분류. JS의 "Key" | "Mouse" | "Pen".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Category {
    /// 키보드.
    Key,
    /// 마우스.
    Mouse,
    /// 펜.
    Pen,
}

impl Category {
    /// 모든 분류 (JS `soundPacks`의 키 순서).
    pub const ALL: [Category; 3] = [Category::Key, Category::Mouse, Category::Pen];

    /// JS가 쓰는 이름 ("Key"/"Mouse"/"Pen").
    pub fn name(self) -> &'static str {
        match self {
            Self::Key => "Key",
            Self::Mouse => "Mouse",
            Self::Pen => "Pen",
        }
    }

    /// 소리 폴더 이름. DEVICE_FOLDERS, main.js L31.
    pub fn folder(self) -> &'static str {
        match self {
            Self::Key => "Device_Keyboard",
            Self::Mouse => "Device_Mouse",
            Self::Pen => "Device_Pen",
        }
    }

    /// 폴더 이름(대소문자 무시)에서 분류를 찾는다. categoryByFolder, main.js L40.
    pub fn from_folder(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.folder().eq_ignore_ascii_case(name))
    }
}

/// `resources/sounds` 아래 첫 폴더로 쓰는 이름인가 (장치 소리 팩, Notifications, System. 대소문자 무시).
fn is_sound_folder(name: &str) -> bool {
    Category::from_folder(name).is_some() || name.eq_ignore_ascii_case(NOTIFICATION_FOLDER) || name.eq_ignore_ascii_case(SYSTEM_FOLDER)
}

/// 카탈로그를 만들 때의 오류.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogError {
    /// pack.json이 JSON이 아니다. (JS는 빌드 단계에서 실패한다)
    InvalidManifest {
        /// 해당 파일 경로.
        path: String,
        /// 파서 메시지.
        message: String,
    },
}

impl std::fmt::Display for CatalogError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidManifest { path, message } => write!(f, "pack.json을 읽지 못했습니다: {path}: {message}"),
        }
    }
}

impl std::error::Error for CatalogError {}

/// 소리 파일 하나.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundFile {
    /// `resources/sounds` 기준 상대 경로 (슬래시, 앞 슬래시 없음).
    // 예: `Device_Keyboard/01_Plastic/plastic_alpha_R1.wav`.
    pub rel: String,
    /// 백엔드에 보내는 경로. `../resources/sounds/<rel>`.
    pub path: String,
    /// 재생용 주소. `snd:<rel>`.
    pub url: String,
    lower: String,
}

impl SoundFile {
    fn new(rel: String) -> Self {
        let path = format!("{JS_PATH_PREFIX}{rel}");
        Self { url: format!("{SND_SCHEME}{rel}"), lower: path.to_lowercase(), path, rel }
    }
}

/// 소리 팩 하나 (장치별).
#[derive(Debug, Clone, PartialEq)]
pub struct Pack {
    /// 소문자 id (폴더 이름에서 순서 번호를 뗀 것).
    pub id: String,
    /// 실제 폴더 이름 (순서 번호 포함).
    pub folder: String,
    /// 순서 번호. 없으면 `NO_ORDER`.
    pub order: f64,
    /// 화면에 보이는 이름.
    pub display_name: String,
}

/// 알림음 하나.
#[derive(Debug, Clone, PartialEq)]
pub struct NotificationSound {
    /// 소문자 id (파일 이름에서 순서 번호를 뗀 것).
    pub id: String,
    /// 재생용 주소.
    pub url: String,
    /// 순서 번호.
    pub order: f64,
    /// 확장자를 뗀 파일 이름.
    pub stem: String,
    /// 화면에 보이는 이름.
    pub name: String,
}

/// 소리 카탈로그: 파일, 장치별 팩, 알림음.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SoundCatalog {
    files: Vec<SoundFile>,
    packs: BTreeMap<Category, Vec<Pack>>,
    notifications: Vec<NotificationSound>,
}

/// 숫자 순서 접두사(`12_`)를 뗀다. stripOrder, main.js L36.
pub fn strip_order(name: &str) -> &str {
    let digits = name.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && name.as_bytes().get(digits) == Some(&b'_') { &name[digits + 1..] } else { name }
}

/// 숫자 순서 접두사 값. 없으면 `NO_ORDER`.
fn order_of(name: &str) -> f64 {
    let digits = name.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && name.as_bytes().get(digits) == Some(&b'_') { name[..digits].parse::<f64>().unwrap_or(NO_ORDER) } else { NO_ORDER }
}

/// `localizedName`: 문자열이면 그대로, 아니면 `ko` → `en` → "". main.js L61.
pub fn localized_name(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Object(map) => ["ko", "en"].iter().filter_map(|k| map.get(*k)).filter_map(|v| v.as_str()).find(|s| !s.is_empty()).unwrap_or("").to_string(),
        _ => String::new(),
    }
}

/// ICU 비슷한 문자열 비교 (`localeCompare`의 근사). 기호 < 숫자 < 영문(대소문자 무시) < 그 밖, 같으면 소문자가 먼저.
// 기호 순서는 ICU 기본 표를 따른다 (`_`가 `.`보다 앞). 파일 이름 정렬에만 쓰이며 한글 등은 코드 순서로 근사한다.
pub fn locale_compare(a: &str, b: &str) -> Ordering {
    const PUNCT: &str = " _-,;:!?.'\"()[]{}@*/\\&#%`^+<=>|~$";
    fn primary(c: char) -> (u8, u32) {
        if let Some(pos) = PUNCT.find(c) { return (0, pos as u32); }
        if c.is_ascii_digit() { return (1, c as u32); }
        if c.is_ascii_alphabetic() { return (2, c.to_ascii_lowercase() as u32); }
        if c.is_alphabetic() { return (3, c as u32); }
        (0, 1000 + c as u32)
    }
    let by_primary = a.chars().map(primary).cmp(b.chars().map(primary));
    if by_primary != Ordering::Equal { return by_primary; }
    // 소문자가 대문자보다 앞.
    for (x, y) in a.chars().zip(b.chars()) {
        if x != y { return if x.is_lowercase() { Ordering::Less } else { Ordering::Greater }; }
    }
    Ordering::Equal
}

/// 파일이 `<stem>.wav` 이거나 `<stem>_<숫자>.wav`(변형)이면 맞는다. `file`과 `stem`은 소문자. main.js L2543.
fn stem_matches(file: &str, stem: &str) -> bool {
    let Some(base) = file.strip_suffix(".wav") else { return false };
    if base == stem { return true; }
    base.strip_prefix(stem).and_then(|rest| rest.strip_prefix('_')).is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

/// 입력 경로에서 `resources/sounds` 기준 상대 경로를 뽑는다. `\`는 `/`로 바꾸고 `/sounds/` 뒤를 취한다.
// `sounds/`로 시작하거나 바로 알려진 폴더로 시작하는 경로도 받는다. 그 밖(예: assets/…)은 None.
fn sound_rel(path: &str) -> Option<String> {
    let norm = path.replace('\\', "/");
    let lower = norm.to_ascii_lowercase();
    let rel = if let Some(idx) = lower.find("/sounds/") {
        &norm[idx + "/sounds/".len()..]
    } else if let Some(rest) = lower.strip_prefix("sounds/") {
        &norm[norm.len() - rest.len()..]
    } else {
        let trimmed = norm.trim_start_matches("./").trim_start_matches('/');
        if !trimmed.split('/').next().is_some_and(is_sound_folder) { return None; }
        trimmed
    };
    let rel = rel.trim_start_matches('/');
    if rel.is_empty() { None } else { Some(rel.to_string()) }
}

impl SoundCatalog {
    /// 파일 목록과 pack.json 내용으로 카탈로그를 만든다. 입력은 `(경로, 내용)`: `.wav`는 내용 `None`, `pack.json`은 JSON 바이트.
    // 소리 폴더 밖 파일(이모지 등)은 무시한다. `.wav`는 정확히 소문자 확장자만 받는다 (Vite 글롭 `*.wav`와 같다).
    // 입력 순서가 `files` 순서다. 같은 상대 경로가 둘이면 먼저 나온 것만 쓴다. discoverSoundPacks/discoverNotifications, main.js L38-L87.
    pub fn build<'a, I>(assets: I) -> Result<Self, CatalogError>
    where
        I: IntoIterator<Item = (&'a str, Option<&'a [u8]>)>,
    {
        let mut catalog = SoundCatalog::default();
        for category in Category::ALL { catalog.packs.insert(category, Vec::new()); }
        let mut seen = std::collections::HashSet::new();
        let mut notification_labels: BTreeMap<String, String> = BTreeMap::new();
        for (path, content) in assets {
            let Some(rel) = sound_rel(path) else { continue };
            let segments: Vec<&str> = rel.split('/').collect();
            let is_manifest = segments.last().is_some_and(|name| name.eq_ignore_ascii_case("pack.json"));
            if is_manifest {
                let metadata = match content {
                    Some(bytes) => serde_json::from_slice::<serde_json::Value>(bytes).map_err(|e| CatalogError::InvalidManifest { path: path.to_string(), message: e.to_string() })?,
                    None => serde_json::Value::Null,
                };
                catalog.add_manifest(&segments, &metadata, &mut notification_labels);
            } else if rel.ends_with(".wav") && seen.insert(rel.clone()) {
                catalog.files.push(SoundFile::new(rel));
            }
        }
        for list in catalog.packs.values_mut() {
            list.sort_by(|a, b| a.order.partial_cmp(&b.order).unwrap_or(Ordering::Equal).then_with(|| locale_compare(&a.folder, &b.folder)));
        }
        catalog.notifications = catalog.discover_notifications(&notification_labels);
        Ok(catalog)
    }

    fn add_manifest(&mut self, segments: &[&str], metadata: &serde_json::Value, labels: &mut BTreeMap<String, String>) {
        // 장치 팩: <Device_*>/<폴더>/pack.json
        if let (3, Some(category)) = (segments.len(), Category::from_folder(segments[0])) {
            let folder = segments[1];
            let name = metadata.get("name").map(localized_name).unwrap_or_default();
            let display_name = if name.is_empty() { strip_order(folder).to_string() } else { name };
            self.packs.entry(category).or_default().push(Pack { id: strip_order(folder).to_lowercase(), folder: folder.to_string(), order: order_of(folder), display_name });
            return;
        }
        // 알림음 이름표: Notifications/pack.json
        if let (2, true, Some(map)) = (segments.len(), segments[0].eq_ignore_ascii_case(NOTIFICATION_FOLDER), metadata.as_object()) {
            for (key, value) in map {
                // key.replace(/\.wav$/i, "")
                let cut = key.len().checked_sub(4).filter(|at| key.get(*at..).is_some_and(|tail| tail.eq_ignore_ascii_case(".wav")));
                let key = cut.map_or(key.as_str(), |at| &key[..at]);
                let id = strip_order(key).to_lowercase();
                // value?.name ?? value
                let named = value.get("name").filter(|n| !n.is_null()).unwrap_or(value);
                labels.insert(id, localized_name(named));
            }
        }
    }

    fn discover_notifications(&self, labels: &BTreeMap<String, String>) -> Vec<NotificationSound> {
        let mut items: Vec<NotificationSound> = self
            .files
            .iter()
            .filter_map(|file| {
                let segments: Vec<&str> = file.rel.split('/').collect();
                if segments.len() != 2 || !segments[0].eq_ignore_ascii_case(NOTIFICATION_FOLDER) { return None; }
                let stem = segments[1].strip_suffix(".wav")?;
                let id = strip_order(stem).to_lowercase();
                let name = labels.get(&id).filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| strip_order(stem).to_string());
                Some(NotificationSound { id, url: file.url.clone(), order: order_of(stem), stem: stem.to_string(), name })
            })
            .collect();
        items.sort_by(|a, b| a.order.partial_cmp(&b.order).unwrap_or(Ordering::Equal).then_with(|| locale_compare(&a.stem, &b.stem)));
        items
    }

    /// 한 장치의 팩 목록 (순서대로, 오디오가 없는 팩 포함).
    pub fn packs(&self, category: Category) -> &[Pack] {
        self.packs.get(&category).map_or(&[], Vec::as_slice)
    }

    /// 알림음 목록 (순서대로).
    pub fn notifications(&self) -> &[NotificationSound] {
        &self.notifications
    }

    /// 알림음 id의 주소. 같은 id가 둘이면 앞의 것. notificationUrl, main.js L88.
    pub fn notification_url(&self, id: &str) -> Option<&str> {
        self.notifications.iter().find(|n| n.id == id).map(|n| n.url.as_str())
    }

    /// 안내음(System 폴더) 주소. `System/<id>.wav`, 대소문자 무시. systemSoundUrl, main.js L91.
    pub fn system_sound_url(&self, id: &str) -> Option<&str> {
        let suffix = format!("/sounds/{}/{}.wav", SYSTEM_FOLDER.to_lowercase(), id.to_lowercase());
        self.files.iter().find(|f| f.lower.ends_with(&suffix)).map(|f| f.url.as_str())
    }

    fn pack_dir(category: Category, pack: &Pack) -> String {
        format!("/sounds/{}/{}/", category.folder(), pack.folder).to_lowercase()
    }

    fn pack_info(&self, category: Category, id: &str) -> Option<&Pack> {
        self.packs(category).iter().find(|p| p.id == id)
    }

    fn files_in_dir(&self, dir_lower: &str) -> Vec<&SoundFile> {
        self.files.iter().filter(|f| f.lower.contains(dir_lower)).collect()
    }

    /// 팩 폴더에 소리 파일이 하나라도 있는가. soundPackHasAudio, main.js L92.
    pub fn pack_has_audio(&self, category: Category, id: &str) -> bool {
        let Some(pack) = self.pack_info(category, id) else { return false };
        !self.files_in_dir(&Self::pack_dir(category, pack)).is_empty()
    }

    /// 기본 팩: 오디오가 있는 첫 팩, 없으면 첫 팩, 없으면 "". defaultSoundPack, main.js L98.
    pub fn default_pack(&self, category: Category) -> String {
        let packs = self.packs(category);
        packs.iter().find(|p| self.pack_has_audio(category, &p.id)).or_else(|| packs.first()).map(|p| p.id.clone()).unwrap_or_default()
    }

    /// 팩이 `<id>_<stem>.wav`(또는 `_숫자` 변형)를 가지고 있는가. packHasSound, main.js L3023.
    pub fn pack_has_sound(&self, category: Category, pack_id: &str, stem: &str) -> bool {
        let Some(pack) = self.pack_info(category, pack_id) else { return false };
        let dir = Self::pack_dir(category, pack);
        let wanted = format!("{}_{}", pack_id.to_lowercase(), stem);
        self.files.iter().any(|f| f.lower.contains(&dir) && stem_matches(f.lower.rsplit('/').next().unwrap_or(""), &wanted))
    }

    /// 설정 화면의 소리 팩 선택지 `(id, 표시 이름)`: 오디오가 있는 팩만. volumeMarkup, main.js L1799.
    pub fn pack_choices(&self, category: Category) -> Vec<(String, String)> {
        self.packs(category).iter().filter(|p| self.pack_has_audio(category, &p.id)).map(|p| (p.id.clone(), p.display_name.clone())).collect()
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// 백엔드로 보내는 모양 (invoke 인자)
// ---------------------------------------------------------------------------------------------------------------------

/// 카탈로그 파일 한 줄. soundcore.rs `CatalogFile`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogFilePayload {
    /// `../resources/sounds/<상대 경로>`.
    pub path: String,
    /// `snd:<상대 경로>`.
    pub url: String,
}

/// 카탈로그 팩 한 줄. soundcore.rs `CatalogPack`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogPackPayload {
    /// 팩 id.
    pub id: String,
    /// 폴더 이름.
    pub folder: String,
}

/// `set_sound_catalog`의 `catalog`. soundcore.rs `CatalogInput`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogPayload {
    /// 모든 `.wav`.
    pub files: Vec<CatalogFilePayload>,
    /// "Key"/"Mouse"/"Pen"별 팩 목록.
    pub packs: BTreeMap<String, Vec<CatalogPackPayload>>,
    /// 분류별 기본 팩 id.
    pub defaults: BTreeMap<String, String>,
    /// 알림음 id -> 주소 (같은 id는 뒤의 것이 이긴다).
    pub notifications: BTreeMap<String, String>,
}

/// `invoke("set_sound_catalog", { catalog })`의 인자. sendSoundCatalog, main.js L3053.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetSoundCatalogArgs {
    /// 카탈로그.
    pub catalog: CatalogPayload,
}

impl SoundCatalog {
    /// `set_sound_catalog` 인자를 만든다.
    pub fn payload(&self) -> SetSoundCatalogArgs {
        let files = self.files.iter().map(|f| CatalogFilePayload { path: f.path.clone(), url: f.url.clone() }).collect();
        let packs = Category::ALL.iter().map(|c| (c.name().to_string(), self.packs(*c).iter().map(|p| CatalogPackPayload { id: p.id.clone(), folder: p.folder.clone() }).collect())).collect();
        let defaults = Category::ALL.iter().map(|c| (c.name().to_string(), self.default_pack(*c))).collect();
        let notifications = self.notifications.iter().map(|n| (n.id.clone(), n.url.clone())).collect();
        SetSoundCatalogArgs { catalog: CatalogPayload { files, packs, defaults, notifications } }
    }
}

/// 소리 관련 설정 (settings 중 소리에 쓰는 것).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AudioSettings {
    /// 스피커 음량 0~100.
    pub volume: f64,
    /// 키보드 음량.
    pub keyboard_volume: f64,
    /// 마우스 음량.
    pub mouse_volume: f64,
    /// 펜 음량.
    pub tablet_volume: f64,
    /// 키보드 소리 팩 id.
    pub keyboard_sound: String,
    /// 마우스 소리 팩 id.
    pub mouse_sound: String,
    /// 펜 소리 팩 id.
    pub tablet_sound: String,
    /// 내 입력 소리를 나도 듣기.
    pub listen_self: bool,
    /// 다른 사람의 입력도 내 소리 팩으로 듣기.
    pub others_use_my_sounds: bool,
    /// 자리비움이면 모든 소리 끄기.
    pub mute_on_idle: bool,
    /// 음소거 중에는 알림음도 끄기.
    pub mute_notifications_on_mute: bool,
    /// 다른 사람 소리 모두 끄기.
    pub mute_others: bool,
    /// 공간 음향.
    pub spatial_audio: bool,
    /// 채널 밸런스 사용.
    pub channel_balance_enabled: bool,
    /// 채널 밸런스 값.
    pub channel_balance: f64,
    /// 알림음별 켜짐 (적혀 있지 않으면 켜짐).
    pub notification_sounds: BTreeMap<String, bool>,
    /// 자리비움 판단 시간(분).
    pub idle_minutes: f64,
    /// 내 이모지 id.
    pub emoji: String,
    /// 서버 주소.
    pub server_url: String,
}

impl Default for AudioSettings {
    /// 설정 파일에 값이 없을 때의 기본값.
    // 소리 팩 id는 비어 있다. defaultSoundSettings, main.js L103.
    fn default() -> Self {
        Self {
            volume: 30.0,
            keyboard_volume: 100.0,
            mouse_volume: 80.0,
            tablet_volume: 80.0,
            keyboard_sound: String::new(),
            mouse_sound: String::new(),
            tablet_sound: String::new(),
            listen_self: false,
            others_use_my_sounds: false,
            mute_on_idle: false,
            mute_notifications_on_mute: false,
            mute_others: false,
            spatial_audio: true,
            channel_balance_enabled: true,
            channel_balance: 60.0,
            notification_sounds: BTreeMap::new(),
            idle_minutes: f64::from(IDLE_DEFAULT),
            emoji: DEFAULT_EMOJI.to_string(),
            server_url: String::new(),
        }
    }
}

/// `Number(x) || 0`.
fn num_or_zero(value: f64) -> f64 {
    if value.is_nan() { 0.0 } else { value }
}

/// `sleepAfterMs()/60000`: 15/30/60이면 그 값, 아니면 30. main.js L224.
pub fn idle_minutes(setting: f64) -> u32 {
    IDLE_CHOICES.iter().copied().find(|m| f64::from(*m) == setting).unwrap_or(IDLE_DEFAULT)
}

impl AudioSettings {
}

/// 상태에 실리는 멤버 한 줄. soundcore.rs `MemberSound`.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MemberSoundPayload {
    /// 슬롯.
    pub slot: i64,
    /// 키보드 팩 (없으면 null).
    pub key: Option<String>,
    /// 마우스 팩.
    pub mouse: Option<String>,
    /// 펜 팩.
    pub pen: Option<String>,
    /// 사용자 음량 0~100.
    #[serde(serialize_with = "js_num")]
    pub volume: f64,
    /// 자리 번호 (없으면 null).
    pub seat: Option<usize>,
}

/// `set_sound_state`의 `state`. soundcore.rs `SoundState`.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SoundStatePayload {
    /// 내 슬롯.
    pub my_slot: i64,
    /// 내 소리도 듣기.
    pub listen_self: bool,
    /// 남의 입력도 내 팩으로.
    pub others_use_my_sounds: bool,
    /// 공간 음향.
    pub spatial_audio: bool,
    /// 밸런스 사용.
    pub channel_balance_enabled: bool,
    /// 밸런스 값 (`Number(x) || 60`).
    #[serde(serialize_with = "js_num")]
    pub channel_balance: f64,
    /// 스피커 음량 (`Number(x) || 0`).
    #[serde(serialize_with = "js_num")]
    pub volume: f64,
    /// 키보드 음량.
    #[serde(serialize_with = "js_num")]
    pub keyboard_volume: f64,
    /// 마우스 음량.
    #[serde(serialize_with = "js_num")]
    pub mouse_volume: f64,
    /// 펜 음량.
    #[serde(serialize_with = "js_num")]
    pub tablet_volume: f64,
    /// 키보드 팩.
    pub keyboard_sound: String,
    /// 마우스 팩.
    pub mouse_sound: String,
    /// 펜 팩.
    pub tablet_sound: String,
    /// 구름에 들어와 있는가.
    pub joined: bool,
    /// 자리비움 판단 시간(분).
    pub idle_minutes: u32,
    /// 구름 멤버 (구름 밖이면 빈 목록).
    pub members: Vec<MemberSoundPayload>,
    /// 내 이모지.
    pub emoji: String,
    /// 다른 사람 소리 끄기.
    pub mute_others: bool,
    /// 자리비움이면 소리 끄기.
    pub mute_on_idle: bool,
    /// 음소거 중 알림음 끄기.
    pub mute_notifications: bool,
    /// 알림음별 켜짐.
    pub notification_sounds: BTreeMap<String, bool>,
    /// 서버 주소.
    pub server_url: String,
}

/// `invoke("set_sound_state", { state })`의 인자.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SetSoundStateArgs {
    /// 상태.
    pub state: SoundStatePayload,
}

/// 지금 설정과 구름 상태로 `set_sound_state` 인자를 만든다.
// 호출자가 한 틱에 모아 한 번만 보낸다 (JS의 `soundStateQueued`). syncSoundState, main.js L3062.
pub fn build_sound_state(settings: &AudioSettings, room: &RoomState) -> SetSoundStateArgs {
    let pack = |id: &Option<String>| id.clone().filter(|v| !v.is_empty());
    let members = room.members.iter().filter(|_| room.joined).map(|m| MemberSoundPayload {
        slot: m.slot,
        key: pack(&m.key),
        mouse: pack(&m.mouse),
        pen: pack(&m.pen),
        volume: room.volumes.of(Some(m)),
        seat: room.seats.get(&m.slot).copied(),
    });
    let balance = num_or_zero(settings.channel_balance);
    SetSoundStateArgs {
        state: SoundStatePayload {
            my_slot: room.my_slot,
            listen_self: settings.listen_self,
            others_use_my_sounds: settings.others_use_my_sounds,
            spatial_audio: settings.spatial_audio,
            channel_balance_enabled: settings.channel_balance_enabled,
            channel_balance: if balance == 0.0 { 60.0 } else { balance },
            volume: num_or_zero(settings.volume),
            keyboard_volume: num_or_zero(settings.keyboard_volume),
            mouse_volume: num_or_zero(settings.mouse_volume),
            tablet_volume: num_or_zero(settings.tablet_volume),
            keyboard_sound: settings.keyboard_sound.clone(),
            mouse_sound: settings.mouse_sound.clone(),
            tablet_sound: settings.tablet_sound.clone(),
            joined: room.joined,
            idle_minutes: idle_minutes(settings.idle_minutes),
            members: members.collect(),
            emoji: if settings.emoji.is_empty() { DEFAULT_EMOJI.to_string() } else { settings.emoji.clone() },
            mute_others: settings.mute_others,
            mute_on_idle: settings.mute_on_idle,
            mute_notifications: settings.mute_notifications_on_mute,
            notification_sounds: settings.notification_sounds.clone(),
            server_url: settings.server_url.clone(),
        },
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// 누르고 뗄 때 소리가 나뉘는 입력
// ---------------------------------------------------------------------------------------------------------------------

/// 짧게 누르면 일반 소리, 오래 누르면 hold/release 소리를 내는 입력 후보 `(소리 번호, 분류, 이름 stem)`.
// SPLIT_INPUTS, main.js L3016.
pub const SPLIT_INPUTS: [(i64, Category, &str); 6] = [
    (0, Category::Mouse, "left"),
    (1, Category::Mouse, "middle"),
    (3, Category::Mouse, "right"),
    (24, Category::Key, "mod_shift"),
    (25, Category::Key, "mod_ctrl"),
    (26, Category::Key, "mod_alt"),
];

/// 일반·hold·release 소리가 모두 있는 입력의 소리 번호. syncSplitClicks, main.js L3033.
pub fn split_click_kinds(catalog: &SoundCatalog, settings: &AudioSettings) -> Vec<i64> {
    SPLIT_INPUTS
        .iter()
        .filter(|(_, category, stem)| {
            let pack = if *category == Category::Mouse { &settings.mouse_sound } else { &settings.keyboard_sound };
            ["", "_hold", "_release"].iter().all(|suffix| catalog.pack_has_sound(*category, pack, &format!("{stem}{suffix}")))
        })
        .map(|(kind, _, _)| *kind)
        .collect()
}

/// `invoke("set_split_clicks", { kinds })`의 인자.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SetSplitClicksArgs {
    /// 나뉘는 입력의 소리 번호.
    pub kinds: Vec<i64>,
}

/// 마지막으로 보낸 목록을 기억해 같으면 다시 보내지 않는다 (`splitClicksKey`). 처음에는 빈 목록도 한 번 보낸다.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SplitClicksSync {
    last: Option<Vec<i64>>,
}

impl SplitClicksSync {
    /// 보낼 호출이 있으면 돌려준다.
    pub fn sync(&mut self, catalog: &SoundCatalog, settings: &AudioSettings) -> Option<SetSplitClicksArgs> {
        let kinds = split_click_kinds(catalog, settings);
        if self.last.as_ref() == Some(&kinds) { return None; }
        self.last = Some(kinds.clone());
        Some(SetSplitClicksArgs { kinds })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::room::{Member, XorShift64};

    const LISTING: &str = include_str!("../testdata/asset-listing.txt");
    const KEY_PLASTIC: &str = include_str!("../../assets/sounds/Device_Keyboard/01_Plastic/pack.json");
    const KEY_THOCKY: &str = include_str!("../../assets/sounds/Device_Keyboard/02_Thocky/pack.json");
    const KEY_WALNUT: &str = include_str!("../../assets/sounds/Device_Keyboard/03_Walnut/pack.json");
    const MOUSE_PLASTIC: &str = include_str!("../../assets/sounds/Device_Mouse/01_Plastic/pack.json");
    const MOUSE_RUBBER: &str = include_str!("../../assets/sounds/Device_Mouse/02_Rubber/pack.json");
    const MOUSE_WALNUT: &str = include_str!("../../assets/sounds/Device_Mouse/03_Walnut/pack.json");
    const PEN_PAPER: &str = include_str!("../../assets/sounds/Device_Pen/01_Paper/pack.json");
    const NOTIFICATIONS: &str = include_str!("../../assets/sounds/Notifications/pack.json");
    const SOUNDCORE_SRC: &str = include_str!("../../core/src/soundcore.rs");

    fn manifest_for(path: &str) -> Option<&'static str> {
        Some(match path {
            "resources/sounds/Device_Keyboard/01_Plastic/pack.json" => KEY_PLASTIC,
            "resources/sounds/Device_Keyboard/02_Thocky/pack.json" => KEY_THOCKY,
            "resources/sounds/Device_Keyboard/03_Walnut/pack.json" => KEY_WALNUT,
            "resources/sounds/Device_Mouse/01_Plastic/pack.json" => MOUSE_PLASTIC,
            "resources/sounds/Device_Mouse/02_Rubber/pack.json" => MOUSE_RUBBER,
            "resources/sounds/Device_Mouse/03_Walnut/pack.json" => MOUSE_WALNUT,
            "resources/sounds/Device_Pen/01_Paper/pack.json" => PEN_PAPER,
            "resources/sounds/Notifications/pack.json" => NOTIFICATIONS,
            _ => return None,
        })
    }

    fn real_catalog() -> SoundCatalog {
        let assets: Vec<(&str, Option<&[u8]>)> = LISTING.lines().map(str::trim).filter(|l| !l.is_empty()).map(|path| (path, manifest_for(path).map(str::as_bytes))).collect();
        SoundCatalog::build(assets).unwrap()
    }

    fn mini(paths: &[&str]) -> SoundCatalog {
        let manifests: &[(&str, &str)] = &[
            ("Device_Keyboard/01_Plastic/pack.json", r#"{"name":{"ko":"플라스틱","en":"Plastic"}}"#),
            ("Device_Mouse/01_Plastic/pack.json", r#"{"name":"Plastic"}"#),
        ];
        let mut assets: Vec<(&str, Option<&[u8]>)> = manifests.iter().map(|(p, j)| (*p, Some(j.as_bytes()))).collect();
        assets.extend(paths.iter().map(|p| (*p, None)));
        SoundCatalog::build(assets).unwrap()
    }

    fn mem(slot: i64, key: Option<&str>) -> Member {
        Member { slot, cid: Some(format!("c{slot}")), nick: Some(format!("n{slot}")), key: key.map(str::to_string), ..Member::default() }
    }

    fn room_with(me: i64, members: Vec<Member>) -> RoomState {
        let mut room = RoomState::new();
        (room.joined, room.my_slot, room.host, room.members) = (true, me, me, members);
        room.sync_seats(&mut XorShift64(5));
        room
    }

    /// 소리 팩을 카탈로그의 기본 팩으로 채운 설정.
    fn defaults_for(c: &SoundCatalog) -> AudioSettings {
        AudioSettings { keyboard_sound: c.default_pack(Category::Key), mouse_sound: c.default_pack(Category::Mouse), tablet_sound: c.default_pack(Category::Pen), ..AudioSettings::default() }
    }

    // ---- 실제 자산으로 카탈로그 ----

    #[test]
    fn real_assets_counts_per_category() {
        let c = real_catalog();
        // asset-listing.txt 기준 (pack.json 제외한 .wav)
        for (folder, count) in [("Device_Keyboard/", 65), ("Device_Mouse/", 36), ("Device_Pen/", 6), ("Notifications/", 2), ("System/", 2)] {
            assert_eq!(c.files.iter().filter(|f| f.rel.starts_with(folder)).count(), count, "{folder}");
        }
        assert_eq!(c.files.len(), 111, "이모지(assets/…)는 포함하지 않는다");
        assert_eq!(c.packs(Category::Key).len(), 3);
        assert_eq!(c.packs(Category::Mouse).len(), 3);
        assert_eq!(c.packs(Category::Pen).len(), 1);
        assert_eq!(c.notifications().len(), 2);
    }

    #[test]
    fn real_assets_packs_names_and_defaults() {
        let c = real_catalog();
        let names = |cat: Category| c.packs(cat).iter().map(|p| (p.id.as_str(), p.folder.as_str(), p.display_name.as_str(), p.order)).collect::<Vec<_>>();
        assert_eq!(names(Category::Key), [("plastic", "01_Plastic", "플라스틱", 1.0), ("thocky", "02_Thocky", "쏘키", 2.0), ("walnut", "03_Walnut", "호두", 3.0)]);
        assert_eq!(names(Category::Mouse), [("plastic", "01_Plastic", "플라스틱", 1.0), ("rubber", "02_Rubber", "고무", 2.0), ("walnut", "03_Walnut", "호두", 3.0)]);
        assert_eq!(names(Category::Pen), [("paper", "01_Paper", "종이", 1.0)]);
        assert_eq!((c.default_pack(Category::Key), c.default_pack(Category::Mouse), c.default_pack(Category::Pen)), ("plastic".into(), "plastic".into(), "paper".into()));
        assert!(c.pack_has_audio(Category::Key, "walnut") && !c.pack_has_audio(Category::Key, "paper") && !c.pack_has_audio(Category::Key, ""));
        assert_eq!(c.pack_choices(Category::Mouse), [("plastic".to_string(), "플라스틱".to_string()), ("rubber".into(), "고무".into()), ("walnut".into(), "호두".into())]);
    }

    #[test]
    fn real_assets_notifications_and_system() {
        let c = real_catalog();
        let list: Vec<_> = c.notifications().iter().map(|n| (n.id.as_str(), n.name.as_str(), n.url.as_str(), n.order)).collect();
        assert_eq!(list, [("cloud_chat", "메시지", "snd:Notifications/01_cloud_chat.wav", 1.0), ("cloud_enter", "구름 입장", "snd:Notifications/02_cloud_enter.wav", 2.0)]);
        assert_eq!(c.notification_url("cloud_enter"), Some("snd:Notifications/02_cloud_enter.wav"));
        assert_eq!(c.notification_url("nope"), None);
        assert_eq!(c.system_sound_url("mute"), Some("snd:System/mute.wav"));
        assert_eq!(c.system_sound_url("unmute"), Some("snd:System/unmute.wav"));
        assert_eq!(c.system_sound_url("MUTE"), Some("snd:System/mute.wav"));
        assert_eq!(c.system_sound_url("other"), None);
    }

    #[test]
    fn real_assets_urls_are_snd_relative_forward_slash() {
        let c = real_catalog();
        for f in &c.files {
            assert!(f.url.starts_with("snd:") && !f.url.contains('\\') && !f.url.starts_with("snd:/"), "{}", f.url);
            assert_eq!(f.url, format!("snd:{}", f.rel));
            assert!(!f.rel.starts_with("resources") && !f.rel.starts_with('/') && f.rel.ends_with(".wav"), "{}", f.rel);
            assert_eq!(f.path, format!("../resources/sounds/{}", f.rel));
            assert!(f.rel.split('/').next().is_some_and(is_sound_folder));
        }
        assert!(c.files.iter().any(|f| f.url == "snd:Device_Keyboard/01_Plastic/plastic_alpha_R1.wav"));
    }

    #[test]
    fn real_assets_every_pack_has_audio() {
        let c = real_catalog();
        for category in Category::ALL {
            for pack in c.packs(category) {
                assert!(c.pack_has_audio(category, &pack.id), "{category:?} {}", pack.id);
            }
        }
    }

    #[test]
    fn real_assets_split_clicks() {
        let c = real_catalog();
        let mut s = defaults_for(&c);
        // 플라스틱: 마우스 left/middle/right와 키보드 shift/ctrl/alt에 hold/release가 모두 있다
        assert_eq!(split_click_kinds(&c, &s), [0, 1, 3, 24, 25, 26]);
        // 호두 마우스에도 모두 있다. 고무 마우스는 목록에 따라 달라진다 -> 계산이 일치하는지만 본다
        s.mouse_sound = "walnut".into();
        assert_eq!(split_click_kinds(&c, &s), [0, 1, 3, 24, 25, 26]);
        s.mouse_sound = "rubber".into();
        let rubber_has = |stem: &str| ["", "_hold", "_release"].iter().all(|suffix| c.files.iter().any(|f| f.rel == format!("Device_Mouse/02_Rubber/rubber_{stem}{suffix}.wav")));
        let expect: Vec<i64> = [(0, "left"), (1, "middle"), (3, "right")].iter().filter(|(_, stem)| rubber_has(stem)).map(|(k, _)| *k).chain([24, 25, 26]).collect();
        assert_eq!(split_click_kinds(&c, &s), expect);
    }

    #[test]
    fn real_assets_payload_json_shape() {
        let c = real_catalog();
        let json = serde_json::to_value(c.payload()).unwrap();
        assert_eq!(json["catalog"]["files"].as_array().unwrap().len(), 111);
        assert_eq!(json["catalog"]["files"][0], serde_json::json!({"path": "../resources/sounds/Device_Keyboard/01_Plastic/plastic_alpha_R1.wav", "url": "snd:Device_Keyboard/01_Plastic/plastic_alpha_R1.wav"}));
        assert_eq!(json["catalog"]["packs"]["Pen"], serde_json::json!([{"id": "paper", "folder": "01_Paper"}]));
        assert_eq!(json["catalog"]["defaults"], serde_json::json!({"Key": "plastic", "Mouse": "plastic", "Pen": "paper"}));
        assert_eq!(json["catalog"]["notifications"], serde_json::json!({"cloud_chat": "snd:Notifications/01_cloud_chat.wav", "cloud_enter": "snd:Notifications/02_cloud_enter.wav"}));
        // 백엔드가 만나는 모양으로 되읽힌다
        let back: SetSoundCatalogArgs = serde_json::from_value(json).unwrap();
        assert_eq!(back, c.payload());
    }

    // ---- 카탈로그 만들기 (작은 입력) ----

    #[test]
    fn build_accepts_path_variants_and_ignores_others() {
        let a = SoundCatalog::build([
            ("../resources/sounds/Device_Keyboard/01_Plastic/plastic_left.wav", None),
            ("resources\\sounds\\Device_Keyboard\\01_Plastic\\plastic_right.wav", None),
            ("Device_Keyboard/01_Plastic/plastic_middle.wav", None),
            ("sounds/Device_Keyboard/01_Plastic/plastic_wheel.wav", None),
            ("/abs/x/sounds/Device_Keyboard/01_Plastic/plastic_x.wav", None),
            ("assets/emoji_system/1f507.svg", None),
            ("assets/other/readme.wav", None),
            ("resources/sounds/Device_Keyboard/01_Plastic/UPPER.WAV", None),
            ("resources/sounds/Device_Keyboard/01_Plastic/plastic_left.wav", None),
        ])
        .unwrap();
        let rels: Vec<_> = a.files.iter().map(|f| f.rel.as_str()).collect();
        assert_eq!(rels, ["Device_Keyboard/01_Plastic/plastic_left.wav", "Device_Keyboard/01_Plastic/plastic_right.wav", "Device_Keyboard/01_Plastic/plastic_middle.wav", "Device_Keyboard/01_Plastic/plastic_wheel.wav", "Device_Keyboard/01_Plastic/plastic_x.wav"]);
    }

    #[test]
    fn manifest_name_rules_and_ordering() {
        let manifests: Vec<(&str, &str)> = vec![
            ("resources/sounds/Device_Keyboard/10_Late/pack.json", r#"{"name":{"en":"Late"}}"#),
            ("resources/sounds/Device_Keyboard/02_Beta/pack.json", r#"{"name":{"ko":"","en":"B"}}"#),
            ("resources/sounds/Device_Keyboard/Unnumbered/pack.json", r#"{}"#),
            ("resources/sounds/Device_Keyboard/01_Alpha/pack.json", r#"{"name":"알파"}"#),
            ("resources/sounds/Device_Keyboard/03_Empty/pack.json", r#"{"name":""}"#),
            ("resources/sounds/Device_Keyboard/04_Null/pack.json", "null"),
            ("resources/sounds/device_mouse/01_Lower/PACK.JSON", r#"{"name":{"ko":"소문자"}}"#),
            ("resources/sounds/Device_Keyboard/zz/deep/pack.json", r#"{"name":"무시"}"#),
        ];
        let assets: Vec<(&str, Option<&[u8]>)> = manifests.iter().map(|(p, j)| (*p, Some(j.as_bytes()))).collect();
        let c = SoundCatalog::build(assets).unwrap();
        let key: Vec<_> = c.packs(Category::Key).iter().map(|p| (p.id.as_str(), p.display_name.as_str())).collect();
        assert_eq!(key, [("alpha", "알파"), ("beta", "B"), ("empty", "Empty"), ("null", "Null"), ("late", "Late"), ("unnumbered", "Unnumbered")]);
        assert_eq!(c.packs(Category::Mouse)[0].display_name, "소문자");
        assert_eq!(c.packs(Category::Mouse)[0].folder, "01_Lower");
        // 오디오가 없는 팩은 선택지에 없고, 기본 팩은 첫 팩으로 대체된다
        assert!(c.pack_choices(Category::Key).is_empty());
        assert_eq!(c.default_pack(Category::Key), "alpha");
        assert_eq!(c.default_pack(Category::Pen), "");
    }

    #[test]
    fn default_pack_prefers_first_with_audio() {
        let c = SoundCatalog::build([
            ("resources/sounds/Device_Mouse/01_A/pack.json", Some(br#"{}"#.as_slice())),
            ("resources/sounds/Device_Mouse/02_B/pack.json", Some(br#"{}"#.as_slice())),
            ("resources/sounds/Device_Mouse/02_B/b_left.wav", None),
        ])
        .unwrap();
        assert_eq!(c.default_pack(Category::Mouse), "b");
    }

    #[test]
    fn invalid_manifest_is_an_error() {
        let err = SoundCatalog::build([("resources/sounds/Device_Pen/01_X/pack.json", Some(b"{oops".as_slice()))]).unwrap_err();
        assert!(matches!(&err, CatalogError::InvalidManifest { path, .. } if path.contains("01_X")));
        assert!(err.to_string().contains("pack.json"));
    }

    #[test]
    fn notification_labels_and_duplicates() {
        // 한글 키가 들어 있어도 확장자 처리에서 패닉하지 않는다 ("가나"는 6바이트라 len-4가 글자 중간)
        let json = r#"{"01_alpha.wav":{"name":{"ko":"가"}},"beta":"나","gamma":{"name":null},"Delta":{"en":"D"},"가나":"한글"}"#.as_bytes();
        let c = SoundCatalog::build([
            ("resources/sounds/Notifications/pack.json", Some(json)),
            ("resources/sounds/Notifications/02_beta.wav", None),
            ("resources/sounds/Notifications/01_alpha.wav", None),
            ("resources/sounds/Notifications/delta.wav", None),
            ("resources/sounds/Notifications/gamma.wav", None),
            ("resources/sounds/Notifications/sub/ignored.wav", None),
            ("resources/sounds/Notifications/03_alpha.wav", None),
        ])
        .unwrap();
        let list: Vec<_> = c.notifications().iter().map(|n| (n.id.as_str(), n.name.as_str())).collect();
        // 순서 번호 없는 것은 맨 뒤(stem 순), 같은 id는 둘 다 목록에 있다
        assert_eq!(list, [("alpha", "가"), ("beta", "나"), ("alpha", "가"), ("delta", "D"), ("gamma", "gamma")]);
        assert_eq!(c.notification_url("alpha"), Some("snd:Notifications/01_alpha.wav"), "목록에서는 앞의 것");
        let payload = c.payload();
        assert_eq!(payload.catalog.notifications["alpha"], "snd:Notifications/03_alpha.wav", "백엔드 쪽은 뒤의 것이 이긴다 (JS 그대로)");
    }

    #[test]
    fn helpers_strip_order_and_localized_name() {
        assert_eq!(strip_order("01_Plastic"), "Plastic");
        assert_eq!(strip_order("1_2_x"), "2_x");
        assert_eq!(strip_order("_x"), "_x");
        assert_eq!(strip_order("12abc"), "12abc");
        assert_eq!(strip_order("007"), "007");
        assert_eq!(localized_name(&serde_json::json!("x")), "x");
        assert_eq!(localized_name(&serde_json::json!({"ko": "", "en": "E"})), "E");
        assert_eq!(localized_name(&serde_json::json!({"ja": "J"})), "");
        assert_eq!(localized_name(&serde_json::json!(5)), "");
        assert_eq!(Category::from_folder("DEVICE_MOUSE"), Some(Category::Mouse));
        assert!(is_sound_folder("system") && !is_sound_folder("nope"));
    }

    #[test]
    fn locale_compare_matches_icu_for_file_names() {
        use Ordering::*;
        assert_eq!(locale_compare("a", "B"), Less);
        assert_eq!(locale_compare("a", "A"), Less);
        assert_eq!(locale_compare("file2", "file10"), Greater, "숫자는 글자 단위 비교");
        assert_eq!(locale_compare("x_2.wav", "x.wav"), Less, "'_'는 '.'보다 앞");
        assert_eq!(locale_compare("same", "same"), Equal);
        assert_eq!(locale_compare("ab", "abc"), Less);
        assert_eq!(locale_compare("1", "a"), Less);
    }

    // ---- 백엔드로 가는 JSON ----

    fn camel(snake: &str) -> String {
        let mut out = String::new();
        let mut upper = false;
        for ch in snake.chars() {
            if ch == '_' { upper = true; } else if upper { out.extend(ch.to_uppercase()); upper = false; } else { out.push(ch); }
        }
        out
    }

    /// soundcore.rs 소스에서 `pub struct <name> {` 블록의 `pub 필드:` 이름을 읽는다.
    fn backend_fields(name: &str) -> Vec<String> {
        let start = SOUNDCORE_SRC.find(&format!("pub struct {name} {{")).unwrap();
        let rest = &SOUNDCORE_SRC[start..];
        let block = &rest[..rest.find("\n}").unwrap()];
        let mut fields: Vec<String> = block.lines().skip(1).filter_map(|l| l.trim().strip_prefix("pub ")).filter_map(|l| l.split(':').next()).map(|s| s.trim().to_string()).collect();
        fields.sort();
        fields
    }

    fn keys(value: &serde_json::Value) -> Vec<String> {
        let mut k: Vec<String> = value.as_object().unwrap().keys().cloned().collect();
        k.sort();
        k
    }

    #[test]
    fn payload_fields_match_soundcore_rs() {
        let c = real_catalog();
        let json = serde_json::to_value(c.payload()).unwrap();
        assert_eq!(keys(&json["catalog"]), backend_fields("CatalogInput"));
        assert_eq!(keys(&json["catalog"]["files"][0]), backend_fields("CatalogFile"));
        assert_eq!(keys(&json["catalog"]["packs"]["Key"][0]), backend_fields("CatalogPack"));

        let room = room_with(1, vec![mem(1, Some("plastic")), mem(2, None)]);
        let state = serde_json::to_value(build_sound_state(&defaults_for(&c), &room)).unwrap();
        let camel_fields: Vec<String> = { let mut v: Vec<String> = backend_fields("SoundState").iter().map(|f| camel(f)).collect(); v.sort(); v };
        assert_eq!(keys(&state["state"]), camel_fields, "SoundState 필드 이름이 soundcore.rs와 같아야 한다");
        let member_fields: Vec<String> = { let mut v: Vec<String> = backend_fields("MemberSound").iter().map(|f| camel(f)).collect(); v.sort(); v };
        assert_eq!(keys(&state["state"]["members"][0]), member_fields);
    }

    #[test]
    fn sound_state_json_equals_js_invoke_args() {
        let mut settings = AudioSettings { keyboard_sound: "plastic".into(), mouse_sound: "plastic".into(), tablet_sound: "paper".into(), server_url: "https://x/".into(), ..AudioSettings::default() };
        settings.notification_sounds.insert("cloud_chat".into(), false);
        let mut room = room_with(1, vec![mem(1, Some("walnut")), { let mut m = mem(2, None); m.mouse = Some("rubber".into()); m.pen = Some(String::new()); m }]);
        room.seats.clear();
        room.seats.insert(2, 6);
        room.volumes.session.insert("c2".into(), 55.5);
        let json = serde_json::to_value(build_sound_state(&settings, &room)).unwrap();
        let expected = serde_json::json!({"state": {
            "mySlot": 1, "listenSelf": false, "othersUseMySounds": false, "spatialAudio": true,
            "channelBalanceEnabled": true, "channelBalance": 60,
            "volume": 30, "keyboardVolume": 100, "mouseVolume": 80, "tabletVolume": 80,
            "keyboardSound": "plastic", "mouseSound": "plastic", "tabletSound": "paper",
            "joined": true, "idleMinutes": 30,
            "members": [
                {"slot": 1, "key": "walnut", "mouse": null, "pen": null, "volume": 100, "seat": null},
                {"slot": 2, "key": null, "mouse": "rubber", "pen": null, "volume": 55.5, "seat": 6}
            ],
            "emoji": "1f4a7", "muteOthers": false, "muteOnIdle": false, "muteNotifications": false,
            "notificationSounds": {"cloud_chat": false}, "serverUrl": "https://x/"
        }});
        assert_eq!(json, expected);
        // 문자열로 직렬화해도 정수는 `30`이다 (serde가 `30.0`으로 쓰면 u32 필드가 읽지 못한다)
        let text = serde_json::to_string(&build_sound_state(&settings, &room)).unwrap();
        assert!(text.contains(r#""idleMinutes":30,"#) && text.contains(r#""volume":30,"#) && text.contains(r#""channelBalance":60,"#), "{text}");
    }

    #[test]
    fn sound_state_defaults_and_not_joined() {
        let settings = AudioSettings { idle_minutes: 20.0, channel_balance: f64::NAN, volume: f64::NAN, emoji: String::new(), mute_notifications_on_mute: true, ..AudioSettings::default() };
        let mut room = room_with(1, vec![mem(1, None)]);
        room.leave();
        let state = build_sound_state(&settings, &room).state;
        assert!(!state.joined && state.members.is_empty() && state.my_slot == -1);
        assert_eq!((state.idle_minutes, state.channel_balance, state.volume), (30, 60.0, 0.0));
        assert_eq!(state.emoji, DEFAULT_EMOJI);
        assert!(state.mute_notifications);
        assert_eq!(idle_minutes(15.0), 15);
        assert_eq!(idle_minutes(60.0), 60);
        assert_eq!(idle_minutes(45.0), 30);
    }

    #[test]
    fn audio_settings_deserialize_from_settings_json() {
        let s: AudioSettings = serde_json::from_str(r#"{"volume":50,"keyboardSound":"walnut","listenSelf":true,"notificationSounds":{"cloud_chat":false},"idleMinutes":60,"unrelated":1}"#).unwrap();
        assert_eq!((s.volume, s.keyboard_sound.as_str(), s.listen_self, s.idle_minutes), (50.0, "walnut", true, 60.0));
        assert_eq!(s.mouse_volume, 80.0);
        assert!(!s.notification_sounds["cloud_chat"]);
    }

    // ---- 갈라지는 입력 ----

    #[test]
    fn split_clicks_need_all_three_and_sync_dedupes() {
        let c = mini(&[
            "Device_Mouse/01_Plastic/plastic_left.wav", "Device_Mouse/01_Plastic/plastic_left_hold.wav", "Device_Mouse/01_Plastic/plastic_left_release.wav",
            "Device_Mouse/01_Plastic/plastic_right.wav", "Device_Mouse/01_Plastic/plastic_right_hold_2.wav",
            "Device_Keyboard/01_Plastic/plastic_mod_shift.wav", "Device_Keyboard/01_Plastic/plastic_mod_shift_hold.wav", "Device_Keyboard/01_Plastic/plastic_mod_shift_release_3.wav",
        ]);
        let s = AudioSettings { keyboard_sound: "plastic".into(), mouse_sound: "plastic".into(), ..AudioSettings::default() };
        assert_eq!(split_click_kinds(&c, &s), [0, 24]);
        let mut sync = SplitClicksSync::default();
        assert_eq!(sync.sync(&c, &s), Some(SetSplitClicksArgs { kinds: vec![0, 24] }));
        assert_eq!(sync.sync(&c, &s), None, "같은 목록은 다시 보내지 않는다");
        let other = AudioSettings { mouse_sound: "nope".into(), ..s.clone() };
        assert_eq!(sync.sync(&c, &other), Some(SetSplitClicksArgs { kinds: vec![24] }));
        // 처음에는 빈 목록도 한 번 보낸다
        let mut fresh = SplitClicksSync::default();
        let empty = AudioSettings::default();
        assert_eq!(fresh.sync(&c, &empty), Some(SetSplitClicksArgs { kinds: vec![] }));
        assert_eq!(fresh.sync(&c, &empty), None);
        // 다른 팩의 파일은 세지 않는다 / 변형 접미사는 숫자만
        assert!(!c.pack_has_sound(Category::Mouse, "plastic", "left_h"));
        assert!(c.pack_has_sound(Category::Mouse, "plastic", "right_hold"));
        assert!(!c.pack_has_sound(Category::Pen, "plastic", "left"));
    }
}
