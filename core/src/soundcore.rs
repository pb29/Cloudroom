// 입력 소리를 WebView(JS)를 거치지 않고 Rust에서 바로 고르고 재생한다.
//
// 예전에는 `입력 감지(Rust) → JS(소리 파일 고르기) → Rust(재생)`을 거쳤고, WebView가 느려지면 입력 소리가 몰려서 나왔다.
// 이제는 JS가 소리 목록(카탈로그)과 현재 상태(소리 팩, 음량, 참가자 목록)를 Rust에 미리 알려 두고,
// 입력이 들어오면 Rust가 파일 고르기, 음량/위치 계산, 재생, 서버로 보내기까지 직접 한다.
// 카탈로그나 상태가 아직 없으면(예: 시작 직후) 이벤트에 그 사실을 표시해서 JS가 예전 방식으로 처리한다.
use crate::{audio::AudioEngine, mixer::Placement};
use serde::Deserialize;
use std::{
    collections::HashMap,
    sync::{atomic::{AtomicBool, Ordering}, mpsc, Mutex, Once, OnceLock},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use crate::shim::AppHandle;

const SEAT_X: [f32; 4] = [-1.0, -1.0 / 3.0, 1.0 / 3.0, 1.0];
// 서버로 보내는 입력은 이 간격보다 촘촘하게 보내지 않는다.
const SEND_INTERVAL: Duration = Duration::from_millis(100);
/// 맥의 휠은 이보다 자주 보내지 않는다. 트랙패드를 오래 밀어도 서버의 입력 폭주 차단(초당 8회)에 걸리지 않게 한다.
const WHEEL_SEND_INTERVAL: Duration = Duration::from_millis(if cfg!(target_os = "macos") { 150 } else { 100 });

#[derive(Deserialize, Clone, Default)]
pub struct CatalogFile {
    /// 소스 기준 경로. 예: ../resources/sounds/Device_Keyboard/01_Plastic/plastic_left.wav
    pub path: String,
    /// 재생용 주소. 예: snd:Device_Keyboard/01_Plastic/plastic_left.wav (옛 클라이언트는 /assets/plastic_left-BvX7Mx51.wav 꼴이었다)
    pub url: String,
}

#[derive(Deserialize, Clone, Default)]
pub struct CatalogPack {
    pub id: String,
    pub folder: String,
}

#[derive(Deserialize, Clone, Default)]
pub struct CatalogInput {
    pub files: Vec<CatalogFile>,
    /// "Key", "Mouse", "Pen" 별 소리 팩 목록
    pub packs: HashMap<String, Vec<CatalogPack>>,
    /// 소리 팩이 없을 때 쓰는 기본 팩. 카테고리별.
    pub defaults: HashMap<String, String>,
    /// 알림음(구름 입장, 채팅 등)의 id별 재생용 주소
    #[serde(default)]
    pub notifications: HashMap<String, String>,
}

#[derive(Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct MemberSound {
    pub slot: i64,
    pub key: Option<String>,
    pub mouse: Option<String>,
    pub pen: Option<String>,
    /// 이 사용자의 소리 음량(0~100)
    pub volume: f32,
    pub seat: Option<u32>,
}

#[derive(Deserialize, Clone, Default)]
#[serde(rename_all = "camelCase")]
pub struct SoundState {
    pub my_slot: i64,
    pub listen_self: bool,
    pub others_use_my_sounds: bool,
    pub spatial_audio: bool,
    pub channel_balance_enabled: bool,
    pub channel_balance: f32,
    pub volume: f32,
    pub keyboard_volume: f32,
    pub mouse_volume: f32,
    pub tablet_volume: f32,
    pub keyboard_sound: String,
    pub mouse_sound: String,
    pub tablet_sound: String,
    /// 구름에 들어와 있는지. 자리비움은 구름에 있을 때만 판단한다.
    #[serde(default)]
    pub joined: bool,
    /// 이 시간(분) 동안 입력이 없으면 자리비움으로 본다.
    #[serde(default = "default_idle_minutes")]
    pub idle_minutes: u32,
    #[serde(default)]
    pub members: Vec<MemberSound>,
    /// 알림음별 켜짐 여부. 적혀 있지 않으면 켜져 있다.
    #[serde(default)]
    pub notification_sounds: HashMap<String, bool>,
    /// 서버 주소. 서버 연결 확인과 업데이트 확인에 쓴다.
    #[serde(default)]
    pub server_url: String,
    /// 내가 고른 이모지(16진 코드). 자리비움일 때는 잠자는 이모지로 바꿔서 서버에 알린다.
    #[serde(default)]
    pub emoji: String,
    /// 다른 참가자의 입력 소리를 모두 끈다.
    #[serde(default)]
    pub mute_others: bool,
    /// 자리비움 상태일 때 모든 사운드를 음소거한다.
    #[serde(default)]
    pub mute_on_idle: bool,
    /// 음소거(다른 참가자 소리 끄기) 중에는 알림 소리도 끈다.
    #[serde(default)]
    pub mute_notifications: bool,
}

fn default_idle_minutes() -> u32 { 30 }

/// 자리비움 판단. 마지막 입력 시각을 기준으로 입력이 없으면 자리비움, 입력이 오면 바로 돌아온다.
#[derive(Default)]
struct Idle {
    last_input: Option<Instant>,
    sleeping: bool,
    joined: bool,
    after: Duration,
}

impl Idle {
    fn set(&mut self, joined: bool, minutes: u32, now: Instant) {
        // 구름에 들어온 순간부터 센다.
        if joined && !self.joined { self.last_input = Some(now); }
        if !joined { self.sleeping = false; }
        self.joined = joined;
        self.after = Duration::from_secs(minutes.max(1) as u64 * 60);
    }
    /// 입력이 들어왔다. 자리비움에서 돌아왔으면 true.
    fn input(&mut self, now: Instant) -> bool {
        self.last_input = Some(now);
        std::mem::replace(&mut self.sleeping, false)
    }
    /// 시간이 지났다. 새로 자리비움이 되었으면 true.
    fn tick(&mut self, now: Instant) -> bool {
        let idle = self.joined && !self.sleeping && self.last_input.is_some_and(|last| now.duration_since(last) >= self.after);
        if idle { self.sleeping = true; }
        idle
    }
}

struct PreparedFile {
    /// 소문자로 바꾸고 `\`를 `/`로 바꾼 전체 경로
    path: String,
    /// 소문자 파일 이름
    file: String,
    url: String,
}

