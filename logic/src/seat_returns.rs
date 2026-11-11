//! 구름에서 나간 자리를 서버가 맡아 두는 시간 동안 기억해 두었다가 되돌아갈 때 쓴다.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};

/// 명시적으로 나갔을 때 서버가 자리를 맡아 두는 시간(ms). server/src/main.rs의 LEAVE_GRACE와 같아야 한다.
pub const LEFT_GRACE_MS: i64 = 5 * 60 * 1000;
/// 연결이 끊겼을 때 서버가 자리를 맡아 두는 시간(ms). server/src/main.rs의 OFFLINE_GRACE와 같아야 한다.
pub const OFFLINE_GRACE_MS: i64 = 15 * 60 * 1000;

/// 되돌아갈 수 있는 자리 하나. settings.json의 seatReturns 항목과 키 이름이 같다.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeatReturn {
    /// 정규화한 서버 주소.
    pub server: String,
    /// 계정 구분. 게스트는 "guest", 그 외에는 사용자 이름.
    pub owner: String,
    /// 구름 코드(영문 대문자와 2-9 여섯 글자).
    pub code: String,
    /// 자리를 되찾는 데 쓰는 키.
    pub key: String,
    /// 공개 구름인지 여부.
    #[serde(default)]
    pub public: bool,
    /// 나간 시각(ms).
    #[serde(rename = "leftAt")]
    pub left_at: i64,
    /// 서버가 자리를 놓아 주는 시각(ms).
    #[serde(rename = "expiresAt")]
    pub expires_at: i64,
}

/// 자리 기억에 필요한 설정 값. 나머지 설정은 `other`에 그대로 담겨 다시 저장된다.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SeatSettings {
    /// 접속할 서버 주소.
    #[serde(rename = "serverUrl")]
    pub server_url: String,
    /// 게스트로 접속 중인지 여부.
    #[serde(rename = "isGuest", default)]
    pub is_guest: bool,
    /// 로그인한 사용자 이름.
    #[serde(default)]
    pub username: Option<String>,
    /// 기억해 둔 자리 목록.
    #[serde(rename = "seatReturns", default, deserialize_with = "lenient_seats")]
    pub seat_returns: Vec<SeatReturn>,
    /// 이 모듈이 다루지 않는 나머지 설정 항목.
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// 읽을 수 없는 항목은 버리고 나머지 자리만 읽는다.
fn lenient_seats<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<SeatReturn>, D::Error> {
    let raw = Option::<Vec<Value>>::deserialize(deserializer)?;
    Ok(raw
        .unwrap_or_default()
        .into_iter()
        .filter_map(|value| serde_json::from_value(value).ok())
        .collect())
}

/// 현재 서버와 계정을 가리키는 구분 값.
struct Scope {
    server: String,
    owner: String,
}

impl Scope {
    /// 자리가 현재 서버와 계정의 것인지 확인한다.
    fn owns(&self, seat: &SeatReturn) -> bool {
        seat.server == self.server && seat.owner == self.owner
    }
}

/// JS의 trim과 같은 공백 기준.
fn is_js_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

/// 현재 설정의 서버 주소와 계정으로 구분 값을 만든다.
fn scope(settings: &SeatSettings) -> Scope {
    let address = settings.server_url.trim_matches(is_js_space);
    let owner = if settings.is_guest {
        "guest".to_string()
    } else {
        settings.username.clone().unwrap_or_default()
    };
    let server = match normalize_href(&with_scheme(address)) {
        Some(href) => href.trim_end_matches('/').to_string(),
        None => address.to_string(),
    };
    Scope { server, owner }
}

/// 주소에 스킴이 없으면 붙인다. 로컬 주소는 http, 나머지는 https.
fn with_scheme(address: &str) -> String {
    if address.contains("://") {
        return address.to_string();
    }
    let local = address.starts_with("localhost") || address.starts_with("127.0.0.1") || address.starts_with("[::1]");
    format!("{}://{address}", if local { "http" } else { "https" })
}

/// 구름 코드 형식(`^[A-Z2-9]{6}$`)인지 확인한다.
fn valid_code(code: &str) -> bool {
    code.chars().count() == 6 && code.chars().all(|c| c.is_ascii_uppercase() || ('2'..='9').contains(&c))
}

