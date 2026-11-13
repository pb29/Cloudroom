// 구름별 채팅 기록과 구름에 있는 동안 저절로 바뀌는 세션 값(재입장 키, 입장권, 복귀 정보)을 cache 폴더의 확장자 없는 "cache" 파일 하나에 둔다.
// 채팅은 서버 소켓을 읽는 Rust가 직접 기록하므로 창이 숨겨져 있거나 WebView가 잠들어 있어도 빠지지 않는다.
// 화면(JS)은 구름에 들어갈 때 입장 응답(joined)에 실려 오는 기록(history)만 받는다.
// 텍스트 편집기로 열어도 내용을 알아볼 수 없게 바이트를 뒤섞어 저장한다. 암호화가 아니라 단순히 가리는 용도다.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{collections::HashMap, fs, path::PathBuf, sync::Mutex};

const CHAT_LOG_MAX: usize = 1000;
// 구름을 나간 뒤 채팅 기록을 남겨 두는 시간. 앱이 꺼져 있던 시간도 포함한 실제 시간이다.
// 앱을 켤 때, 구름에 들어올 때, 구름에서 나갈 때는 지우지 않고, 앱이 켜져 있는 동안 30분마다(`expire_chat_logs`) 확인해서 지운다.
// 구름에 들어가 있는 채로 앱이 꺼졌다면 그 구름은 앱이 꺼진 때 나간 것으로 본다. (켤 때 나간 상태로 바꾼다)
const CHAT_TTL_MS: u64 = 36 * 60 * 60 * 1000;

#[derive(Default, Serialize, Deserialize)]
struct Room {
    #[serde(default)]
    log: Vec<Value>,
    // 구름을 나간 시각. 들어와 있는 동안은 None이라 지워지지 않는다.
    #[serde(default, rename = "leftAt")]
    left_at: Option<u64>,
}

#[derive(Default, Serialize, Deserialize)]
struct Store {
    #[serde(default)]
    rooms: HashMap<String, Room>,
    // resumeCode, resumeKey, roomTicket, leftAt, seatReturns (lib.rs의 SESSION_KEYS)
    #[serde(default)]
    session: Value,
    // 앱이 마지막으로 켜져 있던 것으로 아는 시각. 구름에 들어간 채 꺼진 구름이 언제 나간 것인지 정하는 데 쓴다. (30분마다와 들어오고 나갈 때 갱신)
    #[serde(default, rename = "lastAlive")]
    last_alive: u64,
}

static STORE: Mutex<Option<Store>> = Mutex::new(None);
// 지금 로그인한 계정을 가리키는 값(계정 이름이나 게스트). 채팅 기록은 이 값별로 따로 보관한다.
static OWNER: Mutex<Option<String>> = Mutex::new(None);
// 지금 들어와 있는 구름의 (구름 코드, 저장 키). 들어올 때 정하므로 도중에 계정이 바뀌어도 기록이 엉뚱한 곳에 남지 않는다.
static ACTIVE: Mutex<Option<(String, String)>> = Mutex::new(None);

/// 채팅 기록의 주인을 알린다. None이면 로그인하지 않은 상태라 기록을 남기지도, 보여 주지도 않는다.
pub fn set_owner(owner: Option<String>) {
    *OWNER.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = owner;
}

fn owner() -> Option<String> {
    OWNER.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
}

// 저장 키. 주인이 다르면 같은 구름 코드라도 기록이 섞이지 않는다.
fn room_key(owner: &str, code: &str) -> String {
    format!("{owner}|{code}")
}

// 주인을 가르기 전의 기록은 구름 코드만 키로 쓴다. 지금 계정이 처음 그 구름을 열 때 넘겨받는다.
// (예전에는 로그아웃할 때 기록을 지웠으므로, 남아 있는 기록은 지금 계정의 것이다)
fn claim_legacy(store: &mut Store, key: &str, code: &str) {
    if store.rooms.contains_key(key) { return; }
    if let Some(room) = store.rooms.remove(code) { store.rooms.insert(key.to_owned(), room); }
}