struct Prepared {
    files: Vec<PreparedFile>,
    packs: HashMap<String, Vec<CatalogPack>>,
    defaults: HashMap<String, String>,
    notifications: HashMap<String, String>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Who {
    Local,
    Slot(i64),
}

#[derive(Debug, PartialEq)]
struct Picked {
    url: String,
    name: String,
}

struct Core {
    catalog: Option<Prepared>,
    state: Option<SoundState>,
    last_sent: Option<Instant>,
    rng: u64,
    idle: Idle,
    roster: Roster,
}

static CORE: Mutex<Core> = Mutex::new(Core {
    catalog: None,
    state: None,
    last_sent: None,
    rng: 0,
    idle: Idle { last_input: None, sleeping: false, joined: false, after: Duration::from_secs(30 * 60) },
    roster: Roster { me: None, members: Vec::new() },
});

/// 서버 메시지에서 읽은 참가자. 입장 알림음과 채팅 알림음을 정하는 데 쓴다.
#[derive(Clone, Debug, PartialEq)]
struct RosterMember {
    slot: i64,
    key: String,
    uid: Option<String>,
    reconnected: bool,
}

#[derive(Default)]
struct Roster {
    me: Option<i64>,
    members: Vec<RosterMember>,
}

fn roster_members(value: &serde_json::Value) -> Vec<RosterMember> {
    value
        .get("members")
        .and_then(|members| members.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|member| {
                    let slot = member.get("slot")?.as_i64()?;
                    let cid = member.get("cid").and_then(|cid| cid.as_str()).filter(|cid| !cid.is_empty());
                    Some(RosterMember {
                        slot,
                        key: cid.map(str::to_owned).unwrap_or_else(|| format!("slot-{slot}")),
                        uid: member.get("uid").and_then(|uid| uid.as_str()).filter(|uid| !uid.is_empty()).map(str::to_owned),
                        reconnected: member.get("reconnected").and_then(|flag| flag.as_bool()).unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

// 음소거는 사용자 음량이 0%인 것이다.
fn member_muted(state: &SoundState, member: &RosterMember) -> bool {
    state.members.iter().any(|sound| sound.slot == member.slot && sound.volume <= 0.0)
}

/// 알리지 않을 채팅인지: 내가 보냈거나 음소거한 사용자가 보낸 것이다.
fn chat_is_silent(core: &Core, chat: &serde_json::Value) -> bool {
    let Some(slot) = chat.get("slot").and_then(|slot| slot.as_i64()) else { return false };
    let state = core.state.as_ref();
    let mine = Some(slot) == core.roster.me.or(state.map(|state| state.my_slot));
    mine || state.is_some_and(|state| core.roster.members.iter().find(|member| member.slot == slot).is_some_and(|member| member_muted(state, member)))
}

/// 새로 들어온 참가자가 있는지. 내가 아니고, 다시 연결한 것이 아니고, 이전에 없었고, 음소거하지 않은 사용자만 센다.
fn someone_entered(previous: &[RosterMember], next: &[RosterMember], me: Option<i64>, state: &SoundState) -> bool {
    if previous.is_empty() {
        return false;
    }
    next.iter().any(|member| Some(member.slot) != me && !member.reconnected && !previous.iter().any(|old| old.key == member.key) && !member_muted(state, member))
}
static IDLE_TIMER: Once = Once::new();
static JOBS: OnceLock<mpsc::Sender<Job>> = OnceLock::new();

enum Job {
    Local { app: AppHandle, kind: u8, velocity: u8, listen: bool },
    Remote { app: AppHandle, events: Vec<(u8, u8, u8)> },
    Motion { app: AppHandle, slot: i64, velocities: Vec<[f32; 2]> },
    Notify { app: AppHandle, id: &'static str },
}

/// 로컬 입력을 처리한 결과. JS가 같은 일을 또 하지 않도록 이벤트에 실어 보낸다.
#[derive(Clone, Copy, Default)]
pub struct LocalFlags {
    /// 소리 재생을 맡았거나 재생할 필요가 없다. (JS는 소리를 내지 않는다)
    pub sound_done: bool,
    /// 서버로 보내는 일을 맡았다. (JS는 보내지 않는다)
    pub send_done: bool,
}

/// 긋기 시작, 긋는 중(0.3초마다), 긋기 끝.
pub(crate) const PEN_STROKE: u8 = 33;
pub(crate) const PEN_STROKE_ON: u8 = 34;
pub(crate) const PEN_STROKE_END: u8 = 35;

fn kind_name(kind: u8) -> Option<&'static str> {
    Some(match kind {
        0 => "left", 1 => "middle", 2 => "wheel", 3 => "right", 4 => "side_back", 5 => "side_forward",
        8 => "left_release", 9 => "middle_release", 10 => "right_release",
        11 => "left_hold", 12 => "middle_hold", 13 => "right_hold",
        16 => "key_normal", 17 => "mod_tab", 18 => "mod_caps", 19 => "mod_shift_hold", 20 => "mod_ctrl_hold", 21 => "mod_alt_hold",
        22 => "mod_enter", 23 => "mod_escape", 24 => "mod_shift", 25 => "mod_ctrl", 26 => "mod_alt",
        32 => "pen_tap", PEN_STROKE | PEN_STROKE_ON => "pen_stroke",
        40 => "alpha_R1", 41 => "alpha_R2", 42 => "alpha_R3", 43 => "alpha_R4", 44 => "mod_space", 45 => "mod_backspace",
        46 => "mod_shift_release", 47 => "mod_ctrl_release", 48 => "mod_alt_release",
        49 => "alpha_fallback",
        _ => return None,
    })
}

fn category_of(kind: u8, name: &str) -> &'static str {
    if name == "alpha_fallback" || (40..=49).contains(&kind) { "Key" } else if kind < 16 { "Mouse" } else if kind < 32 { "Key" } else { "Pen" }
}

fn device_folder(category: &str) -> &'static str {
    match category { "Key" => "device_keyboard", "Mouse" => "device_mouse", _ => "device_pen" }
}

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        // xorshift64
        let mut x = if self.0 == 0 { 0x9E37_79B9_7F4A_7C15 } else { self.0 };
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: usize) -> usize {
        if n <= 1 { 0 } else { (self.next() % n as u64) as usize }
    }
}

fn prepare(input: CatalogInput) -> Prepared {
    let files = input
        .files
        .into_iter()
        .map(|file| {
            let path = file.path.replace('\\', "/").to_lowercase();
            let name = path.rsplit('/').next().unwrap_or("").to_owned();
            PreparedFile { path, file: name, url: file.url }
        })
        .collect();
    Prepared { files, packs: input.packs, defaults: input.defaults, notifications: input.notifications }
}

// 파일 이름이 `<stem>.wav` 이거나 `<stem>_<숫자>.wav`(같은 소리의 여러 변형)이면 맞는 파일이다.
fn stem_matches(file: &str, stem: &str) -> bool {
    let Some(base) = file.strip_suffix(".wav") else { return false };
    if base == stem { return true; }
    base.strip_prefix(stem).and_then(|rest| rest.strip_prefix('_')).is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()))
}

