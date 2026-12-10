//! UI text dictionary, the approach of RouteWorker 0.4.0: every string the user reads is a key with an
//! English and a Korean value from the start.
//!
//! - Key shape: `area.snake_name`. A tooltip ends in `_tip`, an input error starts with `err_`, and a
//!   button's text has a last segment that starts with `btn_` (RULES U-10).
//! - A placeholder is `{name}`; both languages use the same ones (a test checks).
//! - A string that is the same in both languages is not in the dictionary: it is in [`crate::text`].
//! - The words of `company-docs/ui/GLOSSARY.md` are used as written (a test checks the ones in this app).

mod about;
mod common;
mod core_msg;
mod files;
mod hdlc;
mod model_msg;
mod netcfg;
mod script;
mod session;
mod sim;
mod terminal;
mod tftp;
mod transfer;
mod upload;
mod window;

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    Ko,
    En,
}

/// One area's tables.
pub struct Area {
    // Only the tests read the names and prefixes.
    #[cfg_attr(not(test), allow(dead_code))]
    pub name: &'static str,
    #[cfg_attr(not(test), allow(dead_code))]
    pub prefixes: &'static [&'static str],
    pub ko: &'static [(&'static str, &'static str)],
    pub en: &'static [(&'static str, &'static str)],
}

const AREAS: &[Area] = &[
    about::AREA,
    files::AREA,
    tftp::AREA,
    netcfg::AREA,
    common::AREA,
    window::AREA,
    session::AREA,
    terminal::AREA,
    transfer::AREA,
    hdlc::AREA,
    sim::AREA,
    core_msg::AREA,
    model_msg::AREA,
    script::AREA,
    upload::AREA,
];

/// The language of the screens. The app sets it at start from the OS language ([`os_lang`]).
static LANG: AtomicU8 = AtomicU8::new(LANG_EN);
const LANG_KO: u8 = 0;
const LANG_EN: u8 = 1;

type Map = HashMap<&'static str, &'static str>;

struct Dict {
    ko: Map,
    en: Map,
}

fn dict() -> &'static Dict {
    static DICT: OnceLock<Dict> = OnceLock::new();
    DICT.get_or_init(|| {
        let mut d = Dict { ko: Map::new(), en: Map::new() };
        for area in AREAS {
            for (k, v) in area.ko {
                d.ko.entry(k).or_insert(v);
            }
            for (k, v) in area.en {
                d.en.entry(k).or_insert(v);
            }
        }
        d
    })
}

/// The `key` of `lang`, else the English one.
fn lookup(lang: Lang, key: &str) -> Option<&'static str> {
    let d = dict();
    let primary = match lang {
        Lang::Ko => &d.ko,
        Lang::En => &d.en,
    };
    primary.get(key).or_else(|| d.en.get(key)).copied()
}

/// A missing key shows as the key itself (leaked once per key); a test checks that every key in the code exists.
fn missing(key: &str) -> &'static str {
    static MISSING: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let map = MISSING.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = map.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(s) = map.get(key) {
        return s;
    }
    let leaked: &'static str = Box::leak(key.to_owned().into_boxed_str());
    map.insert(key.to_owned(), leaked);
    leaked
}

/// The text of the current language, else English, else the key.
pub fn t(key: &str) -> &'static str {
    lookup(current(), key).unwrap_or_else(|| missing(key))
}

/// [`t`] with the `{name}` placeholders filled in. A placeholder without a value stays as it is.
pub fn tf(key: &str, args: &[(&str, &str)]) -> String {
    substitute(t(key), args)
}

/// A message of the core in the language of the screens (`i18n/core_msg.rs`).
pub fn msg(m: &tw_core::Msg) -> String {
    core_msg::render(m)
}

/// A duration in the language of the screens (GM-54): under a minute it is the seconds with the language's
/// unit word (`common.seconds`: "10 s" in English, the number and the Korean word right after it in Korean);
/// a minute or more is words, see `long_duration`.
pub fn duration(ms: u64) -> String {
    let s = (ms as f64 / 1000.0).round() as u64;
    if s < 60 {
        return tf("common.seconds", &[("n", &s.to_string())]);
    }
    long_duration(s)
}

/// A minute or more as words, never like a clock (GLOSSARY G-112): "1 min 5 s",
/// "1 h 2 min" (Korean likewise in words); a zero last part is left out.
fn long_duration(s: u64) -> String {
    let (h, m, sec) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        if m == 0 {
            return tf("common.hours", &[("h", &h.to_string())]);
        }
        return tf("common.hours_minutes", &[("h", &h.to_string()), ("m", &m.to_string())]);
    }
    if sec == 0 {
        return tf("common.minutes", &[("m", &m.to_string())]);
    }
    tf("common.minutes_seconds", &[("m", &m.to_string()), ("s", &sec.to_string())])
}