fn path() -> Option<PathBuf> {
    crate::cache_dir().map(|dir| dir.join("cache"))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

// 같은 키 흐름을 한 번 더 적용하면 원래대로 돌아온다. (저장과 읽기에 같은 함수를 쓴다)
fn scramble(data: &mut [u8]) {
    let mut state: u32 = 0x9E37_79B9;
    for byte in data {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        *byte ^= (state >> 8) as u8;
    }
}

// 임시 파일에 쓴 뒤 바꿔치기해서 도중에 꺼져도 파일이 깨지지 않게 한다.
fn save(store: &Store) -> Result<(), String> {
    let path = path().ok_or_else(|| "cache 폴더를 찾을 수 없습니다.".to_owned())?;
    if let Some(parent) = path.parent() { fs::create_dir_all(parent).map_err(|e| e.to_string())?; }
    let mut bytes = serde_json::to_vec(store).map_err(|e| e.to_string())?;
    scramble(&mut bytes);
    if fs::read(&path).map(|current| current == bytes).unwrap_or(false) { return Ok(()); }
    let temp = path.with_extension("tmp");
    fs::write(&temp, &bytes).map_err(|e| e.to_string())?;
    fs::rename(&temp, &path).map_err(|e| e.to_string())
}

fn save_logged(store: &Store) {
    if let Err(error) = save(store) { crate::diagnostic_log(format!("cache: save failed: {error}")); }
}

/// 나간 지 보관 시간이 지난 구름의 기록을 지운다. 들어와 있는 구름(나간 시각이 없는 구름)은 건드리지 않는다. 지운 구름이 있으면 true.
fn expire(store: &mut Store, now: u64) -> bool {
    let before = store.rooms.len();
    store.rooms.retain(|_, room| room.left_at.map(|left| now.saturating_sub(left) <= CHAT_TTL_MS).unwrap_or(true));
    store.rooms.len() != before
}

/// 지난 기록을 확인하는 주기. 앱이 켜져 있는 동안 이만큼마다 `expire_chat_logs`를 부른다.
pub const EXPIRE_INTERVAL_MS: u64 = 30 * 60 * 1000;

/// 앱이 켜져 있는 동안 `EXPIRE_INTERVAL_MS`마다 부른다. 나간 지 36시간이 지난 구름의 기록을 지우고, 앱이 켜져 있다는 시각을 저장한다.
pub fn expire_chat_logs() {
    with(|store| {
        let now = now_ms();
        expire(store, now);
        store.last_alive = now;
        save_logged(store);
    });
}

fn trim(log: &mut Vec<Value>) {
    let excess = log.len().saturating_sub(CHAT_LOG_MAX);
    log.drain(..excess);
}

// 서버의 chat 메시지를 화면(JS)의 채팅 항목 모양으로 바꾼다.
fn entry_from_message(text: &str) -> Option<Value> {
    let value: Value = serde_json::from_str(text).ok()?;
    if value.get("t")?.as_str()? != "chat" { return None; }
    let body = value.get("text").and_then(Value::as_str).unwrap_or("");
    if body.is_empty() { return None; }
    let time = value.get("time").and_then(Value::as_f64).filter(|time| *time > 0.0).map(|time| time as u64).unwrap_or_else(now_ms);
    Some(json!({
        "slot": value.get("slot").cloned().unwrap_or(Value::Null),
        "cid": value.get("cid").cloned().unwrap_or(Value::Null),
        "nick": value.get("nick").and_then(Value::as_str).unwrap_or(""),
        "emoji": value.get("emoji").cloned().unwrap_or(Value::Null),
        "text": body,
        "time": time,
    }))
}

fn same_entry(a: &Value, b: &Value) -> bool {
    a.get("time") == b.get("time") && a.get("cid") == b.get("cid") && a.get("text") == b.get("text")
}

fn push_unique(log: &mut Vec<Value>, entry: Value) {
    if !log.iter().any(|existing| same_entry(existing, &entry)) { log.push(entry); }
}

// 예전 방식(WebView localStorage)으로 저장된 구름별 기록({구름 코드: {log, leftAt}})에서 보관 시간이 지나지 않은 구름만 합친다. 이미 있는 구름은 같은 채팅을 건너뛰고 시간순으로 이어 붙인다.
fn merge_rooms(store: &mut Store, legacy: serde_json::Map<String, Value>, now: u64) {
    for (code, item) in legacy {
        let Some(entries) = item.get("log").and_then(Value::as_array) else { continue };
        if entries.is_empty() { continue; }
        // 보관 시간이 지난 구름은 가져오지 않는다.
        if item.get("leftAt").and_then(Value::as_u64).map(|left| now.saturating_sub(left) > CHAT_TTL_MS).unwrap_or(false) { continue; }
        let is_new = !store.rooms.contains_key(&code);
        let room = store.rooms.entry(code).or_default();
        if is_new { room.left_at = Some(item.get("leftAt").and_then(Value::as_u64).unwrap_or(now)); }
        for entry in entries { push_unique(&mut room.log, entry.clone()); }
        room.log.sort_by_key(|entry| entry.get("time").and_then(Value::as_u64).unwrap_or(0));
        trim(&mut room.log);
    }
}

// 서버가 자리를 맡아 두는 시간. src/seat-returns.js의 LEFT_GRACE_MS와 같아야 한다.
const LEFT_GRACE_MS: u64 = 5 * 60 * 1000;

fn modified_within(path: &std::path::Path, now: u64, limit: u64) -> bool {
    fs::metadata(path).and_then(|meta| meta.modified()).ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|elapsed| now.saturating_sub(elapsed.as_millis() as u64) <= limit)
        .unwrap_or(false)
}