fn matches<'a>(dir_files: &[&'a PreparedFile], stem: &str) -> Vec<&'a PreparedFile> {
    let stem = stem.to_lowercase();
    dir_files.iter().copied().filter(|file| stem_matches(&file.file, &stem)).collect()
}

fn member_pack(member: Option<&MemberSound>, category: &str) -> Option<String> {
    let member = member?;
    let value = match category { "Mouse" => &member.mouse, "Key" => &member.key, _ => &member.pen };
    value.clone().filter(|pack| !pack.is_empty())
}

/// 이 입력에 쓸 소리 파일을 고른다. (예전 JS의 playSound 선택 규칙과 같다)
fn select(catalog: &Prepared, state: &SoundState, who: Who, kind: u8, rng: &mut Rng) -> Option<Picked> {
    let mut name = kind_name(kind)?.to_owned();
    let category = category_of(kind, &name);
    let local = who == Who::Local;
    let pack = if local || state.others_use_my_sounds {
        match category { "Mouse" => state.mouse_sound.clone(), "Key" => state.keyboard_sound.clone(), _ => state.tablet_sound.clone() }
    } else {
        let member = match who { Who::Slot(slot) => state.members.iter().find(|member| member.slot == slot), Who::Local => None };
        member_pack(member, category).unwrap_or_else(|| catalog.defaults.get(category).cloned().unwrap_or_default())
    };
    // 없는 팩(예전에 쓰던 팩 이름 등)이면 카테고리의 기본 팩으로 대신한다.
    let find_pack = |id: &str| catalog.packs.get(category).and_then(|packs| packs.iter().find(|candidate| candidate.id == id));
    let pack = if find_pack(&pack).is_some() { pack } else { catalog.defaults.get(category).cloned().unwrap_or(pack) };
    let directory = match find_pack(&pack) {
        Some(info) => format!("/sounds/{}/{}/", device_folder(category), info.folder.to_lowercase()),
        None => format!("/sounds/{}/__missing_pack__/", device_folder(category)),
    };
    let dir_files: Vec<&PreparedFile> = catalog.files.iter().filter(|file| file.path.contains(&directory)).collect();
    let mut found = if name == "alpha_fallback" { Vec::new() } else { matches(&dir_files, &format!("{pack}_{name}")) };
    if found.is_empty() && name == "mod_escape" {
        found = matches(&dir_files, &format!("{pack}_mod_esc"));
    }
    if name.ends_with("_hold") || name.ends_with("_release") {
        let base = name.trim_end_matches("_hold").trim_end_matches("_release").to_owned();
        let has_hold = !matches(&dir_files, &format!("{pack}_{base}_hold")).is_empty();
        let has_release = !matches(&dir_files, &format!("{pack}_{base}_release")).is_empty();
        if !has_hold || !has_release {
            // 누르고 뗄 때 소리가 한 쌍으로 갖춰지지 않은 팩은 뗄 때 소리를 내지 않고, 누를 때 기본 소리를 쓴다.
            if name.ends_with("_release") { return None; }
            found = matches(&dir_files, &format!("{pack}_{base}"));
        }
    }
    let is_alpha_row = matches!(name.as_str(), "alpha_R1" | "alpha_R2" | "alpha_R3" | "alpha_R4");
    if found.is_empty() && (name == "alpha_fallback" || is_alpha_row) {
        let mut rows = vec!["alpha_R1", "alpha_R2", "alpha_R3"];
        for index in (1..rows.len()).rev() {
            rows.swap(index, rng.below(index + 1));
        }
        if name != "alpha_fallback"
            && let Some(position) = rows.iter().position(|row| *row == name) { rows.remove(position); }
        for row in rows {
            let candidates = matches(&dir_files, &format!("{pack}_{row}"));
            if !candidates.is_empty() {
                found = candidates;
                name = row.to_owned();
                break;
            }
        }
    }
    if found.is_empty() { return None; }
    let chosen = rng.below(found.len());
    Some(Picked { url: found[chosen].url.clone(), name })
}

fn gain_for(state: &SoundState, who: Who, kind: u8, velocity: u8) -> f32 {
    let name = kind_name(kind).unwrap_or("");
    let device = match category_of(kind, name) { "Key" => state.keyboard_volume, "Mouse" => state.mouse_volume, _ => state.tablet_volume };
    let sender = match who {
        Who::Local => 1.0,
        Who::Slot(slot) => state.members.iter().find(|member| member.slot == slot).map(|member| member.volume / 100.0).unwrap_or(1.0),
    };
    (state.volume / 100.0 * device / 100.0 * sender * (velocity as f32 / 255.0)).clamp(0.0, 1.0)
}

fn placement_for(state: &SoundState, who: Who) -> Option<Placement> {
    let slot = match who {
        Who::Local => return Some(Placement { left: 1.0, right: 1.0, azimuth: 0.0, depth: 0.3, spread: 0.3, eq: state.spatial_audio }),
        Who::Slot(slot) => slot,
    };
    let seat = state.members.iter().find(|member| member.slot == slot)?.seat?;
    let x = SEAT_X[(seat % 4) as usize];
    let depth = (seat / 4) as f32 / 3.0;
    let (mut left, mut right) = (1.0f32, 1.0f32);
    if state.channel_balance_enabled {
        let balance = if state.channel_balance > 0.0 { state.channel_balance.clamp(55.0, 90.0) } else { 60.0 };
        let far = (100.0 - balance) / balance;
        let strength = if x.abs() > 0.5 { 1.0 } else { 0.5 };
        let far_gain = 1.0 - strength * (1.0 - far);
        if x < 0.0 { right = far_gain } else { left = far_gain }
    }
    Some(Placement { left, right, azimuth: if state.channel_balance_enabled { x } else { 0.0 }, depth, spread: x.abs(), eq: state.spatial_audio })
}

fn seed() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(1) | 1
}

fn play(app: &AppHandle, who: Who, kind: u8, velocity: u8) {
    let engine = app.state::<AudioEngine>();
    let owner = match who { Who::Local => -1, Who::Slot(slot) => slot };
    let stroke = matches!(kind, PEN_STROKE | PEN_STROKE_ON);
    if kind == PEN_STROKE_END { return engine.release(owner); }
    if stroke && engine.extend(owner) { return; }
    let (picked, gain, placement) = {
        let Ok(mut core) = CORE.lock() else { return };
        if core.rng == 0 { core.rng = seed(); }
        let (Some(catalog), Some(state)) = (core.catalog.as_ref(), core.state.as_ref()) else { return };
        if state.mute_on_idle && core.idle.sleeping { return; }
        let mut rng = Rng(core.rng);
        let picked = select(catalog, state, who, kind, &mut rng);
        let gain = gain_for(state, who, kind, velocity);
        let placement = placement_for(state, who);
        core.rng = rng.0;
        let Some(picked) = picked else { return };
        (picked, gain, placement)
    };
    let (placement, load) = (placement.unwrap_or_default(), |url: &str| crate::load_sound_bytes(app, url));
    let result = if stroke {
        engine.hold(owner, gain, placement)
    } else {
        engine.play(&picked.url, gain, placement, || load(&picked.url))
    };
    match result {
        Ok(()) => crate::input_log(format!("native sound: kind={}, file={}, gain={gain:.3}", picked.name, picked.url)),
        Err(error) => crate::diagnostic_log(format!("native sound failed: {error}")),
    }
}

