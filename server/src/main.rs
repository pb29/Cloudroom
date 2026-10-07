use axum::{
    extract::{ws::{Message, WebSocket, WebSocketUpgrade}, ConnectInfo, DefaultBodyLimit, Query, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    routing::{get, post, put},
    Json, Router,
};
use base64::{engine::general_purpose::STANDARD, Engine};
use futures_util::{SinkExt, StreamExt};
use pbkdf2::pbkdf2_hmac;
use rand::{rngs::OsRng, Rng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use subtle::ConstantTimeEq;
use tokio::sync::{mpsc, OwnedSemaphorePermit, Semaphore};
use tower_http::services::ServeDir;
use unicode_segmentation::UnicodeSegmentation;

const CODE_ALPHABET: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const KNOWN_KINDS: &[u8] = &[0,1,2,3,4,5,8,9,10,11,12,13,16,17,18,19,20,21,22,23,32,33,40,41,42,43,44,45,46,47,48,49];
const TEXT_LIMIT: usize = 1024;
const CLIENT_EVENT_SIZE: usize = 2;
const MAX_FRAME_EVENTS: usize = 32;
const TOKEN_LIFETIME: u64 = 90 * 24 * 60 * 60;
const PBKDF2_ITERATIONS: u32 = 120_000;

#[derive(Clone)]
struct AppState(Arc<Inner>);

struct Inner {
    data_dir: PathBuf,
    accounts: Mutex<AccountData>,
    rate: Mutex<HashMap<String, Bucket>>,
    rooms: Mutex<HashMap<String, Arc<Room>>>,
    room_size: usize,
    max_rooms: usize,
    trust_proxy: bool,
    connections: Arc<Semaphore>,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct AccountData {
    #[serde(default)] accounts: HashMap<String, Account>,
    #[serde(default)] tokens: HashMap<String, TokenRecord>,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Account { hash: String, created: i64, nickname: Option<String> }
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct TokenRecord { user: String, expires: i64 }
struct Bucket { count: u32, start: Instant }

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Credentials { username: String, password: String }
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NicknameBody { nickname: String }
#[derive(Deserialize)]
struct NickQuery { name: Option<String> }
#[derive(Deserialize)]
struct WsQuery { nick: String }

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AuthResponse { token: String, username: String, #[serde(skip_serializing_if = "Option::is_none")] nickname: Option<String> }
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Availability { valid: bool, available: bool }
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MeResponse { username: String, #[serde(skip_serializing_if = "Option::is_none")] nickname: Option<String> }
#[derive(Serialize)]
struct ErrorBody { error: String }

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct MemberInfo { slot: usize, nick: String, #[serde(skip_serializing_if = "Option::is_none")] user: Option<String>, #[serde(skip_serializing_if = "Option::is_none")] key: Option<String>, #[serde(skip_serializing_if = "Option::is_none")] mouse: Option<String>, #[serde(skip_serializing_if = "Option::is_none")] pen: Option<String> }
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ServerMessage { t: String, #[serde(skip_serializing_if = "Option::is_none")] code: Option<String>, #[serde(skip_serializing_if = "Option::is_none")] me: Option<usize>, #[serde(skip_serializing_if = "Option::is_none")] members: Option<Vec<MemberInfo>>, #[serde(skip_serializing_if = "Option::is_none")] error: Option<String> }
#[derive(Deserialize)]
struct ClientMessage { t: String, code: Option<String>, key: Option<String>, mouse: Option<String>, pen: Option<String> }

enum Outgoing { Event(u8, u8, u8), Text(String) }
struct Member {
    nick: String, user: Option<String>,
    sounds: Mutex<(Option<String>, Option<String>, Option<String>)>,
    slot: Mutex<Option<usize>>,
    tx: mpsc::Sender<Outgoing>,
    limiter: Mutex<(f64, Instant)>,
    room: Mutex<Option<Weak<Room>>>,
}
struct Room { code: String, slots: Mutex<Vec<Option<Arc<Member>>>> }

impl AppState {
    fn new() -> Self {
        let data_dir = std::env::var_os("CLOUDROOM_DATA").map(PathBuf::from)
            .unwrap_or_else(|| std::env::current_exe().unwrap_or_default().parent().unwrap_or(Path::new("." )).join("data"));
        let _ = std::fs::create_dir_all(data_dir.join("downloads"));
        let accounts_path = data_dir.join("accounts.json");
        let accounts = match std::fs::read(&accounts_path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(data) => data,
                Err(_) => {
                    let backup = data_dir.join(format!("accounts.json.corrupt-{}", unix_now()));
                    let _ = std::fs::copy(&accounts_path, backup);
                    AccountData::default()
                }
            },
            Err(_) => AccountData::default(),
        };
        Self(Arc::new(Inner {
            data_dir, accounts: Mutex::new(accounts), rate: Mutex::new(HashMap::new()), rooms: Mutex::new(HashMap::new()),
            room_size: env_int("CLOUDROOM_MAX_ROOM_SIZE", 16, 2, 64) as usize,
            max_rooms: env_int("CLOUDROOM_MAX_ROOMS", 5000, 1, 100000) as usize,
            trust_proxy: std::env::var("CLOUDROOM_TRUST_PROXY").ok().as_deref() == Some("1"),
            connections: Arc::new(Semaphore::new(env_int("CLOUDROOM_MAX_CONNECTIONS", 4000, 10, 100000) as usize)),
        }))
    }

    fn save_accounts(&self, data: &mut AccountData) -> Result<(), String> {
        let now = unix_now();
        data.tokens.retain(|_, token| token.expires >= now);
        let path = self.0.data_dir.join("accounts.json");
        let temp = self.0.data_dir.join("accounts.json.tmp");
        let bytes = serde_json::to_vec(data).map_err(|e| e.to_string())?;
        std::fs::write(&temp, bytes).map_err(|e| e.to_string())?;
        std::fs::rename(&temp, &path).map_err(|e| e.to_string())
    }

    fn issue_token(&self, username: &str) -> Result<String, String> {
        let mut bytes = [0u8; 32]; OsRng.fill_bytes(&mut bytes);
        let token = base64_url(&bytes);
        let key = hex(&Sha256::digest(token.as_bytes()));
        let mut data = self.0.accounts.lock().unwrap();
        data.tokens.insert(key, TokenRecord { user: username.to_owned(), expires: (unix_now() as u64 + TOKEN_LIFETIME) as i64 });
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
    let downloads = state.0.data_dir.join("downloads");
    let app = Router::new()
        .route("/health", get(health))
        .route("/api/username", get(username_available))
        .route("/api/register", post(register))
        .route("/api/login", post(login))
        .route("/api/me", get(me))
        .route("/api/nickname", put(set_nickname))
        .route("/api/client-version", get(client_version))
        .route("/api/version", get(client_version))
        .route("/ws", get(ws_upgrade))
        .nest_service("/downloads", ServeDir::new(downloads))
        .layer(DefaultBodyLimit::max(4096))
        .with_state(state);
    let port = env_int("PORT", 8080, 1, 65535) as u16;
    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await.expect("bind server port");
    eprintln!("Cloudroom Rust server listening on 0.0.0.0:{port}");
    axum::serve(listener, app.into_make_service_with_connect_info::<SocketAddr>()).await.expect("run server");
}

async fn health(State(state): State<AppState>) -> String {
    format!("ok rooms={}", state.0.rooms.lock().unwrap().len())
}
async fn username_available(State(state): State<AppState>, Query(q): Query<NickQuery>) -> Json<Availability> {
    let name = q.name.unwrap_or_default(); let valid = valid_username(&name);
    let available = valid && !state.0.accounts.lock().unwrap().accounts.contains_key(&name);
    Json(Availability { valid, available })
}
async fn register(State(state): State<AppState>, ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Result<Json<Credentials>, axum::extract::rejection::JsonRejection>) -> Response {
    let Json(body) = match body { Ok(v) => v, Err(_) => return error(StatusCode::BAD_REQUEST, "invalid_username") };
    if !valid_username(&body.username) { return error(StatusCode::BAD_REQUEST, "invalid_username"); }
    if !valid_password(&body.password) { return error(StatusCode::BAD_REQUEST, "invalid_password"); }
    let ip = client_ip(&state, addr, &headers);
    if !state.hit(&format!("register|{ip}"), 10, Duration::from_secs(3600)) { return error(StatusCode::TOO_MANY_REQUESTS, "rate_limited"); }
    let hash = password_hash(&body.password);
    {
        let mut data = state.0.accounts.lock().unwrap();
        if data.accounts.contains_key(&body.username) { return error(StatusCode::CONFLICT, "username_taken"); }
        data.accounts.insert(body.username.clone(), Account { hash, created: unix_now(), nickname: None });
        if let Err(e) = state.save_accounts(&mut data) { eprintln!("account save failed: {e}"); return error(StatusCode::INTERNAL_SERVER_ERROR, "server_error"); }
    }
    match state.issue_token(&body.username) {
        Ok(token) => Json(AuthResponse { token, username: body.username, nickname: None }).into_response(),
        Err(e) => { eprintln!("token save failed: {e}"); error(StatusCode::INTERNAL_SERVER_ERROR, "server_error") }
    }
}
async fn login(State(state): State<AppState>, ConnectInfo(addr): ConnectInfo<SocketAddr>, headers: HeaderMap, body: Result<Json<Credentials>, axum::extract::rejection::JsonRejection>) -> Response {
    let Json(body) = match body { Ok(v) => v, Err(_) => return error(StatusCode::BAD_REQUEST, "invalid_credentials") };
    if !valid_username(&body.username) || body.password.is_empty() || body.password.encode_utf16().count() > 128 { return error(StatusCode::BAD_REQUEST, "invalid_credentials"); }
    let key = format!("login|{}|{}", client_ip(&state, addr, &headers), body.username);
    if blocked(&state, &key, 8, Duration::from_secs(600)) { return error(StatusCode::TOO_MANY_REQUESTS, "rate_limited"); }
    let account = state.0.accounts.lock().unwrap().accounts.get(&body.username).map(|a| (a.hash.clone(), a.nickname.clone()));
    let valid = account.as_ref().map(|a| verify_password(&a.0, &body.password)).unwrap_or_else(|| { let _ = password_hash(&body.password); false });
    if !valid { let _ = state.hit(&key, 8, Duration::from_secs(600)); return error(StatusCode::UNAUTHORIZED, "invalid_credentials"); }
    state.0.rate.lock().unwrap().remove(&key);
    match state.issue_token(&body.username) {
        Ok(token) => Json(AuthResponse { token, username: body.username, nickname: account.unwrap().1 }).into_response(),
        Err(e) => { eprintln!("token save failed: {e}"); error(StatusCode::INTERNAL_SERVER_ERROR, "server_error") }
    }
}
async fn me(State(state): State<AppState>, headers: HeaderMap) -> Response {
    let Some(user) = authenticated(&state, &headers) else { return error(StatusCode::UNAUTHORIZED, "unauthorized") };
    let nickname = state.0.accounts.lock().unwrap().accounts.get(&user).and_then(|a| a.nickname.clone());
    Json(MeResponse { username: user, nickname }).into_response()
}
async fn set_nickname(State(state): State<AppState>, headers: HeaderMap, body: Result<Json<NicknameBody>, axum::extract::rejection::JsonRejection>) -> Response {
    let Some(user) = authenticated(&state, &headers) else { return error(StatusCode::UNAUTHORIZED, "unauthorized") };
    let Json(body) = match body { Ok(v) => v, Err(_) => return error(StatusCode::BAD_REQUEST, "invalid_nickname") };
    if !valid_nickname(&body.nickname) { return error(StatusCode::BAD_REQUEST, "invalid_nickname"); }
    if !state.hit(&format!("nickname|{user}"), 60, Duration::from_secs(3600)) { return error(StatusCode::TOO_MANY_REQUESTS, "rate_limited"); }
    let nickname = body.nickname.trim().to_owned();
    let mut data = state.0.accounts.lock().unwrap();
    if let Some(account) = data.accounts.get_mut(&user) { account.nickname = Some(nickname.clone()); }
    if let Err(e) = state.save_accounts(&mut data) { eprintln!("account save failed: {e}"); return error(StatusCode::INTERNAL_SERVER_ERROR, "server_error"); }
    Json(MeResponse { username: user, nickname: Some(nickname) }).into_response()
}
async fn client_version(State(state): State<AppState>) -> Response {
    match tokio::fs::read(state.0.data_dir.join("client-version.json")).await {
        Ok(bytes) => ([(header::CONTENT_TYPE, "application/json")], bytes).into_response(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => StatusCode::NOT_FOUND.into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

async fn ws_upgrade(State(state): State<AppState>, Query(q): Query<WsQuery>, headers: HeaderMap, ws: WebSocketUpgrade) -> Response {
    if !valid_nickname(&q.nick) { return StatusCode::BAD_REQUEST.into_response(); }
    let token = bearer(&headers).or_else(|| requested_protocols(&headers).into_iter().find_map(|p| p.strip_prefix("cloudroom-auth.").map(str::to_owned)));
    let user = match token { Some(t) => match state.resolve_token(&t) { Some(u) => Some(u), None => return StatusCode::UNAUTHORIZED.into_response() }, None => None };
    let permit = match state.0.connections.clone().try_acquire_owned() { Ok(permit) => permit, Err(_) => return StatusCode::SERVICE_UNAVAILABLE.into_response() };
    ws.max_message_size(TEXT_LIMIT).max_frame_size(TEXT_LIMIT).protocols(["cloudroom-v1".to_owned()])
        .on_upgrade(move |socket| websocket(socket, state, q.nick.trim().to_owned(), user, permit)).into_response()
}

async fn websocket(socket: WebSocket, state: AppState, nick: String, user: Option<String>, _permit: OwnedSemaphorePermit) {
    let (tx, mut rx) = mpsc::channel::<Outgoing>(1000);
    let member = Arc::new(Member { nick, user, sounds: Mutex::new((None, None, None)), slot: Mutex::new(None), tx, limiter: Mutex::new((10.0, Instant::now())), room: Mutex::new(None) });
    let (mut sink, mut stream) = socket.split();
    loop {
        tokio::select! {
            outgoing = rx.recv() => {
                let Some(outgoing) = outgoing else { break };
                let label = match &outgoing {
                    Outgoing::Text(text) => serde_json::from_str::<serde_json::Value>(text).ok()
                        .and_then(|value| value.get("t").and_then(|kind| kind.as_str()).map(str::to_owned))
                        .unwrap_or_else(|| "invalid-json".to_owned()),
                    Outgoing::Event(..) => "event".to_owned(),
                };
                let msg = match outgoing { Outgoing::Text(s) => Message::Text(s.into()), Outgoing::Event(slot, kind, velocity) => Message::Binary(vec![slot, kind, velocity].into()) };
                if sink.send(msg).await.is_err() {
                    eprintln!("WebSocket: failed to send {label} frame");
                    break;
                }
                if label != "event" { eprintln!("WebSocket: sent {label} frame"); }
            }
            incoming = stream.next() => {
                match incoming {
                    Some(Ok(Message::Text(text))) => handle_text(&state, &member, text.as_str()),
                    Some(Ok(Message::Binary(bytes))) => handle_events(&member, &bytes),
                    Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                    _ => {}
                }
            }
        }
    }
    leave_room(&state, &member);
}

fn handle_text(state: &AppState, member: &Arc<Member>, text: &str) {
    if text.len() > TEXT_LIMIT { return; }
    let Ok(message) = serde_json::from_str::<ClientMessage>(text) else {
        eprintln!("WebSocket: ignored malformed client message");
        return;
    };
    match message.t.as_str() {
        "create" => {
            eprintln!("WebSocket: received create request");
            if member.room.lock().unwrap().is_some() { send_error(member, "already_in_room"); return; }
            let mut rooms = state.0.rooms.lock().unwrap();
            if rooms.len() >= state.0.max_rooms { send_error(member, "server_full"); return; }
            for _ in 0..20 {
                let code = new_code(); if rooms.contains_key(&code) { continue; }
                let room = Arc::new(Room { code: code.clone(), slots: Mutex::new(vec![None; state.0.room_size]) });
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
            if member.room.lock().unwrap().is_some() { send_error(member, "already_in_room"); return; }
            let code = message.code.unwrap_or_default().trim().to_ascii_uppercase();
            if !valid_room_code(&code) { send_error(member, "not_found"); return; }
            let room = state.0.rooms.lock().unwrap().get(&code).cloned();
            let Some(room) = room else { send_error(member, "not_found"); return; };
            if !add_member(&room, member.clone()) { send_error(member, "room_full"); return; }
            send_members(&room, Some(member));
        }
        "sounds" => {
            *member.sounds.lock().unwrap() = (clean_sound(message.key), clean_sound(message.mouse), clean_sound(message.pen));
            if let Some(room) = member.room.lock().unwrap().as_ref().and_then(Weak::upgrade) { send_members(&room, None); }
        }
        "leave" => { leave_room(state, member); send(member, ServerMessage { t: "left".into(), code: None, me: None, members: None, error: None }); }
        _ => {}
    }
}
fn handle_events(member: &Arc<Member>, bytes: &[u8]) {
    if bytes.len() < CLIENT_EVENT_SIZE || bytes.len() % CLIENT_EVENT_SIZE != 0 || bytes.len() / CLIENT_EVENT_SIZE > MAX_FRAME_EVENTS { return; }
    let room = member.room.lock().unwrap().as_ref().and_then(Weak::upgrade);
    let Some(room) = room else { return; };
    let slot = member.slot.lock().unwrap().unwrap_or(0).min(255) as u8;
    for event in bytes.chunks_exact(CLIENT_EVENT_SIZE) {
        if !KNOWN_KINDS.contains(&event[0]) || !consume_event(member) { continue; }
        let slots = room.slots.lock().unwrap();
        for recipient in slots.iter().flatten() {
            if !Arc::ptr_eq(recipient, member) { let _ = recipient.tx.try_send(Outgoing::Event(slot, event[0], event[1])); }
        }
    }
}
fn consume_event(member: &Arc<Member>) -> bool {
    let now = Instant::now(); let mut limiter = member.limiter.lock().unwrap();
    limiter.0 = (limiter.0 + now.duration_since(limiter.1).as_secs_f64() * 10.0).min(10.0); limiter.1 = now;
    if limiter.0 < 1.0 { return false; } limiter.0 -= 1.0; true
}

fn add_member(room: &Arc<Room>, member: Arc<Member>) -> bool {
    let mut slots = room.slots.lock().unwrap();
    let Some(slot) = slots.iter().position(Option::is_none) else { return false; };
    slots[slot] = Some(member.clone());
    *member.slot.lock().unwrap() = Some(slot); *member.room.lock().unwrap() = Some(Arc::downgrade(room)); true
}
fn send_members(room: &Arc<Room>, joined: Option<&Arc<Member>>) {
    let slots = room.slots.lock().unwrap();
    let members: Vec<MemberInfo> = slots.iter().enumerate().filter_map(|(i, m)| m.as_ref().map(|m| {
        let sounds = m.sounds.lock().unwrap(); MemberInfo { slot: i, nick: m.nick.clone(), user: m.user.clone(), key: sounds.0.clone(), mouse: sounds.1.clone(), pen: sounds.2.clone() }
    })).collect();
    let recipients: Vec<Arc<Member>> = slots.iter().flatten().cloned().collect();
    drop(slots);
    for member in recipients {
        let is_joined = joined.is_some_and(|j| Arc::ptr_eq(j, &member));
        send(&member, ServerMessage { t: if is_joined { "joined" } else { "members" }.into(), code: if is_joined { Some(room.code.clone()) } else { None }, me: if is_joined { *member.slot.lock().unwrap() } else { None }, members: Some(members.clone()), error: None });
    }
}
fn leave_room(state: &AppState, member: &Arc<Member>) {
    let room = member.room.lock().unwrap().take().and_then(|r| r.upgrade()); let Some(room) = room else { return; };
    let code = room.code.clone();
    let slot = member.slot.lock().unwrap().take();
    let mut slots = room.slots.lock().unwrap();
    if let Some(i) = slot { if slots.get(i).and_then(Option::as_ref).is_some_and(|m| Arc::ptr_eq(m, member)) { slots[i] = None; } }
    let empty = slots.iter().all(Option::is_none); drop(slots);
    if empty { state.0.rooms.lock().unwrap().remove(&code); } else { send_members(&room, None); }
}
fn send(member: &Arc<Member>, message: ServerMessage) {
    if let Ok(json) = serde_json::to_string(&message) {
        let kind = message.t;
        if member.tx.try_send(Outgoing::Text(json)).is_err() {
            eprintln!("WebSocket: failed to queue {kind} response");
        }
    }
}
fn send_error(member: &Arc<Member>, error: &str) { send(member, ServerMessage { t: "error".into(), code: None, me: None, members: None, error: Some(error.into()) }); }

fn valid_username(s: &str) -> bool { (3..=32).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'.') }
fn valid_password(s: &str) -> bool { (8..=128).contains(&s.encode_utf16().count()) }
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
fn blocked(state: &AppState, key: &str, max: u32, window: Duration) -> bool {
    let now = Instant::now(); let all = state.0.rate.lock().unwrap();
    all.get(key).is_some_and(|b| now.duration_since(b.start) <= window && b.count >= max)
}
fn error(status: StatusCode, code: &str) -> Response { (status, Json(ErrorBody { error: code.to_owned() })).into_response() }
fn new_code() -> String { let mut rng = OsRng; (0..6).map(|_| CODE_ALPHABET[rng.gen_range(0..CODE_ALPHABET.len())] as char).collect() }
fn base64_url(b: &[u8]) -> String { base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(b) }
fn hex(b: &[u8]) -> String { b.iter().map(|v| format!("{v:02X}")).collect() }
fn unix_now() -> i64 { SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64 }
fn env_int(name: &str, fallback: i64, min: i64, max: i64) -> i64 { std::env::var(name).ok().and_then(|v| v.parse().ok()).map(|v: i64| v.clamp(min, max)).unwrap_or(fallback) }