// 예전 session.json에서 아직 유효한 값만 남긴다. 재입장 키는 나간 뒤 LEFT_GRACE_MS 안에서만, 복귀 정보는 만료 전까지만, 입장권은 파일이 보관 시간 안에 저장된 경우에만 쓴다.
fn valid_session(session: Value, now: u64, ticket_fresh: bool) -> Value {
    let Value::Object(mut map) = session else { return Value::Null };
    let resumable = map.get("leftAt").and_then(Value::as_u64).map(|left| now.saturating_sub(left) < LEFT_GRACE_MS).unwrap_or(false);
    if !resumable { for key in ["resumeCode", "resumeKey", "leftAt"] { map.remove(key); } }
    if let Some(Value::Array(seats)) = map.get_mut("seatReturns") {
        seats.retain(|seat| seat.get("expiresAt").and_then(Value::as_u64).map(|expires| expires > now).unwrap_or(false));
    }
    if !ticket_fresh { map.remove("roomTicket"); }
    Value::Object(map)
}

// 예전 버전이 남긴 파일(session.json, pending-messages.json)에서 시간이 아직 유효한 것만 옮겨 담고, 파일은 유효 여부와 상관없이 지운다.
fn migrate_legacy(store: &mut Store) -> Vec<PathBuf> {
    let mut obsolete = Vec::new();
    let now = now_ms();
    if let Ok(path) = crate::session_path() {
        if let Some(session) = fs::read_to_string(&path).ok().and_then(|raw| serde_json::from_str::<Value>(&raw).ok()) {
            if !store.session.is_object() { store.session = valid_session(session, now, modified_within(&path, now, CHAT_TTL_MS)); }
        }
        if path.is_file() { obsolete.push(path); }
    }
    let mut pending_paths: Vec<PathBuf> = crate::pending_saved_path().into_iter().collect();
    if let Some(parent) = crate::cache_dir().and_then(|dir| dir.parent().map(PathBuf::from)) { pending_paths.push(parent.join("pending-messages.json")); }
    for path in pending_paths {
        let Some(saved) = fs::read_to_string(&path).ok().and_then(|raw| serde_json::from_str::<Value>(&raw).ok()) else { continue };
        for item in saved.get("chats").and_then(Value::as_array).into_iter().flatten() {
            let (Some(code), Some(text)) = (item.get("code").and_then(Value::as_str), item.get("text").and_then(Value::as_str)) else { continue };
            let Some(entry) = entry_from_message(text) else { continue };
            // 보관 시간이 지난 채팅은 가져오지 않는다.
            if entry.get("time").and_then(Value::as_u64).map(|time| now.saturating_sub(time) > CHAT_TTL_MS).unwrap_or(true) { continue; }
            let room = store.rooms.entry(code.to_owned()).or_default();
            push_unique(&mut room.log, entry);
            room.log.sort_by_key(|entry| entry.get("time").and_then(Value::as_u64).unwrap_or(0));
            trim(&mut room.log);
        }
        if modified_within(&path, now, CHAT_TTL_MS) {
            if let Some(ticket) = saved.get("ticket").and_then(|item| item.get("text")).and_then(Value::as_str).and_then(|text| serde_json::from_str::<Value>(text).ok()) {
                set_ticket(store, &ticket);
            }
        }
        obsolete.push(path);
    }
    obsolete
}

