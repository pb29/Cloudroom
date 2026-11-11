//! 소리 팩 목록 만들기와 소리 재생 계산. (main.js discoverSoundPacks/discoverNotifications/sendSoundCatalog/syncSoundState/receiveSoundEvents/playSound)
//!
//! 시계, 파일, 난수 원천을 쓰지 않는다. 파일 목록과 pack.json 내용은 호출자가 `(경로, 내용)` 쌍으로 넘기고, 난수는 `Rand`로 받는다.
//! 카탈로그 주소는 `snd:<resources/sounds 기준 상대 경로>` 이다. `files[].path`는 백엔드(soundcore.rs)가 `/sounds/<폴더>/<팩>/`을 포함하는지로
//! 찾으므로 JS와 같이 `../resources/sounds/<상대 경로>` 모양으로 보낸다.

use crate::format::sound_kind_name;
use crate::room::{DEFAULT_EMOJI, Placement, Rand, RoomState, SpatialSettings, Who, js_num, pick};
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
/// 공간 음향 저역 통과의 가장 밝은 쪽(깊이 0) 차단 주파수(Hz). main.js L2615.
pub const EQ_CUTOFF_NEAR_HZ: f64 = 18_000.0;
/// 공간 음향 저역 통과의 가장 먼 쪽(깊이 1) 차단 주파수(Hz). main.js L2615.
pub const EQ_CUTOFF_FAR_HZ: f64 = 5_500.0;
/// 내 입력을 서버로 보내는 최소 간격(ms). main.js L2650.
pub const INPUT_SEND_INTERVAL_MS: i64 = 100;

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

/// `resources/sounds` 아래 첫 폴더의 종류: 장치 소리 팩, Notifications, System.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SoundFolder {
    /// Device_Keyboard / Device_Mouse / Device_Pen.
    Device(Category),
    /// Notifications.
    Notifications,
    /// System.
    System,
}

impl SoundFolder {
    /// 폴더 이름(대소문자 무시)을 분류한다.
    pub fn parse(name: &str) -> Option<Self> {
        if let Some(category) = Category::from_folder(name) { return Some(Self::Device(category)); }
        if name.eq_ignore_ascii_case(NOTIFICATION_FOLDER) { return Some(Self::Notifications); }
        if name.eq_ignore_ascii_case(SYSTEM_FOLDER) { return Some(Self::System); }
        None
    }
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

    /// 어느 폴더(장치/알림/시스템)의 파일인가.
    pub fn folder(&self) -> Option<SoundFolder> {
        self.rel.split('/').next().and_then(SoundFolder::parse)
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
        trimmed.split('/').next().and_then(SoundFolder::parse)?;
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
            let name = match metadata.get("name") {
                Some(serde_json::Value::String(s)) => s.clone(),
                Some(other) => localized_name(other),
                None => String::new(),
            };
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

    /// 모든 소리 파일 (`.wav`).
    pub fn files(&self) -> &[SoundFile] {
        &self.files
    }

    /// 한 폴더의 파일 수.
    pub fn count_files(&self, folder: SoundFolder) -> usize {
        self.files.iter().filter(|f| f.folder() == Some(folder)).count()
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

    /// 파일 이름 stem에 맞는 파일들 (`dir` 안). matchesStem, main.js L2542.
    fn matches<'a>(files: &[&'a SoundFile], stem: &str) -> Vec<&'a SoundFile> {
        let stem = stem.to_lowercase();
        files.iter().copied().filter(|f| stem_matches(f.lower.rsplit('/').next().unwrap_or(""), &stem)).collect()
    }
}

