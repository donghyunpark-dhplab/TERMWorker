//! Text, hex and placeholders of a rule (`simulator.ts` lines 230-383).

use super::{control_code, is_js_space, js_trim, Pattern, PatternKind, LOOP_VARS};
use crate::msg::Msg;

/// One piece of a text or hex field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Str(String),
    Byte(u8),
    /// `{i}`, `{j+1}`: the repeat variable of this depth and what is added.
    Loop {
        depth: usize,
        add: i64,
    },
    Rx,
    RxAt(i64),
    RxSlice(Option<i64>, Option<i64>),
}

pub type Parsed<T> = Result<T, Msg>;

/// `-?\d{1,9}` as a whole string.
fn int9(s: &str) -> Option<i64> {
    let digits = s.strip_prefix('-').unwrap_or(s);
    if digits.is_empty() || digits.len() > 9 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// `{i+1}`, `{rx[2]}`, `{rx[-3:]}` (without the braces).
fn parse_placeholder(body: &str) -> Parsed<Part> {
    let b: String = body.chars().filter(|c| !is_js_space(*c)).collect();
    if let Some(part) = loop_var(&b) {
        return Ok(part);
    }
    if b == "rx" {
        return Ok(Part::Rx);
    }
    if let Some(inner) = b.strip_prefix("rx[").and_then(|r| r.strip_suffix(']')) {
        if let Some(n) = int9(inner) {
            return Ok(Part::RxAt(n));
        }
        if let Some((a, z)) = inner.split_once(':') {
            let side = |s: &str| if s.is_empty() { Some(None) } else { int9(s).map(Some) };
            if let (Some(a), Some(z)) = (side(a), side(z)) {
                return Ok(Part::RxSlice(a, z));
            }
        }
    }
    Err(Msg::new("model.sim_placeholder_unknown")
        .with("text", format!("{{{body}}}"))
        .with("examples", "{i}, {i+1}, {j}, {k}, {rx}, {rx[0]}, {rx[-1]}")
        .with("last", "{rx[1:3]}")
        .with("open2", "{{")
        .with("open", "{"))
}

/// `^([ijk])(?:([+-])(\d{1,9}))?$`
fn loop_var(b: &str) -> Option<Part> {
    let depth = LOOP_VARS.iter().position(|v| b.starts_with(v))?;
    let rest = &b[1..];
    if rest.is_empty() {
        return Some(Part::Loop { depth, add: 0 });
    }
    let sign = rest.chars().next()?;
    let digits = &rest[1..];
    if (sign != '+' && sign != '-')
        || digits.is_empty()
        || digits.len() > 9
        || !digits.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let n: i64 = digits.parse().ok()?;
    Some(Part::Loop { depth, add: if sign == '-' { -n } else { n } })
}

/// Text with escapes (`\r \n \t \0 \xNN \\`) and, when `placeholders`, `{...}`
/// placeholders. `\xNN` is the byte NN; other characters are UTF-8.
pub fn parse_text(text: &str, placeholders: bool) -> Parsed<Vec<Part>> {
    let chars: Vec<char> = text.chars().collect();
    let mut parts = Vec::new();
    let mut s = String::new();
    fn flush(parts: &mut Vec<Part>, s: &mut String) {
        if !s.is_empty() {
            parts.push(Part::Str(std::mem::take(s)));
        }
    }
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\\' {
            let Some(&n) = chars.get(i + 1) else { return Err(Msg::new("model.sim_backslash_end")) };
            i += 1;
            match n {
                'r' => s.push('\r'),
                'n' => s.push('\n'),
                't' => s.push('\t'),
                '0' => s.push('\0'),
                '\\' => s.push('\\'),
                'x' => {
                    let h: String = chars[(i + 1).min(chars.len())..(i + 3).min(chars.len())].iter().collect();
                    if h.chars().count() != 2 || !h.bytes().all(|b| b.is_ascii_hexdigit()) {
                        return Err(Msg::new("model.sim_hex_escape"));
                    }
                    let b = u8::from_str_radix(&h, 16).expect("two hex digits");
                    i += 2;
                    if b < 0x80 {
                        s.push(b as char);
                    } else {
                        flush(&mut parts, &mut s);
                        parts.push(Part::Byte(b));
                    }
                }
                _ => return Err(Msg::new("model.sim_unknown_escape").with("char", n.to_string())),
            }
        } else if c == '{' && placeholders {
            if chars.get(i + 1) == Some(&'{') {
                s.push('{');
                i += 2;
                continue;
            }
            let Some(end) = chars[i..].iter().position(|c| *c == '}').map(|p| p + i) else {
                return Err(Msg::new("model.sim_brace_unclosed")
                    .with("open", "{")
                    .with("close", "}")
                    .with("open2", "{{"));
            };
            let body: String = chars[i + 1..end].iter().collect();
            let p = parse_placeholder(&body)?;
            flush(&mut parts, &mut s);
            parts.push(p);
            i = end;
        } else {
            s.push(c);
        }
        i += 1;
    }
    flush(&mut parts, &mut s);
    Ok(parts)
}