/// 형식이 맞고 아직 만료되지 않은 자리인지 확인한다.
fn is_live(seat: &SeatReturn, now: i64) -> bool {
    !seat.key.is_empty() && valid_code(&seat.code) && seat.expires_at > now
}

/// 만료되었거나 잘못된 자리를 목록에서 지운다.
fn prune(settings: &mut SeatSettings, now: i64) {
    settings.seat_returns.retain(|seat| is_live(seat, now));
}

/// leftAt이 가장 큰 자리. 같으면 먼저 나온 것을 고른다.
fn latest<'a>(seats: impl Iterator<Item = &'a SeatReturn>) -> Option<&'a SeatReturn> {
    seats.fold(None, |best: Option<&SeatReturn>, seat| match best {
        Some(b) if b.left_at >= seat.left_at => Some(b),
        _ => Some(seat),
    })
}

/// 만료된 자리를 지우고, 현재 서버와 계정의 자리를 돌려준다.
pub fn return_seats(settings: &mut SeatSettings, now: i64) -> Vec<&SeatReturn> {
    let current = scope(settings);
    prune(settings, now);
    settings.seat_returns.iter().filter(|seat| current.owns(seat)).collect()
}

/// 나간 자리를 기억한다. `left`가 참이면 명시적으로 나간 것, 거짓이면 연결이 끊긴 것이다.
pub fn remember_seat(settings: &mut SeatSettings, code: &str, key: &str, is_public: bool, left: bool, now: i64) {
    if code.is_empty() || key.is_empty() {
        return;
    }
    let current = scope(settings);
    prune(settings, now);
    settings.seat_returns.retain(|seat| !(current.owns(seat) && seat.code == code));
    let grace = if left { LEFT_GRACE_MS } else { OFFLINE_GRACE_MS };
    settings.seat_returns.push(SeatReturn {
        server: current.server,
        owner: current.owner,
        code: code.to_string(),
        key: key.to_string(),
        public: is_public,
        left_at: now,
        expires_at: now.saturating_add(grace),
    });
}

/// 코드로 자리를 찾는다. 코드가 없으면 가장 최근에 나간 공개 구름의 자리를 돌려준다.
pub fn find_return_seat<'a>(settings: &'a mut SeatSettings, code: Option<&str>, now: i64) -> Option<&'a SeatReturn> {
    let seats = return_seats(settings, now);
    match code.filter(|c| !c.is_empty()) {
        Some(code) => seats.into_iter().find(|seat| seat.code == code),
        None => latest(seats.into_iter().filter(|seat| seat.public)),
    }
}

/// 현재 서버와 계정의 해당 코드 자리를 지운다.
pub fn forget_seat(settings: &mut SeatSettings, code: &str) {
    let current = scope(settings);
    settings.seat_returns.retain(|seat| !(current.owns(seat) && seat.code == code));
}

/// 홈 화면에서 돌아갈 가장 최근의 자리. 공개 여부와 관계없이 고른다.
pub fn latest_return_seat(settings: &mut SeatSettings, now: i64) -> Option<&SeatReturn> {
    latest(return_seats(settings, now).into_iter())
}

// ---- WHATWG URL 중 서버 주소 정규화에 필요한 부분만 옮긴 구현 ----

/// 특수 스킴인지 확인한다.
fn is_special(scheme: &str) -> bool {
    matches!(scheme, "http" | "https" | "ws" | "wss" | "ftp" | "file")
}

/// 스킴의 기본 포트.
fn default_port(scheme: &str) -> Option<u16> {
    match scheme {
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        "ftp" => Some(21),
        _ => None,
    }
}

/// 지정한 문자 집합에 드는 바이트를 %XX로 바꾼다.
fn encode(input: &str, in_set: impl Fn(u8) -> bool) -> String {
    let mut out = String::with_capacity(input.len());
    for &byte in input.as_bytes() {
        if byte >= 0x80 || in_set(byte) {
            out.push_str(&format!("%{byte:02X}"));
        } else {
            out.push(char::from(byte));
        }
    }
    out
}

/// 경로에서 %XX로 바꿀 바이트.
fn path_set(b: u8) -> bool {
    b <= 0x20 || b == 0x7f || matches!(b, b'"' | b'<' | b'>' | b'`' | b'{' | b'}' | b'#' | b'?')
}

