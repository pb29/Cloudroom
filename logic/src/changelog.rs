//! 패치노트: 간이 YAML 파서, 버전 비교와 선택, 끝에서 스크롤해 버전을 넘기는 상태 로직.

// ---- 간이 YAML ----

/// 간이 YAML 파서가 만드는 값. 숫자는 문자열로 남는다.
#[derive(Debug, Clone, PartialEq)]
pub enum Yaml {
    /// null, ~, 빈 값.
    Null,
    /// true 또는 false.
    Bool(bool),
    /// 문자열.
    Str(String),
    /// `-` 목록.
    List(Vec<Yaml>),
    /// `key: value` 맵. 키 순서를 유지하고 중복 키는 뒤의 값이 덮어쓴다.
    Map(Vec<(String, Yaml)>),
}

impl Yaml {
    /// 맵에서 키에 해당하는 값을 찾는다.
    pub fn get(&self, key: &str) -> Option<&Yaml> {
        match self {
            Yaml::Map(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    /// JS의 참/거짓 판정과 같다.
    fn truthy(&self) -> bool {
        match self {
            Yaml::Null => false,
            Yaml::Bool(b) => *b,
            Yaml::Str(s) => !s.is_empty(),
            Yaml::List(_) | Yaml::Map(_) => true,
        }
    }

    /// JS의 String(value)와 같은 문자열 변환.
    fn js_string(&self) -> String {
        match self {
            Yaml::Null => "null".to_string(),
            Yaml::Bool(b) => b.to_string(),
            Yaml::Str(s) => s.clone(),
            Yaml::List(items) => items
                .iter()
                .map(|item| if matches!(item, Yaml::Null) { String::new() } else { item.js_string() })
                .collect::<Vec<_>>()
                .join(","),
            Yaml::Map(_) => "[object Object]".to_string(),
        }
    }
}

/// 간이 YAML 파싱 실패 이유.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum YamlError {
    /// 들여쓰기가 지나치게 깊다.
    TooDeep,
}

/// 중첩 한도. JS는 호출 스택이 넘치면 예외가 난다.
const MAX_DEPTH: usize = 256;

/// 비어 있지 않은 한 줄과 그 들여쓰기.
struct Line {
    indent: usize,
    text: String,
}

/// 줄 목록 위를 오가며 읽는 파서.
struct Parser {
    lines: Vec<Line>,
    pos: usize,
}

/// JS의 trim/\s와 같은 공백 기준.
fn is_js_space(c: char) -> bool {
    (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}'
}

/// JS 정규식의 `.`가 받지 않는 줄 끝 문자인지 확인한다.
fn is_line_terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}')
}

/// 목록 항목(`-` 또는 `- ...`)인지 확인한다.
fn is_item(text: &str) -> bool {
    text == "-" || text.starts_with("- ")
}

/// `key: value` 형태를 나눈다. 값이 없으면 두 번째 칸은 None.
fn key_of(text: &str) -> Option<(&str, Option<&str>)> {
    let colon = text.find(':')?;
    let key = text.get(..colon)?;
    let mut chars = key.chars();
    let first = chars.next()?;
    if !(first.is_ascii_alphabetic() || first == '_') || !chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
        return None;
    }
    let tail = text.get(colon + 1..)?;
    if tail.is_empty() {
        return Some((key, None));
    }
    if !tail.starts_with(is_js_space) {
        return None;
    }
    let rest = tail.trim_start_matches(is_js_space);
    if rest.chars().any(is_line_terminator) {
        return None;
    }
    Some((key, Some(rest)))
}

/// 따옴표 안의 값을 읽는다. 읽지 못하면 앞뒤 한 글자씩 잘라 돌려준다.
fn double_quoted(text: &str) -> String {
    let body = match text.rfind('"') {
        Some(end) if end > 0 => text.get(..=end).unwrap_or(text),
        _ => text,
    };
    if let Ok(parsed) = serde_json::from_str::<String>(body) {
        return parsed;
    }
    let chars: Vec<char> = body.chars().collect();
    if chars.len() < 2 { String::new() } else { chars[1..chars.len() - 1].iter().collect() }
}

/// 값 뒤의 ` # 주석`을 지운다.
fn strip_comment(text: &str) -> &str {
    let mut prev_space = false;
    let mut run_start = 0;
    for (i, c) in text.char_indices() {
        if is_js_space(c) {
            if !prev_space {
                run_start = i;
            }
            prev_space = true;
        } else {
            if c == '#' && prev_space && !text[i..].chars().any(is_line_terminator) {
                return &text[..run_start];
            }
            prev_space = false;
        }
    }
    text
}