fn play_notification(app: &AppHandle, id: &str) {
    let (url, gain) = {
        let Ok(core) = CORE.lock() else { return };
        let (Some(catalog), Some(state)) = (core.catalog.as_ref(), core.state.as_ref()) else { return };
        if state.mute_on_idle && core.idle.sleeping { return; }
        if state.mute_others && state.mute_notifications { return; }
        if state.notification_sounds.get(id) == Some(&false) {
            return;
        }
        let Some(url) = catalog.notifications.get(id).cloned() else { return };
        (url, (state.volume / 100.0).clamp(0.0, 1.0))
    };
    if gain <= 0.0 {
        return;
    }
    let engine = app.state::<AudioEngine>();
    if let Err(error) = engine.play(&url, gain, Placement::default(), || crate::load_sound_bytes(app, &url)) {
        crate::diagnostic_log(format!("notification sound failed: {error}"));
    }
}

fn worker() -> &'static mpsc::Sender<Job> {
    JOBS.get_or_init(|| {
        let (sender, receiver) = mpsc::channel::<Job>();
        let _ = std::thread::Builder::new().name("cloudroom-sound".into()).spawn(move || {
            while let Ok(job) = receiver.recv() {
                match job {
                    Job::Local { app, kind, velocity, listen } => {
                        let as_heard = heard_by_others();
                        if listen && !as_heard { play(&app, Who::Local, kind, velocity); }
                        let sent = send_to_server(&app, kind, velocity);
                        if listen && as_heard && sent { play(&app, Who::Local, kind, velocity); }
                    }
                    Job::Motion { app, slot, velocities } => app.state::<AudioEngine>().guide(slot, &velocities),
                    Job::Notify { app, id } => play_notification(&app, id),
                    Job::Remote { app, events } => {
                        for (slot, kind, velocity) in events {
                            let who = {
                                let Ok(core) = CORE.lock() else { continue };
                                let Some(state) = core.state.as_ref() else { continue };
                                if state.mute_on_idle && core.idle.sleeping { continue; }
                                let member = state.members.iter().find(|member| member.slot == slot as i64);
                                if member.is_some_and(|member| member.volume <= 0.0) { continue; }
                                let mine = slot as i64 == state.my_slot;
                                if state.mute_others || (mine && !state.listen_self) { continue; }
                                if mine { Who::Local } else { Who::Slot(slot as i64) }
                            };
                            play(&app, who, kind, velocity);
                        }
                    }
                }
            }
        });
        sender
    })
}

/// 내 소리를 다른 사람에게 들리는 대로(보내지 않는 입력은 빼고, 긋는 방향은 무작위로) 들려줄지. 저장하지 않는다.
static HEARD_BY_OTHERS: AtomicBool = AtomicBool::new(false);

pub fn heard_by_others() -> bool { HEARD_BY_OTHERS.load(Ordering::Relaxed) }
pub fn set_heard_by_others(on: bool) { HEARD_BY_OTHERS.store(on, Ordering::Relaxed); }

/// 내 입력 소리를 낼지. 구름 밖에서도 켜져 있으면 내고, 음소거 중에는 내지 않는다.
fn hears_self(state: &SoundState) -> bool { state.listen_self && !state.mute_others }

/// 지금 내 입력 소리를 듣고 있는지.
pub fn listening() -> bool {
    CORE.lock().is_ok_and(|core| core.state.as_ref().is_some_and(hears_self))
}

/// 펜 움직임을 그대로 전송할지(설정). 꺼져 있으면 움직임은 이 컴퓨터를 벗어나지 않는다.
pub(crate) static SHARE_PEN_MOTION: AtomicBool = AtomicBool::new(false);
pub(crate) fn shares_pen_motion() -> bool { SHARE_PEN_MOTION.load(Ordering::Relaxed) }

/// 펜 움직임 프레임의 첫 바이트와, 한 프레임에 모아 보내는 움직임 수(0.1초).
const PEN_MOTION: u8 = 36;
const MOTION_BATCH: usize = 4;

/// 긋는 중인 획의 번호(긋지 않으면 None)와 아직 보내지 않은 움직임.
struct Sharing { count: u32, stroke: Option<u32>, waiting: Vec<u8> }
static SHARING: Mutex<Sharing> = Mutex::new(Sharing { count: 0, stroke: None, waiting: Vec::new() });

/// 속도를 두 바이트로 줄인다. 63을 넘는 속도는 소리가 더 달라지지 않으므로 방향만 남기고 줄인다.
fn pack_motion([x, y]: [f32; 2]) -> [u8; 2] {
    let fit = 2.0 * (63.0 / x.hypot(y).max(63.0));
    [x, y].map(|value| (value * fit).round() as i8 as u8)
}

fn unpack_motion(bytes: &[u8]) -> Vec<[f32; 2]> {
    bytes.as_chunks::<2>().0.iter().map(|pair| pair.map(|value| f32::from(value as i8) / 2.0)).collect()
}

fn motion_frame(waiting: &mut Vec<u8>) -> Vec<u8> { std::iter::once(PEN_MOTION).chain(waiting.drain(..)).collect() }

/// 획이 시작되거나 이어지거나 끝났다. 입력과 함께 보낼 움직임 프레임을 돌려준다.
fn share_stroke(app: &AppHandle, kind: u8) -> Option<Vec<u8>> {
    if !matches!(kind, PEN_STROKE | PEN_STROKE_ON | PEN_STROKE_END) { return None; }
    let mut sharing = SHARING.lock().ok()?;
    if kind == PEN_STROKE_END || !shares_pen_motion() {
        sharing.stroke = None;
        let rest = motion_frame(&mut sharing.waiting);
        return (shares_pen_motion() && rest.len() > 1).then_some(rest);
    }
    if sharing.stroke.is_some() { return None; }
    sharing.count = sharing.count.wrapping_add(1);
    let stroke = sharing.count;
    (sharing.stroke, sharing.waiting) = (Some(stroke), pack_motion(crate::mixer::PEN_MOTION.get()).to_vec());
    let app = app.clone();
    crate::shim::async_runtime::spawn(async move {
        let step = Duration::from_secs_f32(crate::mixer::MOTION_STEP);
        let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + step, step);
        let mut news = (crate::mixer::PEN_MOTION.news(), Instant::now());
        loop {
            ticks.tick().await;
            let now = crate::mixer::PEN_MOTION.news();
            if now != news.0 { news = (now, Instant::now()); }
            // 내 소리와 같이, 소식이 끊기면 멈춘 것으로 본다.
            let velocity = if news.1.elapsed() > Duration::from_millis(60) { [0.0; 2] } else { crate::mixer::PEN_MOTION.get() };
            let frame = {
                let Ok(mut sharing) = SHARING.lock() else { return };
                if sharing.stroke != Some(stroke) { return; }
                if !shares_pen_motion() { (sharing.stroke, sharing.waiting) = (None, Vec::new()); return; }
                sharing.waiting.extend(pack_motion(velocity));
                if sharing.waiting.len() < MOTION_BATCH * 2 { continue; }
                motion_frame(&mut sharing.waiting)
            };
            crate::send_pen_motion(&app, frame).await;
        }
    });
    Some(motion_frame(&mut sharing.waiting))
}