fn set_ticket(store: &mut Store, message: &Value) {
    let (Some(code), Some(token)) = (message.get("code").and_then(Value::as_str), message.get("ticket").and_then(Value::as_str)) else { return };
    if !store.session.is_object() { store.session = json!({}); }
    if let Some(object) = store.session.as_object_mut() { object.insert("roomTicket".to_owned(), json!({ "code": code, "token": token })); }
}

/// 구름에 들어가 있는 채로 앱이 꺼진 구름(나간 시각이 없는 구름)은 앱이 꺼진 때(마지막으로 켜져 있던 시각) 나간 것으로 본다.
/// 마지막 시각을 모르면(예전 파일) 지금으로 본다.
fn mark_unfinished_rooms_as_left(store: &mut Store, now: u64) {
    let closed_at = if store.last_alive > 0 { store.last_alive.min(now) } else { now };
    for room in store.rooms.values_mut() {
        if room.left_at.is_none() { room.left_at = Some(closed_at); }
    }
    store.last_alive = now;
}

fn load() -> Store {
    let mut store = path()
        .and_then(|path| fs::read(path).ok())
        .and_then(|mut bytes| { scramble(&mut bytes); serde_json::from_slice::<Store>(&bytes).ok() })
        .unwrap_or_default();
    let now = now_ms();
    let obsolete = migrate_legacy(&mut store);
    mark_unfinished_rooms_as_left(&mut store, now);
    if !obsolete.is_empty() {
        // 새 파일에 저장된 것을 확인한 뒤에만 예전 파일을 지운다.
        if save(&store).is_ok() { for path in obsolete { let _ = fs::remove_file(path); } }
    }
    store
}

fn with<R>(action: impl FnOnce(&mut Store) -> R) -> R {
    let mut guard = STORE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    action(guard.get_or_insert_with(load))
}

pub(crate) fn session_values() -> Value {
    with(|store| store.session.clone())
}

pub(crate) fn set_session_values(value: Value) -> Result<(), String> {
    with(|store| {
        if store.session == value { return Ok(()); }
        store.session = value;
        save(store)
    })
}

// 구름에 있는 동안 받은 채팅을 구름 코드별로 기록한다. 창이 보이는지와 상관없이 소켓을 읽는 쪽에서 부른다.
pub(crate) fn record_chat(room: &str, text: &str) {
    if room.is_empty() { return; }
    let Some(entry) = entry_from_message(text) else { return };
    let Some(key) = key_for(room) else { return };
    with(|store| {
        claim_legacy(store, &key, room);
        let room = store.rooms.entry(key).or_default();
        room.log.push(entry);
        trim(&mut room.log);
        save_logged(store);
    });
}