/// 한 줄짜리 값을 읽는다.
fn scalar(value: &str) -> Yaml {
    let text = value.trim_matches(is_js_space);
    if text.starts_with('"') {
        return Yaml::Str(double_quoted(text));
    }
    if text.starts_with('\'') {
        let inner = match text.rfind('\'') {
            Some(end) if end > 0 => text.get(1..end).unwrap_or(""),
            _ => text.get(1..).unwrap_or(""),
        };
        return Yaml::Str(inner.replace("''", "'"));
    }
    match strip_comment(text) {
        "true" => Yaml::Bool(true),
        "false" => Yaml::Bool(false),
        "null" | "~" | "" => Yaml::Null,
        bare => Yaml::Str(bare.to_string()),
    }
}

impl Parser {
    /// 현재 줄부터 맵 또는 목록 하나를 읽는다.
    fn parse_block(&mut self, depth: usize) -> Result<Yaml, YamlError> {
        if depth > MAX_DEPTH {
            return Err(YamlError::TooDeep);
        }
        match self.lines.get(self.pos) {
            None => Ok(Yaml::Null),
            Some(line) if is_item(&line.text) => {
                let indent = line.indent;
                self.parse_list(indent, depth)
            }
            Some(line) => {
                let indent = line.indent;
                self.parse_map(indent, depth)
            }
        }
    }

    /// 같은 들여쓰기의 `key: value` 줄들을 맵으로 읽는다.
    fn parse_map(&mut self, indent: usize, depth: usize) -> Result<Yaml, YamlError> {
        let mut out: Vec<(String, Yaml)> = Vec::new();
        while let Some(line) = self.lines.get(self.pos) {
            if line.indent != indent || is_item(&line.text) {
                break;
            }
            let parsed = key_of(&line.text).map(|(k, r)| (k.to_string(), r.map(str::to_string)));
            self.pos += 1;
            let Some((key, rest)) = parsed else { continue };
            let value = match rest.as_deref() {
                None | Some("") => match self.lines.get(self.pos) {
                    Some(next) if next.indent > indent || (next.indent == indent && is_item(&next.text)) => {
                        self.parse_block(depth + 1)?
                    }
                    _ => Yaml::Null,
                },
                Some(rest) => scalar(rest),
            };
            match out.iter_mut().find(|(k, _)| *k == key) {
                Some(slot) => slot.1 = value,
                None => out.push((key, value)),
            }
        }
        Ok(Yaml::Map(out))
    }

    /// 같은 들여쓰기의 `- ` 줄들을 목록으로 읽는다.
    fn parse_list(&mut self, indent: usize, depth: usize) -> Result<Yaml, YamlError> {
        let mut out = Vec::new();
        while let Some(line) = self.lines.get(self.pos) {
            if line.indent != indent || !is_item(&line.text) {
                break;
            }
            let text = line.text.clone();
            let content = text.get(1..).unwrap_or("").trim_matches(is_js_space).to_string();
            self.pos += 1;
            if content.is_empty() {
                let nested = matches!(self.lines.get(self.pos), Some(next) if next.indent > indent);
                out.push(if nested { self.parse_block(depth + 1)? } else { Yaml::Null });
                continue;
            }
            if key_of(&content).is_some() {
                // "- key: value"는 "- " 뒤를 들여쓴 맵의 첫 줄로 다시 읽는다.
                let key_indent = indent + (text.chars().count() - content.chars().count());
                self.pos -= 1;
                if let Some(slot) = self.lines.get_mut(self.pos) {
                    *slot = Line { indent: key_indent, text: content };
                }
                out.push(self.parse_map(key_indent, depth + 1)?);
            } else {
                out.push(scalar(&content));
            }
        }
        Ok(Yaml::List(out))
    }
}

/// 간이 YAML을 읽는다. 맵, `-` 목록, 따옴표 문자열, true/false/null과 `#` 주석만 지원한다.
pub fn parse_yaml_lite(text: &str) -> Result<Yaml, YamlError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        let trimmed = raw.trim_matches(is_js_space);
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let indent = raw.chars().take_while(|&c| c == ' ').count();
        lines.push(Line { indent, text: trimmed.to_string() });
    }
    Parser { lines, pos: 0 }.parse_block(0)
}

// ---- 버전 비교 ----

