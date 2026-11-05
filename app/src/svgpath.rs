//! M, L, H, V, C, Z(대소문자 모두)만 지원하는 작은 SVG 경로 해석기. 구름 모양 하나를 그리는 데 쓴다.
#[derive(Clone, Copy, Debug)]
pub enum Seg {
    Move(f32, f32),
    Line(f32, f32),
    Cubic([f32; 6]),
    Close,
}

pub fn parse(d: &str) -> Vec<Seg> {
    let mut out = Vec::new();
    let bytes: Vec<char> = d.chars().collect();
    let (mut i, mut cur, mut start) = (0usize, (0f32, 0f32), (0f32, 0f32));
    let mut cmd = ' ';
    let number = |i: &mut usize| -> Option<f32> {
        while *i < bytes.len() && (bytes[*i] == ',' || bytes[*i].is_whitespace()) { *i += 1; }
        let begin = *i;
        if *i < bytes.len() && (bytes[*i] == '-' || bytes[*i] == '+') { *i += 1; }
        let mut dot = false;
        while *i < bytes.len() {
            let c = bytes[*i];
            if c.is_ascii_digit() { *i += 1; } else if c == '.' && !dot { dot = true; *i += 1; } else { break; }
        }
        if begin == *i { return None; }
        bytes[begin..*i].iter().collect::<String>().parse().ok()
    };
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i] == ',' || bytes[i].is_whitespace()) { i += 1; }
        if i >= bytes.len() { break; }
        if bytes[i].is_ascii_alphabetic() { cmd = bytes[i]; i += 1; if matches!(cmd, 'Z' | 'z') { out.push(Seg::Close); cur = start; continue; } }
        let rel = cmd.is_ascii_lowercase();
        let (bx, by) = if rel { cur } else { (0.0, 0.0) };
        match cmd.to_ascii_uppercase() {
            'M' => { let (Some(x), Some(y)) = (number(&mut i), number(&mut i)) else { break }; cur = (bx + x, by + y); start = cur; out.push(Seg::Move(cur.0, cur.1)); cmd = if rel { 'l' } else { 'L' }; }
            'L' => { let (Some(x), Some(y)) = (number(&mut i), number(&mut i)) else { break }; cur = (bx + x, by + y); out.push(Seg::Line(cur.0, cur.1)); }
            'H' => { let Some(x) = number(&mut i) else { break }; cur.0 = bx + x; out.push(Seg::Line(cur.0, cur.1)); }
            'V' => { let Some(y) = number(&mut i) else { break }; cur.1 = by + y; out.push(Seg::Line(cur.0, cur.1)); }
            'C' => {
                let mut v = [0f32; 6];
                let mut ok = true;
                for (n, slot) in v.iter_mut().enumerate() { match number(&mut i) { Some(value) => *slot = value + if n % 2 == 0 { bx } else { by }, None => { ok = false; break; } } }
                if !ok { break; }
                cur = (v[4], v[5]);
                out.push(Seg::Cubic(v));
            }
            _ => break,
        }
    }
    out
}
