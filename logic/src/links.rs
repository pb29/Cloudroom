//! 채팅 메시지의 링크 분리. (main.js CHAT_URL / trimUrlEnd / chatTextMarkup 대응)
//!
//! JS는 정규식으로 후보를 찾고, 끝 문장 부호를 떼고, `new URL()`로 검증한다. 여기서는 정규식 없이 손으로 같은 동작을 만든다.

/// 메시지 조각.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Segment<'a> {
    /// 일반 텍스트.
    Text(&'a str),
    /// https 링크 (끝 문장 부호는 이미 떼어 낸 상태).
    Link(&'a str),
}

/// CHAT_URL 문자 클래스: `[A-Za-z0-9\-._~:/?#\[\]@!$&'()*+,;=%]`.
fn is_url_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric()
        || matches!(
            b,
            b'-' | b'.' | b'_' | b'~' | b':' | b'/' | b'?' | b'#' | b'[' | b']' | b'@' | b'!' | b'$' | b'&'
                | b'\'' | b'(' | b')' | b'*' | b'+' | b',' | b';' | b'=' | b'%'
        )
}

/// `/https:\/\/[A-Za-z0-9][클래스]*/g`의 왼쪽부터 겹치지 않는 일치를 (시작, 끝) 바이트 위치로 돌려준다.
/// 앞 글자 검사(단어 경계)가 없어서 `xhttps://a.com`도 일치한다. (JS 그대로)
fn find_candidates(text: &str) -> Vec<(usize, usize)> {
    const PREFIX: &[u8] = b"https://";
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i + PREFIX.len() < bytes.len() {
        if bytes[i..].starts_with(PREFIX) && bytes[i + PREFIX.len()].is_ascii_alphanumeric() {
            let mut end = i + PREFIX.len() + 1;
            while end < bytes.len() && is_url_byte(bytes[end]) {
                end += 1;
            }
            out.push((i, end));
            i = end;
        } else {
            i += 1;
        }
    }
    out
}

/// 링크 끝에 붙은 문장 부호를 뗀다 (trimUrlEnd). `. , ! ? ; : ' *`는 무조건 떼고,
/// `)`/`]`는 링크 안의 여는 괄호보다 닫는 괄호가 더 많을 때만 뗀다.
pub fn trim_url_end(url: &str) -> &str {
    let mut url = url;
    while let Some(end) = url.chars().next_back() {
        if matches!(end, '.' | ',' | '!' | '?' | ';' | ':' | '\'' | '*') {
            url = &url[..url.len() - 1];
            continue;
        }
        let opener = match end {
            ')' => '(',
            ']' => '[',
            _ => break,
        };
        let closes = url.chars().filter(|&c| c == end).count();
        let opens = url.chars().filter(|&c| c == opener).count();
        if closes > opens {
            url = &url[..url.len() - 1];
            continue;
        }
        break;
    }
    url
}

/// `new URL(url).protocol === "https:" && url.length > 8` 근사. 호스트/포트만 WHATWG 규칙으로 검사한다.
/// 근사 한계: IDNA(퓨니코드) 오류와 퍼센트 디코딩 결과가 잘못된 UTF-8인 경우는 반영하지 않는다.
pub fn is_valid_https_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    if url.len() <= 8 {
        return false;
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let host_port = match authority.rfind('@') {
        Some(i) => &authority[i + 1..],
        None => authority,
    };
    let (host, port) = match host_port.find(':') {
        Some(i) => (&host_port[..i], Some(&host_port[i + 1..])),
        None => (host_port, None),
    };
    if host.is_empty() {
        return false;
    }
    if let Some(port) = port {
        if !port.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        let digits = port.trim_start_matches('0');
        if digits.len() > 5 || digits.parse::<u32>().is_ok_and(|n| n > 65535) {
            return false;
        }
    }
    host_ok(host)
}