/// 질의 문자열에서 %XX로 바꿀 바이트.
fn query_set(special: bool) -> impl Fn(u8) -> bool {
    move |b| b <= 0x20 || b == 0x7f || matches!(b, b'"' | b'#' | b'<' | b'>') || (special && b == b'\'')
}

/// 조각(#) 부분에서 %XX로 바꿀 바이트.
fn fragment_set(b: u8) -> bool {
    b <= 0x20 || b == 0x7f || matches!(b, b'"' | b'<' | b'>' | b'`')
}

/// 자격 증명(사용자 이름, 비밀번호)에서 %XX로 바꿀 바이트.
fn userinfo_set(b: u8) -> bool {
    path_set(b) || matches!(b, b'/' | b':' | b';' | b'=' | b'@' | b'[' | b'\\' | b']' | b'^' | b'|')
}

/// 퍼센트 인코딩을 풀어 UTF-8 문자열로 만든다.
fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        let hex = |k: usize| bytes.get(i + k).and_then(|&c| char::from(c).to_digit(16));
        match (b, hex(1), hex(2)) {
            (b'%', Some(hi), Some(lo)) => {
                out.push((hi * 16 + lo) as u8);
                i += 3;
            }
            _ => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).ok()
}

/// IPv4 주소의 한 부분(10진, 0x 16진, 0 시작 8진)을 읽는다.
fn ipv4_part(part: &str) -> Option<u64> {
    if part.is_empty() {
        return None;
    }
    let (digits, radix) = if let Some(rest) = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X")) {
        (rest, 16)
    } else if part.len() > 1 && part.starts_with('0') {
        (&part[1..], 8)
    } else {
        (part, 10)
    };
    if digits.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(digits, radix).ok()
}

/// 마지막 구성 요소가 숫자이면 IPv4로 읽어 점으로 구분한 형태로 돌려준다. 숫자가 아니면 `Ok(None)`.
fn parse_ipv4(host: &str) -> Result<Option<String>, ()> {
    let mut parts: Vec<&str> = host.split('.').collect();
    if parts.last() == Some(&"") && parts.len() > 1 {
        parts.pop();
    }
    let numeric = |p: &str| ipv4_part(p).is_some();
    match parts.last() {
        Some(last) if numeric(last) => {}
        _ => return Ok(None),
    }
    if parts.len() > 4 {
        return Err(());
    }
    let mut numbers = Vec::with_capacity(parts.len());
    for part in &parts {
        numbers.push(ipv4_part(part).ok_or(())?);
    }
    let Some(last) = numbers.pop() else { return Err(()) };
    if numbers.iter().any(|&n| n > 255) || last >= 256u64.pow((5 - parts.len()) as u32) {
        return Err(());
    }
    let mut value = last;
    for (i, n) in numbers.iter().enumerate() {
        value += n * 256u64.pow((3 - i) as u32);
    }
    Ok(Some(format!("{}.{}.{}.{}", value >> 24, (value >> 16) & 255, (value >> 8) & 255, value & 255)))
}

/// 특수 스킴의 호스트를 정규화한다.
fn parse_host(raw: &str) -> Option<String> {
    if let Some(inner) = raw.strip_prefix('[') {
        let inner = inner.strip_suffix(']')?;
        let ok = !inner.is_empty() && inner.chars().all(|c| c.is_ascii_hexdigit() || c == ':' || c == '.');
        return ok.then(|| format!("[{}]", inner.to_ascii_lowercase()));
    }
    let decoded = percent_decode(raw)?.to_ascii_lowercase();
    let forbidden = |c: char| {
        matches!(c, '\0' | '\t' | '\n' | '\r' | ' ' | '#' | '/' | ':' | '<' | '>' | '?' | '@' | '[' | '\\' | ']' | '^' | '|' | '%')
            || c.is_control()
            || !c.is_ascii()
    };
    if decoded.is_empty() || decoded.chars().any(forbidden) {
        return None;
    }
    match parse_ipv4(&decoded) {
        Ok(Some(ip)) => Some(ip),
        Ok(None) => Some(decoded),
        Err(()) => None,
    }
}