// 지금 들어와 있는 구름이면 들어올 때 정한 키를, 아니면 현재 주인의 키를 돌려준다. 주인이 없으면 None.
fn key_for(code: &str) -> Option<String> {
    if let Some((active_code, key)) = ACTIVE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).as_ref() {
        if active_code == code { return Some(key.clone()); }
    }
    owner().map(|owner| room_key(&owner, code))
}

// 입장 응답(joined)에 그 구름의 채팅 기록(history)을 실어 화면에 넘긴다. 다른 메시지는 그대로 둔다.
// 기록은 지금 계정의 것만 싣는다.
pub(crate) fn attach_history(text: &str) -> String {
    let Ok(mut message) = serde_json::from_str::<Value>(text) else { return text.to_owned() };
    if message.get("t").and_then(Value::as_str) != Some("joined") { return text.to_owned(); }
    let Some(code) = message.get("code").and_then(Value::as_str).map(str::to_owned) else { return text.to_owned() };
    let key = owner().map(|owner| room_key(&owner, &code));
    *ACTIVE.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = key.clone().map(|key| (code.clone(), key));
    let history = match key {
        Some(key) => with(|store| {
            claim_legacy(store, &key, &code);
            let room = store.rooms.entry(key).or_default();
            room.left_at = None;
            let history = room.log.clone();
            save_logged(store);
            history
        }),
        None => Vec::new(),
    };
    message["history"] = Value::Array(history);
    message.to_string()
}

// 구름을 나가거나 연결이 끊긴 시각을 남긴다. 이 시각부터 보관 시간이 흐른다.
pub(crate) fn mark_left(room: &str) {
    if room.is_empty() { return; }
    let Some(key) = key_for(room) else { return };
    {
        let mut active = ACTIVE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if active.as_ref().is_some_and(|(code, _)| code == room) { *active = None; }
    }
    with(|store| {
        if let Some(room) = store.rooms.get_mut(&key) {
            room.left_at = Some(now_ms());
        }
        save_logged(store);
    });
}