/// JS의 Number(text)와 같은 문자열 → 숫자 변환. 읽을 수 없으면 NaN.
fn js_number(text: &str) -> f64 {
    let t = text.trim_matches(is_js_space);
    if t.is_empty() {
        return 0.0;
    }
    for (prefix, radix) in [("0x", 16), ("0X", 16), ("0o", 8), ("0O", 8), ("0b", 2), ("0B", 2)] {
        if let Some(digits) = t.strip_prefix(prefix) {
            if digits.is_empty() {
                return f64::NAN;
            }
            return digits.chars().try_fold(0.0_f64, |acc, c| c.to_digit(radix).map(|d| acc * f64::from(radix) + f64::from(d))).unwrap_or(f64::NAN);
        }
    }
    let (negative, body) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    if body == "Infinity" {
        return if negative { f64::NEG_INFINITY } else { f64::INFINITY };
    }
    // 숫자[.숫자][e[+-]숫자] 또는 .숫자 형태만 허용한다.
    let bytes = body.as_bytes();
    let digits = |i: &mut usize| {
        let start = *i;
        while bytes.get(*i).is_some_and(u8::is_ascii_digit) {
            *i += 1;
        }
        *i - start
    };
    let mut i = 0;
    let int = digits(&mut i);
    let mut frac = 0;
    if bytes.get(i) == Some(&b'.') {
        i += 1;
        frac = digits(&mut i);
    }
    if int + frac == 0 {
        return f64::NAN;
    }
    if matches!(bytes.get(i), Some(b'e' | b'E')) {
        i += 1;
        if matches!(bytes.get(i), Some(b'+' | b'-')) {
            i += 1;
        }
        if digits(&mut i) == 0 {
            return f64::NAN;
        }
    }
    if i != bytes.len() {
        return f64::NAN;
    }
    body.parse::<f64>().map_or(f64::NAN, |v| if negative { -v } else { v })
}

/// JS의 String(number)와 같은 숫자 → 문자열 변환.
fn js_number_string(n: f64) -> String {
    if n.is_nan() {
        return "NaN".to_string();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if n == 0.0 {
        return "0".to_string();
    }
    let a = n.abs();
    if !(1e-6..1e21).contains(&a) {
        let s = format!("{n:e}");
        return match s.split_once('e') {
            Some((m, e)) if !e.starts_with('-') => format!("{m}e+{e}"),
            _ => s,
        };
    }
    n.to_string()
}

/// 버전 문자열을 비교용 키로 바꾼다. 앞의 v와 뒤의 `.0`을 떼고 각 부분을 숫자로 읽는다.
pub fn version_key(value: &str) -> String {
    let stripped = match value.chars().next() {
        Some('v' | 'V') => value[1..].trim_start_matches(is_js_space),
        _ => value,
    };
    let joined = stripped
        .split('.')
        .map(|part| {
            let n = js_number(part);
            js_number_string(if n.is_nan() || n == 0.0 { 0.0 } else { n })
        })
        .collect::<Vec<_>>()
        .join(".");
    let mut key = joined.as_str();
    while let Some(shorter) = key.strip_suffix(".0") {
        key = shorter;
    }
    key.to_string()
}

// ---- 패치노트 항목 ----

/// 버전 안의 한 묶음(예: "변경 사항")과 그 항목들.
#[derive(Debug, Clone, PartialEq)]
pub struct ChangelogSection {
    /// 묶음 제목.
    pub number: Option<String>,
    /// 항목 문장들.
    pub items: Vec<String>,
}

/// 패치노트 한 버전.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ChangelogEntry {
    /// 한 줄 제목.
    pub tagline: Option<String>,
    /// 날짜 표시 문자열.
    pub date: Option<String>,
    /// 버전 문자열.
    pub version: Option<String>,
    /// 실행 직후 자동으로 보여 줄지(showAfterLaunch가 true인지).
    pub show_after_launch: bool,
    /// 항목이 하나 이상 있는 묶음들.
    pub sections: Vec<ChangelogSection>,
}