/// 선택된 소리 팩 id: 저장된 값이 비면 첫 선택지.
// 선택지가 없으면 "". `settings[key] || choices[0][0]`, main.js L1801.
pub fn selected_pack(choices: &[(String, String)], saved: &str) -> String {
    if !saved.is_empty() { saved.to_string() } else { choices.first().map(|c| c.0.clone()).unwrap_or_default() }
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
    // 소리 팩 id는 비어 있다 (`with_default_packs`로 채운다). defaultSoundSettings, main.js L103.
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
    /// 소리 팩 id를 카탈로그의 기본 팩으로 채운 기본 설정.
    pub fn defaults_for(catalog: &SoundCatalog) -> Self {
        let mut settings = Self::default();
        settings.with_default_packs(catalog);
        settings
    }

    /// 소리 팩 id를 카탈로그의 기본 팩으로 채운다.
    pub fn with_default_packs(&mut self, catalog: &SoundCatalog) {
        self.keyboard_sound = catalog.default_pack(Category::Key);
        self.mouse_sound = catalog.default_pack(Category::Mouse);
        self.tablet_sound = catalog.default_pack(Category::Pen);
    }

    /// 저장된 팩이 사라졌거나 오디오가 없으면 기본 팩으로 바꾼다. 하나라도 바꾸면 true (저장해야 한다). 시작할 때 한 번만 한다. main.js L3213.
    pub fn correct_packs(&mut self, catalog: &SoundCatalog) -> bool {
        let mut changed = false;
        for (category, field) in [(Category::Key, &mut self.keyboard_sound), (Category::Mouse, &mut self.mouse_sound), (Category::Pen, &mut self.tablet_sound)] {
            if !catalog.pack_has_audio(category, field) {
                *field = catalog.default_pack(category);
                changed = true;
            }
        }
        changed
    }

    /// 설정에서 고른 팩 id.
    pub fn pack_of(&self, category: Category) -> &str {
        match category {
            Category::Key => &self.keyboard_sound,
            Category::Mouse => &self.mouse_sound,
            Category::Pen => &self.tablet_sound,
        }
    }

    /// 장치별 음량.
    pub fn device_volume(&self, category: Category) -> f64 {
        match category {
            Category::Key => self.keyboard_volume,
            Category::Mouse => self.mouse_volume,
            Category::Pen => self.tablet_volume,
        }
    }

    /// 공간 음향 설정.
    pub fn spatial(&self) -> SpatialSettings {
        SpatialSettings { spatial_audio: self.spatial_audio, channel_balance_enabled: self.channel_balance_enabled, channel_balance: self.channel_balance }
    }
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

fn non_empty(value: &Option<String>) -> Option<String> {
    value.clone().filter(|v| !v.is_empty())
}

/// 지금 설정과 구름 상태로 `set_sound_state` 인자를 만든다.
// 호출자가 한 틱에 모아 한 번만 보낸다 (JS의 `soundStateQueued`). syncSoundState, main.js L3062.
pub fn build_sound_state(settings: &AudioSettings, room: &RoomState) -> SetSoundStateArgs {
    let members = if room.joined {
        room.members
            .iter()
            .map(|m| MemberSoundPayload {
                slot: m.slot,
                key: non_empty(&m.key),
                mouse: non_empty(&m.mouse),
                pen: non_empty(&m.pen),
                volume: room.volumes.of(Some(m)),
                seat: room.seats.get(&m.slot).copied(),
            })
            .collect()
    } else {
        Vec::new()
    };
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
            members,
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
            catalog.pack_has_sound(*category, pack, stem) && catalog.pack_has_sound(*category, pack, &format!("{stem}_hold")) && catalog.pack_has_sound(*category, pack, &format!("{stem}_release"))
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
    last_key: Option<String>,
}

impl SplitClicksSync {
    /// 보낼 호출이 있으면 돌려준다.
    pub fn sync(&mut self, catalog: &SoundCatalog, settings: &AudioSettings) -> Option<SetSplitClicksArgs> {
        let kinds = split_click_kinds(catalog, settings);
        let key = kinds.iter().map(i64::to_string).collect::<Vec<_>>().join(",");
        if self.last_key.as_deref() == Some(key.as_str()) { return None; }
        self.last_key = Some(key);
        Some(SetSplitClicksArgs { kinds })
    }

    /// 보내기에 실패했다. 다음에 다시 보내도록 기억을 지운다.
    pub fn failed(&mut self) {
        self.last_key = None;
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// 소리 재생 계산
// ---------------------------------------------------------------------------------------------------------------------

/// 재생 환경.
#[derive(Debug, Clone, Copy)]
pub struct SoundEnv<'a> {
    /// 소리 카탈로그.
    pub catalog: &'a SoundCatalog,
    /// 소리 설정.
    pub settings: &'a AudioSettings,
    /// 자리비움 중인가.
    pub sleeping: bool,
}

/// `play_sound`의 인자. 위치가 있으면 left/right/azimuth/depth/spread/eq가 같은 단계에 펼쳐진다. main.js L2581.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlaySoundArgs {
    /// 재생 주소.
    pub url: String,
    /// 이득 0~1.
    #[serde(serialize_with = "js_num")]
    pub gain: f64,
    /// 위치 (알림음과 안내음에는 없다).
    #[serde(flatten)]
    pub placement: Option<Placement>,
}

/// 재생하지 않는 이유.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkipReason {
    /// 자리비움 중이고 "자리비움이면 소리 끄기"가 켜져 있다.
    MutedOnIdle,
    /// 모르는 소리 번호.
    UnknownKind,
    /// hold/release 쌍이 갖춰지지 않은 팩의 release 소리.
    UnpairedRelease,
    /// 맞는 파일이 없다. 진단 로그 `sound missing: ...`.
    Missing {
        /// 분류.
        category: Category,
        /// 팩 id.
        pack: String,
        /// 소리 이름.
        kind: String,
        /// 찾은 폴더.
        directory: String,
    },
}

impl SkipReason {
    /// 진단 로그 문구가 있으면 돌려준다.
    pub fn log_line(&self) -> Option<String> {
        match self {
            Self::Missing { category, pack, kind, directory } => Some(format!("sound missing: category={}, pack={pack}, kind={kind}, directory={directory}", category.name())),
            _ => None,
        }
    }
}

/// 재생하기로 한 소리.
#[derive(Debug, Clone, PartialEq)]
pub struct SoundPlan {
    /// 고른 파일 주소.
    pub url: String,
    /// 최종 소리 이름 (대체되었으면 대체 후 이름).
    pub name: String,
    /// 쓴 팩 id.
    pub pack: String,
    /// 이득 0~1.
    pub gain: f64,
    /// 위치. 자리를 못 구하면 None.
    pub placement: Option<Placement>,
    /// 남길 로그 줄 (대체 소리를 쓴 경우).
    pub notes: Vec<String>,
}

impl SoundPlan {
    /// `play_sound` 인자.
    pub fn args(&self) -> PlaySoundArgs {
        PlaySoundArgs { url: self.url.clone(), gain: self.gain, placement: self.placement }
    }
}

/// 재생 결정.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayOutcome {
    /// 재생한다.
    Play(SoundPlan),
    /// 재생하지 않는다.
    Skip(SkipReason),
}

fn category_of(kind: i64, name: &str) -> Category {
    if name == "alpha_fallback" || (40..=49).contains(&kind) {
        Category::Key
    } else if kind < 16 {
        Category::Mouse
    } else if kind < 32 {
        Category::Key
    } else {
        Category::Pen
    }
}