// 예전 버전이 WebView 저장소(localStorage)에 남긴 채팅 기록을 한 번 옮겨 담는다.
pub fn import_chat_cache(cache: String) {
    let Ok(Value::Object(legacy)) = serde_json::from_str::<Value>(&cache) else { return };
    with(|store| {
        let now = now_ms();
        merge_rooms(store, legacy, now);
        save_logged(store);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scramble_round_trips_and_hides_text() {
        let original = "{\"rooms\":{\"ABCD\":{\"log\":[\"안녕\"]}}}".as_bytes().to_vec();
        let mut bytes = original.clone();
        scramble(&mut bytes);
        assert_ne!(bytes, original);
        scramble(&mut bytes);
        assert_eq!(bytes, original);
    }

    #[test]
    fn chat_message_becomes_an_entry() {
        let entry = entry_from_message(r#"{"t":"chat","slot":2,"cid":"c1","nick":"a","emoji":"1f4a7","text":"hi","time":1700000000000}"#).unwrap();
        assert_eq!(entry["text"], "hi");
        assert_eq!(entry["time"], 1700000000000u64);
        assert!(entry_from_message(r#"{"t":"chat","text":""}"#).is_none());
        assert!(entry_from_message(r#"{"t":"members"}"#).is_none());
    }

    #[test]
    fn legacy_rooms_merge_without_duplicates_in_time_order() {
        let mut store = Store::default();
        store.rooms.insert("ABCD".into(), Room { log: vec![json!({"time": 20, "cid": "a", "text": "second"})], left_at: None });
        let legacy = json!({
            "ABCD": { "log": [{"time": 10, "cid": "a", "text": "first"}, {"time": 20, "cid": "a", "text": "second"}], "leftAt": 5 },
            "WXYZ": { "log": [{"time": 1, "cid": "b", "text": "other"}], "leftAt": 7 },
        });
        let Value::Object(legacy) = legacy else { unreachable!() };
        merge_rooms(&mut store, legacy, 100);
        let texts: Vec<&str> = store.rooms["ABCD"].log.iter().map(|entry| entry["text"].as_str().unwrap()).collect();
        assert_eq!(texts, ["first", "second"]);
        assert_eq!(store.rooms["ABCD"].left_at, None);
        assert_eq!(store.rooms["WXYZ"].left_at, Some(7));
    }

    fn room(left_at: Option<u64>) -> Room {
        Room { log: vec![], left_at }
    }

    #[test]
    fn a_left_room_is_deleted_only_once_36_hours_have_passed_since_leaving() {
        let mut store = Store::default();
        store.rooms.insert("LEFT".into(), room(Some(1000)));
        store.rooms.insert("HERE".into(), room(None));
        // 정확히 36시간까지는 남고, 그보다 지나면 지운다. 들어와 있는 구름은 아무리 시간이 흘러도 남는다.
        assert!(!expire(&mut store, 1000 + CHAT_TTL_MS));
        assert!(store.rooms.contains_key("LEFT"));
        assert!(expire(&mut store, 1000 + CHAT_TTL_MS + 1));
        assert!(!store.rooms.contains_key("LEFT"));
        assert!(store.rooms.contains_key("HERE"));
    }

    #[test]
    fn a_room_left_open_when_the_app_closed_counts_as_left_when_the_app_was_last_alive() {
        let mut store = Store::default();
        store.last_alive = 5000;
        store.rooms.insert("LEFT".into(), room(Some(1000)));
        store.rooms.insert("OPEN".into(), room(None));
        mark_unfinished_rooms_as_left(&mut store, 9_000_000);
        assert_eq!(store.rooms["LEFT"].left_at, Some(1000));
        assert_eq!(store.rooms["OPEN"].left_at, Some(5000));
        assert_eq!(store.last_alive, 9_000_000);
        // 마지막으로 켜져 있던 시각을 모르는 예전 파일은 지금 나간 것으로 본다.
        let mut old = Store::default();
        old.rooms.insert("OPEN".into(), room(None));
        mark_unfinished_rooms_as_left(&mut old, 7000);
        assert_eq!(old.rooms["OPEN"].left_at, Some(7000));
    }

    #[test]
    fn the_same_code_keeps_separate_history_per_owner() {
        assert_ne!(room_key("user:alice", "ABCDEF"), room_key("user:bob", "ABCDEF"));
        assert_ne!(room_key("user:alice", "ABCDEF"), room_key("guest", "ABCDEF"));
        assert_eq!(room_key("guest", "ABCDEF"), room_key("guest", "ABCDEF"));
    }

    #[test]
    fn old_history_without_an_owner_moves_to_the_first_account_that_opens_it() {
        let mut store = Store::default();
        store.rooms.insert("ABCDEF".into(), Room { log: vec![json!({"time": 1, "cid": "a", "text": "old"})], left_at: None });
        let key = room_key("user:alice", "ABCDEF");
        claim_legacy(&mut store, &key, "ABCDEF");
        assert!(!store.rooms.contains_key("ABCDEF"));
        assert_eq!(store.rooms[&key].log.len(), 1);
        // 다른 계정이 같은 구름을 열면 이미 넘어간 기록은 보이지 않는다.
        let other = room_key("user:bob", "ABCDEF");
        claim_legacy(&mut store, &other, "ABCDEF");
        assert!(!store.rooms.contains_key(&other));
    }

    #[test]
    fn claiming_never_overwrites_history_that_already_has_an_owner() {
        let mut store = Store::default();
        let key = room_key("user:alice", "ABCDEF");
        store.rooms.insert(key.clone(), Room { log: vec![json!({"text": "mine"})], left_at: None });
        store.rooms.insert("ABCDEF".into(), Room { log: vec![json!({"text": "legacy"})], left_at: None });
        claim_legacy(&mut store, &key, "ABCDEF");
        assert_eq!(store.rooms[&key].log[0]["text"], "mine");
    }
}