/// 다른 사람이 그대로 전송한 펜 움직임([자리, 36, (가로, 세로)*])이면 그 사람의 긋는 소리에 이어 준다.
pub fn on_pen_motion(app: &AppHandle, data: &[u8]) -> bool {
    let [slot, PEN_MOTION, motion @ ..] = data else { return false };
    let _ = worker().send(Job::Motion { app: app.clone(), slot: i64::from(*slot), velocities: unpack_motion(motion) });
    true
}

/// 서버로 보낸다. 앞 입력에 너무 가까워 보내지 않으면 false.
fn send_to_server(app: &AppHandle, kind: u8, velocity: u8) -> bool {
    let motion = share_stroke(app, kind);
    // 긋기의 시작, 이어짐(0.3초마다), 끝은 앞 입력에 바로 이어져도 빠뜨리지 않는다. 빠지면 받는 쪽의 길이가 달라진다.
    if !matches!(kind, PEN_STROKE | PEN_STROKE_ON | PEN_STROKE_END) {
        let Ok(mut core) = CORE.lock() else { return false };
        let now = Instant::now();
        if core.last_sent.is_some_and(|last| now.duration_since(last) < if kind == 2 { WHEEL_SEND_INTERVAL } else { SEND_INTERVAL }) { return false; }
        core.last_sent = Some(now);
    }
    let app = app.clone();
    crate::shim::async_runtime::spawn(async move {
        // 받는 쪽은 소리가 난 뒤에야 움직임을 이을 수 있으므로, 끝날 때만 움직임을 먼저 보낸다.
        let (before, after) = if kind == PEN_STROKE_END { (motion, None) } else { (None, motion) };
        if let Some(frame) = before { crate::send_pen_motion(&app, frame).await; }
        crate::send_binary(&app, vec![kind, velocity]).await;
        if let Some(frame) = after { crate::send_pen_motion(&app, frame).await; }
    });
    true
}

fn active() -> bool {
    CORE.lock().map(|core| core.catalog.is_some() && core.state.is_some()).unwrap_or(false)
}

/// 입력이 있었다는 사실만 기록한다. (자리비움 판단)
pub fn note_input(app: &AppHandle) {
    let woke = CORE.lock().map(|mut core| core.idle.input(Instant::now())).unwrap_or(false);
    if woke { emit_presence(app, false); }
}

/// 이 컴퓨터에서 입력이 일어났을 때 호출한다. 입력을 감지한 스레드에서 부르므로 오래 걸리는 일은 별도 스레드가 한다.
pub fn on_local_input(app: &AppHandle, kind: u8, velocity: u8) -> LocalFlags {
    // 입력이 있었다는 사실은 소리 목록이나 상태가 없어도 항상 기록한다.
    note_input(app);
    let listen = {
        let Ok(core) = CORE.lock() else { return LocalFlags::default() };
        let (Some(_), Some(state)) = (core.catalog.as_ref(), core.state.as_ref()) else { return LocalFlags::default() };
        hears_self(state)
    };
    let engine_ready = app.state::<AudioEngine>().is_ready();
    // 소리를 내야 하는데 오디오를 쓸 수 없으면 JS가 대신(WebAudio) 낸다.
    let play_here = listen && engine_ready;
    let _ = worker().send(Job::Local { app: app.clone(), kind, velocity, listen: play_here });
    LocalFlags { sound_done: !listen || engine_ready, send_done: true }
}

/// 서버에서 다른 참가자의 입력 이벤트를 받았을 때 호출한다. 소리를 Rust가 맡으면 true.
pub fn on_session_binary(app: &AppHandle, data: &[u8]) -> bool {
    if !active() || !app.state::<AudioEngine>().is_ready() { return false; }
    let events: Vec<(u8, u8, u8)> = data.as_chunks::<3>().0.iter().map(|chunk| (chunk[0], chunk[1], chunk[2])).collect();
    let _ = worker().send(Job::Remote { app: app.clone(), events });
    true
}

/// 서버에서 텍스트 메시지를 받았을 때 호출한다. 채팅 알림음과 입장 알림음을 Rust가 맡으면 true.
/// (true이면 JS는 같은 알림음을 다시 재생하지 않고 화면만 갱신한다)
pub fn on_session_text(app: &AppHandle, text: &str) -> bool {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else { return false };
    let kind = value.get("t").and_then(|kind| kind.as_str()).unwrap_or("");
    if !matches!(kind, "joined" | "members" | "chat") {
        return false;
    }
    let ready = active() && app.state::<AudioEngine>().is_ready();
    let notify = |id: &'static str| {
        let _ = worker().send(Job::Notify { app: app.clone(), id });
    };
    let Ok(mut core) = CORE.lock() else { return false };
    match kind {
        "joined" => {
            // 처음 들어올 때는 알리지 않고, 이후 변화를 비교할 기준만 기억한다.
            core.roster.me = value.get("me").and_then(|me| me.as_i64());
            core.roster.members = roster_members(&value);
            false
        }
        "members" => {
            let next = roster_members(&value);
            let entered = core.state.as_ref().is_some_and(|state| someone_entered(&core.roster.members, &next, core.roster.me, state));
            core.roster.members = next;
            if !ready {
                return false;
            }
            if entered {
                drop(core);
                notify("cloud_enter");
            }
            true
        }
        _ => {
            if !ready {
                return false;
            }
            if value.get("text").and_then(|text| text.as_str()).unwrap_or("").is_empty() {
                return true;
            }
            if !chat_is_silent(&core, &value) {
                drop(core);
                notify("cloud_chat");
            }
            true
        }
    }
}