/// JS `[...].sort(() => Math.random() - 0.5)` 대신 Fisher-Yates를 쓴다. (JS의 정렬 기반 섞기는 고르지 않다)
fn shuffle(items: &mut [&'static str], rng: &mut dyn Rand) {
    for i in (1..items.len()).rev() {
        let j = pick(rng, i + 1);
        items.swap(i, j);
    }
}

/// 입력 소리 하나의 파일, 이득, 위치를 정한다. playSound, main.js L2527.
// `velocity`는 0~255. 자리가 아직 없으면 자리를 맞추는 부작용이 있어 `room`은 가변이다.
pub fn plan_sound(env: &SoundEnv<'_>, room: &mut RoomState, rng: &mut dyn Rand, who: Who, kind: i64, velocity: f64) -> PlayOutcome {
    let SoundEnv { catalog, settings, sleeping } = *env;
    if settings.mute_on_idle && sleeping { return PlayOutcome::Skip(SkipReason::MutedOnIdle); }
    let Some(base_name) = sound_kind_name(kind) else { return PlayOutcome::Skip(SkipReason::UnknownKind) };
    let mut name = base_name.to_string();
    let local = who == Who::Local;
    let category = category_of(kind, &name);
    let member = match who {
        Who::Slot(slot) => room.member(slot),
        Who::Local => None,
    };
    let pack = if local || settings.others_use_my_sounds {
        settings.pack_of(category).to_string()
    } else {
        let from_member = member.and_then(|m| match category {
            Category::Mouse => m.mouse.as_deref(),
            Category::Key => m.key.as_deref(),
            Category::Pen => m.pen.as_deref(),
        });
        match from_member.filter(|p| !p.is_empty()) {
            Some(p) => p.to_string(),
            None => catalog.default_pack(category),
        }
    };
    let pack_info = catalog.pack_info(category, &pack);
    let pack_id = pack_info.map_or(pack.as_str(), |p| p.id.as_str()).to_string();
    let expected_directory = match pack_info {
        Some(p) => SoundCatalog::pack_dir(category, p),
        None => format!("/sounds/{}/__missing_pack__/", category.folder()),
    };
    let dir_files = catalog.files_in_dir(&expected_directory);
    let full_stem = format!("{pack_id}_{name}").to_lowercase();
    let mut notes = Vec::new();
    let mut found = if name == "alpha_fallback" { Vec::new() } else { SoundCatalog::matches(&dir_files, &full_stem) };
    // 일부 팩은 mod_esc라는 이름을 쓴다. 이때는 `packId`가 아니라 `pack`을 쓴다 (JS 그대로).
    if found.is_empty() && name == "mod_escape" {
        found = SoundCatalog::matches(&dir_files, &format!("{pack}_mod_esc"));
    }
    if name.ends_with("_hold") || name.ends_with("_release") {
        let base = name.strip_suffix("_hold").or_else(|| name.strip_suffix("_release")).unwrap_or(&name).to_string();
        let has_hold = !SoundCatalog::matches(&dir_files, &format!("{pack_id}_{base}_hold")).is_empty();
        let has_release = !SoundCatalog::matches(&dir_files, &format!("{pack_id}_{base}_release")).is_empty();
        if !has_hold || !has_release {
            if name.ends_with("_release") { return PlayOutcome::Skip(SkipReason::UnpairedRelease); }
            found = SoundCatalog::matches(&dir_files, &format!("{pack_id}_{base}"));
            if !found.is_empty() { notes.push(format!("hold/release pair incomplete; using base sound: {name} -> {base}")); }
        }
    }
    let is_alpha_row = matches!(name.as_str(), "alpha_R1" | "alpha_R2" | "alpha_R3" | "alpha_R4");
    if found.is_empty() && (name == "alpha_fallback" || is_alpha_row) {
        let mut rows: Vec<&'static str> = vec!["alpha_R1", "alpha_R2", "alpha_R3"];
        shuffle(&mut rows, rng);
        if name != "alpha_fallback" {
            // splice(indexOf(name), 1): alpha_R4는 목록에 없어 indexOf가 -1이고, splice(-1, 1)은 마지막 항목을 지운다. (JS 버그를 그대로 옮김)
            match rows.iter().position(|row| *row == name) {
                Some(position) => { rows.remove(position); }
                None => { rows.pop(); }
            }
        }
        for row in rows {
            let candidates = SoundCatalog::matches(&dir_files, &format!("{pack}_{row}"));
            if !candidates.is_empty() {
                found = candidates;
                notes.push(format!("alpha sound fallback: {name} -> {row}"));
                name = row.to_string();
                break;
            }
        }
    }
    if found.is_empty() {
        return PlayOutcome::Skip(SkipReason::Missing { category, pack, kind: name, directory: expected_directory });
    }
    found.sort_by(|a, b| locale_compare(&a.path, &b.path));
    let chosen = found[pick(rng, found.len())];
    let sender_volume = if local { 1.0 } else { room.volumes.of(member) / 100.0 };
    let device_volume = settings.device_volume(category);
    let gain = (settings.volume / 100.0 * device_volume / 100.0 * sender_volume * (velocity / 255.0)).clamp(0.0, 1.0);
    let url = chosen.url.clone();
    let placement = room.placement_for(who, &settings.spatial(), rng);
    PlayOutcome::Play(SoundPlan { url, name, pack, gain, placement, notes })
}

/// 알림음 재생 계산: 자리비움/음소거/개별 끔이면 None.
// `force`(미리 듣기)는 그 검사를 건너뛴다. 이득은 스피커 음량 그대로(0이면 재생 안 함). playNotification, main.js L2411.
pub fn plan_notification(env: &SoundEnv<'_>, id: &str, force: bool) -> Option<PlaySoundArgs> {
    let settings = env.settings;
    if !force && settings.mute_on_idle && env.sleeping { return None; }
    if !force && settings.mute_others && settings.mute_notifications_on_mute { return None; }
    let url = env.catalog.notification_url(id)?;
    if !force && settings.notification_sounds.get(id) == Some(&false) { return None; }
    let gain = (settings.volume / 100.0).clamp(0.0, 1.0);
    if gain <= 0.0 { return None; }
    Some(PlaySoundArgs { url: url.to_string(), gain, placement: None })
}

/// 안내음(음소거/음소거 해제) 재생 계산: 음소거나 알림음 설정과 상관없이 스피커 음량으로.
// 음량 0이면 None. playSystemSound, main.js L2427.
pub fn plan_system_sound(env: &SoundEnv<'_>, id: &str) -> Option<PlaySoundArgs> {
    let url = env.catalog.system_sound_url(id)?;
    let gain = (env.settings.volume / 100.0).clamp(0.0, 1.0);
    if gain <= 0.0 { return None; }
    Some(PlaySoundArgs { url: url.to_string(), gain, placement: None })
}

/// 공간 음향 저역 통과 차단 주파수(Hz): `18000 * (5500/18000)^depth`. playWebAudio, main.js L2615.
pub fn eq_cutoff_hz(depth: f64) -> f64 {
    EQ_CUTOFF_NEAR_HZ * (EQ_CUTOFF_FAR_HZ / EQ_CUTOFF_NEAR_HZ).powf(depth)
}

/// 받은 소리 이벤트 한 건의 처리 계획.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SoundEvent {
    /// 보낸 슬롯.
    pub slot: i64,
    /// 소리 번호.
    pub kind: i64,
    /// 세기 0~255.
    pub velocity: u8,
    /// 말하는 중 표시를 켤지. (음소거한 사용자는 켜지 않는다)
    pub flash: bool,
    /// 소리를 낼 대상. 내 슬롯이면 `Local`. 낼 필요가 없으면 None.
    pub play: Option<Who>,
}