/// 경로의 `.`와 `..` 조각을 처리한다.
fn normalize_path(path: &str, special: bool) -> String {
    let path = if special { path.replace('\\', "/") } else { path.to_string() };
    if path.is_empty() {
        return if special { "/".to_string() } else { String::new() };
    }
    let mut segments: Vec<String> = Vec::new();
    let pieces: Vec<&str> = path.strip_prefix('/').unwrap_or(&path).split('/').collect();
    let last = pieces.len().saturating_sub(1);
    for (i, piece) in pieces.iter().enumerate() {
        let lower = piece.to_ascii_lowercase();
        let single = lower == "." || lower == "%2e";
        let double = matches!(lower.as_str(), ".." | ".%2e" | "%2e." | "%2e%2e");
        if double {
            segments.pop();
            if i == last {
                segments.push(String::new());
            }
        } else if single {
            if i == last {
                segments.push(String::new());
            }
        } else {
            segments.push(encode(piece, path_set));
        }
    }
    format!("/{}", segments.join("/"))
}

/// `new URL(text).href`와 같은 결과를 만든다. 실패하면 None.
fn normalize_href(input: &str) -> Option<String> {
    let cleaned: String = input
        .trim_matches(|c: char| c <= ' ')
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let colon = cleaned.find(':')?;
    let scheme = cleaned.get(..colon)?;
    let mut chars = scheme.chars();
    if !chars.next()?.is_ascii_alphabetic() || !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        return None;
    }
    let scheme = scheme.to_ascii_lowercase();
    let special = is_special(&scheme);
    let rest = cleaned.get(colon + 1..)?;

    let (rest, fragment) = match rest.split_once('#') {
        Some((a, f)) => (a, Some(f)),
        None => (rest, None),
    };
    let (rest, query) = match rest.split_once('?') {
        Some((a, q)) => (a, Some(q)),
        None => (rest, None),
    };
    let tail = {
        let q = query.map(|q| format!("?{}", encode(q, query_set(special)))).unwrap_or_default();
        let f = fragment.map(|f| format!("#{}", encode(f, fragment_set))).unwrap_or_default();
        format!("{q}{f}")
    };

    let after_slashes = if scheme == "file" {
        Some(rest.strip_prefix("//").unwrap_or_else(|| rest.trim_start_matches(['/', '\\'])))
    } else if special {
        Some(rest.trim_start_matches(['/', '\\']))
    } else {
        rest.strip_prefix("//")
    };
    let Some(after) = after_slashes else {
        // 권한 부분이 없는 비특수 스킴은 경로를 그대로 둔다.
        return Some(format!("{scheme}:{}{tail}", encode(rest, |b| b <= 0x1f || b == 0x7f)));
    };
    let end = after.find(|c| c == '/' || (special && c == '\\')).unwrap_or(after.len());
    let (authority, path) = (after.get(..end)?, after.get(end..)?);

    let (userinfo, hostport) = match authority.rfind('@') {
        Some(at) => (authority.get(..at), authority.get(at + 1..)?),
        None => (None, authority),
    };
    let (host_raw, port_raw) = split_port(hostport);
    let port = match port_raw {
        Some(p) if !p.is_empty() => {
            if !p.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let n: u32 = p.trim_start_matches('0').parse().unwrap_or(0);
            if n > 65535 {
                return None;
            }
            Some(n as u16)
        }
        _ => None,
    };
    let host = if special {
        if scheme == "file" {
            let h = if host_raw.is_empty() { Some(String::new()) } else { parse_host(host_raw) };
            h.map(|h| if h == "localhost" { String::new() } else { h })?
        } else {
            if host_raw.is_empty() || (userinfo.is_some() && host_raw.is_empty()) {
                return None;
            }
            parse_host(host_raw)?
        }
    } else {
        encode(host_raw, |b| b <= 0x1f || b == 0x7f || b == b' ')
    };
    let port = port.filter(|&p| Some(p) != default_port(&scheme));

    let mut href = format!("{scheme}://");
    if let Some(info) = userinfo.filter(|i| !i.is_empty()) {
        let (user, pass) = info.split_once(':').unwrap_or((info, ""));
        href.push_str(&encode(user, userinfo_set));
        if !pass.is_empty() {
            href.push(':');
            href.push_str(&encode(pass, userinfo_set));
        }
        href.push('@');
    }
    href.push_str(&host);
    if let Some(p) = port {
        href.push_str(&format!(":{p}"));
    }
    href.push_str(&normalize_path(path, special));
    href.push_str(&tail);
    Some(href)
}