impl ChangelogEntry {
    /// 맵 형태의 YAML 항목에서 만든다. 맵이 아니면 빈 항목이 된다.
    pub fn from_yaml(entry: &Yaml) -> Self {
        let text = |key: &str| entry.get(key).filter(|v| v.truthy()).map(Yaml::js_string);
        let Yaml::Map(pairs) = entry else { return Self::default() };
        let show_after_launch = pairs.iter().any(|(k, v)| k.to_lowercase() == "showafterlaunch" && *v == Yaml::Bool(true));
        let sections = match entry.get("versions") {
            Some(Yaml::List(list)) => list
                .iter()
                .filter_map(|section| match section.get("items") {
                    Some(Yaml::List(items)) if !items.is_empty() => Some(ChangelogSection {
                        number: section.get("number").filter(|v| v.truthy()).map(Yaml::js_string),
                        items: items.iter().map(Yaml::js_string).collect(),
                    }),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        Self { tagline: text("tagline"), date: text("date"), version: text("version"), show_after_launch, sections }
    }
}

/// 번들된 YAML 문자열에서 패치노트 목록(최신이 앞)을 읽는다. 읽을 수 없으면 빈 목록.
pub fn load_changelog(raw: &str) -> Vec<ChangelogEntry> {
    let Ok(data) = parse_yaml_lite(raw) else { return Vec::new() };
    match data.get("changelog") {
        Some(Yaml::List(entries)) => entries
            .iter()
            .filter(|entry| matches!(entry, Yaml::Map(_) | Yaml::List(_)))
            .map(ChangelogEntry::from_yaml)
            .collect(),
        _ => Vec::new(),
    }
}

/// 실행 중인 버전과 같고 실행 직후 표시 플래그가 켜진 항목들.
pub fn launch_changelog_entries<'a>(entries: &'a [ChangelogEntry], version: &str) -> Vec<&'a ChangelogEntry> {
    let wanted = version_key(version);
    entries
        .iter()
        .filter(|entry| entry.show_after_launch && entry.version.as_deref().is_some_and(|v| version_key(v) == wanted))
        .collect()
}

/// 실행 시 패치노트 처리 결과.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaunchPlan {
    /// lastSeenVersion을 현재 버전으로 바꿔 저장해야 하는지.
    pub save_seen_version: bool,
    /// 업데이트 후 첫 실행이면 처음 보여 줄 항목의 위치. 보여 줄 것이 없으면 None.
    pub dialog_index: Option<usize>,
}

/// 실행 시 패치노트를 띄울지 정한다. main.js의 업데이트 확인 부분과 같다.
/// `has_account`는 닉네임(공백 제외)이나 토큰이 있는지 여부로, 기록이 없는 첫 실행과 업데이트를 가른다.
pub fn plan_launch(entries: &[ChangelogEntry], app_version: &str, last_seen: Option<&str>, has_account: bool) -> LaunchPlan {
    let seen = last_seen.filter(|s| !s.is_empty());
    let updated = match seen {
        Some(seen) => seen != app_version,
        None => has_account,
    };
    let dialog_index = if updated {
        let wanted = version_key(app_version);
        entries
            .iter()
            .position(|entry| entry.show_after_launch && entry.version.as_deref().is_some_and(|v| version_key(v) == wanted))
    } else {
        None
    };
    LaunchPlan { save_seen_version: seen != Some(app_version), dialog_index }
}

// ---- 끝에서 스크롤해 버전 넘기기 ----

/// 트랙패드처럼 작은 값이 연속으로 들어오는 스크롤은 이 간격(ms) 안에 이어지면 한 번으로 센다.
pub const WHEEL_GAP: f64 = 140.0;
/// 이 값 이상으로 한 번에 들어오는 스크롤은 마우스 휠로 보고, 휠 한 칸(100)마다 한 번으로 센다.
pub const WHEEL_NOTCH: f64 = 100.0;
/// 마우스 휠로 보는 최소 스크롤 양(픽셀).
const MOUSE_DELTA: f64 = 40.0;
/// 끝에서 더 스크롤했을 때 안내가 뜨는 횟수.
pub const HINT_AT: u32 = 5;
/// 안내가 완전히 나타난 뒤 버전이 바뀌는 횟수.
pub const SWITCH_AFTER: u32 = 5;
/// 안내 애니메이션 시간(ms).
pub const HINT_ANIM: f64 = 200.0;
/// 이 시간(ms) 동안 스크롤이 없으면 센 횟수를 지운다.
pub const IDLE_RESET: f64 = 1800.0;
/// 버전이 바뀐 직후 남은 스크롤 이벤트를 무시하는 시간(ms).
pub const SWITCH_COOLDOWN: f64 = 500.0;

/// 스크롤 방향. 위는 최신 버전 쪽, 아래는 이전 버전 쪽이다.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// 위로(JS의 -1).
    Up,
    /// 아래로(JS의 1).
    Down,
}

/// 끝에서 센 스크롤 횟수 상태.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Overscroll {
    /// 세고 있는 방향.
    pub direction: Option<Direction>,
    /// 안내가 뜨기 전까지 센 횟수.
    pub count: u32,
    /// 안내가 뜬 뒤 센 횟수.
    pub after: u32,
    /// 안내가 뜬 시각(ms).
    pub shown_at: Option<f64>,
    /// 마지막 스크롤 시각(ms).
    pub last: f64,
}

impl Default for Overscroll {
    fn default() -> Self {
        Self { direction: None, count: 0, after: 0, shown_at: None, last: f64::NEG_INFINITY }
    }
}

/// 스크롤 한 번 처리한 결과.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OverscrollResult {
    /// 안내를 띄울 방향.
    pub hint: Option<Direction>,
    /// 버전을 옮길 방향.
    pub go: Option<Direction>,
}