/// 서버의 소리 이벤트 묶음(3바이트: 슬롯, 종류, 세기)을 처리 계획으로 바꾼다.
// 개발 빌드의 최근 입력 기록(`RecentInputs::record`)은 음소거와 상관없이 모든 이벤트에 한다. receiveSoundEvents, main.js L2508.
// `played`는 백엔드가 이미 소리를 냈다는 표시. 끝에 3바이트가 안 되는 나머지는 버린다.
pub fn receive_sound_events(data: &[u8], played: bool, room: &RoomState, settings: &AudioSettings, sleeping: bool) -> Vec<SoundEvent> {
    let mut out = Vec::new();
    for triple in data.chunks_exact(3) {
        let slot = i64::from(triple[0]);
        let mut event = SoundEvent { slot, kind: i64::from(triple[1]), velocity: triple[2], flash: false, play: None };
        if room.is_muted(room.member(slot)) {
            out.push(SoundEvent { flash: false, ..event });
            continue;
        }
        event.flash = true;
        let mine = slot == room.my_slot;
        let blocked = played
            || (mine && (!settings.listen_self || settings.mute_others))
            || (!mine && settings.mute_others)
            || (settings.mute_on_idle && sleeping);
        if !blocked { event.play = Some(if mine { Who::Local } else { Who::Slot(slot) }); }
        out.push(event);
    }
    out
}

/// 내 키보드/마우스 입력에 대한 할 일.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalInputPlan {
    /// 내 소리를 JS(UI)가 직접 낸다.
    pub play_local: bool,
    /// 내 말하는 중 표시를 켠다.
    pub flash_self: bool,
    /// 서버로 입력을 보낸다 (`send_session_binary { data: [kind, velocity] }`).
    pub send_binary: bool,
}

/// 입력을 서버로 보내는 간격 제한(100ms)을 기억한다. `lastInputSent`, main.js L2650.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct InputGate {
    last_sent: i64,
}

/// 입력 세기 `velocity || 255`.
pub fn local_velocity(velocity: Option<u8>) -> u8 {
    velocity.filter(|v| *v != 0).unwrap_or(255)
}