/// 창이 보이지 않을 때 알릴 채팅: 내가 보낸 것도, 음소거한 사용자의 것도, 빈 메시지도 아닌 경우 (별명, 내용, 이모지)를 돌려준다.
pub fn chat_alert(text: &str) -> Option<(String, String, String)> {
    let value = serde_json::from_str::<serde_json::Value>(text).ok()?;
    if value.get("t").and_then(|kind| kind.as_str()) != Some("chat") {
        return None;
    }
    let body = value.get("text").and_then(|text| text.as_str()).filter(|text| !text.is_empty())?;
    if chat_is_silent(&*CORE.lock().ok()?, &value) {
        return None;
    }
    let nick = value.get("nick").and_then(|nick| nick.as_str()).filter(|nick| !nick.is_empty()).unwrap_or("게스트");
    let emoji = value.get("emoji").and_then(|emoji| emoji.as_str()).unwrap_or("");
    Some((nick.to_owned(), body.to_owned(), emoji.to_owned()))
}

/// 서버 연결이 끝나면 참가자 기록을 비운다.
pub fn reset_session() {
    if let Ok(mut core) = CORE.lock() {
        core.roster = Roster::default();
    }
}

/// JS가 알려 준 서버 주소. 아직 모르면 None.
pub fn server_url() -> Option<String> {
    CORE.lock().ok().and_then(|core| core.state.as_ref().map(|state| state.server_url.clone())).filter(|url| !url.is_empty())
}

pub fn set_sound_catalog(catalog: CatalogInput) {
    if let Ok(mut core) = CORE.lock() {
        core.catalog = Some(prepare(catalog));
    }
}

const SLEEP_EMOJI: &str = "1f634";
const DEFAULT_EMOJI: &str = "1f4a7";

// 화면(JS)이 알고 있는 자리비움 상태. 창이 보이지 않는 동안 바뀐 것은 창이 보일 때 알린다.
static JS_SLEEPING: AtomicBool = AtomicBool::new(false);

/// 서버에 보낼 sounds 메시지. 자리비움이면 이모지를 잠자는 이모지로 바꾼다.
fn sounds_message(state: &SoundState, sleeping: bool) -> String {
    let emoji = if sleeping { SLEEP_EMOJI } else if state.emoji.is_empty() { DEFAULT_EMOJI } else { state.emoji.as_str() };
    serde_json::json!({ "t": "sounds", "key": state.keyboard_sound, "mouse": state.mouse_sound, "pen": state.tablet_sound, "emoji": emoji }).to_string()
}

/// 지금 상태로 서버에 보낼 sounds 메시지. 이모지(자리비움이면 잠자는 이모지)와 소리 팩은 화면(JS)의 값이 아니라 여기(Rust)의 상태로 정한다.
/// 화면은 창이 숨겨진 동안 자리비움 상태를 받지 못해 오래된 값을 가질 수 있으므로, 접속할 때 이 메시지를 써서 서버의 이모지가 어긋나지 않게 한다.
pub fn current_sounds_message() -> Option<String> {
    let core = CORE.lock().ok()?;
    let state = core.state.as_ref()?;
    Some(sounds_message(state, core.idle.sleeping))
}

/// 서버가 아는 값(이모지, 소리 팩)이 바뀌었는지.
fn sounds_changed(old: &SoundState, new: &SoundState) -> bool {
    old.emoji != new.emoji || old.keyboard_sound != new.keyboard_sound || old.mouse_sound != new.mouse_sound || old.tablet_sound != new.tablet_sound
}

// 자리비움 상태가 바뀌면 Rust가 서버에 직접 알린다. 화면(JS)에는 창이 보일 때만 알리고, 숨겨져 있으면 창이 보일 때 알린다.
fn emit_presence(app: &AppHandle, sleeping: bool) {
    let message = CORE.lock().ok().and_then(|core| core.state.as_ref().map(|state| sounds_message(state, sleeping)));
    if let Some(message) = message {
        let app = app.clone();
        crate::shim::async_runtime::spawn(async move { crate::send_text(&app, message).await; });
    }
    if crate::window_shown() { sync_presence(app); }
}

/// 화면(JS)이 아는 자리비움 상태가 실제와 다르면 알린다. 창이 보일 때 부른다.
pub fn sync_presence(app: &AppHandle) {
    use crate::shim::Emitter;
    let sleeping = CORE.lock().map(|core| core.idle.sleeping).unwrap_or(false);
    if JS_SLEEPING.swap(sleeping, Ordering::Relaxed) != sleeping {
        let _ = app.emit("presence", serde_json::json!({ "sleeping": sleeping }));
    }
}

fn start_idle_timer(app: &AppHandle) {
    IDLE_TIMER.call_once(|| {
        let app = app.clone();
        let _ = std::thread::Builder::new().name("cloudroom-idle".into()).spawn(move || loop {
            std::thread::sleep(Duration::from_secs(5));
            let asleep = CORE.lock().map(|mut core| core.idle.tick(Instant::now())).unwrap_or(false);
            if asleep { emit_presence(&app, true); }
        });
    });
}