/// 퍼센트 디코딩. 결과가 올바른 UTF-8이 아니면 None (JS는 URL 파싱 실패).
fn percent_decode(host: &str) -> Option<String> {
    let b = host.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let pair = if b[i] == b'%' && i + 2 < b.len() {
            let hi = (b[i + 1] as char).to_digit(16);
            let lo = (b[i + 2] as char).to_digit(16);
            hi.zip(lo)
        } else {
            None
        };
        if let Some((hi, lo)) = pair {
            out.push((hi * 16 + lo) as u8);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn host_ok(host: &str) -> bool {
    let Some(decoded) = percent_decode(host) else {
        return false;
    };
    let forbidden = |c: char| {
        matches!(c, '\u{0}'..='\u{1f}' | ' ' | '#' | '/' | ':' | '<' | '>' | '?' | '@' | '[' | '\\' | ']' | '^' | '|' | '%' | '\u{7f}')
    };
    if decoded.is_empty() || decoded.chars().any(forbidden) {
        return false;
    }
    let ascii = decoded.to_ascii_lowercase();
    if ascii.split('.').any(|label| label.starts_with("xn--") && !punycode_label_ok(&label[4..])) {
        return false;
    }
    if ends_in_number(&ascii) { ipv4_parse(&ascii) } else { true }
}

/// `xn--` 뒤 퓨니코드(RFC 3492)가 해독되고 결과에 ASCII 외 문자가 있는지 본다. IDNA 변환 실패 근사.
fn punycode_label_ok(rest: &str) -> bool {
    const BASE: u32 = 36;
    let (basic, extended) = match rest.rfind('-') {
        Some(i) => (&rest[..i], &rest[i + 1..]),
        None => ("", rest),
    };
    if extended.is_empty() || !basic.is_ascii() {
        return false;
    }
    let mut out: Vec<u32> = basic.chars().map(u32::from).collect();
    let (mut n, mut i, mut bias): (u32, u32, u32) = (128, 0, 72);
    let digits: Vec<u32> = extended
        .chars()
        .map(|c| match c {
            'a'..='z' => c as u32 - 'a' as u32,
            '0'..='9' => c as u32 - '0' as u32 + 26,
            _ => 99,
        })
        .collect();
    let mut pos = 0;
    while pos < digits.len() {
        let old_i = i;
        let mut w: u32 = 1;
        let mut k = BASE;
        loop {
            let Some(&d) = digits.get(pos) else { return false };
            pos += 1;
            if d >= BASE {
                return false;
            }
            let Some(inc) = d.checked_mul(w) else { return false };
            let Some(ni) = i.checked_add(inc) else { return false };
            i = ni;
            let t = if k <= bias { 1 } else if k >= bias + 26 { 26 } else { k - bias };
            if d < t {
                break;
            }
            let Some(nw) = w.checked_mul(BASE - t) else { return false };
            w = nw;
            k += BASE;
        }
        let len = out.len() as u32 + 1;
        let mut delta = if old_i == 0 { (i - old_i) / 700 } else { (i - old_i) / 2 };
        delta += delta / len;
        let mut k2 = 0;
        while delta > ((BASE - 1) * 26) / 2 {
            delta /= BASE - 1;
            k2 += BASE;
        }
        bias = k2 + (BASE * delta) / (delta + 38);
        let Some(nn) = n.checked_add(i / len) else { return false };
        n = nn;
        i %= len;
        if char::from_u32(n).is_none() {
            return false;
        }
        out.insert(i as usize, n);
        i += 1;
    }
    out.iter().any(|&c| c > 127)
}

fn is_hex_number(s: &str) -> bool {
    s.len() >= 2 && (s.starts_with("0x") || s.starts_with("0X")) && s[2..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn ends_in_number(host: &str) -> bool {
    let mut parts: Vec<&str> = host.split('.').collect();
    if parts.last() == Some(&"") {
        if parts.len() == 1 {
            return false;
        }
        parts.pop();
    }
    match parts.last() {
        Some(last) => (!last.is_empty() && last.bytes().all(|b| b.is_ascii_digit())) || is_hex_number(last),
        None => false,
    }
}

fn ipv4_number(part: &str) -> Option<u128> {
    if part.is_empty() {
        return None;
    }
    let (digits, radix) = if is_hex_number(part) || part == "0x" || part == "0X" {
        (&part[2..], 16)
    } else if part.len() >= 2 && part.starts_with('0') {
        (&part[1..], 8)
    } else {
        (part, 10)
    };
    if digits.is_empty() {
        return Some(0);
    }
    let mut n: u128 = 0;
    for c in digits.chars() {
        n = n.saturating_mul(radix).saturating_add(u128::from(c.to_digit(radix as u32)?));
    }
    Some(n)
}

fn ipv4_parse(host: &str) -> bool {
    let mut parts: Vec<&str> = host.split('.').collect();
    if parts.last() == Some(&"") && parts.len() > 1 {
        parts.pop();
    }
    if parts.len() > 4 {
        return false;
    }
    let mut nums = Vec::new();
    for p in &parts {
        match ipv4_number(p) {
            Some(n) => nums.push(n),
            None => return false,
        }
    }
    let Some((last, init)) = nums.split_last() else {
        return false;
    };
    if init.iter().any(|&n| n > 255) {
        return false;
    }
    *last < 256u128.pow((5 - nums.len()) as u32)
}

/// 채팅 텍스트를 텍스트/링크 조각으로 나눈다 (chatTextMarkup).
/// 후보가 `new URL` 검증에 실패하면 링크로 만들지 않고 일반 텍스트에 그대로 남긴다.
/// 뗀 끝 문장 부호는 다음 텍스트 조각의 앞에 붙는다. 빈 텍스트 조각은 만들지 않는다.
pub fn split_links(text: &str) -> Vec<Segment<'_>> {
    let mut out = Vec::new();
    let mut last = 0;
    for (start, end) in find_candidates(text) {
        let url = trim_url_end(&text[start..end]);
        if !is_valid_https_url(url) {
            continue;
        }
        if start > last {
            out.push(Segment::Text(&text[last..start]));
        }
        out.push(Segment::Link(url));
        last = start + url.len();
    }
    if last < text.len() {
        out.push(Segment::Text(&text[last..]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use Segment::{Link, Text};

    #[test]
    fn plain_text_has_no_links() {
        assert_eq!(split_links("안녕하세요"), vec![Text("안녕하세요")]);
        assert_eq!(split_links(""), Vec::<Segment>::new());
        assert_eq!(split_links("http://example.com"), vec![Text("http://example.com")]);
        assert_eq!(split_links("HTTPS://example.com"), vec![Text("HTTPS://example.com")]);
        assert_eq!(split_links("ftp://example.com"), vec![Text("ftp://example.com")]);
    }

    #[test]
    fn simple_link_with_korean() {
        assert_eq!(
            split_links("이거 보세요 https://example.com/가나 다음"),
            vec![Text("이거 보세요 "), Link("https://example.com/"), Text("가나 다음")]
        );
        assert_eq!(split_links("링크https://a.com끝"), vec![Text("링크"), Link("https://a.com"), Text("끝")]);
    }

    #[test]
    fn link_at_start_and_end() {
        assert_eq!(split_links("https://a.com 뒤"), vec![Link("https://a.com"), Text(" 뒤")]);
        assert_eq!(split_links("앞 https://a.com"), vec![Text("앞 "), Link("https://a.com")]);
        assert_eq!(split_links("https://a.com"), vec![Link("https://a.com")]);
    }

    #[test]
    fn trailing_punctuation() {
        assert_eq!(split_links("https://a.com."), vec![Link("https://a.com"), Text(".")]);
        assert_eq!(split_links("https://a.com, 그리고"), vec![Link("https://a.com"), Text(", 그리고")]);
        assert_eq!(split_links("https://a.com!?"), vec![Link("https://a.com"), Text("!?")]);
        assert_eq!(split_links("https://a.com/x?!.,;:'*"), vec![Link("https://a.com/x"), Text("?!.,;:'*")]);
        // '?'만 있는 쿼리 시작도 뗀다
        assert_eq!(split_links("https://a.com/path?"), vec![Link("https://a.com/path"), Text("?")]);
        // 떼지 않는 문자: / # = % & + ~ -
        assert_eq!(split_links("https://a.com/"), vec![Link("https://a.com/")]);
        assert_eq!(split_links("https://a.com/a#"), vec![Link("https://a.com/a#")]);
        assert_eq!(split_links("https://a.com/a="), vec![Link("https://a.com/a=")]);
        assert_eq!(split_links("https://a.com/a-"), vec![Link("https://a.com/a-")]);
    }

    #[test]
    fn closing_paren_wrapping_link() {
        assert_eq!(split_links("(https://a.com)"), vec![Text("("), Link("https://a.com"), Text(")")]);
        assert_eq!(split_links("(see https://a.com/x)."), vec![Text("(see "), Link("https://a.com/x"), Text(").")]);
        assert_eq!(split_links("https://a.com)"), vec![Link("https://a.com"), Text(")")]);
        assert_eq!(split_links("https://a.com))"), vec![Link("https://a.com"), Text("))")]);
    }

    #[test]
    fn balanced_parens_kept() {
        let wiki = "https://namu.wiki/w/%EC%86%8C%EB%82%98%ED%8B%B0%EB%84%A4(%EC%98%81%ED%99%94)";
        assert_eq!(split_links(wiki), vec![Link(wiki)]);
        let t = format!("{wiki}.");
        assert_eq!(split_links(&t), vec![Link(wiki), Text(".")]);
        let t = format!("({wiki})");
        assert_eq!(split_links(&t), vec![Text("("), Link(wiki), Text(")")]);
        assert_eq!(split_links("https://a.com/x(y)z)"), vec![Link("https://a.com/x(y)z"), Text(")")]);
    }

    #[test]
    fn nested_parens() {
        assert_eq!(split_links("https://a.com/(a(b))"), vec![Link("https://a.com/(a(b))")]);
        assert_eq!(split_links("https://a.com/(a(b)))"), vec![Link("https://a.com/(a(b))"), Text(")")]);
        // 여는 괄호가 더 많으면 닫는 괄호를 그대로 둔다
        assert_eq!(split_links("https://a.com/((a)"), vec![Link("https://a.com/((a)")]);
    }

    #[test]
    fn square_brackets_balanced_separately() {
        assert_eq!(split_links("https://a.com/x[1]"), vec![Link("https://a.com/x[1]")]);
        assert_eq!(split_links("https://a.com/x]"), vec![Link("https://a.com/x"), Text("]")]);
        // 소괄호와 대괄호는 서로 세지 않는다
        assert_eq!(split_links("https://a.com/(x]"), vec![Link("https://a.com/(x"), Text("]")]);
    }

    #[test]
    fn paren_trim_interleaves_with_punctuation() {
        // ")" 를 떼고 나면 "." 가 다시 끝에 와서 이어서 뗀다
        assert_eq!(split_links("https://a.com.)"), vec![Link("https://a.com"), Text(".)")]);
        // "." 를 뗀 뒤 균형 잡힌 ")" 는 남는다
        assert_eq!(split_links("https://a.com/(x)."), vec![Link("https://a.com/(x)"), Text(".")]);
    }

    #[test]
    fn multiple_links() {
        assert_eq!(
            split_links("https://a.com 와 https://b.org/x, 그리고 (https://c.net)!"),
            vec![
                Link("https://a.com"),
                Text(" 와 "),
                Link("https://b.org/x"),
                Text(", 그리고 ("),
                Link("https://c.net"),
                Text(")!"),
            ]
        );
        assert_eq!(split_links("https://a.com\nhttps://b.com"), vec![Link("https://a.com"), Text("\n"), Link("https://b.com")]);
    }

    #[test]
    fn adjacent_links_without_separator_merge() {
        // 공백 없이 붙으면 첫 일치가 전부 삼킨다 (JS 그대로)
        assert_eq!(split_links("https://a.comhttps://b.com"), vec![Link("https://a.comhttps://b.com")]);
    }

    #[test]
    fn no_word_boundary_before_scheme() {
        assert_eq!(split_links("xhttps://a.com"), vec![Text("x"), Link("https://a.com")]);
    }

    #[test]
    fn scheme_without_host_is_text() {
        assert_eq!(split_links("https://"), vec![Text("https://")]);
        assert_eq!(split_links("https:// a.com"), vec![Text("https:// a.com")]);
        assert_eq!(split_links("https://."), vec![Text("https://.")]);
        assert_eq!(split_links("https://-a.com"), vec![Text("https://-a.com")]);
        assert_eq!(split_links("https://가나다.com"), vec![Text("https://가나다.com")]);
    }

    #[test]
    fn url_ends_at_non_class_char() {
        assert_eq!(split_links("https://a.com/한글"), vec![Link("https://a.com/"), Text("한글")]);
        assert_eq!(split_links("https://a.com\"x"), vec![Link("https://a.com"), Text("\"x")]);
        assert_eq!(split_links("https://a.com<b>"), vec![Link("https://a.com"), Text("<b>")]);
        assert_eq!(split_links("<https://a.com>"), vec![Text("<"), Link("https://a.com"), Text(">")]);
    }

    #[test]
    fn invalid_candidates_stay_text() {
        // 숫자가 아닌 포트
        assert_eq!(split_links("https://a:b/"), vec![Text("https://a:b/")]);
        // 범위 밖 포트
        assert_eq!(split_links("https://a.com:99999"), vec![Text("https://a.com:99999")]);
        assert_eq!(split_links("https://a.com:65535"), vec![Link("https://a.com:65535")]);
        assert_eq!(split_links("https://a.com:65536"), vec![Text("https://a.com:65536")]);
        // 호스트에 금지 문자
        assert_eq!(split_links("https://a[b.com"), vec![Text("https://a[b.com")]);
        assert_eq!(split_links("https://a%zz.com"), vec![Text("https://a%zz.com")]);
        assert_eq!(split_links("https://a%20b.com"), vec![Text("https://a%20b.com")]);
        // 호스트 없음
        assert_eq!(split_links("https://a@/x"), vec![Text("https://a@/x")]);
        assert_eq!(split_links("https://a@b.com"), vec![Link("https://a@b.com")]);
        // 숫자로 끝나는 호스트는 IPv4여야 한다
        assert_eq!(split_links("https://1.2.3.4"), vec![Link("https://1.2.3.4")]);
        assert_eq!(split_links("https://1.2.3.4.5"), vec![Text("https://1.2.3.4.5")]);
        assert_eq!(split_links("https://1.2.3.256"), vec![Text("https://1.2.3.256")]);
        assert_eq!(split_links("https://256.1.1.1"), vec![Text("https://256.1.1.1")]);
        assert_eq!(split_links("https://a.1"), vec![Text("https://a.1")]);
        assert_eq!(split_links("https://a1.com"), vec![Link("https://a1.com")]);
        assert_eq!(split_links("https://0x7f.1"), vec![Link("https://0x7f.1")]);
    }

    #[test]
    fn invalid_candidate_does_not_break_following_link() {
        assert_eq!(
            split_links("https://a:b/ https://ok.com"),
            vec![Text("https://a:b/ "), Link("https://ok.com")]
        );
    }

    #[test]
    fn userinfo_port_query_fragment() {
        let u = "https://user:pw@host.com:8080/p/a-t_h~x?q=1&r=%EC%95%88#frag";
        assert_eq!(split_links(u), vec![Link(u)]);
        assert_eq!(split_links("https://host.com?q"), vec![Link("https://host.com?q")]);
        assert_eq!(split_links("https://host.com#x"), vec![Link("https://host.com#x")]);
        assert_eq!(split_links("https://host.com:"), vec![Link("https://host.com"), Text(":")]);
    }

    #[test]
    fn percent_and_punycode_hosts() {
        // 실제 JS(node 22)의 new URL 결과와 대조해 정한 기대값
        assert_eq!(split_links("https://xn--bcher-kva.com"), vec![Link("https://xn--bcher-kva.com")]);
        assert_eq!(split_links("https://xn--9t4b11yi5a.com"), vec![Link("https://xn--9t4b11yi5a.com")]);
        assert_eq!(split_links("https://xn--"), vec![Text("https://xn--")]);
        assert_eq!(split_links("https://a%ff.com"), vec![Text("https://a%ff.com")]);
        assert_eq!(split_links("https://a%41.com"), vec![Link("https://a%41.com")]);
        assert_eq!(split_links("https://a%EC%95%88.com"), vec![Link("https://a%EC%95%88.com")]);
        assert_eq!(split_links("https://a%2fb.com"), vec![Text("https://a%2fb.com")]);
    }

    #[test]
    fn trim_url_end_direct() {
        assert_eq!(trim_url_end("https://a.com/x)"), "https://a.com/x");
        assert_eq!(trim_url_end("https://a.com/(x)"), "https://a.com/(x)");
        assert_eq!(trim_url_end("https://a.com/..."), "https://a.com/");
        assert_eq!(trim_url_end(""), "");
        assert_eq!(trim_url_end("..."), "");
    }

    #[test]
    fn segments_concatenate_back_to_input() {
        let samples = [
            "안녕 https://a.com/x(y), 그리고 (https://b.org). 끝!",
            "https://a:b https://c.com)))",
            "no links here",
            "https://a.com\n\nhttps://b.com?",
        ];
        for s in samples {
            let joined: String = split_links(s)
                .into_iter()
                .map(|seg| match seg {
                    Text(t) | Link(t) => t,
                })
                .collect();
            assert_eq!(joined, s);
        }
    }
}