impl InputGate {
    /// 전역 입력 이벤트 하나를 처리한다.
    // `sound_done`/`send_done`은 백엔드가 이미 처리했다는 표시. global-input 리스너, main.js L2645.
    pub fn on_input(&mut self, settings: &AudioSettings, room_connected: bool, room_joined: bool, sound_done: bool, send_done: bool, now_ms: i64) -> LocalInputPlan {
        let play_local = settings.listen_self && !settings.mute_others && !sound_done;
        let mut plan = LocalInputPlan { play_local, flash_self: false, send_binary: false };
        if !room_connected || now_ms - self.last_sent < INPUT_SEND_INTERVAL_MS { return plan; }
        self.last_sent = now_ms;
        plan.flash_self = room_joined;
        plan.send_binary = !send_done;
        plan
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::room::{Member, RoomUpdate, XorShift64};

    const LISTING: &str = include_str!("../testdata/asset-listing.txt");
    const KEY_PLASTIC: &str = include_str!("../../client/resources/sounds/Device_Keyboard/01_Plastic/pack.json");
    const KEY_THOCKY: &str = include_str!("../../client/resources/sounds/Device_Keyboard/02_Thocky/pack.json");
    const KEY_WALNUT: &str = include_str!("../../client/resources/sounds/Device_Keyboard/03_Walnut/pack.json");
    const MOUSE_PLASTIC: &str = include_str!("../../client/resources/sounds/Device_Mouse/01_Plastic/pack.json");
    const MOUSE_RUBBER: &str = include_str!("../../client/resources/sounds/Device_Mouse/02_Rubber/pack.json");
    const MOUSE_WALNUT: &str = include_str!("../../client/resources/sounds/Device_Mouse/03_Walnut/pack.json");
    const PEN_PAPER: &str = include_str!("../../client/resources/sounds/Device_Pen/01_Paper/pack.json");
    const NOTIFICATIONS: &str = include_str!("../../client/resources/sounds/Notifications/pack.json");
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

    fn env_of<'a>(c: &'a SoundCatalog, s: &'a AudioSettings, sleeping: bool) -> SoundEnv<'a> {
        SoundEnv { catalog: c, settings: s, sleeping }
    }

    fn mem(slot: i64, key: Option<&str>) -> Member {
        Member { slot, cid: Some(format!("c{slot}")), nick: Some(format!("n{slot}")), key: key.map(str::to_string), ..Member::default() }
    }

    fn room_with(me: i64, members: Vec<Member>) -> RoomState {
        let mut room = RoomState::new();
        room.on_joined(&RoomUpdate { me: Some(me), host: Some(me), members, ..RoomUpdate::default() }, true, 0, &mut XorShift64(5));
        room
    }

    // ---- 실제 자산으로 카탈로그 ----

    #[test]
    fn real_assets_counts_per_category() {
        let c = real_catalog();
        // asset-listing.txt 기준 (pack.json 제외한 .wav)
        assert_eq!(c.count_files(SoundFolder::Device(Category::Key)), 65);
        assert_eq!(c.count_files(SoundFolder::Device(Category::Mouse)), 36);
        assert_eq!(c.count_files(SoundFolder::Device(Category::Pen)), 6);
        assert_eq!(c.count_files(SoundFolder::Notifications), 2);
        assert_eq!(c.count_files(SoundFolder::System), 2);
        assert_eq!(c.files().len(), 111, "이모지(assets/…)는 포함하지 않는다");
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
        for f in c.files() {
            assert!(f.url.starts_with("snd:") && !f.url.contains('\\') && !f.url.starts_with("snd:/"), "{}", f.url);
            assert_eq!(f.url, format!("snd:{}", f.rel));
            assert!(!f.rel.starts_with("resources") && !f.rel.starts_with('/') && f.rel.ends_with(".wav"), "{}", f.rel);
            assert_eq!(f.path, format!("../resources/sounds/{}", f.rel));
            assert!(f.folder().is_some());
        }
        assert!(c.files().iter().any(|f| f.url == "snd:Device_Keyboard/01_Plastic/plastic_alpha_R1.wav"));
    }

    #[test]
    fn real_assets_every_pack_has_audio_and_fallback_works() {
        let c = real_catalog();
        for category in Category::ALL {
            for pack in c.packs(category) {
                assert!(c.pack_has_audio(category, &pack.id), "{category:?} {}", pack.id);
            }
        }
        let mut s = AudioSettings { keyboard_sound: "gone".into(), mouse_sound: "rubber".into(), tablet_sound: String::new(), ..AudioSettings::default() };
        assert!(s.correct_packs(&c));
        assert_eq!((s.keyboard_sound.as_str(), s.mouse_sound.as_str(), s.tablet_sound.as_str()), ("plastic", "rubber", "paper"));
        assert!(!s.correct_packs(&c));
        assert_eq!(AudioSettings::defaults_for(&c).keyboard_sound, "plastic");
        assert_eq!(selected_pack(&c.pack_choices(Category::Key), ""), "plastic");
        assert_eq!(selected_pack(&c.pack_choices(Category::Key), "walnut"), "walnut");
        assert_eq!(selected_pack(&[], ""), "");
    }

    #[test]
    fn real_assets_split_clicks() {
        let c = real_catalog();
        let mut s = AudioSettings::defaults_for(&c);
        // 플라스틱: 마우스 left/middle/right와 키보드 shift/ctrl/alt에 hold/release가 모두 있다
        assert_eq!(split_click_kinds(&c, &s), [0, 1, 3, 24, 25, 26]);
        // 호두 마우스에도 모두 있다. 고무 마우스는 목록에 따라 달라진다 -> 계산이 일치하는지만 본다
        s.mouse_sound = "walnut".into();
        assert_eq!(split_click_kinds(&c, &s), [0, 1, 3, 24, 25, 26]);
        s.mouse_sound = "rubber".into();
        let rubber_has = |stem: &str| ["", "_hold", "_release"].iter().all(|suffix| c.files().iter().any(|f| f.rel == format!("Device_Mouse/02_Rubber/rubber_{stem}{suffix}.wav")));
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

    #[test]
    fn real_assets_every_kind_finds_a_file_for_default_packs() {
        let c = real_catalog();
        let settings = AudioSettings::defaults_for(&c);
        let env = SoundEnv { catalog: &c, settings: &settings, sleeping: false };
        let mut room = room_with(0, vec![mem(0, None)]);
        let mut rng = XorShift64(7);
        let mut played = 0;
        for kind in 0..=49 {
            if sound_kind_name(kind).is_none() { continue; }
            if let PlayOutcome::Play(plan) = plan_sound(&env, &mut room, &mut rng, Who::Local, kind, 255.0) {
                assert!(plan.url.starts_with("snd:Device_"), "{}", plan.url);
                played += 1;
            }
        }
        // 마우스 wheel(2)·펜(32,33) 중 파일이 있는 것은 반드시 재생된다
        assert!(played >= 30);
        let PlayOutcome::Play(pen) = plan_sound(&env, &mut room, &mut rng, Who::Local, 32, 255.0) else { panic!("pen_tap") };
        assert!(pen.url.starts_with("snd:Device_Pen/01_Paper/paper_pen_tap_"), "{}", pen.url);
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
        let rels: Vec<_> = a.files().iter().map(|f| f.rel.as_str()).collect();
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
        assert_eq!(SoundFolder::parse("system"), Some(SoundFolder::System));
        assert_eq!(SoundFolder::parse("nope"), None);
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
        let state = serde_json::to_value(build_sound_state(&AudioSettings::defaults_for(&c), &room)).unwrap();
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
    fn play_sound_args_json() {
        let with = PlaySoundArgs { url: "snd:a.wav".into(), gain: 0.5, placement: Some(Placement { left: 1.0, right: 0.75, azimuth: -1.0, depth: 0.0, spread: 1.0, eq: true }) };
        assert_eq!(serde_json::to_value(&with).unwrap(), serde_json::json!({"url": "snd:a.wav", "gain": 0.5, "left": 1, "right": 0.75, "azimuth": -1, "depth": 0, "spread": 1, "eq": true}));
        let without = PlaySoundArgs { url: "snd:a.wav".into(), gain: 1.0, placement: None };
        assert_eq!(serde_json::to_value(&without).unwrap(), serde_json::json!({"url": "snd:a.wav", "gain": 1}));
        assert_eq!(serde_json::to_string(&without).unwrap(), r#"{"url":"snd:a.wav","gain":1}"#);
        assert_eq!(serde_json::to_value(SetSplitClicksArgs { kinds: vec![0, 3] }).unwrap(), serde_json::json!({"kinds": [0, 3]}));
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
        sync.failed();
        assert_eq!(sync.sync(&c, &other), Some(SetSplitClicksArgs { kinds: vec![24] }), "실패하면 다시 보낸다");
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

    // ---- 재생 계산 ----

    fn full_pack_catalog() -> SoundCatalog {
        mini(&[
            "Device_Keyboard/01_Plastic/plastic_alpha_R1.wav", "Device_Keyboard/01_Plastic/plastic_alpha_R2.wav", "Device_Keyboard/01_Plastic/plastic_alpha_R3.wav",
            "Device_Keyboard/01_Plastic/plastic_mod_esc.wav", "Device_Keyboard/01_Plastic/plastic_mod_space_2.wav", "Device_Keyboard/01_Plastic/plastic_mod_space.wav",
            "Device_Keyboard/01_Plastic/plastic_mod_shift.wav", "Device_Keyboard/01_Plastic/plastic_mod_shift_hold.wav",
            "Device_Keyboard/01_Plastic/plastic_mod_ctrl.wav", "Device_Keyboard/01_Plastic/plastic_mod_ctrl_hold.wav", "Device_Keyboard/01_Plastic/plastic_mod_ctrl_release.wav",
            "Device_Mouse/01_Plastic/plastic_left.wav", "Device_Mouse/01_Plastic/plastic_left_hold.wav", "Device_Mouse/01_Plastic/plastic_left_release.wav",
            "Device_Mouse/01_Plastic/plastic_right.wav", "Device_Mouse/01_Plastic/plastic_right_release.wav",
        ])
    }

    fn plain_settings(c: &SoundCatalog) -> AudioSettings {
        AudioSettings { volume: 100.0, keyboard_volume: 100.0, mouse_volume: 100.0, tablet_volume: 100.0, ..AudioSettings::defaults_for(c) }
    }

    fn play(c: &SoundCatalog, s: &AudioSettings, room: &mut RoomState, who: Who, kind: i64, velocity: f64) -> PlayOutcome {
        let env = SoundEnv { catalog: c, settings: s, sleeping: false };
        plan_sound(&env, room, &mut XorShift64(11), who, kind, velocity)
    }

    fn url_of(outcome: PlayOutcome) -> String {
        match outcome {
            PlayOutcome::Play(plan) => plan.url,
            PlayOutcome::Skip(reason) => panic!("skipped: {reason:?}"),
        }
    }

    #[test]
    fn gain_formula_and_clamp() {
        let c = full_pack_catalog();
        let mut room = room_with(0, vec![mem(0, None), mem(1, None)]);
        let mut s = plain_settings(&c);
        s.volume = 50.0;
        s.mouse_volume = 80.0;
        s.keyboard_volume = 40.0;
        let gain = |o: PlayOutcome| match o { PlayOutcome::Play(p) => p.gain, other => panic!("{other:?}") };
        let expected = 50.0 / 100.0 * 80.0 / 100.0 * 1.0 * (128.0 / 255.0);
        assert_eq!(gain(play(&c, &s, &mut room, Who::Local, 0, 128.0)), expected);
        // 키보드 장치 음량, 다른 사람 음량
        assert_eq!(gain(play(&c, &s, &mut room, Who::Local, 44, 255.0)), 50.0 / 100.0 * 40.0 / 100.0 * 1.0 * 1.0);
        room.set_user_volume(1, 50.0);
        assert_eq!(gain(play(&c, &s, &mut room, Who::Slot(1), 0, 255.0)), 50.0 / 100.0 * 80.0 / 100.0 * 0.5 * 1.0);
        // 내 소리는 내 사용자 음량을 쓰지 않는다
        room.set_user_volume(0, 10.0);
        assert_eq!(gain(play(&c, &s, &mut room, Who::Local, 0, 255.0)), 50.0 / 100.0 * 80.0 / 100.0);
        // 음량 0이면 0, 100%를 넘기면 1로 자른다
        s.volume = 0.0;
        assert_eq!(gain(play(&c, &s, &mut room, Who::Local, 0, 255.0)), 0.0);
        s.volume = 500.0;
        assert_eq!(gain(play(&c, &s, &mut room, Who::Local, 0, 255.0)), 1.0);
        // 목록에 없는 슬롯은 사용자 음량 100%
        s.volume = 50.0;
        assert_eq!(gain(play(&c, &s, &mut room, Who::Slot(9), 0, 255.0)), 50.0 / 100.0 * 80.0 / 100.0);
    }

    #[test]
    fn placement_in_plan() {
        let c = full_pack_catalog();
        let mut room = room_with(0, vec![mem(0, None), mem(1, None)]);
        room.seats.insert(1, 3);
        let s = plain_settings(&c);
        let PlayOutcome::Play(local) = play(&c, &s, &mut room, Who::Local, 0, 255.0) else { panic!() };
        assert_eq!(local.placement, Some(crate::room::local_placement(&s.spatial())));
        let PlayOutcome::Play(other) = play(&c, &s, &mut room, Who::Slot(1), 0, 255.0) else { panic!() };
        let p = other.placement.unwrap();
        assert!((p.left - 40.0 / 60.0).abs() < 1e-12 && p.right == 1.0 && p.azimuth == 1.0 && p.depth == 0.0 && p.spread == 1.0 && p.eq);
        // 자리가 없고 목록에도 없는 슬롯: 위치 없음
        let PlayOutcome::Play(unknown) = play(&c, &s, &mut room, Who::Slot(9), 0, 255.0) else { panic!() };
        assert_eq!(unknown.placement, None);
        assert_eq!(serde_json::to_value(unknown.args()).unwrap().as_object().unwrap().len(), 2);
    }

    #[test]
    fn eq_cutoff_values() {
        assert_eq!(eq_cutoff_hz(0.0), 18_000.0);
        assert!((eq_cutoff_hz(1.0) - 5_500.0).abs() < 1e-9);
        assert!((eq_cutoff_hz(0.5) - (18_000.0f64 * 5_500.0).sqrt()).abs() < 1e-6);
    }

    #[test]
    fn variants_and_escape_alias() {
        let c = full_pack_catalog();
        let mut room = room_with(0, vec![mem(0, None)]);
        let s = plain_settings(&c);
        // mod_space(44)는 plastic_mod_space와 plastic_mod_space_2 중 하나
        let urls: std::collections::BTreeSet<String> = (0..20)
            .map(|seed| {
                let env = SoundEnv { catalog: &c, settings: &s, sleeping: false };
                url_of(plan_sound(&env, &mut room, &mut XorShift64(seed + 1), Who::Local, 44, 255.0))
            })
            .collect();
        assert_eq!(urls.into_iter().collect::<Vec<_>>(), ["snd:Device_Keyboard/01_Plastic/plastic_mod_space.wav", "snd:Device_Keyboard/01_Plastic/plastic_mod_space_2.wav"]);
        // mod_escape(23) -> plastic_mod_esc
        assert_eq!(url_of(play(&c, &s, &mut room, Who::Local, 23, 255.0)), "snd:Device_Keyboard/01_Plastic/plastic_mod_esc.wav");
        // 모르는 번호
        assert_eq!(play(&c, &s, &mut room, Who::Local, 6, 255.0), PlayOutcome::Skip(SkipReason::UnknownKind));
    }

    #[test]
    fn hold_release_pairing() {
        let c = full_pack_catalog();
        let mut room = room_with(0, vec![mem(0, None)]);
        let s = plain_settings(&c);
        // left: 일반+hold+release 모두 있음 -> hold(11)와 release(8)는 자기 소리
        assert!(url_of(play(&c, &s, &mut room, Who::Local, 11, 255.0)).ends_with("plastic_left_hold.wav"));
        assert!(url_of(play(&c, &s, &mut room, Who::Local, 8, 255.0)).ends_with("plastic_left_release.wav"));
        // right: hold가 없어 쌍이 아님 -> release(10)는 소리 없음, hold(13)는 일반 소리로 대체
        assert_eq!(play(&c, &s, &mut room, Who::Local, 10, 255.0), PlayOutcome::Skip(SkipReason::UnpairedRelease));
        let PlayOutcome::Play(plan) = play(&c, &s, &mut room, Who::Local, 13, 255.0) else { panic!() };
        assert!(plan.url.ends_with("plastic_right.wav"));
        assert_eq!(plan.notes, ["hold/release pair incomplete; using base sound: right_hold -> right"]);
        // mod_shift: hold만 있고 release 없음 -> hold(19)가 일반 소리로 대체 (hold 파일이 있어도 JS는 그렇게 한다)
        assert!(url_of(play(&c, &s, &mut room, Who::Local, 19, 255.0)).ends_with("plastic_mod_shift.wav"));
        assert_eq!(play(&c, &s, &mut room, Who::Local, 46, 255.0), PlayOutcome::Skip(SkipReason::UnpairedRelease));
        // 쌍이 완전한 ctrl
        assert!(url_of(play(&c, &s, &mut room, Who::Local, 20, 255.0)).ends_with("plastic_mod_ctrl_hold.wav"));
    }

    #[test]
    fn alpha_rows_fall_back_to_other_rows() {
        // R4 파일은 없다 -> R1~R3 중 하나로 대체
        let c = full_pack_catalog();
        let mut room = room_with(0, vec![mem(0, None)]);
        let s = plain_settings(&c);
        let PlayOutcome::Play(plan) = play(&c, &s, &mut room, Who::Local, 43, 255.0) else { panic!() };
        assert!(plan.name.starts_with("alpha_R") && plan.name != "alpha_R4");
        assert_eq!(plan.notes.len(), 1);
        // alpha_fallback(49)은 처음부터 대체 경로
        let PlayOutcome::Play(plan) = play(&c, &s, &mut room, Who::Local, 49, 255.0) else { panic!() };
        assert!(["alpha_R1", "alpha_R2", "alpha_R3"].contains(&plan.name.as_str()));
        // R1이 없는 팩에서 R1을 누르면 자기 자신(R1)은 후보에서 빠진다
        let c2 = mini(&["Device_Keyboard/01_Plastic/plastic_alpha_R2.wav"]);
        let s2 = plain_settings(&c2);
        let PlayOutcome::Play(plan) = play(&c2, &s2, &mut room, Who::Local, 40, 255.0) else { panic!() };
        assert_eq!(plan.name, "alpha_R2");
    }

    #[test]
    fn alpha_r4_fallback_drops_last_row_js_bug() {
        // 파일이 R3만 있다. R4 -> JS는 splice(-1,1)로 섞인 목록의 마지막을 지우므로, R3가 마지막에 오는 섞기에서는 소리가 없다.
        let c = mini(&["Device_Keyboard/01_Plastic/plastic_alpha_R3.wav"]);
        let s = plain_settings(&c);
        let mut room = room_with(0, vec![mem(0, None)]);
        let (mut played, mut silent) = (0, 0);
        for seed in 1..200u64 {
            let env = SoundEnv { catalog: &c, settings: &s, sleeping: false };
            match plan_sound(&env, &mut room, &mut XorShift64(seed), Who::Local, 43, 255.0) {
                PlayOutcome::Play(_) => played += 1,
                PlayOutcome::Skip(SkipReason::Missing { .. }) => silent += 1,
                other => panic!("{other:?}"),
            }
        }
        assert!(played > 0 && silent > 0, "R3가 마지막에 섞이면 지워져 소리가 안 난다: played={played} silent={silent}");
        // R1~R3를 누르는 경우는 자기 자신만 빠지므로 R3 파일이 있으면 R1을 눌러도 항상 난다
        for seed in 1..50u64 {
            let env = SoundEnv { catalog: &c, settings: &s, sleeping: false };
            assert!(matches!(plan_sound(&env, &mut room, &mut XorShift64(seed), Who::Local, 40, 255.0), PlayOutcome::Play(_)));
        }
    }

    #[test]
    fn pack_choice_rules() {
        let c = SoundCatalog::build([
            ("Device_Mouse/01_Plastic/pack.json", Some(br#"{}"#.as_slice())),
            ("Device_Mouse/02_Metal/pack.json", Some(br#"{}"#.as_slice())),
            ("Device_Keyboard/01_Plastic/pack.json", Some(br#"{}"#.as_slice())),
            ("Device_Mouse/01_Plastic/plastic_left.wav", None),
            ("Device_Mouse/02_Metal/metal_left.wav", None),
            ("Device_Keyboard/01_Plastic/plastic_alpha_R1.wav", None),
        ])
        .unwrap();
        let mut s = plain_settings(&c);
        let mut room = room_with(0, vec![mem(0, None), { let mut m = mem(1, None); m.mouse = Some("metal".into()); m }, { let mut m = mem(2, None); m.mouse = Some("ghost".into()); m }, mem(3, None)]);
        // 남의 소리는 그 사람이 고른 팩, 모르면 기본 팩, 없는 팩이면 소리 없음(백엔드와 다르다)
        assert!(url_of(play(&c, &s, &mut room, Who::Slot(1), 0, 255.0)).contains("Device_Mouse/02_Metal/metal_left"));
        assert!(url_of(play(&c, &s, &mut room, Who::Slot(3), 0, 255.0)).contains("Device_Mouse/01_Plastic/plastic_left"));
        let ghost = play(&c, &s, &mut room, Who::Slot(2), 0, 255.0);
        assert!(matches!(&ghost, PlayOutcome::Skip(SkipReason::Missing { pack, directory, .. }) if pack == "ghost" && directory == "/sounds/Device_Mouse/__missing_pack__/"));
        assert!(matches!(ghost, PlayOutcome::Skip(ref r) if r.log_line().unwrap().starts_with("sound missing: category=Mouse, pack=ghost, kind=left")));
        // othersUseMySounds면 남의 소리도 내 팩
        s.others_use_my_sounds = true;
        s.mouse_sound = "metal".into();
        assert!(url_of(play(&c, &s, &mut room, Who::Slot(3), 0, 255.0)).contains("Device_Mouse/02_Metal/metal_left"));
        // 저장된 내 팩이 사라졌다면 시작할 때 고친다
        s.mouse_sound = "gone".into();
        assert!(s.correct_packs(&c));
        assert_eq!(s.mouse_sound, "plastic");
    }

    #[test]
    fn mute_on_idle_blocks_input_sounds() {
        let c = full_pack_catalog();
        let mut room = room_with(0, vec![mem(0, None)]);
        let s = AudioSettings { mute_on_idle: true, ..plain_settings(&c) };
        let env = SoundEnv { catalog: &c, settings: &s, sleeping: true };
        assert_eq!(plan_sound(&env, &mut room, &mut XorShift64(1), Who::Local, 0, 255.0), PlayOutcome::Skip(SkipReason::MutedOnIdle));
        let awake = SoundEnv { sleeping: false, ..env };
        assert!(matches!(plan_sound(&awake, &mut room, &mut XorShift64(1), Who::Local, 0, 255.0), PlayOutcome::Play(_)));
    }

    #[test]
    fn notification_and_system_plans() {
        let c = real_catalog();
        let mut s = AudioSettings { volume: 40.0, ..AudioSettings::defaults_for(&c) };
        let plan = plan_notification(&env_of(&c, &s, false), "cloud_chat", false).unwrap();
        assert_eq!((plan.url.as_str(), plan.gain, plan.placement), ("snd:Notifications/01_cloud_chat.wav", 0.4, None));
        assert!(plan_notification(&env_of(&c, &s, false), "missing", false).is_none());
        s.notification_sounds.insert("cloud_chat".into(), false);
        assert!(plan_notification(&env_of(&c, &s, false), "cloud_chat", false).is_none());
        assert!(plan_notification(&env_of(&c, &s, false), "cloud_chat", true).is_some(), "미리 듣기는 개별 끔을 무시");
        s.notification_sounds.clear();
        s.mute_on_idle = true;
        assert!(plan_notification(&env_of(&c, &s, true), "cloud_enter", false).is_none());
        assert!(plan_notification(&env_of(&c, &s, true), "cloud_enter", true).is_some());
        s.mute_on_idle = false;
        s.mute_others = true;
        assert!(plan_notification(&env_of(&c, &s, false), "cloud_enter", false).is_some(), "음소거만으로는 알림음을 끄지 않는다");
        s.mute_notifications_on_mute = true;
        assert!(plan_notification(&env_of(&c, &s, false), "cloud_enter", false).is_none());
        // 음량 0이면 미리 듣기도 없다
        s.volume = 0.0;
        assert!(plan_notification(&env_of(&c, &s, false), "cloud_enter", true).is_none());
        // 안내음은 음소거 설정과 무관
        s.volume = 150.0;
        let sys = plan_system_sound(&env_of(&c, &s, true), "mute").unwrap();
        assert_eq!((sys.url.as_str(), sys.gain), ("snd:System/mute.wav", 1.0));
        s.volume = 0.0;
        assert!(plan_system_sound(&env_of(&c, &s, false), "mute").is_none());
        assert!(plan_system_sound(&env_of(&c, &s, false), "missing").is_none());
    }

    // ---- 받은 소리 이벤트 ----

    #[test]
    fn receive_events_table() {
        let c = full_pack_catalog();
        let mut room = room_with(2, vec![mem(1, None), mem(2, None), mem(3, None)]);
        room.set_user_volume(3, 0.0);
        let s = plain_settings(&c);
        // 슬롯1(남), 슬롯2(나), 슬롯3(음소거), 슬롯9(목록에 없음); 마지막 2바이트는 버린다
        let data = [1, 0, 200, 2, 0, 200, 3, 0, 200, 9, 3, 7, 5, 5];
        let events = receive_sound_events(&data, false, &room, &s, false);
        let summary: Vec<_> = events.iter().map(|e| (e.slot, e.flash, e.play)).collect();
        assert_eq!(summary, [(1, true, Some(Who::Slot(1))), (2, true, None), (3, false, None), (9, true, Some(Who::Slot(9)))]);
        assert_eq!((events[3].kind, events[3].velocity), (3, 7));
        // 내 소리 듣기를 켜면 Local
        let listen = AudioSettings { listen_self: true, ..s.clone() };
        let events = receive_sound_events(&[2, 1, 99], false, &room, &listen, false);
        assert_eq!(events[0].play, Some(Who::Local));
        // 음소거(muteOthers)면 남의 소리도 내 소리도 없지만 표시는 켠다
        let muted = AudioSettings { mute_others: true, listen_self: true, ..s.clone() };
        let events = receive_sound_events(&[1, 0, 1, 2, 0, 1], false, &room, &muted, false);
        assert!(events.iter().all(|e| e.flash && e.play.is_none()));
        // 이미 백엔드가 재생했다
        let events = receive_sound_events(&[1, 0, 1], true, &room, &s, false);
        assert!(events[0].flash && events[0].play.is_none());
        // 자리비움 + 자리비움이면 소리 끄기
        let idle = AudioSettings { mute_on_idle: true, ..s.clone() };
        assert!(receive_sound_events(&[1, 0, 1], false, &room, &idle, true)[0].play.is_none());
        assert!(receive_sound_events(&[1, 0, 1], false, &room, &idle, false)[0].play.is_some());
        assert!(receive_sound_events(&[], false, &room, &s, false).is_empty());
        assert!(receive_sound_events(&[1, 2], false, &room, &s, false).is_empty());
    }

    #[test]
    fn local_input_gate() {
        let s = AudioSettings { listen_self: true, ..AudioSettings::default() };
        let mut gate = InputGate::default();
        let p = gate.on_input(&s, true, true, false, false, 1000);
        assert_eq!(p, LocalInputPlan { play_local: true, flash_self: true, send_binary: true });
        // 100ms 안에는 소리만, 표시와 전송은 건너뛴다
        let p = gate.on_input(&s, true, true, false, false, 1099);
        assert_eq!(p, LocalInputPlan { play_local: true, flash_self: false, send_binary: false });
        let p = gate.on_input(&s, true, true, true, true, 1100);
        assert_eq!(p, LocalInputPlan { play_local: false, flash_self: true, send_binary: false });
        // 연결이 없으면 소리만
        let p = gate.on_input(&s, false, false, false, false, 5000);
        assert_eq!(p, LocalInputPlan { play_local: true, flash_self: false, send_binary: false });
        // 연결만 되고 입장 전이면 표시 없이 전송
        let p = gate.on_input(&AudioSettings::default(), true, false, false, false, 6000);
        assert_eq!(p, LocalInputPlan { play_local: false, flash_self: false, send_binary: true });
        let muted = AudioSettings { listen_self: true, mute_others: true, ..AudioSettings::default() };
        assert!(!InputGate::default().on_input(&muted, true, true, false, false, 100).play_local);
        assert_eq!((local_velocity(None), local_velocity(Some(0)), local_velocity(Some(9))), (255, 255, 9));
    }
}