/// 끝에서의 스크롤을 센다. 끝이 아니거나 더 넘길 곳이 없으면 횟수를 지우고 아무 일도 하지 않는다.
/// 1단계는 HINT_AT번 뒤 안내, 2단계는 안내 애니메이션 뒤 SWITCH_AFTER번 뒤 버전 이동이다. `delta`는 픽셀 단위 스크롤 양.
pub fn overscroll_step(
    state: &mut Overscroll,
    direction: Option<Direction>,
    now: f64,
    can_go: bool,
    at_edge: bool,
    delta: f64,
) -> OverscrollResult {
    let Some(direction) = direction.filter(|_| can_go && at_edge) else {
        *state = Overscroll::default();
        return OverscrollResult::default();
    };
    if state.direction != Some(direction) {
        *state = Overscroll { direction: Some(direction), ..Overscroll::default() };
    }
    let size = delta.abs();
    let inputs = if size >= MOUSE_DELTA {
        (size / WHEEL_NOTCH).round().max(1.0) as u32
    } else if now - state.last > WHEEL_GAP {
        1
    } else {
        0
    };
    state.last = now;
    let Some(shown_at) = state.shown_at else {
        state.count = state.count.saturating_add(inputs);
        if state.count < HINT_AT {
            return OverscrollResult::default();
        }
        state.shown_at = Some(now);
        return OverscrollResult { hint: Some(direction), go: None };
    };
    // 안내가 나타나는 동안의 스크롤은 세지 않는다.
    if now - shown_at < HINT_ANIM {
        return OverscrollResult { hint: Some(direction), go: None };
    }
    state.after = state.after.saturating_add(inputs);
    if state.after >= SWITCH_AFTER {
        *state = Overscroll::default();
        return OverscrollResult { hint: None, go: Some(direction) };
    }
    OverscrollResult { hint: Some(direction), go: None }
}

/// 휠 이벤트의 deltaMode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeltaMode {
    /// 픽셀 단위(0).
    Pixel,
    /// 줄 단위(1).
    Line,
    /// 쪽 단위(2).
    Page,
}

/// 버전을 바꾼 뒤 스크롤을 둘 위치.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScrollAnchor {
    /// 맨 위.
    Top,
    /// 맨 아래.
    Bottom,
}

/// 보여 줄 버전을 바꾸라는 지시.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PageSwitch {
    /// 새로 보여 줄 항목 위치.
    pub index: usize,
    /// 스크롤 위치.
    pub anchor: ScrollAnchor,
}

/// 안내 지연 타이머를 어떻게 할지.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IdleTimer {
    /// 걸려 있던 타이머를 지우기만 한다.
    Clear,
    /// 걸려 있던 타이머를 지우고 IDLE_RESET 뒤 `idle_reset`을 부르도록 다시 건다.
    Arm,
}

/// 휠 이벤트 하나를 처리한 결과.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WheelOutcome {
    /// 보여 줄 안내 방향. None이면 안내를 모두 숨긴다.
    pub hint: Option<Direction>,
    /// 버전을 바꿔야 하면 그 내용. 바꿀 때는 안내도 숨긴다.
    pub switch: Option<PageSwitch>,
    /// 타이머 처리.
    pub timer: IdleTimer,
}

/// 한 번에 한 버전만 보여 주는 대화상자의 상태. 시각은 호출하는 쪽에서 넘긴다.
#[derive(Debug, Clone, PartialEq)]
pub struct ChangelogPager {
    len: usize,
    index: usize,
    counter: Overscroll,
    ignore_until: f64,
}

impl ChangelogPager {
    /// 항목 수와 처음 위치로 만든다. 위치는 범위 안으로 맞춘다.
    pub fn new(len: usize, index: usize) -> Self {
        Self { len, index: index.min(len.saturating_sub(1)), counter: Overscroll::default(), ignore_until: 0.0 }
    }

    /// 지금 보여 주는 항목 위치.
    pub fn index(&self) -> usize {
        self.index
    }

    /// 센 횟수 상태.
    pub fn counter(&self) -> &Overscroll {
        &self.counter
    }

    /// 항목을 직접 바꿔 보여 준다. 센 횟수는 지운다.
    pub fn show(&mut self, index: usize) {
        self.index = index;
        self.counter = Overscroll::default();
    }

    /// 안내 지연 타이머가 끝났을 때 센 횟수를 지운다.
    pub fn idle_reset(&mut self) {
        self.counter = Overscroll::default();
    }