pub fn set_sound_state(app: AppHandle, state: SoundState) {
    start_idle_timer(&app);
    let mut announce = None;
    if let Ok(mut core) = CORE.lock() {
        core.idle.set(state.joined, state.idle_minutes, Instant::now());
        if !state.joined { JS_SLEEPING.store(false, Ordering::Relaxed); }
        // 구름에 들어와 있는 동안 이모지나 소리 팩을 바꾸면 Rust가 서버에 알린다. (처음 들어올 때는 접속 메시지에 이미 들어 있다)
        if state.joined && core.state.as_ref().is_some_and(|old| old.joined && sounds_changed(old, &state)) {
            announce = Some(sounds_message(&state, core.idle.sleeping));
        }
        core.state = Some(state);
    }
    if let Some(message) = announce {
        crate::shim::async_runtime::spawn(async move { crate::send_text(&app, message).await; });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_emoji_and_sound_pack_changes_are_announced_to_the_server() {
        let old = SoundState::default();
        let mut new = old.clone();
        assert!(!sounds_changed(&old, &new));
        new.volume = 10.0;
        assert!(!sounds_changed(&old, &new), "음량은 서버가 모른다");
        new.emoji = "1f600".into();
        assert!(sounds_changed(&old, &new));
        let mut pack = old.clone();
        pack.keyboard_sound = "walnut".into();
        assert!(sounds_changed(&old, &pack));
    }

    fn catalog(files: &[&str]) -> Prepared {
        let mut packs = HashMap::new();
        packs.insert("Key".to_owned(), vec![CatalogPack { id: "plastic".into(), folder: "01_Plastic".into() }]);
        packs.insert("Mouse".to_owned(), vec![CatalogPack { id: "plastic".into(), folder: "01_Plastic".into() }]);
        let mut defaults = HashMap::new();
        defaults.insert("Key".to_owned(), "plastic".to_owned());
        defaults.insert("Mouse".to_owned(), "plastic".to_owned());
        prepare(CatalogInput {
            files: files.iter().map(|path| CatalogFile { path: path.to_string(), url: format!("/assets/{}", path.rsplit('/').next().unwrap()) }).collect(),
            packs,
            defaults,
            notifications: HashMap::new(),
        })
    }

    fn state() -> SoundState {
        SoundState {
            my_slot: 0, listen_self: true, spatial_audio: true, channel_balance: 60.0, volume: 80.0,
            keyboard_volume: 50.0, mouse_volume: 80.0, tablet_volume: 80.0,
            keyboard_sound: "plastic".into(), mouse_sound: "plastic".into(), tablet_sound: "".into(),
            ..SoundState::default()
        }
    }

    const KEY: &str = "../resources/sounds/Device_Keyboard/01_Plastic/";
    const MOUSE: &str = "../resources/sounds/Device_Mouse/01_Plastic/";

    #[test]
    fn unknown_pack_falls_back_to_the_default_pack() {
        let catalog = catalog(&[&format!("{MOUSE}plastic_left.wav")]);
        let mut state = state();
        state.mouse_sound = "prototype".into();
        let mut rng = Rng(3);
        let picked = select(&catalog, &state, Who::Local, 0, &mut rng).unwrap();
        assert!(picked.url.ends_with("plastic_left.wav"), "{}", picked.url);
    }

    #[test]
    fn picks_plain_and_numbered_variants() {
        let catalog = catalog(&[&format!("{MOUSE}plastic_wheel_2.wav"), &format!("{MOUSE}plastic_wheel_3.wav"), &format!("{MOUSE}plastic_wheelx.wav")]);
        let mut rng = Rng(7);
        for _ in 0..20 {
            let picked = select(&catalog, &state(), Who::Local, 2, &mut rng).unwrap();
            assert!(picked.url.ends_with("wheel_2.wav") || picked.url.ends_with("wheel_3.wav"), "{}", picked.url);
        }
    }

    #[test]
    fn hold_and_release_need_a_pair() {
        let only_hold = catalog(&[&format!("{MOUSE}plastic_left.wav"), &format!("{MOUSE}plastic_left_hold.wav")]);
        let mut rng = Rng(3);
        // 쌍이 없으면 뗄 때는 소리가 없고, 누를 때는 기본 소리를 쓴다.
        assert!(select(&only_hold, &state(), Who::Local, 8, &mut rng).is_none());
        assert!(select(&only_hold, &state(), Who::Local, 11, &mut rng).unwrap().url.ends_with("plastic_left.wav"));
        let pair = catalog(&[&format!("{MOUSE}plastic_left_hold.wav"), &format!("{MOUSE}plastic_left_release.wav")]);
        assert!(select(&pair, &state(), Who::Local, 11, &mut rng).unwrap().url.ends_with("left_hold.wav"));
        assert!(select(&pair, &state(), Who::Local, 8, &mut rng).unwrap().url.ends_with("left_release.wav"));
    }

    #[test]
    fn own_sounds_play_outside_a_cloud_too() {
        let outside = state();
        assert!(!outside.joined && hears_self(&outside));
        assert!(hears_self(&SoundState { joined: true, ..state() }));
        assert!(!hears_self(&SoundState { listen_self: false, ..state() }));
        assert!(!hears_self(&SoundState { mute_others: true, ..state() }));
    }

    #[test]
    fn pen_motion_survives_two_bytes() {
        assert_eq!(unpack_motion(&pack_motion([12.5, -30.0])), [[12.5, -30.0]]);
        // 빠른 획은 방향을 지킨 채 줄인다.
        let [[x, y]] = unpack_motion(&pack_motion([300.0, -400.0]))[..] else { panic!() };
        assert!((x.hypot(y) - 63.0).abs() < 0.5 && (x / y + 0.75).abs() < 0.02, "{x} {y}");
        assert_eq!(motion_frame(&mut vec![1, 2]), [36, 1, 2]);
    }

    #[test]
    fn alpha_rows_fall_back_to_other_rows() {
        let catalog = catalog(&[&format!("{KEY}plastic_alpha_R1.wav"), &format!("{KEY}plastic_alpha_R3.wav")]);
        let mut rng = Rng(11);
        assert!(select(&catalog, &state(), Who::Local, 40, &mut rng).unwrap().url.ends_with("alpha_R1.wav"));
        // R2가 없으면 다른 행의 소리를 쓰고, 이름도 그 행으로 바뀐다.
        let picked = select(&catalog, &state(), Who::Local, 41, &mut rng).unwrap();
        assert!(picked.name == "alpha_R1" || picked.name == "alpha_R3");
        assert!(select(&catalog, &state(), Who::Local, 49, &mut rng).is_some());
    }

    #[test]
    fn escape_uses_the_short_name_when_needed() {
        let catalog = catalog(&[&format!("{KEY}plastic_mod_esc.wav")]);
        let mut rng = Rng(5);
        assert!(select(&catalog, &state(), Who::Local, 23, &mut rng).unwrap().url.ends_with("mod_esc.wav"));
    }

    #[test]
    fn missing_pack_or_sound_gives_nothing() {
        let catalog = catalog(&[&format!("{KEY}plastic_alpha_R1.wav")]);
        let mut rng = Rng(5);
        assert!(select(&catalog, &state(), Who::Local, 44, &mut rng).is_none());
        assert!(select(&catalog, &state(), Who::Local, 99, &mut rng).is_none());
        let mut other = state();
        other.keyboard_sound = "unknown".into();
        // 없는 팩은 기본 팩으로 대신하므로 소리가 난다.
        assert!(select(&catalog, &other, Who::Local, 40, &mut rng).is_some());
    }

    #[test]
    fn others_use_their_own_pack_unless_overridden() {
        let mut packs = HashMap::new();
        packs.insert("Mouse".to_owned(), vec![CatalogPack { id: "plastic".into(), folder: "01_Plastic".into() }, CatalogPack { id: "metal".into(), folder: "02_Metal".into() }]);
        let catalog = prepare(CatalogInput {
            files: vec![
                CatalogFile { path: format!("{MOUSE}plastic_left.wav"), url: "/a/plastic".into() },
                CatalogFile { path: "../resources/sounds/Device_Mouse/02_Metal/metal_left.wav".into(), url: "/a/metal".into() },
            ],
            packs,
            defaults: HashMap::from([("Mouse".to_owned(), "plastic".to_owned())]),
            notifications: HashMap::new(),
        });
        let mut state = state();
        state.members = vec![MemberSound { slot: 1, mouse: Some("metal".into()), volume: 100.0, ..MemberSound::default() }];
        let mut rng = Rng(9);
        assert_eq!(select(&catalog, &state, Who::Slot(1), 0, &mut rng).unwrap().url, "/a/metal");
        assert_eq!(select(&catalog, &state, Who::Slot(2), 0, &mut rng).unwrap().url, "/a/plastic");
        state.others_use_my_sounds = true;
        assert_eq!(select(&catalog, &state, Who::Slot(1), 0, &mut rng).unwrap().url, "/a/plastic");
    }

    #[test]
    fn gain_follows_volumes_and_velocity() {
        let mut state = state();
        state.members = vec![MemberSound { slot: 1, volume: 50.0, ..MemberSound::default() }];
        // 스피커 80% x 키보드 50% x 속도 100%
        assert!((gain_for(&state, Who::Local, 40, 255) - 0.4).abs() < 1e-5);
        assert!((gain_for(&state, Who::Slot(1), 40, 255) - 0.2).abs() < 1e-5);
        assert!(gain_for(&state, Who::Local, 40, 0).abs() < 1e-5);
    }

    fn roster(json: &str) -> Vec<RosterMember> {
        roster_members(&serde_json::from_str(json).unwrap())
    }

    #[test]
    fn entering_members_are_announced_except_me_muted_or_reconnected() {
        let mut state = state();
        state.members = vec![MemberSound { slot: 3, volume: 0.0, ..MemberSound::default() }, MemberSound { slot: 4, volume: 100.0, ..MemberSound::default() }];
        let before = roster(r#"{"members":[{"slot":0,"cid":"me"},{"slot":1,"cid":"a"}]}"#);
        let next = roster(r#"{"members":[{"slot":0,"cid":"me"},{"slot":1,"cid":"a"},{"slot":2,"cid":"b"}]}"#);
        assert!(someone_entered(&before, &next, Some(0), &state));
        assert!(!someone_entered(&before, &before, Some(0), &state));
        let me_only = roster(r#"{"members":[{"slot":1,"cid":"a"},{"slot":0,"cid":"me"}]}"#);
        assert!(!someone_entered(&roster(r#"{"members":[{"slot":1,"cid":"a"}]}"#), &me_only, Some(0), &state));
        for json in [
            r#"{"members":[{"slot":0,"cid":"me"},{"slot":1,"cid":"a"},{"slot":2,"cid":"b","reconnected":true}]}"#,
            r#"{"members":[{"slot":0,"cid":"me"},{"slot":1,"cid":"a"},{"slot":3,"cid":"c"}]}"#,
        ] {
            assert!(!someone_entered(&before, &roster(json), Some(0), &state), "{json}");
        }
        assert!(!someone_entered(&[], &next, Some(0), &state));
    }

    #[test]
    fn members_without_cid_use_the_slot_as_key() {
        let list = roster(r#"{"members":[{"slot":3},{"slot":4,"cid":""}]}"#);
        assert_eq!(list.iter().map(|member| member.key.as_str()).collect::<Vec<_>>(), ["slot-3", "slot-4"]);
    }

    #[test]
    fn every_input_kind_the_ui_knows_has_a_name() {
        // 짧게 누른 Shift/Ctrl/Alt(24~26)도 소리 이름이 있어야 소리가 난다.
        for (kind, name) in [(19, "mod_shift_hold"), (20, "mod_ctrl_hold"), (21, "mod_alt_hold"), (24, "mod_shift"), (25, "mod_ctrl"), (26, "mod_alt"), (46, "mod_shift_release"), (47, "mod_ctrl_release"), (48, "mod_alt_release")] {
            assert_eq!(kind_name(kind), Some(name), "kind {kind}");
        }
    }

    #[test]
    fn sounds_message_swaps_in_the_sleep_emoji() {
        let mut state = state();
        state.emoji = "1f600".into();
        let awake: serde_json::Value = serde_json::from_str(&sounds_message(&state, false)).unwrap();
        let asleep: serde_json::Value = serde_json::from_str(&sounds_message(&state, true)).unwrap();
        assert_eq!((awake["t"].as_str(), awake["emoji"].as_str(), awake["key"].as_str()), (Some("sounds"), Some("1f600"), Some("plastic")));
        assert_eq!(asleep["emoji"].as_str(), Some(SLEEP_EMOJI));
        state.emoji.clear();
        assert!(sounds_message(&state, false).contains(DEFAULT_EMOJI));
    }

    #[test]
    fn idle_follows_input_and_time() {
        let start = Instant::now();
        let mut idle = Idle::default();
        idle.set(true, 15, start);
        assert!(!idle.tick(start + Duration::from_secs(14 * 60)));
        // 입력이 오면 시간이 처음부터 다시 센다.
        assert!(!idle.input(start + Duration::from_secs(14 * 60)));
        assert!(!idle.tick(start + Duration::from_secs(28 * 60)));
        assert!(idle.tick(start + Duration::from_secs(30 * 60)));
        // 이미 자리비움이면 다시 알리지 않고, 입력이 오면 돌아온다.
        assert!(!idle.tick(start + Duration::from_secs(40 * 60)));
        assert!(idle.input(start + Duration::from_secs(41 * 60)));
        assert!(!idle.input(start + Duration::from_secs(42 * 60)));
    }

    #[test]
    fn idle_only_counts_inside_a_room() {
        let start = Instant::now();
        let mut idle = Idle::default();
        idle.set(false, 15, start);
        assert!(!idle.tick(start + Duration::from_secs(3600)));
        // 구름에 들어온 순간부터 센다.
        idle.set(true, 15, start + Duration::from_secs(3600));
        assert!(!idle.tick(start + Duration::from_secs(3600 + 14 * 60)));
        assert!(idle.tick(start + Duration::from_secs(3600 + 15 * 60)));
        // 구름을 나가면 자리비움도 풀린다.
        idle.set(false, 15, start + Duration::from_secs(8000));
        assert!(!idle.sleeping);
    }

    #[test]
    fn placement_uses_seats_and_balance() {
        let mut state = state();
        assert_eq!(placement_for(&state, Who::Local), Some(Placement { left: 1.0, right: 1.0, azimuth: 0.0, depth: 0.3, spread: 0.3, eq: true }));
        state.members = vec![MemberSound { slot: 1, seat: Some(0), volume: 100.0, ..MemberSound::default() }, MemberSound { slot: 2, volume: 100.0, ..MemberSound::default() }];
        // 균형을 쓰지 않으면 좌우 음량은 같고 위치 정보만 있다.
        let plain = placement_for(&state, Who::Slot(1)).unwrap();
        assert_eq!((plain.left, plain.right, plain.azimuth, plain.depth), (1.0, 1.0, 0.0, 0.0));
        state.channel_balance_enabled = true;
        let panned = placement_for(&state, Who::Slot(1)).unwrap();
        // 왼쪽 끝 자리: 오른쪽이 작아진다. (60%: 먼 쪽 = 40/60)
        assert_eq!(panned.left, 1.0);
        assert!((panned.right - 2.0 / 3.0).abs() < 1e-5);
        assert_eq!(panned.azimuth, -1.0);
        assert!(placement_for(&state, Who::Slot(2)).is_none());
    }
}