/// 호스트와 포트를 나눈다. 대괄호 안의 콜론은 포트 구분이 아니다.
fn split_port(hostport: &str) -> (&str, Option<&str>) {
    let search_from = hostport.rfind(']').map_or(0, |i| i + 1);
    match hostport.get(search_from..).and_then(|s| s.find(':')) {
        Some(i) => (&hostport[..search_from + i], Some(&hostport[search_from + i + 1..])),
        None => (hostport, None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preferences() -> SeatSettings {
        SeatSettings {
            server_url: "http://127.0.0.1:8080/".into(),
            is_guest: true,
            username: None,
            seat_returns: Vec::new(),
            other: Map::new(),
        }
    }

    fn find_key(settings: &mut SeatSettings, code: Option<&str>, now: i64) -> Option<String> {
        find_return_seat(settings, code, now).map(|seat| seat.key.clone())
    }

    #[test]
    fn return_keys_survive_visits_to_other_rooms_and_restart_serialization() {
        let mut settings = preferences();
        remember_seat(&mut settings, "ABCDEF", "key-a", false, true, 1000);
        remember_seat(&mut settings, "GHJKLM", "key-b", true, true, 2000);
        let text = serde_json::to_string(&settings).unwrap();
        let mut restored: SeatSettings = serde_json::from_str(&text).unwrap();
        assert_eq!(find_key(&mut restored, Some("ABCDEF"), 3000).as_deref(), Some("key-a"));
        assert_eq!(find_key(&mut restored, Some("GHJKLM"), 3000).as_deref(), Some("key-b"));
        assert_eq!(find_return_seat(&mut restored, None, 3000).map(|s| s.code.as_str()), Some("GHJKLM"));
    }

    #[test]
    fn explicit_leave_and_connection_loss_use_the_servers_different_grace_periods() {
        let mut settings = preferences();
        remember_seat(&mut settings, "ABCDEF", "left", true, true, 1000);
        remember_seat(&mut settings, "GHJKLM", "offline", true, false, 1000);
        assert_eq!(find_key(&mut settings, Some("ABCDEF"), 1000 + LEFT_GRACE_MS - 1).as_deref(), Some("left"));
        assert_eq!(find_key(&mut settings, Some("GHJKLM"), 1000 + OFFLINE_GRACE_MS - 1).as_deref(), Some("offline"));
        assert_eq!(find_key(&mut settings, Some("ABCDEF"), 1000 + LEFT_GRACE_MS), None);
        assert_eq!(find_key(&mut settings, Some("GHJKLM"), 1000 + LEFT_GRACE_MS).as_deref(), Some("offline"));
        assert_eq!(find_key(&mut settings, Some("GHJKLM"), 1000 + OFFLINE_GRACE_MS), None);
    }

    #[test]
    fn keys_are_scoped_by_server_and_account_and_normalize_localhost_addresses() {
        let mut settings = preferences();
        settings.server_url = "localhost:8080".into();
        remember_seat(&mut settings, "ABCDEF", "guest", true, true, 1000);
        settings.server_url = "http://localhost:8080/".into();
        assert_eq!(find_key(&mut settings, Some("ABCDEF"), 2000).as_deref(), Some("guest"));
        settings.server_url = "http://localhost:8081/".into();
        assert_eq!(find_key(&mut settings, Some("ABCDEF"), 2000), None);
        settings.server_url = "http://localhost:8080/".into();
        settings.is_guest = false;
        settings.username = Some("alice".into());
        assert_eq!(find_key(&mut settings, Some("ABCDEF"), 2000), None);
    }

    #[test]
    fn public_search_selects_the_latest_public_return_without_selecting_private_rooms() {
        let mut settings = preferences();
        remember_seat(&mut settings, "ABCDEF", "older", true, true, 1000);
        remember_seat(&mut settings, "GHJKLM", "newer", true, true, 2000);
        remember_seat(&mut settings, "NPQRST", "private", false, true, 3000);
        assert_eq!(find_key(&mut settings, None, 4000).as_deref(), Some("newer"));
        forget_seat(&mut settings, "GHJKLM");
        assert_eq!(find_key(&mut settings, None, 4000).as_deref(), Some("older"));
    }

    #[test]
    fn renewed_keys_replace_obsolete_keys_without_duplicating_room_records() {
        let mut settings = preferences();
        remember_seat(&mut settings, "ABCDEF", "first", true, true, 1000);
        remember_seat(&mut settings, "ABCDEF", "renewed", true, true, 2000);
        assert_eq!(return_seats(&mut settings, 3000).len(), 1);
        assert_eq!(find_key(&mut settings, Some("ABCDEF"), 3000).as_deref(), Some("renewed"));
    }

    // 아래는 JS 테스트에 없는 추가 확인이다.

    #[test]
    fn latest_return_seat_ignores_visibility_and_prefers_first_on_ties() {
        let mut settings = preferences();
        remember_seat(&mut settings, "ABCDEF", "a", true, true, 1000);
        remember_seat(&mut settings, "GHJKLM", "b", false, true, 2000);
        assert_eq!(latest_return_seat(&mut settings, 3000).map(|s| s.key.as_str()), Some("b"));
        remember_seat(&mut settings, "NPQRST", "c", false, true, 2000);
        assert_eq!(latest_return_seat(&mut settings, 3000).map(|s| s.key.as_str()), Some("b"));
    }

    #[test]
    fn json_shape_matches_settings_json_keys() {
        let mut settings = preferences();
        remember_seat(&mut settings, "ABCDEF", "k", true, true, 1000);
        let value = serde_json::to_value(&settings).unwrap();
        assert_eq!(
            value["seatReturns"][0],
            serde_json::json!({"server":"http://127.0.0.1:8080","owner":"guest","code":"ABCDEF","key":"k","public":true,"leftAt":1000,"expiresAt":1000 + LEFT_GRACE_MS})
        );
    }

    #[test]
    fn unknown_settings_survive_roundtrip_and_bad_seats_are_dropped() {
        let text = r#"{"serverUrl":"x","isGuest":true,"username":null,"theme":"dark","seatReturns":[null,{"code":1},{"server":"s","owner":"o","code":"ABCDEF","key":"k","leftAt":1,"expiresAt":2}]}"#;
        let settings: SeatSettings = serde_json::from_str(text).unwrap();
        assert_eq!(settings.seat_returns.len(), 1);
        assert_eq!(serde_json::to_value(&settings).unwrap()["theme"], "dark");
        let none: SeatSettings = serde_json::from_str(r#"{"serverUrl":"x","seatReturns":null}"#).unwrap();
        assert!(none.seat_returns.is_empty());
    }

    #[test]
    fn invalid_codes_and_empty_keys_are_pruned() {
        let mut settings = preferences();
        remember_seat(&mut settings, "abcdef", "k", true, true, 1000);
        remember_seat(&mut settings, "ABCDE1", "k", true, true, 1000);
        remember_seat(&mut settings, "ABCDEF", "", true, true, 1000);
        assert!(return_seats(&mut settings, 1001).is_empty());
        assert!(settings.seat_returns.is_empty());
    }

    #[test]
    fn server_addresses_normalize_like_whatwg_url() {
        let cases = [
            ("http://127.0.0.1:8080/", "http://127.0.0.1:8080"),
            ("localhost:8080", "http://localhost:8080"),
            ("Example.COM", "https://example.com"),
            ("https://example.com:443/a/../b/", "https://example.com/b"),
            ("http://example.com:80", "http://example.com"),
            ("  example.com/x  ", "https://example.com/x"),
            ("http://127.1:9/", "http://127.0.0.1:9"),
            ("[::1]:3000", "http://[::1]:3000"),
            ("https://user:pw@Host.io/p?q=1#f", "https://user:pw@host.io/p?q=1#f"),
        ];
        for (input, expected) in cases {
            let mut settings = preferences();
            settings.server_url = input.into();
            assert_eq!(scope(&settings).server, expected, "{input}");
        }
        // 파싱할 수 없는 주소는 그대로 쓴다.
        let mut settings = preferences();
        settings.server_url = "http://exa mple.com".into();
        assert_eq!(scope(&settings).server, "http://exa mple.com");
        settings.server_url = "https://host:99999".into();
        assert_eq!(scope(&settings).server, "https://host:99999");
    }
}