    /// 휠 이벤트를 처리한다. 방향이 없거나 버전 전환 직후라면 None.
    pub fn wheel(&mut self, now: f64, delta_y: f64, mode: DeltaMode, at_top: bool, at_bottom: bool) -> Option<WheelOutcome> {
        let direction = if delta_y > 0.0 {
            Direction::Down
        } else if delta_y < 0.0 {
            Direction::Up
        } else {
            return None;
        };
        if now < self.ignore_until {
            return None;
        }
        let (can_go, at_edge) = match direction {
            Direction::Down => (self.index + 1 < self.len, at_bottom),
            Direction::Up => (self.index > 0, at_top),
        };
        // 줄/쪽 단위로 들어오는 값은 픽셀로 바꿔서 센다.
        let delta = match mode {
            DeltaMode::Pixel => delta_y,
            DeltaMode::Line => delta_y * 33.0,
            DeltaMode::Page => delta_y * 600.0,
        };
        let result = overscroll_step(&mut self.counter, Some(direction), now, can_go, at_edge, delta);
        if result.hint.is_none() && result.go.is_none() && self.counter.count == 0 && self.counter.after == 0 {
            return Some(WheelOutcome { hint: None, switch: None, timer: IdleTimer::Clear });
        }
        if let Some(go) = result.go {
            self.ignore_until = now + SWITCH_COOLDOWN;
            let (index, anchor) = match go {
                Direction::Down => (self.index + 1, ScrollAnchor::Top),
                Direction::Up => (self.index.saturating_sub(1), ScrollAnchor::Bottom),
            };
            self.show(index);
            return Some(WheelOutcome { hint: None, switch: Some(PageSwitch { index, anchor }), timer: IdleTimer::Arm });
        }
        Some(WheelOutcome { hint: result.hint, switch: None, timer: IdleTimer::Arm })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const YAML: &str = include_str!("../../assets/changelog.yaml");

    fn entry(version: Option<&str>, show: bool) -> ChangelogEntry {
        ChangelogEntry { version: version.map(str::to_string), show_after_launch: show, ..ChangelogEntry::default() }
    }

    fn step(state: &mut Overscroll, now: f64) -> OverscrollResult {
        overscroll_step(state, Some(Direction::Down), now, true, true, WHEEL_NOTCH)
    }

    #[test]
    fn bundled_yaml_retains_every_release_with_the_version_field() {
        let data = parse_yaml_lite(YAML).unwrap();
        let Some(Yaml::List(entries)) = data.get("changelog") else { panic!("changelog is not a list") };
        assert_eq!(entries.len(), YAML.lines().filter(|l| l.starts_with("  - ")).count());
        assert!(!entries.iter().any(|e| matches!(e, Yaml::Map(p) if p.iter().any(|(k, _)| k == "name"))));
        assert_eq!(
            entries.iter().filter(|e| e.get("version").is_some_and(Yaml::truthy)).count(),
            YAML.lines().filter(|l| l.starts_with("    version:")).count()
        );
    }

    #[test]
    fn launch_notes_require_the_running_version_and_its_launch_flag() {
        let entries = vec![
            entry(Some("v0.1.5"), true),
            entry(Some("v0.1.4"), true),
            entry(Some("v0.1.4"), false),
            ChangelogEntry { tagline: Some("No version".into()), show_after_launch: true, ..ChangelogEntry::default() },
        ];
        assert_eq!(launch_changelog_entries(&entries, "0.1.4"), vec![&entries[1]]);
        assert!(launch_changelog_entries(&entries, "0.1.3").is_empty());
    }

    #[test]
    fn five_overscrolls_show_the_hint_and_five_more_after_the_animation_switch_the_version() {
        let mut state = Overscroll::default();
        let mut now = 0.0;
        let mut first = Vec::new();
        for _ in 0..HINT_AT {
            now += WHEEL_GAP + 10.0;
            first.push(step(&mut state, now).hint);
        }
        assert_eq!(first, [None, None, None, None, Some(Direction::Down)]);
        // 안내가 나타나는 동안에는 세지 않는다.
        let _ = step(&mut state, now + 10.0);
        assert_eq!(state.after, 0);
        now += HINT_ANIM;
        let mut second = Vec::new();
        for _ in 0..SWITCH_AFTER {
            now += WHEEL_GAP + 10.0;
            second.push(step(&mut state, now).go);
        }
        assert_eq!(second, [None, None, None, None, Some(Direction::Down)]);
        assert_eq!(HINT_AT, 5);
        assert_eq!(SWITCH_AFTER, 5);
    }

    #[test]
    fn small_consecutive_events_trackpad_count_as_one() {
        let mut state = Overscroll::default();
        for i in 0..40 {
            overscroll_step(&mut state, Some(Direction::Down), f64::from(i) * 5.0, true, true, 8.0);
        }
        assert_eq!(state.count, 1);
    }

    #[test]
    fn mouse_wheel_counts_per_notch_even_when_fast_and_multiple_notches_per_event() {
        let mut fast = Overscroll::default();
        let results: Vec<_> = (0..HINT_AT)
            .map(|i| overscroll_step(&mut fast, Some(Direction::Down), f64::from(i) * 20.0, true, true, 100.0))
            .collect();
        assert_eq!(results[HINT_AT as usize - 1].hint, Some(Direction::Down));
        let mut coarse = Overscroll::default();
        assert_eq!(overscroll_step(&mut coarse, Some(Direction::Down), 0.0, true, true, 300.0).hint, None);
        assert_eq!(overscroll_step(&mut coarse, Some(Direction::Down), 50.0, true, true, 300.0).hint, Some(Direction::Down));
    }

    #[test]
    fn count_resets_when_not_at_edge_nothing_to_go_to_or_direction_changes() {
        let mut state = Overscroll::default();
        for i in 0..4 {
            step(&mut state, f64::from(i) * 200.0);
        }
        assert_eq!(state.count, 4);
        assert_eq!(overscroll_step(&mut state, Some(Direction::Down), 900.0, true, false, WHEEL_NOTCH), OverscrollResult::default());
        assert_eq!(state.count, 0);
        step(&mut state, 1200.0);
        overscroll_step(&mut state, Some(Direction::Up), 1500.0, true, true, WHEEL_NOTCH);
        assert_eq!(state.direction, Some(Direction::Up));
        assert_eq!(state.count, 1);
        assert_eq!(overscroll_step(&mut state, Some(Direction::Up), 2000.0, false, true, WHEEL_NOTCH), OverscrollResult::default());
    }

    // changelogArticle의 HTML 테스트 두 건은 마크업 생성이라 옮기지 않았다. 대신 같은 입력의 데이터 쪽 동작을 확인한다.

    #[test]
    fn optional_title_fields_are_absent_when_missing() {
        for mask in 1..8 {
            let mut map = Vec::new();
            for (i, key) in ["tagline", "date", "version"].iter().enumerate() {
                if mask & (1 << i) != 0 {
                    map.push((key.to_string(), Yaml::Str(key.to_string())));
                }
            }
            let e = ChangelogEntry::from_yaml(&Yaml::Map(map));
            assert_eq!(e.tagline.is_some(), mask & 1 != 0);
            assert_eq!(e.date.is_some(), mask & 2 != 0);
            assert_eq!(e.version.is_some(), mask & 4 != 0);
        }
        let empty = ChangelogEntry::from_yaml(&Yaml::Map(Vec::new()));
        assert!(empty.tagline.is_none() && empty.date.is_none() && empty.version.is_none());
    }

    #[test]
    fn long_items_are_kept_whole() {
        let text = format!("{}<script>", "아주긴문장".repeat(100));
        let yaml = Yaml::Map(vec![
            ("tagline".into(), Yaml::Str("<b>Title</b>".into())),
            ("versions".into(), Yaml::List(vec![Yaml::Map(vec![("items".into(), Yaml::List(vec![Yaml::Str(text.clone())]))])])),
        ]);
        let e = ChangelogEntry::from_yaml(&yaml);
        assert_eq!(e.tagline.as_deref(), Some("<b>Title</b>"));
        assert_eq!(e.sections[0].items, [text]);
    }

    // 아래는 JS 테스트에 없는 추가 확인이다.

    #[test]
    fn real_changelog_loads_in_order_with_sections() {
        let entries = load_changelog(YAML);
        let versions: Vec<_> = entries.iter().filter_map(|e| e.version.as_deref()).collect();
        assert_eq!(versions, ["0.2.1", "0.2.0", "0.1.10", "0.1.9", "0.1.8", "0.1.7", "0.1.6", "0.1.5", "0.1.4"]);
        // 아래 확인은 옛 앱에서 옮겨 온 0.1.10 이하의 항목에 대한 것이다. (맨 위에 새 버전 두 건이 쌓이므로 그것들은 건너뛴다)
        let entries = &entries[2..];
        assert_eq!(entries[1].sections.len(), 2);
        assert_eq!(entries[1].sections[0].number.as_deref(), Some("변경 사항"));
        assert_eq!(entries[1].sections[0].items.len(), 3);
        assert_eq!(entries[5].tagline.as_deref(), Some("싹 갈아엎었어요."));
        assert_eq!(entries[0].tagline, None);
        // 번들 YAML에는 showAfterLaunch가 한 건도 없다.
        assert!(entries.iter().all(|e| !e.show_after_launch));
        assert!(entries[2].sections[0].items[1].contains('\n'));
    }

    #[test]
    fn version_keys() {
        assert_eq!(version_key("v0.1.4"), "0.1.4");
        assert_eq!(version_key("V 1.0.0"), "1");
        assert_eq!(version_key("1.0"), "1");
        assert_eq!(version_key("0.0"), "0");
        assert_eq!(version_key("0.1.10"), "0.1.10");
        assert_eq!(version_key("1.2.x"), "1.2");
        assert_eq!(version_key("1.02.0x10"), "1.2.16");
        assert_eq!(version_key("1.-3"), "1.-3");
        assert_eq!(version_key(""), "0");
        assert_eq!(version_key("1e21"), "1e+21");
    }

    #[test]
    fn launch_plan_follows_main_js() {
        let entries = vec![entry(Some("0.1.5"), true), entry(Some("0.1.4"), true)];
        let p = plan_launch(&entries, "0.1.4", Some("0.1.3"), false);
        assert_eq!(p, LaunchPlan { save_seen_version: true, dialog_index: Some(1) });
        assert_eq!(plan_launch(&entries, "0.1.4", Some("0.1.4"), true), LaunchPlan { save_seen_version: false, dialog_index: None });
        assert_eq!(plan_launch(&entries, "0.1.4", None, false), LaunchPlan { save_seen_version: true, dialog_index: None });
        assert_eq!(plan_launch(&entries, "0.1.4", Some(""), true).dialog_index, Some(1));
        assert_eq!(plan_launch(&entries, "0.1.4", Some("v0.1.4"), false).dialog_index, Some(1));
    }

    #[test]
    fn yaml_lite_scalars_and_shapes() {
        let y = parse_yaml_lite("\u{feff}# c\r\na: 'it''s' # x\nb: \"q\\n\" \nc: true\nd: ~\ne:\nf:\n  - 1\n  - x: 2\n    y: 3\n  -\n    - z\ng: a # b\nh: a#b\ni: \"bad\n").unwrap();
        let s = |v: &str| Yaml::Str(v.into());
        assert_eq!(y.get("a"), Some(&s("it's")));
        assert_eq!(y.get("b"), Some(&s("q\n")));
        assert_eq!(y.get("c"), Some(&Yaml::Bool(true)));
        assert_eq!(y.get("d"), Some(&Yaml::Null));
        assert_eq!(y.get("e"), Some(&Yaml::Null));
        assert_eq!(
            y.get("f"),
            Some(&Yaml::List(vec![
                s("1"),
                Yaml::Map(vec![("x".into(), s("2")), ("y".into(), s("3"))]),
                Yaml::List(vec![s("z")]),
            ]))
        );
        assert_eq!(y.get("g"), Some(&s("a")));
        assert_eq!(y.get("h"), Some(&s("a#b")));
        assert_eq!(y.get("i"), Some(&s("ba")));
        assert_eq!(parse_yaml_lite("").unwrap(), Yaml::Null);
    }

    #[test]
    fn yaml_depth_is_bounded() {
        let text: String = (0..400).map(|i| format!("{}a:\n", " ".repeat(i))).collect();
        assert_eq!(parse_yaml_lite(&text), Err(YamlError::TooDeep));
    }

    #[test]
    fn pager_switches_after_ten_wheel_notches_and_ignores_the_cooldown() {
        assert_eq!(ChangelogPager::new(3, 9).index(), 2);
        let mut pager = ChangelogPager::new(3, 0);
        let mut now = 0.0;
        let mut last = None;
        for _ in 0..(HINT_AT + SWITCH_AFTER) {
            now += if pager.counter().shown_at.is_some() && last.is_none() { HINT_ANIM + 200.0 } else { 200.0 };
            last = pager.wheel(now, 100.0, DeltaMode::Pixel, false, true).and_then(|o| o.switch).or(last);
        }
        assert_eq!(last, Some(PageSwitch { index: 1, anchor: ScrollAnchor::Top }));
        assert_eq!(pager.index(), 1);
        assert_eq!(pager.wheel(now + 100.0, 100.0, DeltaMode::Pixel, false, true), None);
        assert_eq!(pager.wheel(now + 100.0, 0.0, DeltaMode::Pixel, false, true), None);
        // 맨 위가 아니면 위로 넘길 수 없고 횟수만 지운다.
        let o = pager.wheel(now + 1000.0, -100.0, DeltaMode::Pixel, false, false);
        assert_eq!(o, Some(WheelOutcome { hint: None, switch: None, timer: IdleTimer::Clear }));
        // 마지막 항목에서는 아래로 넘길 수 없다.
        let mut end = ChangelogPager::new(1, 0);
        assert_eq!(end.wheel(10.0, 500.0, DeltaMode::Line, false, true).map(|o| o.timer), Some(IdleTimer::Clear));
    }
}