/// Seconds with one decimal under a minute ("10.3 s"), else as [`duration`].
pub fn seconds(secs: f64) -> String {
    if secs >= 59.95 {
        return long_duration(secs.round() as u64);
    }
    tf("common.seconds", &[("n", &format!("{secs:.1}"))])
}

/// A message of the model in the language of the screens (`i18n/model_msg.rs`).
pub fn model_msg(m: &tw_model::msg::Msg) -> String {
    model_msg::render(m)
}

/// Switches the language of every screen from the next frame. In tests it only switches the language
/// of the test's own thread ([`test_lang`]).
pub fn set_lang(lang: Lang) {
    #[cfg(test)]
    TEST_LANG.with(|l| l.set(Some(lang)));
    #[cfg(not(test))]
    LANG.store(if lang == Lang::Ko { LANG_KO } else { LANG_EN }, Ordering::Relaxed);
}

pub fn current() -> Lang {
    #[cfg(test)]
    {
        if let Some(lang) = TEST_LANG.with(std::cell::Cell::get) {
            return lang;
        }
    }
    match LANG.load(Ordering::Relaxed) {
        LANG_KO => Lang::Ko,
        _ => Lang::En,
    }
}

#[cfg(test)]
thread_local! {
    static TEST_LANG: std::cell::Cell<Option<Lang>> = const { std::cell::Cell::new(None) };
}

/// A test's language: set for this thread only, and back to the default when the value is dropped.
#[cfg(test)]
pub(crate) fn test_lang(lang: Lang) -> TestLang {
    set_lang(lang);
    TestLang
}

#[cfg(test)]
pub(crate) struct TestLang;

#[cfg(test)]
impl Drop for TestLang {
    fn drop(&mut self) {
        TEST_LANG.with(|l| l.set(None));
    }
}

/// The language of this run: `TERMWORKER_LANG=ko` or `en` when set (for a test or demo run), else the OS language.
pub fn chosen_lang() -> Lang {
    match std::env::var("TERMWORKER_LANG").ok().as_deref().map(str::to_ascii_lowercase).as_deref() {
        Some("ko") => Lang::Ko,
        Some("en") => Lang::En,
        _ => os_lang(),
    }
}

/// Korean when the OS language is Korean, else English.
pub fn os_lang() -> Lang {
    match ui_language_is_korean() {
        Some(true) => Lang::Ko,
        Some(false) => Lang::En,
        None => lang_from_env(|name| std::env::var(name).ok()),
    }
}

/// Whether the user's Windows display language is Korean (`GetUserDefaultUILanguage`); `None` elsewhere.
#[cfg(windows)]
fn ui_language_is_korean() -> Option<bool> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    // SAFETY: no arguments and no preconditions; it returns one LANGID.
    let langid = unsafe { GetUserDefaultUILanguage() };
    // The low 10 bits are the primary language; LANG_KOREAN = 0x12.
    Some(langid & 0x03ff == 0x12)
}

#[cfg(not(windows))]
fn ui_language_is_korean() -> Option<bool> {
    None
}

/// The first non-empty of `LC_ALL`, `LC_MESSAGES`, `LANG` ("ko", "ko_KR.UTF-8" ...).
fn lang_from_env(get: impl Fn(&str) -> Option<String>) -> Lang {
    let value = ["LC_ALL", "LC_MESSAGES", "LANG"].into_iter().find_map(|n| get(n).filter(|v| !v.is_empty()));
    match value {
        Some(v) if is_korean_locale(&v) => Lang::Ko,
        _ => Lang::En,
    }
}

fn is_korean_locale(v: &str) -> bool {
    let lower = v.to_ascii_lowercase();
    match lower.strip_prefix("ko") {
        Some(rest) => rest.is_empty() || rest.starts_with(['_', '.', '@', '-']),
        None => false,
    }
}

/// The `{name}` placeholders of a text, in order.
#[cfg(test)]
fn placeholders(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('}') else { break };
        out.push(&after[..close]);
        rest = &after[close + 1..];
    }
    out
}

/// One pass over `template`: what is filled in is not scanned again.
fn substitute(template: &str, args: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => {
                let name = &after[..close];
                match args.iter().find(|(k, _)| *k == name) {
                    Some((_, v)) => out.push_str(v),
                    None => {
                        out.push('{');
                        out.push_str(name);
                        out.push('}');
                    }
                }
                rest = &after[close + 1..];
            }
            None => {
                out.push_str(&rest[open..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests;
