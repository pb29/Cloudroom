use axum::{
    extract::{rejection::JsonRejection, ws::{Message, WebSocket, WebSocketUpgrade}, ConnectInfo, DefaultBodyLimit, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post, put},
    Json, Router,
};
use base64::{engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD}, Engine};
use futures_util::{SinkExt, StreamExt};
use pbkdf2::pbkdf2_hmac;
use rand::{rngs::OsRng, Rng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use hmac::{Hmac, Mac};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{atomic::{AtomicBool, AtomicI64, AtomicU64, Ordering}, Arc, Mutex, OnceLock, Weak},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;
use tokio::sync::{mpsc, OwnedSemaphorePermit, Semaphore};
use tower_http::services::ServeDir;
use unicode_segmentation::UnicodeSegmentation;

const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const KNOWN_KINDS: &[u8] = &[0,1,2,3,4,5,8,9,10,11,12,13,16,17,18,19,20,21,22,23,24,25,26,32,33,34,35,40,41,42,43,44,45,46,47,48,49];
const TEXT_LIMIT: usize = 1024;
const CLIENT_EVENT_SIZE: usize = 2;
// 입력 프레임 형식은 접속할 때 협상한 부 프로토콜에 따라 다르다.
//  - cloudroom-v1(또는 협상 없음): 클라이언트 -> 서버 [종류, 세기]*, 서버 -> 클라이언트 [자리, 종류, 세기]*
//  - cloudroom-v2(compact): 클라이언트 -> 서버 [종류]*, 서버 -> 클라이언트 [자리, 종류]*
//  - cloudroom-v3(motion): v2와 같고, 펜 움직임을 그대로 전송하기로 한 사용자의 [36, (가로, 세로)*]가 더 있다. 받는 쪽에는 앞에 자리를 붙여 보낸다.
// 세기는 쓰이지 않는 값(항상 255)이라 v2에는 없다. v1과 v2 사이에서는 255로 채워 서로 호환한다.
const PROTOCOL_MOTION: &str = "cloudroom-v3";
const PROTOCOL_COMPACT: &str = "cloudroom-v2";
const PROTOCOL_LEGACY: &str = "cloudroom-v1";
const DEFAULT_VELOCITY: u8 = 255;
const MAX_FRAME_EVENTS: usize = 32;
/// 펜 움직임 프레임의 첫 바이트와, 한 프레임에 담을 수 있는 움직임 수.
const PEN_MOTION: u8 = 36;
const MAX_FRAME_MOTIONS: usize = 8;
const TOKEN_LIFETIME: u64 = 90 * 24 * 60 * 60;
const MAX_TOKENS_PER_USER: usize = 5;
// 자리를 맡아 두는 시간. 연결이 끊긴 경우(OFFLINE_GRACE)와 직접 나간 경우(LEAVE_GRACE)는 client/src/seat-returns.js와 같은 값이어야 한다.
const OFFLINE_GRACE: Duration = Duration::from_secs(15 * 60);
// 방 정보는 서버에 저장하지 않는다. 대신 접속 중인 멤버에게 서명한 입장권(JWT)을 주기적으로 보내고,
// 서버가 다시 켜진 뒤 클라이언트가 그 입장권을 보내면 검증해서 방과 자리를 다시 만든다.
// 입장권은 발급한 때부터 이 시간 안에만 유효하다. 서버가 켜진 뒤부터 세지 않는다.
// 입장권이 통계를 되살릴 수 있는 시간. 자리와 방을 되살리는 것은 SEAT_TICKET_AGE 안에서만 허용한다.
const TICKET_LIFETIME: i64 = 36 * 60 * 60;
const SEAT_TICKET_AGE: i64 = 30 * 60;
const TICKET_REFRESH: Duration = Duration::from_secs(5 * 60);
const CHAT_UNLOCK: i64 = 300; // 채팅을 켠 뒤 이 시간(초) 안에는 다시 끌 수 있다.
const LEAVE_GRACE: Duration = Duration::from_secs(5 * 60);
const PING_INTERVAL: Duration = Duration::from_secs(25);
const IDLE_LIMIT: Duration = Duration::from_secs(120);
const PBKDF2_ITERATIONS: u32 = 120_000;

#[derive(Clone)]
struct AppState(Arc<Inner>);

struct Inner {
    data_dir: PathBuf,
    accounts: Mutex<AccountData>,
    rate: Mutex<HashMap<String, Bucket>>,
    lockouts: Mutex<HashMap<String, Lockout>>,
    rooms: Mutex<HashMap<String, Arc<Room>>>,
    closed_rooms: Mutex<HashMap<String, Instant>>,
    room_size: usize,
    max_rooms: usize,
    trust_proxy: bool,
    connections: Arc<Semaphore>,
}

#[derive(Default, Serialize, Deserialize)]
struct AccountData {
    #[serde(default, alias = "Accounts")] accounts: BTreeMap<String, Account>,
    #[serde(default, alias = "Tokens")] tokens: BTreeMap<String, TokenRecord>,
}
#[derive(Serialize, Deserialize)]
struct Account {
    #[serde(alias = "Hash")] hash: String,
    #[serde(alias = "Created")] created: i64,
    #[serde(alias = "Nickname")] nickname: Option<String>,
    #[serde(default, alias = "Handle")] handle: Option<String>,
    #[serde(default, alias = "Uid")] uid: Option<String>,
}
#[derive(Serialize, Deserialize)]
struct TokenRecord {
    #[serde(alias = "User")] user: String,
    #[serde(alias = "Expires")] expires: i64,
}
struct Bucket { count: u32, start: Instant }
struct Lockout { fails: u32, strikes: u32, window_start: Instant, locked_until: Option<Instant> }
const LOGIN_MAX_FAILS: u32 = 5;
const LOCK_STEPS: [u64; 4] = [180, 600, 1800, 3600];
const LOCK_WINDOW: Duration = Duration::from_secs(3600);

#[derive(Deserialize)]
struct Credentials { username: String, password: String }
#[derive(Deserialize)]
struct NicknameBody { nickname: String }
#[derive(Deserialize)]
struct HandleBody { handle: String }
#[derive(Deserialize)]
struct NickQuery { name: Option<String> }
#[derive(Deserialize)]
struct WsQuery { nick: String }

#[derive(Serialize)]
struct AuthResponse { token: String, username: String, #[serde(skip_serializing_if = "Option::is_none")] nickname: Option<String>, #[serde(skip_serializing_if = "Option::is_none")] handle: Option<String> }
#[derive(Serialize)]
struct Availability { valid: bool, available: bool }
#[derive(Serialize)]
struct MeResponse { username: String, #[serde(skip_serializing_if = "Option::is_none")] nickname: Option<String>, #[serde(skip_serializing_if = "Option::is_none")] handle: Option<String> }

#[derive(Clone, Serialize)]
struct MemberInfo { slot: usize, order: u64, offline: bool, #[serde(skip_serializing_if = "std::ops::Not::not")] reconnected: bool, nick: String, cid: String, #[serde(skip_serializing_if = "Option::is_none")] uid: Option<String>, #[serde(skip_serializing_if = "Option::is_none")] emoji: Option<String>, #[serde(skip_serializing_if = "Option::is_none")] key: Option<String>, #[serde(skip_serializing_if = "Option::is_none")] mouse: Option<String>, #[serde(skip_serializing_if = "Option::is_none")] pen: Option<String> }
#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct ServerMessage { t: String, #[serde(skip_serializing_if = "Option::is_none")] code: Option<String>, #[serde(skip_serializing_if = "Option::is_none")] me: Option<usize>, #[serde(skip_serializing_if = "Option::is_none")] members: Option<Vec<MemberInfo>>, #[serde(skip_serializing_if = "Option::is_none")] error: Option<String>, #[serde(skip_serializing_if = "Option::is_none")] public: Option<bool>, #[serde(skip_serializing_if = "Option::is_none")] host: Option<usize>, #[serde(skip_serializing_if = "Option::is_none")] chat: Option<bool>, #[serde(skip_serializing_if = "Option::is_none")] chat_lock: Option<u64> }
#[derive(Deserialize)]
struct ClientMessage { t: String, slot: Option<usize>, nick: Option<String>, public: Option<bool>, chat: Option<bool>, emoji: Option<String>, code: Option<String>, key: Option<String>, mouse: Option<String>, pen: Option<String>, text: Option<String>, ticket: Option<String>, gid: Option<String> }

enum Outgoing { Event(u8, u8, u8), Motion(Vec<u8>), Text(String), Close }
/// 사용자별 소리 설정 묶음. 키·마우스·스타일러스 입력음과 이모지(자리비움 여부).
#[derive(Default, Clone)]
struct SoundSlots { key: Option<String>, mouse: Option<String>, pen: Option<String>, emoji: Option<String> }
struct Member {
    nick: Mutex<String>, user: Option<String>, uid: Option<String>, cid: String,
    // 계정이 없는 사용자(게스트)를 알아보는 값. 서버가 서명해서 발급한 gid를 클라이언트가 보여 주면 그 안의 id를 담는다. 다른 사람에게는 알리지 않는다.
    gid: Mutex<Option<String>>,
    sounds: Mutex<SoundSlots>,
    slot: Mutex<Option<usize>>,
    tx: mpsc::Sender<Outgoing>,
    compact: bool,
    motion: bool,
    limiter: Mutex<(f64, Instant)>,
    motion_limiter: Mutex<(f64, Instant)>,
    guard: Mutex<InputGuard>,
    chat_flood: Mutex<(VecDeque<Instant>, Option<Instant>)>,
    room: Mutex<Option<Weak<Room>>>,
    joined_at: Mutex<i64>,
    events: AtomicU64,
    join_seq: AtomicU64,
    offline: AtomicBool,
    left: AtomicBool,
    reconnected: AtomicBool,
    resume_key: String,
}
impl Member {
    fn new(nick: String, user: Option<String>, uid: Option<String>, tx: mpsc::Sender<Outgoing>, compact: bool, motion: bool) -> Self {
        let now = Instant::now();
        Member { nick: Mutex::new(nick), user, uid, cid: new_uid(), gid: Mutex::new(None), sounds: Mutex::new(SoundSlots::default()), slot: Mutex::new(None), tx, compact, motion, limiter: Mutex::new((10.0, now)), motion_limiter: Mutex::new((20.0, now)), guard: Mutex::new(InputGuard::new(now)), chat_flood: Mutex::new((VecDeque::new(), None)), room: Mutex::new(None), joined_at: Mutex::new(0), events: AtomicU64::new(0), join_seq: AtomicU64::new(0), offline: AtomicBool::new(false), left: AtomicBool::new(false), reconnected: AtomicBool::new(false), resume_key: new_uid() }
    }
    fn room(&self) -> Option<Arc<Room>> { self.room.lock().unwrap().as_ref().and_then(Weak::upgrade) }
    fn is_online(&self) -> bool { !self.offline.load(Ordering::Relaxed) }
    // 보낼 줄이 가득 찼거나 끊긴 연결이면 버린다.
    fn send_json(&self, message: serde_json::Value) { let _ = self.tx.try_send(Outgoing::Text(message.to_string())); }
}
// 구름(세션)이 닫힐 때까지만 서버 메모리에 보관하는 사용자별 누적 기록. 나갔다 다시 들어와도 이어서 센다.
// 키는 계정 uid이고, 계정이 없는 게스트는 접속마다 새로 생기는 cid라서 다시 접속하면 새로 시작한다.
#[derive(Default)]
struct Stat { stayed: i64, events: u64 }
struct Room { code: String, rid: String, slots: Mutex<Vec<Option<Arc<Member>>>>, public: AtomicBool, host: Mutex<Option<Arc<Member>>>, stats: Mutex<HashMap<String, Stat>>, chat: AtomicBool, chat_at: AtomicI64, next_seq: AtomicU64, restore: Mutex<Option<RestoreState>> }
// 입장권으로 다시 만든 방에서만 쓴다. 가장 최근에 발급된 입장권의 방 설정과 호스트 정보를 기억한다.
struct RestoreState { iat: i64, host_key: Option<String>, used: HashSet<String> }
impl Room {
    fn new(code: String, rid: String, size: usize, host: Option<Arc<Member>>) -> Self {
        Room { code, rid, slots: Mutex::new(vec![None; size]), public: AtomicBool::new(false), host: Mutex::new(host), stats: Mutex::new(HashMap::new()), chat: AtomicBool::new(false), chat_at: AtomicI64::new(0), next_seq: AtomicU64::new(0), restore: Mutex::new(None) }
    }
    // 채팅을 끌 수 있는 남은 시간(ms). 끌 수 없으면 None.
    fn chat_unlock_ms(&self) -> Option<u64> {
        if !self.chat.load(Ordering::Relaxed) { return None; }
        let left = (self.chat_at.load(Ordering::Relaxed) + CHAT_UNLOCK) * 1000 - unix_ms();
        (left > 0).then_some(left as u64)
    }
    fn is_host(&self, member: &Arc<Member>) -> bool { self.host.lock().unwrap().as_ref().is_some_and(|host| Arc::ptr_eq(host, member)) }
    fn online_members(&self) -> Vec<Arc<Member>> { self.slots.lock().unwrap().iter().flatten().filter(|m| m.is_online()).cloned().collect() }
}
fn stat_key(member: &Member) -> String { member.uid.clone().unwrap_or_else(|| member.cid.clone()) }

// 맵을 주어진 순서대로 JSON 객체로 쓴다. (BTreeMap은 키 순으로만 나온다)
struct Ordered<'a, T>(Vec<(&'a String, &'a T)>);
impl<T: Serialize> Serialize for Ordered<'_, T> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (key, value) in &self.0 { map.serialize_entry(key, value)?; }
        map.end()
    }
}
#[derive(Deserialize, Default)]
struct TokensFileData { #[serde(default)] tokens: BTreeMap<String, TokenRecord> }

fn render_file<T: Serialize>(name: &str, entries: Vec<(&String, &T)>) -> Result<String, String> {
    serde_json::to_string_pretty(&HashMap::from([(name, Ordered(entries))])).map(|text| text + "\n").map_err(|e| e.to_string())
}

// accounts.json은 만든 순서(created)대로, tokens.json은 사용자별 만료 순서대로 쓴다.
fn render_accounts(data: &AccountData) -> Result<(String, String), String> {
    let mut accounts: Vec<(&String, &Account)> = data.accounts.iter().collect();
    accounts.sort_by(|a, b| a.1.created.cmp(&b.1.created).then_with(|| a.0.cmp(b.0)));
    let mut tokens: Vec<(&String, &TokenRecord)> = data.tokens.iter().collect();
    tokens.sort_by(|a, b| a.1.user.cmp(&b.1.user).then_with(|| a.1.expires.cmp(&b.1.expires)).then_with(|| a.0.cmp(b.0)));
    Ok((render_file("accounts", accounts)?, render_file("tokens", tokens)?))
}

fn write_file_atomic(data_dir: &Path, name: &str, text: &str) -> Result<(), String> {
    let temp = data_dir.join(format!("{name}.tmp"));
    std::fs::write(&temp, text).map_err(|e| e.to_string())?;
    std::fs::rename(&temp, data_dir.join(name)).map_err(|e| e.to_string())
}

fn write_accounts(data_dir: &Path, data: &AccountData) -> Result<(), String> {
    let (accounts_text, tokens_text) = render_accounts(data)?;
    write_file_atomic(data_dir, "accounts.json", &accounts_text)?;
    write_file_atomic(data_dir, "tokens.json", &tokens_text)
}

impl AppState {
    fn new() -> Self {
        let data_dir = std::env::var_os("CLOUDROOM_DATA").map(PathBuf::from)
            .unwrap_or_else(|| std::env::current_exe().unwrap_or_default().parent().unwrap_or(Path::new("." )).join("data"));
        let _ = std::fs::create_dir_all(data_dir.join("downloads"));
        let accounts_path = data_dir.join("accounts.json");
        let tokens_path = data_dir.join("tokens.json");
        let mut accounts = AccountData::default();
        if let Ok(bytes) = std::fs::read(&accounts_path) {
            match serde_json::from_slice(&bytes) {
                Ok(data) => accounts = data,
                Err(_) => { let _ = std::fs::copy(&accounts_path, data_dir.join(format!("accounts.json.corrupt-{}", unix_now()))); }
            }
        }
        // 예전에는 토큰도 accounts.json에 있었다. 그 토큰을 이어받고, tokens.json에 있는 것을 합친다.
        if let Ok(bytes) = std::fs::read(&tokens_path) {
            match serde_json::from_slice::<TokensFileData>(&bytes) {
                Ok(file) => accounts.tokens.extend(file.tokens),
                Err(_) => { let _ = std::fs::copy(&tokens_path, data_dir.join(format!("tokens.json.corrupt-{}", unix_now()))); }
            }
        }
        // 파일이 정해진 모양(만든 순서, 토큰 분리)과 다르면 다시 쓴다.
        if let Ok((accounts_text, tokens_text)) = render_accounts(&accounts) {
            let same = |path: &Path, text: &str| std::fs::read_to_string(path).is_ok_and(|current| current == text);
            if !same(&accounts_path, &accounts_text) || !same(&tokens_path, &tokens_text) {
                match write_accounts(&data_dir, &accounts) {
                    Ok(()) => eprintln!("accounts.json / tokens.json rewritten (created order, tokens split)"),
                    Err(e) => eprintln!("accounts.json migration failed: {e}"),
                }
            }
        }
        Self(Arc::new(Inner {
            data_dir, accounts: Mutex::new(accounts), rate: Mutex::new(HashMap::new()), lockouts: Mutex::new(HashMap::new()), rooms: Mutex::new(HashMap::new()), closed_rooms: Mutex::new(HashMap::new()),
            room_size: env_int("CLOUDROOM_MAX_ROOM_SIZE", 16, 2, 64) as usize,
            max_rooms: env_int("CLOUDROOM_MAX_ROOMS", 5000, 1, 100000) as usize,
            trust_proxy: std::env::var("CLOUDROOM_TRUST_PROXY").ok().as_deref() == Some("1"),
            connections: Arc::new(Semaphore::new(env_int("CLOUDROOM_MAX_CONNECTIONS", 4000, 10, 100000) as usize)),
        }))
    }

    fn save_accounts(&self, data: &mut AccountData) -> Result<(), String> {
        let now = unix_now();
        data.tokens.retain(|_, token| token.expires >= now);
        write_accounts(&self.0.data_dir, data)
    }

    fn issue_token(&self, username: &str) -> Result<String, String> {
        let mut bytes = [0u8; 32]; OsRng.fill_bytes(&mut bytes);
        let token = base64_url(&bytes);
        let key = hex(&Sha256::digest(token.as_bytes()));
        let mut data = self.0.accounts.lock().unwrap();
        data.tokens.insert(key.clone(), TokenRecord { user: username.to_owned(), expires: (unix_now() as u64 + TOKEN_LIFETIME) as i64 });
        let mut others: Vec<(String, i64)> = data.tokens.iter().filter(|(k, t)| t.user == username && **k != key).map(|(k, t)| (k.clone(), t.expires)).collect();
        if others.len() >= MAX_TOKENS_PER_USER {
            others.sort_by_key(|t| std::cmp::Reverse(t.1));
            for (old, _) in others.into_iter().skip(MAX_TOKENS_PER_USER - 1) { data.tokens.remove(&old); }
        }
        self.save_accounts(&mut data)?;
        Ok(token)
    }

    fn resolve_token(&self, token: &str) -> Option<String> {
        let key = hex(&Sha256::digest(token.as_bytes()));
        let data = self.0.accounts.lock().unwrap();
        let record = data.tokens.get(&key)?;
        if record.expires < unix_now() || !data.accounts.contains_key(&record.user) { return None; }
        Some(record.user.clone())
    }

    fn hit(&self, key: &str, max: u32, window: Duration) -> bool {
        let now = Instant::now();
        let mut all = self.0.rate.lock().unwrap();
        if all.len() > 10000 { all.retain(|_, b| now.duration_since(b.start) < Duration::from_secs(7200)); }
        let bucket = all.entry(key.to_owned()).or_insert(Bucket { count: 0, start: now });
        if now.duration_since(bucket.start) > window { bucket.count = 0; bucket.start = now; }
        if bucket.count >= max { return false; }
        bucket.count += 1; true
    }
}

#[tokio::main]
async fn main() {
    let state = AppState::new();
    init_ticket_keys(&state.0.data_dir);
    spawn_ticket_refresh(&state);
    let downloads = state.0.data_dir.join("downloads");
    let app = Router::new()
        .route("/health", get(health))
        .route("/api/username", get(username_available))
        .route("/api/register", post(register))
        .route("/api/login", post(login))
        .route("/api/me", get(me))
        .route("/api/logout", post(logout))
        .route("/api/nickname", put(set_nickname))
        .route("/api/handle", get(handle_available).put(set_handle))
        .route("/api/version", get(|State(state): State<AppState>| version_file(state, "client-version.json")))
        .route("/api/version-mac", get(|State(state): State<AppState>| version_file(state, "client-version-mac.json")))
        .route("/api/version-linux", get(|State(state): State<AppState>| version_file(state, "client-version-linux.json")))
        .route("/download", get(|State(state): State<AppState>| download_redirect(state, "client-version.json", "/url")))
        // macOS 처음 설치용 dmg. url 항목은 자동 업데이트용 tar.gz라서 dmg 항목으로 보낸다.
        .route("/download-mac", get(|State(state): State<AppState>| download_redirect(state, "client-version-mac.json", "/dmg")))
        .route("/download-linux", get(|State(state): State<AppState>| download_redirect(state, "client-version-linux.json", "/url")))
        .route("/download-linux-deb", get(|State(state): State<AppState>| download_redirect(state, "client-version-linux.json", "/deb/url")))
        .route("/download-linux-rpm", get(|State(state): State<AppState>| download_redirect(state, "client-version-linux.json", "/rpm/url")))
        // 예전에 알려진 주소. /download로 보낸다.
        .route("/download-win", get(|| async { Redirect::temporary("/download") }))
        .route("/ws", get(ws_upgrade))
        .nest_service("/downloads", ServeDir::new(downloads))
        .layer(DefaultBodyLimit::max(4096))
        .with_state(state);
    let port = env_int("PORT", 8080, 1, 65535) as u16;
    // 입력 이벤트는 몇 바이트짜리 프레임이 자주 오가므로 Nagle 알고리즘을 끈다. (켜져 있으면 상대의 지연 ACK를 기다리며 쌓였다가 한꺼번에 나간다)
    let listener = axum::serve::ListenerExt::tap_io(tokio::net::TcpListener::bind(("0.0.0.0", port)).await.expect("bind server port"), |stream| { let _ = stream.set_nodelay(true); });
    eprintln!("Cloudroom Rust server listening on 0.0.0.0:{port}");
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.expect("run server");
}

type HmacSha256 = Hmac<Sha256>;
// secret: 입장권 서명 키(서버를 다시 켜도 같아야 하므로 파일에 보관), boot: 서버 실행마다 바뀌는 값
struct TicketKeys { secret: Vec<u8>, boot: String }
static TICKET_KEYS: OnceLock<TicketKeys> = OnceLock::new();

fn init_ticket_keys(data_dir: &Path) {
    let stale = data_dir.join("rooms.json");
    if stale.exists() && std::fs::remove_file(&stale).is_ok() { eprintln!("Removed obsolete rooms.json (rooms are now restored from client tickets)"); }
    let secret = match std::env::var("CLOUDROOM_TICKET_SECRET") {
        Ok(value) if value.len() >= 32 => value.into_bytes(),
        _ => {
            let path = data_dir.join("ticket.key");
            match std::fs::read_to_string(&path).ok().and_then(|text| STANDARD.decode(text.trim()).ok()).filter(|bytes| bytes.len() >= 32) {
                Some(bytes) => bytes,
                None => {
                    let mut bytes = vec![0u8; 32]; OsRng.fill_bytes(&mut bytes);
                    if let Err(e) = std::fs::write(&path, STANDARD.encode(&bytes)) { eprintln!("ticket.key save failed: {e}; room tickets will not survive a restart"); }
                    bytes
                }
            }
        }
    };
    let _ = TICKET_KEYS.set(TicketKeys { secret, boot: new_uid() });
}
fn ticket_keys() -> &'static TicketKeys { TICKET_KEYS.get().expect("ticket keys initialized") }

// 멤버 한 명의 자리와 방 설정을 담은 입장권. 키 이름은 메시지 크기 제한(TEXT_LIMIT) 때문에 짧게 쓴다.
#[derive(Serialize, Deserialize)]
struct Ticket {
    b: String, r: String, c: String, p: bool, ch: bool, ca: i64, q: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")] hk: Option<String>,
    k: String, s: usize, o: u64, j: i64, e: u64, ps: i64, pe: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")] u: Option<String>,
    iat: i64, exp: i64,
}
// 게스트 식별 값(gid): "<id>.<서명>". 서버만 서명할 수 있으므로 클라이언트가 설정을 고쳐도 다른 게스트의 gid를 만들 수 없다.
// 서버는 gid를 저장하지 않는다. (서명 키는 ticket.key라서 서버를 다시 켜도 유효하다)
fn gid_mac(id: &str) -> HmacSha256 { ticket_mac(&format!("gid:{id}")) }
fn issue_gid() -> (String, String) {
    let id = new_uid();
    let token = format!("{id}.{}", base64_url(&gid_mac(&id).finalize().into_bytes()));
    (id, token)
}
fn verify_gid(token: &str) -> Option<String> {
    let (id, signature) = token.split_once('.')?;
    if id.is_empty() || id.len() > 64 { return None; }
    let signature = URL_SAFE_NO_PAD.decode(signature).ok()?;
    gid_mac(id).verify_slice(&signature).ok()?;
    Some(id.to_owned())
}
// 입장 요청에서 게스트를 알아본다. 유효한 gid를 보냈으면 그 id를 쓰고, 없거나 위조됐으면 새로 발급해 돌려보낸다.
fn identify_guest(member: &Arc<Member>, presented: Option<&str>) {
    if member.uid.is_some() { return; }
    if let Some(id) = presented.and_then(verify_gid) { *member.gid.lock().unwrap() = Some(id); return; }
    if member.gid.lock().unwrap().is_some() { return; }
    let (id, token) = issue_gid();
    *member.gid.lock().unwrap() = Some(id);
    member.send_json(serde_json::json!({ "t": "gid", "gid": token }));
}
fn key_hash(key: &str) -> String { hex(&Sha256::digest(key.as_bytes()))[..16].to_owned() }
fn ticket_mac(input: &str) -> HmacSha256 {
    let mut mac = HmacSha256::new_from_slice(&ticket_keys().secret).expect("hmac accepts any key length");
    mac.update(input.as_bytes());
    mac
}
fn sign_jwt(claims: &Ticket) -> String {
    let input = format!("{}.{}", base64_url(br#"{"alg":"HS256","typ":"JWT"}"#), base64_url(&serde_json::to_vec(claims).unwrap_or_default()));
    let signature = base64_url(&ticket_mac(&input).finalize().into_bytes());
    format!("{input}.{signature}")
}
fn verify_jwt(token: &str) -> Option<Ticket> {
    let decode = |part: &str| URL_SAFE_NO_PAD.decode(part).ok();
    let mut parts = token.split('.');
    let (header, body, signature) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() { return None; }
    let header_json: serde_json::Value = serde_json::from_slice(&decode(header)?).ok()?;
    if header_json.get("alg").and_then(|v| v.as_str()) != Some("HS256") { return None; }
    ticket_mac(&format!("{header}.{body}")).verify_slice(&decode(signature)?).ok()?;
    let ticket: Ticket = serde_json::from_slice(&decode(body)?).ok()?;
    let now = unix_now();
    (ticket.exp >= now && ticket.iat <= now + 60).then_some(ticket)
}
fn issue_ticket(room: &Room, member: &Member) -> Option<String> {
    let slot = (*member.slot.lock().unwrap())?;
    let now = unix_now();
    let hk = room.host.lock().unwrap().as_ref().map(|host| key_hash(&host.resume_key));
    let (ps, pe) = room.stats.lock().unwrap().get(&stat_key(member)).map(|stat| (stat.stayed, stat.events)).unwrap_or((0, 0));
    Some(sign_jwt(&Ticket {
        b: ticket_keys().boot.clone(), r: room.rid.clone(), c: room.code.clone(),
        p: room.public.load(Ordering::Relaxed), ch: room.chat.load(Ordering::Relaxed), ca: room.chat_at.load(Ordering::Relaxed), q: room.next_seq.load(Ordering::Relaxed),
        hk, k: member.resume_key.clone(), s: slot, o: member.join_seq.load(Ordering::Relaxed), j: *member.joined_at.lock().unwrap(), e: member.events.load(Ordering::Relaxed),
        ps, pe, u: member.uid.clone(), iat: now, exp: now + TICKET_LIFETIME,
    }))
}
fn send_ticket(room: &Room, member: &Member) {
    if !member.is_online() || member.left.load(Ordering::Relaxed) { return; }
    let Some(ticket) = issue_ticket(room, member) else { return; };
    member.send_json(serde_json::json!({ "t": "ticket", "code": room.code, "ticket": ticket }));
}
fn refresh_tickets(state: &AppState) {
    let rooms: Vec<Arc<Room>> = state.0.rooms.lock().unwrap().values().cloned().collect();
    for room in rooms {
        let members: Vec<Arc<Member>> = room.slots.lock().unwrap().iter().flatten().cloned().collect();
        for member in members { send_ticket(&room, &member); }
    }
}

// 같은 방에 다시 들어올 때 입장권에 든 누적 기록으로 이 계정의 기록을 채운다. 서버를 다시 켜서 기록이 비었을 때를 위한 것이다.
// 이 방에 이 계정의 기록이 이미 있으면 건드리지 않는다. 자리와 방 설정은 되살리지 않는다.
fn seed_stats(room: &Room, member: &Member, token: &str) {
    let Some(uid) = member.uid.as_deref() else { return; };
    let Some(ticket) = verify_jwt(token) else { return; };
    if ticket.r != room.rid || ticket.u.as_deref() != Some(uid) { return; }
    let mut stats = room.stats.lock().unwrap();
    let key = stat_key(member);
    if stats.contains_key(&key) { return; }
    // 입장권에는 지난 기록(ps, pe)과 그 뒤로 센 값(발급 때까지 머문 시간, e)이 따로 들어 있다.
    stats.insert(key, Stat { stayed: ticket.ps + (ticket.iat - ticket.j).max(0), events: ticket.pe + ticket.e });
}

// 서버가 다시 켜진 뒤 입장권으로 방과 자리를 다시 만든다. 같은 실행 중에 발급한 입장권은 일반 resume만 허용한다.
fn restore_seat(state: &AppState, member: &Arc<Member>, token: &str) -> Option<Arc<Room>> {
    let ticket = verify_jwt(token)?;
    if ticket.b == ticket_keys().boot || !valid_room_code(&ticket.c) || ticket.s >= state.0.room_size { return None; }
    if unix_now() - ticket.iat > SEAT_TICKET_AGE { return None; }
    if ticket.u.is_some() && ticket.u != member.uid { return None; }
    {
        let mut closed = state.0.closed_rooms.lock().unwrap();
        closed.retain(|_, at| at.elapsed() < Duration::from_secs(SEAT_TICKET_AGE as u64));
        if closed.contains_key(&ticket.r) { return None; }
    }
    let room = {
        let mut rooms = state.0.rooms.lock().unwrap();
        match rooms.get(&ticket.c) {
            Some(room) if room.rid == ticket.r => room.clone(),
            Some(_) => return None,
            None => {
                if rooms.len() >= state.0.max_rooms { return None; }
                let room = Arc::new(Room::new(ticket.c.clone(), ticket.r.clone(), state.0.room_size, None));
                *room.restore.lock().unwrap() = Some(RestoreState { iat: i64::MIN, host_key: None, used: HashSet::new() });
                rooms.insert(ticket.c.clone(), room.clone());
                eprintln!("Room {}: recreated from a client ticket after server restart", ticket.c);
                room
            }
        }
    };
    let claims_host = {
        let mut restore = room.restore.lock().unwrap();
        let restore = restore.as_mut()?;
        if !restore.used.insert(ticket.k.clone()) { return None; }
        // 방 설정은 가장 최근에 발급된 입장권을 따른다.
        if ticket.iat > restore.iat {
            restore.iat = ticket.iat;
            restore.host_key = ticket.hk.clone();
            room.public.store(ticket.p, Ordering::Relaxed);
            room.chat.store(ticket.ch, Ordering::Relaxed);
            room.chat_at.store(ticket.ca, Ordering::Relaxed);
        }
        room.next_seq.fetch_max(ticket.q, Ordering::Relaxed);
        restore.host_key.as_deref() == Some(key_hash(&ticket.k).as_str())
    };
    {
        let mut slots = room.slots.lock().unwrap();
        let slot = if slots[ticket.s].is_none() { ticket.s } else { slots.iter().position(Option::is_none)? };
        slots[slot] = Some(member.clone());
        *member.slot.lock().unwrap() = Some(slot);
        *member.room.lock().unwrap() = Some(Arc::downgrade(&room));
        *member.joined_at.lock().unwrap() = ticket.j;
        member.events.store(ticket.e, Ordering::Relaxed);
        member.join_seq.store(ticket.o, Ordering::Relaxed);
    }
    room.stats.lock().unwrap().insert(stat_key(member), Stat { stayed: ticket.ps, events: ticket.pe });
    {
        // 원래 호스트가 돌아오기 전에는 먼저 돌아온 사람이 호스트를 맡는다.
        let mut host = room.host.lock().unwrap();
        if claims_host || host.is_none() { *host = Some(member.clone()); }
    }
    member.reconnected.store(true, Ordering::Relaxed);
    Some(room)
}

fn spawn_ticket_refresh(state: &AppState) {
    let periodic = state.clone();
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(TICKET_REFRESH);
        tick.tick().await;
        loop { tick.tick().await; refresh_tickets(&periodic); }
    });
    let on_exit = state.clone();
    tokio::spawn(async move {
        wait_for_shutdown().await;
        eprintln!("Shutdown requested; sending fresh room tickets");
        refresh_tickets(&on_exit);
        tokio::time::sleep(Duration::from_millis(300)).await;
        std::process::exit(0);
    });
}

async fn wait_for_shutdown() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut term = signal(SignalKind::terminate()).expect("install SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    { let _ = tokio::signal::ctrl_c().await; }
}

async fn health(State(state): State<AppState>) -> String {
    let rooms = state.0.rooms.lock().unwrap();
    let public = rooms.values().filter(|room| room.public.load(Ordering::Relaxed)).count();
    format!("ok\nrooms={}\npublic_rooms={}", rooms.len() - public, public)
}
async fn username_available(State(state): State<AppState>, Query(q): Query<NickQuery>) -> Json<Availability> {
    let name = q.name.unwrap_or_default(); let valid = valid_username(&name);
    let available = valid && !state.0.accounts.lock().unwrap().accounts.contains_key(&name);
    Json(Availability { valid, available })
}
async fn register(State(state): State<AppState>, ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Result<Json<Credentials>, JsonRejection>) -> Response {
    let Json(body) = match body { Ok(v) => v, Err(_) => return error(StatusCode::BAD_REQUEST, "invalid_username") };
    if !valid_username(&body.username) { return error(StatusCode::BAD_REQUEST, "invalid_username"); }
    if !valid_password(&body.password) { return error(StatusCode::BAD_REQUEST, "invalid_password"); }
    if !strong_password(&body.password) { return error(StatusCode::BAD_REQUEST, "weak_password"); }
    let ip = client_ip(&state, addr, &headers);
    if !state.hit(&format!("register|{ip}"), 10, Duration::from_secs(3600)) { return error(StatusCode::TOO_MANY_REQUESTS, "rate_limited"); }
    let hash = password_hash(&body.password);
    {
        let mut data = state.0.accounts.lock().unwrap();
        if data.accounts.contains_key(&body.username) { return error(StatusCode::CONFLICT, "username_taken"); }
        data.accounts.insert(body.username.clone(), Account { hash, created: unix_now(), nickname: None, handle: None, uid: Some(new_uid()) });
        if let Err(e) = state.save_accounts(&mut data) { return save_failed("account", e); }
    }
    match state.issue_token(&body.username) {
        Ok(token) => Json(AuthResponse { token, username: body.username, nickname: None, handle: None }).into_response(),
        Err(e) => save_failed("token", e),
    }
}
async fn login(State(state): State<AppState>, body: Result<Json<Credentials>, JsonRejection>) -> Response {
    let Json(body) = match body { Ok(v) => v, Err(_) => return error(StatusCode::BAD_REQUEST, "invalid_credentials") };
    if !valid_username(&body.username) || body.password.is_empty() || body.password.encode_utf16().count() > 128 { return error(StatusCode::BAD_REQUEST, "invalid_credentials"); }
    let now = Instant::now();
    {
        let mut locks = state.0.lockouts.lock().unwrap();
        if locks.len() > 10000 { locks.retain(|_, l| l.locked_until.is_some_and(|u| u > now) || now.duration_since(l.window_start) < LOCK_WINDOW); }
        if let Some(lock) = locks.get_mut(&body.username) {
            if let Some(until) = lock.locked_until {
                if until > now { return locked_response((until - now).as_secs().max(1)); }
                lock.locked_until = None;
            }
            if now.duration_since(lock.window_start) >= LOCK_WINDOW { locks.remove(&body.username); }
        }
    }
    let account = state.0.accounts.lock().unwrap().accounts.get(&body.username).map(|a| (a.hash.clone(), a.nickname.clone(), a.handle.clone()));
    let valid = account.as_ref().map(|a| verify_password(&a.0, &body.password)).unwrap_or_else(|| { let _ = password_hash(&body.password); false });
    if !valid {
        let mut locks = state.0.lockouts.lock().unwrap();
        let lock = locks.entry(body.username.clone()).or_insert(Lockout { fails: 0, strikes: 0, window_start: now, locked_until: None });
        lock.fails += 1;
        if lock.fails >= LOGIN_MAX_FAILS {
            let secs = LOCK_STEPS[(lock.strikes as usize).min(LOCK_STEPS.len() - 1)];
            lock.strikes += 1; lock.fails = 0;
            lock.locked_until = Some(now + Duration::from_secs(secs));
            return locked_response(secs);
        }
        let attempts = lock.fails;
        return (StatusCode::UNAUTHORIZED, Json(serde_json::json!({ "error": "invalid_credentials", "attempts": attempts, "max": LOGIN_MAX_FAILS }))).into_response();
    }
    state.0.lockouts.lock().unwrap().remove(&body.username);
    match state.issue_token(&body.username) {
        Ok(token) => { let account = account.unwrap(); Json(AuthResponse { token, username: body.username, nickname: account.1, handle: account.2 }).into_response() },
        Err(e) => save_failed("token", e),
    }
}
async fn me(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(user) = authenticated(&state, &headers) else { return error(StatusCode::UNAUTHORIZED, "unauthorized") };
    let (nickname, handle) = state.0.accounts.lock().unwrap().accounts.get(&user).map(|a| (a.nickname.clone(), a.handle.clone())).unwrap_or((None, None));
    Json(MeResponse { username: user, nickname, handle }).into_response()
}
async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(token) = bearer(&headers) else { return error(StatusCode::UNAUTHORIZED, "unauthorized") };
    let key = hex(&Sha256::digest(token.as_bytes()));
    let mut data = state.0.accounts.lock().unwrap();
    if data.tokens.remove(&key).is_none() { return error(StatusCode::UNAUTHORIZED, "unauthorized"); }
    if let Err(e) = state.save_accounts(&mut data) { return save_failed("account", e); }
    StatusCode::NO_CONTENT.into_response()
}
async fn set_nickname(State(state): State<AppState>, headers: HeaderMap, body: Result<Json<NicknameBody>, JsonRejection>) -> Response {
    let Some(user) = authenticated(&state, &headers) else { return error(StatusCode::UNAUTHORIZED, "unauthorized") };
    let Json(body) = match body { Ok(v) => v, Err(_) => return error(StatusCode::BAD_REQUEST, "invalid_nickname") };
    let cleared = body.nickname.trim().is_empty();
    if !cleared && !valid_nickname(&body.nickname) { return error(StatusCode::BAD_REQUEST, "invalid_nickname"); }
    if !state.hit(&format!("nickname|{user}"), 60, Duration::from_secs(3600)) { return error(StatusCode::TOO_MANY_REQUESTS, "rate_limited"); }
    let mut data = state.0.accounts.lock().unwrap();
    let handle = data.accounts.get(&user).and_then(|a| a.handle.clone());
    if cleared && handle.is_none() { return error(StatusCode::BAD_REQUEST, "invalid_nickname"); }
    let nickname = if cleared { None } else { Some(body.nickname.trim().to_owned()) };
    if let Some(account) = data.accounts.get_mut(&user) { account.nickname = nickname.clone(); }
    if let Err(e) = state.save_accounts(&mut data) { return save_failed("account", e); }
    Json(MeResponse { username: user, nickname, handle }).into_response()
}
async fn handle_available(State(state): State<AppState>, headers: HeaderMap, Query(q): Query<NickQuery>) -> Json<Availability> {
    let name = q.name.unwrap_or_default(); let valid = valid_handle(&name);
    let me = authenticated(&state, &headers);
    let available = valid && !handle_taken(&state.0.accounts.lock().unwrap(), &name, me.as_deref());
    Json(Availability { valid, available })
}
async fn set_handle(State(state): State<AppState>, headers: HeaderMap, body: Result<Json<HandleBody>, JsonRejection>) -> Response {
    let Some(user) = authenticated(&state, &headers) else { return error(StatusCode::UNAUTHORIZED, "unauthorized") };
    let Json(body) = match body { Ok(v) => v, Err(_) => return error(StatusCode::BAD_REQUEST, "invalid_handle") };
    if !valid_handle(&body.handle) { return error(StatusCode::BAD_REQUEST, "invalid_handle"); }
    if !state.hit(&format!("handle|{user}"), 30, Duration::from_secs(3600)) { return error(StatusCode::TOO_MANY_REQUESTS, "rate_limited"); }
    let mut data = state.0.accounts.lock().unwrap();
    if handle_taken(&data, &body.handle, Some(&user)) { return error(StatusCode::CONFLICT, "handle_taken"); }
    let nickname = match data.accounts.get_mut(&user) { Some(account) => { account.handle = Some(body.handle.clone()); account.nickname.clone() } None => return error(StatusCode::UNAUTHORIZED, "unauthorized") };
    if let Err(e) = state.save_accounts(&mut data) { return save_failed("account", e); }
    Json(MeResponse { username: user, nickname, handle: Some(body.handle) }).into_response()
}
async fn version_file(state: AppState, name: &str) -> Response {
    match tokio::fs::read(state.0.data_dir.join(name)).await {
        Ok(bytes) => ([(header::CONTENT_TYPE, "application/json")], bytes).into_response(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => StatusCode::NOT_FOUND.into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// 버전 JSON의 `pointer`(JSON 포인터) 자리에 적힌 파일로 보낸다.
async fn download_redirect(state: AppState, file: &str, pointer: &str) -> Response {
    let Ok(bytes) = tokio::fs::read(state.0.data_dir.join(file)).await else { return StatusCode::NOT_FOUND.into_response(); };
    let Some(url) = serde_json::from_slice::<serde_json::Value>(&bytes).ok().and_then(|v| v.pointer(pointer).and_then(|u| u.as_str()).map(str::to_owned)) else { return StatusCode::NOT_FOUND.into_response(); };
    let path = url.trim().trim_start_matches('/');
    if !path.starts_with("downloads/") || path.contains("..") || path.contains('\\') { return StatusCode::NOT_FOUND.into_response(); }
    Redirect::temporary(&format!("/{path}")).into_response()
}

async fn ws_upgrade(State(state): State<AppState>, Query(q): Query<WsQuery>, headers: HeaderMap, ws: WebSocketUpgrade) -> Response {
    if !valid_nickname(&q.nick) { return StatusCode::BAD_REQUEST.into_response(); }
    let token = bearer(&headers).or_else(|| requested_protocols(&headers).into_iter().find_map(|p| p.strip_prefix("cloudroom-auth.").map(str::to_owned)));
    let user = match token { Some(t) => match state.resolve_token(&t) { Some(u) => Some(u), None => return StatusCode::UNAUTHORIZED.into_response() }, None => None };
    let permit = match state.0.connections.clone().try_acquire_owned() { Ok(permit) => permit, Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response() };
    ws.max_message_size(TEXT_LIMIT).max_frame_size(TEXT_LIMIT).protocols([PROTOCOL_MOTION.to_owned(), PROTOCOL_COMPACT.to_owned(), PROTOCOL_LEGACY.to_owned()])
        .on_upgrade(move |socket| websocket(socket, state, q.nick.trim().to_owned(), user, permit)).into_response()
}

async fn websocket(socket: WebSocket, state: AppState, nick: String, user: Option<String>, _permit: OwnedSemaphorePermit) {
    let motion = socket.protocol().is_some_and(|protocol| protocol.as_bytes() == PROTOCOL_MOTION.as_bytes());
    let compact = motion || socket.protocol().is_some_and(|protocol| protocol.as_bytes() == PROTOCOL_COMPACT.as_bytes());
    let (tx, mut rx) = mpsc::channel::<Outgoing>(1000);
    let uid = user.as_deref().and_then(|u| account_uid(&state, u));
    let member = Arc::new(Member::new(nick, user, uid, tx, compact, motion));
    let (mut sink, mut stream) = socket.split();
    let who = format!("{} cid={}", member.nick.lock().unwrap().clone(), member.cid);
    let mut end_reason = "closed";
    let mut last_rx = Instant::now();
    let mut ping = tokio::time::interval(PING_INTERVAL);
    ping.tick().await;
    eprintln!("WebSocket: connected {who}");
    loop {
        tokio::select! {
            _ = ping.tick() => {
                if last_rx.elapsed() > IDLE_LIMIT { end_reason = "no traffic from client (idle timeout)"; break; }
                if sink.send(Message::Ping(Vec::new().into())).await.is_err() { end_reason = "ping send failed"; break; }
            }
            outgoing = rx.recv() => {
                let Some(outgoing) = outgoing else { end_reason = "outgoing channel closed"; break };
                if matches!(outgoing, Outgoing::Close) { end_reason = "replaced by a resumed connection"; break; }
                let label = match &outgoing {
                    Outgoing::Text(text) => serde_json::from_str::<serde_json::Value>(text).ok()
                        .and_then(|value| value.get("t").and_then(|kind| kind.as_str()).map(str::to_owned))
                        .unwrap_or_else(|| "invalid-json".to_owned()),
                    Outgoing::Event(..) | Outgoing::Motion(_) => "event".to_owned(),
                    Outgoing::Close => String::new(),
                };
                let msg = match outgoing { Outgoing::Text(s) => Message::Text(s.into()), Outgoing::Event(slot, kind, velocity) => Message::Binary(encode_server_event(slot, kind, velocity, compact).into()), Outgoing::Motion(frame) => Message::Binary(frame.into()), Outgoing::Close => break };
                if sink.send(msg).await.is_err() {
                    eprintln!("WebSocket: failed to send {label} frame");
                    end_reason = "frame send failed";
                    break;
                }
                if label != "event" { eprintln!("WebSocket: sent {label} frame"); }
            }
            incoming = stream.next() => {
                last_rx = Instant::now();
                match incoming {
                    Some(Ok(Message::Text(text))) => handle_text(&state, &member, text.as_str()),
                    Some(Ok(Message::Binary(bytes))) => handle_events(&member, &bytes),
                    Some(Ok(Message::Close(_))) => { end_reason = "client sent close frame"; break; }
                    None => { end_reason = "connection ended without close frame"; break; }
                    Some(Err(error)) => { eprintln!("WebSocket: receive error for {who}: {error}"); end_reason = "receive error"; break; }
                    _ => {}
                }
            }
        }
    }
    let room = member.room();
    eprintln!("WebSocket: disconnected {who}: {end_reason}; in room: {}", room.as_ref().map(|r| r.code.as_str()).unwrap_or("-"));
    if let Some(room) = room {
        member.offline.store(true, Ordering::Relaxed);
        send_members(&room, None);
        if !member.left.load(Ordering::Relaxed) { schedule_removal(&state, &member, OFFLINE_GRACE); }
    }
}

fn schedule_removal(state: &AppState, member: &Arc<Member>, grace: Duration) {
    let state = state.clone();
    let member = member.clone();
    tokio::spawn(async move {
        tokio::time::sleep(grace).await;
        if !member.is_online() {
            eprintln!("Room: {} did not return within the grace period ({}s); removing", member.nick.lock().unwrap(), grace.as_secs());
            leave_room(&state, &member);
        }
    });
}

fn handle_text(state: &AppState, member: &Arc<Member>, text: &str) {
    if text.len() > TEXT_LIMIT { return; }
    let Ok(message) = serde_json::from_str::<ClientMessage>(text) else {
        eprintln!("WebSocket: ignored malformed client message");
        return;
    };
    if member.left.load(Ordering::Relaxed) && message.t != "leave" { return; }
    if matches!(message.t.as_str(), "create" | "join" | "join_random" | "resume") {
        identify_guest(member, message.gid.as_deref());
        if message.t == "create" { eprintln!("WebSocket: received create request"); }
        if member.room.lock().unwrap().is_some() { send_error(member, "already_in_room"); return; }
    }
    match message.t.as_str() {
        "create" => {
            let mut rooms = state.0.rooms.lock().unwrap();
            if rooms.len() >= state.0.max_rooms { send_error(member, "server_full"); return; }
            for _ in 0..20 {
                let code = new_code(); if rooms.contains_key(&code) { continue; }
                let room = Arc::new(Room::new(code.clone(), new_uid(), state.0.room_size, Some(member.clone())));
                // 사용자가 기본값으로 고정한 공개/채팅 설정으로 띄운다.
                room.public.store(message.public.unwrap_or(false), Ordering::Relaxed);
                if message.chat == Some(true) { room.chat.store(true, Ordering::Relaxed); room.chat_at.store(unix_now(), Ordering::Relaxed); }
                rooms.insert(code.clone(), room.clone()); drop(rooms);
                if add_member(&room, member.clone()) {
                    eprintln!("WebSocket: created room and queued joined response");
                    send_members(&room, Some(member));
                    return;
                }
                rooms = state.0.rooms.lock().unwrap();
            }
            send_error(member, "server_full");
        }
        "join" => {
            let code = message.code.unwrap_or_default().trim().to_ascii_uppercase();
            if !valid_room_code(&code) { send_error(member, "not_found"); return; }
            let room = state.0.rooms.lock().unwrap().get(&code).cloned();
            let Some(room) = room else { send_error(member, "not_found"); return; };
            if let Some(key) = own_offline_seat(&room, member) {
                handle_text(state, member, &serde_json::json!({ "t": "resume", "code": room.code, "key": key }).to_string());
                return;
            }
            if let Some(token) = message.ticket.as_deref() { seed_stats(&room, member, token); }
            if !add_member(&room, member.clone()) { send_error(member, "room_full"); return; }
            send_members(&room, Some(member));
        }
        "join_random" => {
            let mut candidates: Vec<Arc<Room>> = state.0.rooms.lock().unwrap().values()
                .filter(|room| room.public.load(Ordering::Relaxed) && { let slots = room.slots.lock().unwrap(); slots.iter().any(Option::is_none) && slots.iter().flatten().any(|m| m.is_online()) })
                .cloned().collect();
            let mut rng = OsRng;
            while !candidates.is_empty() {
                let room = candidates.swap_remove(rng.gen_range(0..candidates.len()));
                if let Some(key) = own_offline_seat(&room, member) {
                    handle_text(state, member, &serde_json::json!({ "t": "resume", "code": room.code, "key": key }).to_string());
                    return;
                }
                if add_member(&room, member.clone()) { send_members(&room, Some(member)); return; }
            }
            send_error(member, "no_public_rooms");
        }
        "resume" => {
            let code = message.code.unwrap_or_default().trim().to_ascii_uppercase();
            let key = message.key.unwrap_or_default();
            if !valid_room_code(&code) || key.is_empty() { send_error(member, "not_found"); return; }
            let has_seat = |room: &Room| room.slots.lock().unwrap().iter().flatten().any(|m| m.resume_key == key);
            let room = state.0.rooms.lock().unwrap().get(&code).cloned().filter(|room| has_seat(room));
            let Some(room) = room else {
                match message.ticket.as_deref().and_then(|ticket| restore_seat(state, member, ticket)) {
                    Some(room) => {
                        eprintln!("Room {}: {} restored their seat from a ticket", room.code, member.nick.lock().unwrap());
                        send_members(&room, Some(member));
                    }
                    None => send_error(member, "not_found"),
                }
                return;
            };
            let old = {
                let mut slots = room.slots.lock().unwrap();
                let seat = slots.iter_mut().enumerate().find_map(|(index, seat)| seat.as_mut().filter(|m| m.resume_key == key).map(|seat| (index, seat)));
                let Some((index, seat)) = seat else { send_error(member, "not_found"); return; };
                let old = std::mem::replace(seat, member.clone());
                *member.slot.lock().unwrap() = Some(index);
                *member.room.lock().unwrap() = Some(Arc::downgrade(&room));
                *member.joined_at.lock().unwrap() = *old.joined_at.lock().unwrap();
                member.events.store(old.events.load(Ordering::Relaxed), Ordering::Relaxed);
                member.join_seq.store(old.join_seq.load(Ordering::Relaxed), Ordering::Relaxed);
                old
            };
            {
                let mut host = room.host.lock().unwrap();
                if host.as_ref().is_some_and(|h| Arc::ptr_eq(h, &old)) { *host = Some(member.clone()); }
            }
            let was_left = old.left.load(Ordering::Relaxed);
            member.reconnected.store(!was_left, Ordering::Relaxed);
            eprintln!("Room {}: {} resumed their seat ({})", room.code, member.nick.lock().unwrap(), if was_left { "returned after leaving" } else { "reconnected after connection loss" });
            old.offline.store(false, Ordering::Relaxed);
            old.room.lock().unwrap().take();
            old.slot.lock().unwrap().take();
            let _ = old.tx.try_send(Outgoing::Close);
            send_members(&room, Some(member));
        }
        // 방 설정은 호스트만 바꾼다.
        kind @ ("visibility" | "chat_enable" | "chat_disable") => {
            let Some(room) = member.room() else { return; };
            if room.is_host(member) {
                match kind {
                    "visibility" => room.public.store(message.public.unwrap_or(false), Ordering::Relaxed),
                    "chat_enable" => if !room.chat.swap(true, Ordering::Relaxed) { room.chat_at.store(unix_now(), Ordering::Relaxed); },
                    _ => if room.chat_unlock_ms().is_some() { room.chat.store(false, Ordering::Relaxed); room.chat_at.store(0, Ordering::Relaxed); },
                }
            }
            send_members(&room, None);
        }
        "chat" => {
            let Some(room) = member.room() else { return; };
            if !room.chat.load(Ordering::Relaxed) { return; }
            let Some(text) = message.text.as_deref().map(clean_chat).filter(|t| !t.is_empty()) else { return; };
            if let Err(wait) = chat_allowed(member) {
                member.send_json(serde_json::json!({ "t": "chat_blocked", "ms": wait }));
                return;
            }
            let Some(slot) = *member.slot.lock().unwrap() else { return; };
            let emoji = member.sounds.lock().unwrap().emoji.clone();
            let payload = serde_json::json!({ "t": "chat", "slot": slot, "cid": member.cid, "nick": member.nick.lock().unwrap().clone(), "emoji": emoji, "text": text, "time": unix_ms() }).to_string();
            for recipient in room.online_members() { let _ = recipient.tx.try_send(Outgoing::Text(payload.clone())); }
        }
        "profile" => {
            let Some(room) = member.room() else { return; };
            let Some(index) = message.slot else { return; };
            let target = room.slots.lock().unwrap().get(index).cloned().flatten();
            let Some(target) = target else { return; };
            let (handle, created) = match &target.user {
                Some(user) => state.0.accounts.lock().unwrap().accounts.get(user).map(|a| (a.handle.clone(), Some(a.created))).unwrap_or((None, None)),
                None => (None, None),
            };
            let emoji = target.sounds.lock().unwrap().emoji.clone();
            let (past_stayed, past_events) = room.stats.lock().unwrap().get(&stat_key(&target)).map(|s| (s.stayed, s.events)).unwrap_or((0, 0));
            let reply = serde_json::json!({ "t": "profile", "slot": index, "nick": target.nick.lock().unwrap().clone(), "emoji": emoji, "handle": handle, "created": created, "stayed": past_stayed + (unix_now() - *target.joined_at.lock().unwrap()).max(0), "events": past_events + target.events.load(Ordering::Relaxed) });
            member.send_json(reply);
        }
        "nick" => {
            let Some(nick) = message.nick.map(|n| n.trim().to_owned()).filter(|n| valid_nickname(n)) else { return; };
            *member.nick.lock().unwrap() = nick;
            if let Some(room) = member.room() { send_members(&room, None); }
        }
        "sounds" => {
            *member.sounds.lock().unwrap() = SoundSlots { key: clean_sound(message.key), mouse: clean_sound(message.mouse), pen: clean_sound(message.pen), emoji: clean_emoji(message.emoji) };
            if let Some(room) = member.room() { send_members(&room, None); }
        }
        "leave" => {
            eprintln!("Room: {} left on request (seat kept offline for {}s)", member.nick.lock().unwrap(), LEAVE_GRACE.as_secs());
            if let Some(room) = member.room() {
                // 나가기 전에 마지막 기록이 든 입장권을 보낸다. 오래 지난 뒤 돌아와도 기록을 이어 가는 데 쓴다.
                send_ticket(&room, member);
                if !member.left.swap(true, Ordering::Relaxed) {
                    member.offline.store(true, Ordering::Relaxed);
                    {
                        // 자신은 위에서 오프라인이 되었으므로 들어 있지 않다.
                        let others = room.online_members();
                        let mut host = room.host.lock().unwrap();
                        if host.as_ref().is_some_and(|h| Arc::ptr_eq(h, member)) && !others.is_empty() {
                            *host = Some(others[OsRng.gen_range(0..others.len())].clone());
                        }
                    }
                    send_members(&room, None);
                    schedule_removal(state, member, LEAVE_GRACE);
                }
            }
            send(member, ServerMessage { t: "left".into(), ..Default::default() });
        }
        _ => {}
    }
}
// 클라이언트가 보낸 입력 프레임을 (종류, 세기) 목록으로 푼다. 형식이 맞지 않으면 None.
fn parse_client_events(bytes: &[u8], compact: bool) -> Option<Vec<(u8, u8)>> {
    let size = if compact { 1 } else { CLIENT_EVENT_SIZE };
    if bytes.len() < size || !bytes.len().is_multiple_of(size) || bytes.len() / size > MAX_FRAME_EVENTS { return None; }
    Some(bytes.chunks_exact(size).map(|event| (event[0], if compact { DEFAULT_VELOCITY } else { event[1] })).collect())
}

// 서버가 클라이언트에게 보낼 입력 프레임 하나를 만든다.
fn encode_server_event(slot: u8, kind: u8, velocity: u8, compact: bool) -> Vec<u8> {
    if compact { vec![slot, kind] } else { vec![slot, kind, velocity] }
}

// 펜 움직임 프레임이면 받는 쪽에 보낼 프레임(앞에 자리를 붙인 것)을 만든다.
fn relay_motion(slot: u8, bytes: &[u8]) -> Option<Vec<u8>> {
    let (&PEN_MOTION, samples) = bytes.split_first()? else { return None };
    (!samples.is_empty() && samples.len().is_multiple_of(2) && samples.len() / 2 <= MAX_FRAME_MOTIONS).then(|| [&[slot], bytes].concat())
}

// 펜 움직임은 이 형식을 아는 사람에게만 전달한다. 입력으로 세지 않고, 저장하거나 기록하지 않는다.
fn handle_motion(member: &Arc<Member>, bytes: &[u8]) {
    let Some(room) = member.room() else { return };
    let slot = member.slot.lock().unwrap().unwrap_or(0).min(255) as u8;
    let Some(frame) = relay_motion(slot, bytes) else { return };
    if member.guard.lock().unwrap().blocked || !consume(&member.motion_limiter, 20.0) { return; }
    for recipient in room.slots.lock().unwrap().iter().flatten() {
        if recipient.motion && !Arc::ptr_eq(recipient, member) && recipient.is_online() { let _ = recipient.tx.try_send(Outgoing::Motion(frame.clone())); }
    }
}

fn handle_events(member: &Arc<Member>, bytes: &[u8]) {
    if member.left.load(Ordering::Relaxed) { return; }
    if member.motion && bytes.first() == Some(&PEN_MOTION) { return handle_motion(member, bytes); }
    let Some(events) = parse_client_events(bytes, member.compact) else { return };
    let Some(room) = member.room() else { return; };
    let slot = member.slot.lock().unwrap().unwrap_or(0).min(255) as u8;
    for (kind, velocity) in events {
        if !KNOWN_KINDS.contains(&kind) { continue; }
        // 입력 폭주로 막힌 사용자의 입력은 세지도, 다른 사람에게 전달하지도 않는다. (입력 중 표시도 뜨지 않는다)
        // 긋기(33~35)는 펜이 닿은 입력(32)에 이어지는 소리라 따로 세지 않는다.
        if (33..=35).contains(&kind) {
            if member.guard.lock().unwrap().blocked { continue; }
        } else if !member.guard.lock().unwrap().observe(Instant::now()) { continue; }
        else { member.events.fetch_add(1, Ordering::Relaxed); } // 전달 제한(초당 10개)에 걸린 입력도 실제 입력으로 센다.
        // 긋기가 이어지거나(34) 끝났다는 신호(35)를 빠뜨리면 받는 쪽의 길이가 달라지므로 입력 제한과 따로 센다.
        if !(if matches!(kind, 34 | 35) { consume(&member.motion_limiter, 20.0) } else { consume_event(member) }) { continue; }
        let slots = room.slots.lock().unwrap();
        for recipient in slots.iter().flatten() {
            if !Arc::ptr_eq(recipient, member) && recipient.is_online() { let _ = recipient.tx.try_send(Outgoing::Event(slot, kind, velocity)); }
        }
    }
}
// 입력 폭주 차단: 10초 넘게 1초에 8회 이상 계속 입력하는 사용자는, 1초에 5회 이하로 내려갈 때까지 입력이 막힌다.
// 막힌 동안에도 도착하는 입력으로 속도를 계속 재므로, 계속 빠르게 입력하면 막힌 상태가 이어진다.
const FLOOD_RATE: u32 = 8;
const FLOOD_SECONDS: u32 = 10;
const FLOOD_RELEASE_RATE: u32 = 5;

struct InputGuard { second_start: Instant, count: u32, streak: u32, blocked: bool }

impl InputGuard {
    fn new(now: Instant) -> Self { InputGuard { second_start: now, count: 0, streak: 0, blocked: false } }

    // 1초가 끝날 때마다 그 1초 동안의 입력 수로 상태를 바꾼다.
    fn finish_second(&mut self, count: u32) {
        if self.blocked {
            if count <= FLOOD_RELEASE_RATE { self.blocked = false; self.streak = 0; }
        } else if count >= FLOOD_RATE {
            self.streak += 1;
            if self.streak > FLOOD_SECONDS { self.blocked = true; }
        } else {
            self.streak = 0;
        }
    }

    // 입력이 하나 도착할 때 부른다. 이 입력을 받아들여도 되면 true.
    fn observe(&mut self, now: Instant) -> bool {
        let elapsed = now.saturating_duration_since(self.second_start).as_secs();
        if elapsed >= 1 {
            let finished = self.count;
            self.finish_second(finished);
            // 입력이 없던 1초들은 0회로 센다. 오래 쉬었으면 상태가 풀린다.
            for _ in 1..elapsed.min(FLOOD_SECONDS as u64 + 2) { self.finish_second(0); }
            self.second_start += Duration::from_secs(elapsed);
            self.count = 0;
        }
        self.count += 1;
        !self.blocked
    }
}

fn consume_event(member: &Arc<Member>) -> bool { consume(&member.limiter, 10.0) }

// 초당 rate개까지만 통과시킨다.
fn consume(limiter: &Mutex<(f64, Instant)>, rate: f64) -> bool {
    let now = Instant::now(); let mut limiter = limiter.lock().unwrap();
    limiter.0 = (limiter.0 + now.duration_since(limiter.1).as_secs_f64() * rate).min(rate); limiter.1 = now;
    if limiter.0 < 1.0 { return false; } limiter.0 -= 1.0; true
}

fn own_offline_seat(room: &Room, member: &Member) -> Option<String> {
    let gid = member.gid.lock().unwrap().clone();
    if member.uid.is_none() && gid.is_none() { return None; }
    room.slots.lock().unwrap().iter().flatten()
        .find(|seat| !seat.is_online()
            && (member.uid.is_some() && seat.uid == member.uid || gid.is_some() && *seat.gid.lock().unwrap() == gid))
        .map(|seat| seat.resume_key.clone())
}

fn add_member(room: &Arc<Room>, member: Arc<Member>) -> bool {
    let mut slots = room.slots.lock().unwrap();
    let Some(slot) = slots.iter().position(Option::is_none) else { return false; };
    slots[slot] = Some(member.clone());
    *member.joined_at.lock().unwrap() = unix_now(); member.events.store(0, Ordering::Relaxed);
    member.join_seq.store(room.next_seq.fetch_add(1, Ordering::Relaxed), Ordering::Relaxed);
    *member.slot.lock().unwrap() = Some(slot); *member.room.lock().unwrap() = Some(Arc::downgrade(room));
    eprintln!("Room {}: {} joined (slot {slot}, {} members)", room.code, member.nick.lock().unwrap(), slots.iter().flatten().count());
    true
}
fn send_members(room: &Arc<Room>, joined: Option<&Arc<Member>>) {
    let slots = room.slots.lock().unwrap();
    let members: Vec<MemberInfo> = slots.iter().enumerate().filter_map(|(i, m)| m.as_ref().map(|m| {
        let sounds = m.sounds.lock().unwrap(); MemberInfo { slot: i, order: m.join_seq.load(Ordering::Relaxed), offline: !m.is_online(), reconnected: m.reconnected.load(Ordering::Relaxed), nick: m.nick.lock().unwrap().clone(), cid: m.cid.clone(), uid: m.uid.clone(), emoji: sounds.emoji.clone(), key: sounds.key.clone(), mouse: sounds.mouse.clone(), pen: sounds.pen.clone() }
    })).collect();
    let recipients: Vec<Arc<Member>> = slots.iter().flatten().filter(|m| m.is_online()).cloned().collect();
    drop(slots);
    let public = room.public.load(Ordering::Relaxed);
    let chat = room.chat.load(Ordering::Relaxed);
    let chat_lock = room.chat_unlock_ms();
    let host = room.host.lock().unwrap().as_ref().and_then(|host| *host.slot.lock().unwrap());
    for member in recipients {
        let is_joined = joined.is_some_and(|j| Arc::ptr_eq(j, &member));
        send(&member, ServerMessage { t: if is_joined { "joined" } else { "members" }.into(), code: is_joined.then(|| room.code.clone()), me: if is_joined { *member.slot.lock().unwrap() } else { None }, members: Some(members.clone()), public: Some(public), host, chat: Some(chat), chat_lock, ..Default::default() });
        if is_joined {
            member.send_json(serde_json::json!({ "t": "resume", "code": room.code, "key": member.resume_key }));
        }
        send_ticket(room, &member);
    }
}
fn leave_room(state: &AppState, member: &Arc<Member>) {
    let Some(room) = member.room.lock().unwrap().take().and_then(|r| r.upgrade()) else { return; };
    let code = room.code.clone();
    let slot = member.slot.lock().unwrap().take();
    {
        let stayed = (unix_now() - *member.joined_at.lock().unwrap()).max(0);
        let events = member.events.swap(0, Ordering::Relaxed);
        let mut stats = room.stats.lock().unwrap();
        let stat = stats.entry(stat_key(member)).or_default();
        stat.stayed += stayed; stat.events += events;
    }
    let mut slots = room.slots.lock().unwrap();
    if let Some(i) = slot { if slots.get(i).and_then(Option::as_ref).is_some_and(|m| Arc::ptr_eq(m, member)) { slots[i] = None; } }
    let empty = slots.iter().all(Option::is_none);
    let online: Vec<&Arc<Member>> = slots.iter().flatten().filter(|m| m.is_online()).collect();
    let remaining: Vec<&Arc<Member>> = if online.is_empty() { slots.iter().flatten().collect() } else { online };
    let successor = (!remaining.is_empty()).then(|| remaining[OsRng.gen_range(0..remaining.len())].clone()); drop(slots);
    {
        let mut host = room.host.lock().unwrap();
        if host.as_ref().is_some_and(|h| Arc::ptr_eq(h, member)) { *host = successor; }
    }
    eprintln!("Room {code}: {} removed (slot {}, was offline: {}){}", member.nick.lock().unwrap(), slot.map(|i| i.to_string()).unwrap_or_else(|| "-".into()), !member.is_online(), if empty { "; room closed" } else { "" });
    if empty {
        state.0.rooms.lock().unwrap().remove(&code);
        // 다시 만든 방이 닫히면 남은 입장권으로 또 만들지 못하게 한다.
        if room.restore.lock().unwrap().is_some() { state.0.closed_rooms.lock().unwrap().insert(room.rid.clone(), Instant::now()); }
    } else { send_members(&room, None); }
}
fn send(member: &Arc<Member>, message: ServerMessage) {
    if let Ok(json) = serde_json::to_string(&message) {
        let kind = message.t;
        if member.tx.try_send(Outgoing::Text(json)).is_err() {
            eprintln!("WebSocket: failed to queue {kind} response");
        }
    }
}
const CHAT_BURST: usize = 10;
const CHAT_WINDOW: Duration = Duration::from_secs(10);
const CHAT_COOLDOWN: Duration = Duration::from_secs(5);

fn chat_allowed(member: &Member) -> Result<(), u64> {
    let now = Instant::now();
    let wait = CHAT_COOLDOWN.as_millis() as u64;
    let mut flood = member.chat_flood.lock().unwrap();
    if let Some(until) = flood.1 {
        if now < until {
            flood.1 = Some(now + CHAT_COOLDOWN);
            return Err(wait);
        }
        flood.1 = None;
        flood.0.clear();
    }
    while flood.0.front().is_some_and(|sent| now.duration_since(*sent) > CHAT_WINDOW) { flood.0.pop_front(); }
    if flood.0.len() >= CHAT_BURST {
        flood.1 = Some(now + CHAT_COOLDOWN);
        return Err(wait);
    }
    flood.0.push_back(now);
    Ok(())
}

fn send_error(member: &Arc<Member>, error: &str) { send(member, ServerMessage { t: "error".into(), error: Some(error.into()), ..Default::default() }); }

fn valid_id(s: &str, max: usize) -> bool { (3..=max).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.') }
fn valid_username(s: &str) -> bool { valid_id(s, 32) }
fn valid_password(s: &str) -> bool { (8..=32).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_graphic()) }
fn strong_password(s: &str) -> bool { s.bytes().any(|b| b.is_ascii_alphabetic()) && s.bytes().any(|b| b.is_ascii_digit()) }
fn valid_handle(s: &str) -> bool { valid_id(s, 16) }
fn handle_taken(data: &AccountData, handle: &str, except: Option<&str>) -> bool {
    data.accounts.iter().any(|(user, account)| Some(user.as_str()) != except && account.handle.as_deref().is_some_and(|h| h.eq_ignore_ascii_case(handle)))
}
fn clean_emoji(s: Option<String>) -> Option<String> { s.map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty() && s.len() <= 40 && s.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')) }
fn valid_nickname(s: &str) -> bool {
    let s = s.trim(); let count = s.graphemes(true).count();
    !s.is_empty() && s.encode_utf16().count() <= 1024 && count <= 128 && s.chars().all(|c| !c.is_control() && !matches!(c as u32, 0x202a..=0x202e | 0x2066..=0x2069))
}
fn valid_room_code(s: &str) -> bool { s.len() == 6 && s.bytes().all(|b| CODE_ALPHABET.contains(&b)) }
fn clean_sound(s: Option<String>) -> Option<String> { s.map(|s| s.trim().to_owned()).filter(|s| !s.is_empty() && s.len() <= 64 && !s.chars().any(char::is_control)) }
fn password_hash(password: &str) -> String {
    let mut salt = [0u8;16]; OsRng.fill_bytes(&mut salt); let mut hash = [0u8;32];
    pbkdf2_hmac::<Sha256>(password.as_bytes(), &salt, PBKDF2_ITERATIONS, &mut hash);
    format!("pbkdf2-sha256${}${}${}", PBKDF2_ITERATIONS, STANDARD.encode(salt), STANDARD.encode(hash))
}
fn verify_password(stored: &str, password: &str) -> bool {
    let mut parts = stored.split('$');
    if parts.next() != Some("pbkdf2-sha256") { return false; }
    let Ok(iterations) = parts.next().unwrap_or_default().parse::<u32>() else { return false; };
    let (Ok(salt), Ok(expected)) = (STANDARD.decode(parts.next().unwrap_or_default()), STANDARD.decode(parts.next().unwrap_or_default())) else { return false; };
    if expected.len() != 32 || iterations == 0 || iterations > 2_000_000 { return false; }
    let mut actual = vec![0u8; expected.len()]; pbkdf2_hmac::<Sha256>(password.as_bytes(), &salt, iterations, &mut actual);
    bool::from(actual.as_slice().ct_eq(&expected))
}
fn authenticated(state: &AppState, headers: &HeaderMap) -> Option<String> { bearer(headers).and_then(|t| state.resolve_token(&t)) }
fn bearer(headers: &HeaderMap) -> Option<String> { headers.get(header::AUTHORIZATION)?.to_str().ok()?.strip_prefix("Bearer ").map(|s| s.trim().to_owned()) }
fn requested_protocols(headers: &HeaderMap) -> Vec<String> { headers.get("sec-websocket-protocol").and_then(|v| v.to_str().ok()).unwrap_or("").split(',').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect() }
fn client_ip(state: &AppState, addr: SocketAddr, headers: &HeaderMap) -> String {
    if state.0.trust_proxy { if let Some(ip) = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()).and_then(|s| s.split(',').next()).map(str::trim) { return ip.to_owned(); } }
    addr.ip().to_string()
}
fn locked_response(retry_after: u64) -> Response {
    (StatusCode::TOO_MANY_REQUESTS, Json(serde_json::json!({ "error": "locked", "retryAfter": retry_after }))).into_response()
}
fn save_failed(what: &str, e: String) -> Response {
    eprintln!("{what} save failed: {e}");
    error(StatusCode::INTERNAL_SERVER_ERROR, "server_error")
}
fn error(status: StatusCode, code: &str) -> Response { (status, Json(serde_json::json!({ "error": code }))).into_response() }
// 다른 사용자에게 공개되는 계정 식별자. 로그인 ID와 무관한 무작위 값이며, 클라이언트가 사용자별 음소거를 기억하는 데 쓴다.
fn new_uid() -> String { let mut bytes = [0u8; 12]; OsRng.fill_bytes(&mut bytes); base64_url(&bytes) }
fn account_uid(state: &AppState, user: &str) -> Option<String> {
    let mut data = state.0.accounts.lock().unwrap();
    let account = data.accounts.get_mut(user)?;
    if let Some(uid) = &account.uid { return Some(uid.clone()); }
    let uid = new_uid();
    account.uid = Some(uid.clone());
    if let Err(e) = state.save_accounts(&mut data) { eprintln!("account save failed: {e}"); }
    Some(uid)
}
fn new_code() -> String { let mut rng = OsRng; (0..6).map(|_| CODE_ALPHABET[rng.gen_range(0..CODE_ALPHABET.len())] as char).collect() }
fn base64_url(b: &[u8]) -> String { URL_SAFE_NO_PAD.encode(b) }
fn hex(b: &[u8]) -> String { b.iter().map(|v| format!("{v:02X}")).collect() }
fn unix_ms() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis() as i64 }
fn clean_chat(text: &str) -> String {
    let mut out = String::new();
    let mut newlines = 0;
    for c in text.chars() {
        if c == '\n' {
            if newlines < 2 { out.push(c); }
            newlines += 1;
            continue;
        }
        if c.is_control() { continue; }
        newlines = 0;
        out.push(c);
    }
    out.trim().chars().take(200).collect()
}
fn unix_now() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64 }
fn env_int(name: &str, fallback: i64, min: i64, max: i64) -> i64 { std::env::var(name).ok().and_then(|v| v.parse().ok()).map(|v: i64| v.clamp(min, max)).unwrap_or(fallback) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_frames_follow_the_negotiated_protocol() {
        // v1: [종류, 세기]를 그대로 푼다. 세기가 들어 있어야 한다.
        assert_eq!(parse_client_events(&[16, 255, 40, 200], false), Some(vec![(16, 255), (40, 200)]));
        assert_eq!(parse_client_events(&[16], false), None, "v1은 2바이트 단위");
        // v2: 종류만 오고, 세기는 255로 채운다.
        assert_eq!(parse_client_events(&[16, 40, 41], true), Some(vec![(16, 255), (40, 255), (41, 255)]));
        assert_eq!(parse_client_events(&[], true), None);
        // 한 프레임에 담을 수 있는 입력 수 한도는 두 형식 모두 같다.
        assert!(parse_client_events(&vec![16; MAX_FRAME_EVENTS], true).is_some());
        assert!(parse_client_events(&vec![16; MAX_FRAME_EVENTS + 1], true).is_none());
        assert!(parse_client_events(&vec![16; MAX_FRAME_EVENTS * 2], false).is_some());
        assert!(parse_client_events(&vec![16; MAX_FRAME_EVENTS * 2 + 2], false).is_none());
        // 서버가 보내는 프레임: v1은 3바이트, v2는 2바이트.
        assert_eq!(encode_server_event(3, 16, 255, false), vec![3, 16, 255]);
        assert_eq!(encode_server_event(3, 16, 255, true), vec![3, 16]);
    }

    #[test]
    fn pen_motion_reaches_only_those_who_know_it() {
        assert_eq!(relay_motion(3, &[36, 1, 255, 2, 254]), Some(vec![3, 36, 1, 255, 2, 254]));
        assert_eq!(relay_motion(3, &[36]), None);
        assert_eq!(relay_motion(3, &[36, 1]), None);
        assert_eq!(relay_motion(3, &[33, 1, 1]), None);
        assert_eq!(relay_motion(3, &[&[36][..], &[1; 2 * MAX_FRAME_MOTIONS + 2]].concat()), None);
        assert!(!KNOWN_KINDS.contains(&PEN_MOTION));

        let join = |motion| { let (tx, rx) = mpsc::channel(8); (Arc::new(Member::new("n".into(), None, None, tx, true, motion)), rx) };
        let ((sender, _own), (new, mut new_rx), (old, mut old_rx)) = (join(true), join(true), join(false));
        let room = Arc::new(Room::new("ABCDEF".into(), "r".into(), 3, None));
        for (slot, member) in [&sender, &new, &old].into_iter().enumerate() {
            *member.slot.lock().unwrap() = Some(slot);
            *member.room.lock().unwrap() = Some(Arc::downgrade(&room));
            room.slots.lock().unwrap()[slot] = Some(member.clone());
        }
        handle_events(&sender, &[36, 5, 6]);
        assert!(matches!(new_rx.try_recv(), Ok(Outgoing::Motion(frame)) if frame == [0, 36, 5, 6]));
        assert!(old_rx.try_recv().is_err());
        assert_eq!(sender.events.load(Ordering::Relaxed), 0);
        // 움직임을 모르는 형식으로 접속했으면 보내도 전달하지 않는다.
        handle_events(&old, &[36, 100, 101]);
        assert!(new_rx.try_recv().is_err());
        // 입력 제한에 걸려도 긋기가 이어지거나 끝났다는 신호는 전달한다.
        for _ in 0..15 { handle_events(&sender, &[33]); while new_rx.try_recv().is_ok() {} }
        handle_events(&sender, &[33]);
        assert!(new_rx.try_recv().is_err());
        for kind in [34, 35] {
            handle_events(&sender, &[kind]);
            assert!(matches!(new_rx.try_recv(), Ok(Outgoing::Event(0, sent, _)) if sent == kind));
        }
    }

    // 1초에 per_second회씩 seconds초 동안 입력한다. (start부터 시작해 끝난 시각을 돌려준다)
    fn type_for(guard: &mut InputGuard, start: Instant, from_second: u64, seconds: u64, per_second: u64) -> (Instant, bool) {
        let mut last_allowed = true;
        for second in from_second..from_second + seconds {
            for n in 0..per_second {
                let at = start + Duration::from_millis(second * 1000 + n * (1000 / per_second.max(1)));
                last_allowed = guard.observe(at);
            }
        }
        (start + Duration::from_secs(from_second + seconds), last_allowed)
    }

    #[test]
    fn input_guard_blocks_after_ten_seconds_of_fast_typing_and_releases_below_five_per_second() {
        let start = Instant::now();
        let mut guard = InputGuard::new(start);
        // 1초에 8회로 10초 동안은 아직 막지 않는다.
        let (_, allowed) = type_for(&mut guard, start, 0, 10, 8);
        assert!(allowed, "10초까지는 막지 않는다");
        // 10초를 넘기면(11번째 1초가 끝나는 순간) 막힌다.
        let (_, allowed) = type_for(&mut guard, start, 10, 2, 8);
        assert!(!allowed, "10초를 넘으면 막는다");
        // 막힌 뒤에도 1초에 6회로 계속 입력하면 풀리지 않는다.
        let (_, allowed) = type_for(&mut guard, start, 12, 3, 6);
        assert!(!allowed, "5회를 넘게 계속 입력하면 계속 막는다");
        // 1초에 5회 이하로 내려가면 풀린다.
        let (_, allowed) = type_for(&mut guard, start, 15, 3, 5);
        assert!(allowed, "1초에 5회 이하면 풀린다");
    }

    #[test]
    fn input_guard_does_not_block_short_bursts_or_slower_typing() {
        let start = Instant::now();
        let mut guard = InputGuard::new(start);
        // 7회/초는 오래 해도 막지 않는다.
        let (_, allowed) = type_for(&mut guard, start, 0, 30, 7);
        assert!(allowed);
        // 8회/초를 9초 하고 잠깐 쉬면 연속이 끊겨서 다시 10초를 채워야 막힌다.
        let mut guard = InputGuard::new(start);
        let (_, allowed) = type_for(&mut guard, start, 0, 9, 8);
        assert!(allowed);
        let (_, allowed) = type_for(&mut guard, start, 10, 9, 8);
        assert!(allowed, "중간에 1초 쉬면 연속 시간이 처음부터 다시 쌓인다");
    }

    #[test]
    fn input_guard_releases_after_a_long_pause() {
        let start = Instant::now();
        let mut guard = InputGuard::new(start);
        type_for(&mut guard, start, 0, 12, 8);
        assert!(!guard.observe(start + Duration::from_millis(12_500)), "막힌 상태");
        assert!(guard.observe(start + Duration::from_secs(40)), "오래 쉬면 풀린다");
    }

    fn init_keys() { let _ = TICKET_KEYS.set(TicketKeys { secret: vec![7u8; 32], boot: "test".into() }); }

    #[test]
    fn issued_gid_verifies_and_forgeries_do_not() {
        init_keys();
        let (id, token) = issue_gid();
        assert_eq!(verify_gid(&token), Some(id.clone()));
        // 다른 id에 같은 서명을 붙이거나, 서명을 고치거나, 형식이 틀리면 거부한다.
        let signature = token.split_once('.').unwrap().1;
        assert_eq!(verify_gid(&format!("other-id.{signature}")), None);
        assert_eq!(verify_gid(&format!("{id}.{}A", signature)), None);
        assert_eq!(verify_gid(&id), None);
        assert_eq!(verify_gid(""), None);
        assert_eq!(verify_gid(&format!(".{signature}")), None);
    }

    fn test_member(uid: Option<&str>) -> Arc<Member> {
        let (tx, _rx) = mpsc::channel(8);
        let member = Member::new("n".into(), None, uid.map(str::to_owned), tx, false, false);
        Arc::new(Member { slot: Mutex::new(Some(0)), joined_at: Mutex::new(unix_now() - 100), events: AtomicU64::new(7), ..member })
    }

    #[test]
    fn an_old_ticket_refills_the_stats_of_the_same_account_only_when_the_room_has_none() {
        init_keys();
        let room = Room::new("ABCDEF".into(), "rid".into(), 16, None);
        let before = test_member(Some("u1"));
        room.stats.lock().unwrap().insert("u1".into(), Stat { stayed: 1000, events: 50 });
        let token = issue_ticket(&room, &before).expect("ticket");
        // 서버를 다시 켠 것처럼 기록이 비어 있는 방. 36시간 안의 입장권이라 기록을 이어 받는다.
        let fresh = Room::new("ABCDEF".into(), "rid".into(), 16, None);
        let after = test_member(Some("u1"));
        seed_stats(&fresh, &after, &token);
        let stats = fresh.stats.lock().unwrap();
        let stat = stats.get("u1").expect("seeded");
        assert!(stat.stayed >= 1100 && stat.stayed < 1110, "지난 기록 1000초 + 이번 입장 100초: {}", stat.stayed);
        assert_eq!(stat.events, 57);
        drop(stats);
        // 이미 기록이 있으면 건드리지 않고, 다른 계정이나 다른 방의 입장권은 쓰지 않는다.
        fresh.stats.lock().unwrap().insert("u1".into(), Stat { stayed: 5, events: 5 });
        seed_stats(&fresh, &after, &token);
        assert_eq!(fresh.stats.lock().unwrap().get("u1").map(|s| s.events), Some(5));
        let other_room = Room::new("ABCDEF".into(), "other".into(), 16, None);
        seed_stats(&other_room, &after, &token);
        assert!(other_room.stats.lock().unwrap().is_empty());
        let stranger = test_member(Some("u2"));
        seed_stats(&fresh, &stranger, &token);
        assert!(fresh.stats.lock().unwrap().get("u2").is_none());
        let guest = test_member(None);
        seed_stats(&other_room, &guest, &token);
        assert!(other_room.stats.lock().unwrap().is_empty());
    }

    #[test]
    fn a_ticket_lives_36_hours_but_restores_a_seat_only_for_30_minutes() {
        init_keys();
        let room = Room::new("ABCDEF".into(), "rid".into(), 16, None);
        let member = test_member(Some("u1"));
        let token = issue_ticket(&room, &member).expect("ticket");
        let claims = verify_jwt(&token).expect("valid");
        assert_eq!(claims.exp - claims.iat, 36 * 60 * 60);
        assert_eq!(SEAT_TICKET_AGE, 30 * 60);
    }

    #[test]
    fn gid_signature_is_not_a_room_ticket() {
        init_keys();
        // 방 입장권(JWT)과 서명 방식이 겹치지 않는다.
        assert_eq!(verify_gid("a.b.c"), None);
    }
}

#[cfg(test)]
mod account_file_tests {
    use super::*;

    #[test]
    fn accounts_are_ordered_by_created_and_tokens_live_in_their_own_file() {
        let dir = std::env::temp_dir().join(format!("cloudroom-accounts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let legacy = r#"{
  "accounts": {
    "alice": { "hash": "h", "created": 300, "nickname": null },
    "bob": { "hash": "h", "created": 100, "nickname": null },
    "carol": { "hash": "h", "created": 200, "nickname": null }
  },
  "tokens": { "t1": { "user": "alice", "expires": 4102444800 } }
}
"#;
        std::fs::write(dir.join("accounts.json"), legacy).unwrap();
        std::env::set_var("CLOUDROOM_DATA", &dir);
        let state = AppState::new();
        let accounts = std::fs::read_to_string(dir.join("accounts.json")).unwrap();
        let tokens = std::fs::read_to_string(dir.join("tokens.json")).unwrap();
        assert!(!accounts.contains("tokens") && accounts.find("bob") < accounts.find("carol") && accounts.find("carol") < accounts.find("alice"));
        assert!(tokens.contains("\"t1\"") && !tokens.contains("accounts"));
        assert_eq!(state.0.accounts.lock().unwrap().tokens.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