/// Send hex: `01 {i} {rx[2]} 0x0D,0A` to parts (every byte is a `Byte`).
pub fn parse_send_hex(text: &str) -> Parsed<Vec<Part>> {
    let chars: Vec<char> = text.chars().collect();
    let mut parts = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '{' {
            // `\{([^{}]*)\}` or else a lone brace
            let mut j = i + 1;
            while j < chars.len() && chars[j] != '{' && chars[j] != '}' {
                j += 1;
            }
            if j < chars.len() && chars[j] == '}' {
                let body: String = chars[i + 1..j].iter().collect();
                parts.push(parse_placeholder(&body)?);
                i = j + 1;
                continue;
            }
            return Err(Msg::new("model.sim_brace_unpaired").with("brace", "{"));
        }
        if c == '}' {
            return Err(Msg::new("model.sim_brace_unpaired").with("brace", "}"));
        }
        if is_js_space(c) || c == ',' || c == ';' {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && !(is_js_space(chars[i]) || matches!(chars[i], ',' | ';' | '{' | '}')) {
            i += 1;
        }
        let raw: String = chars[start..i].iter().collect();
        let tok = match raw.get(..2) {
            Some(p) if p.eq_ignore_ascii_case("0x") => &raw[2..],
            _ => &raw[..],
        };
        if tok == "??" {
            return Err(Msg::new("model.sim_any_byte_in_send"));
        }
        if tok.is_empty() || !tok.bytes().all(|b| b.is_ascii_hexdigit()) || tok.len() % 2 == 1 {
            return Err(Msg::new("model.sim_send_not_hex").with("text", raw));
        }
        for k in (0..tok.len()).step_by(2) {
            parts.push(Part::Byte(u8::from_str_radix(&tok[k..k + 2], 16).expect("hex pair")));
        }
    }
    if parts.is_empty() {
        return Err(Msg::new("model.sim_send_hex_empty").with("example", "01 {i} {rx[2]}"));
    }
    Ok(parts)
}

/// Hex bytes pattern `AA 55 ?? 01` to bytes, `None` for `??`.
pub(crate) fn parse_hex_pattern(text: &str) -> Parsed<Vec<Option<u8>>> {
    // `replace(/0x/gi, " ")` then `replace(/[,;:_-]/g, " ")`
    let chars: Vec<char> = text.chars().collect();
    let mut cleaned = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '0' && matches!(chars.get(i + 1), Some('x' | 'X')) {
            cleaned.push(' ');
            i += 2;
            continue;
        }
        cleaned.push(if matches!(chars[i], ',' | ';' | ':' | '_' | '-') { ' ' } else { chars[i] });
        i += 1;
    }
    let cleaned = js_trim(&cleaned);
    if cleaned.is_empty() {
        return Err(Msg::new("model.sim_pattern_hex_empty"));
    }
    let mut out = Vec::new();
    for g in cleaned.split(is_js_space).filter(|g| !g.is_empty()) {
        let b = g.as_bytes();
        let pair_ok = |p: &[u8]| p == b"??" || p.iter().all(u8::is_ascii_hexdigit);
        if b.len() % 2 == 1 || !b.chunks(2).all(pair_ok) {
            return Err(Msg::new("model.sim_pattern_not_hex").with("text", g));
        }
        for p in b.chunks(2) {
            out.push(if p == b"??" {
                None
            } else {
                Some(u8::from_str_radix(std::str::from_utf8(p).expect("ascii"), 16).expect("hex"))
            });
        }
    }
    Ok(out)
}

pub(crate) fn text_bytes(parts: &[Part]) -> Vec<u8> {
    let mut out = Vec::new();
    for p in parts {
        match p {
            Part::Str(s) => out.extend_from_slice(s.as_bytes()),
            Part::Byte(b) => out.push(*b),
            _ => {}
        }
    }
    out
}

/// A pattern to its bytes (`None`: any byte), or what is wrong with it.
pub fn pattern_bytes(p: &Pattern) -> Parsed<Vec<Option<u8>>> {
    match p.kind {
        PatternKind::Text => {
            if p.value.is_empty() {
                return Err(Msg::new("model.sim_match_text_empty"));
            }
            let parts = parse_text(&p.value, false)?;
            Ok(text_bytes(&parts).into_iter().map(Some).collect())
        }
        PatternKind::Char => {
            let mut it = p.value.chars();
            if let (Some(c), None) = (it.next(), it.next()) {
                let mut buf = [0u8; 4];
                return Ok(c.encode_utf8(&mut buf).bytes().map(Some).collect());
            }
            match control_code(&js_trim(&p.value).to_uppercase()) {
                Some(code) => Ok(vec![Some(code)]),
                None => Err(Msg::new("model.sim_char_name")),
            }
        }
        PatternKind::Hex => parse_hex_pattern(&p.value),
        PatternKind::Byte => {
            // `^\s*(?:0x)?([0-9a-fA-F]{1,2})\s*$`
            let t = js_trim(&p.value);
            let t = match t.get(..2) {
                Some(x) if x.eq_ignore_ascii_case("0x") => &t[2..],
                _ => t,
            };
            if (1..=2).contains(&t.len()) && t.bytes().all(|b| b.is_ascii_hexdigit()) {
                Ok(vec![Some(u8::from_str_radix(t, 16).expect("hex"))])
            } else {
                Err(Msg::new("model.sim_one_byte"))
            }
        }
    }
}
