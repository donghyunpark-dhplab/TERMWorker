//! Dictionary checks: both languages have the same keys and placeholders, no empty values, the button
//! rules (U-10, WRD-2), the status line rules (STS-1), the numbers (WRD-3), the GLOSSARY words used
//! here, and that every key the code uses exists and no Korean text is in the code.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use super::*;

fn keys(list: &[(&'static str, &'static str)]) -> BTreeSet<&'static str> {
    list.iter().map(|(k, _)| *k).collect()
}

fn all(lang: Lang) -> impl Iterator<Item = (&'static str, &'static str)> {
    AREAS.iter().flat_map(move |a| {
        match lang {
            Lang::Ko => a.ko,
            Lang::En => a.en,
        }
        .iter()
        .copied()
    })
}

fn value(lang: Lang, key: &str) -> &'static str {
    all(lang).find(|(k, _)| *k == key).map(|(_, v)| v).unwrap_or_else(|| panic!("{lang:?} {key}"))
}

fn placeholder_set(s: &str) -> BTreeSet<&str> {
    placeholders(s).into_iter().collect()
}

fn is_hangul(c: char) -> bool {
    matches!(c, '\u{AC00}'..='\u{D7A3}' | '\u{1100}'..='\u{11FF}' | '\u{3130}'..='\u{318F}')
}

fn last_segment(key: &str) -> &str {
    key.rsplit('.').next().unwrap_or(key)
}

#[test]
fn ko_and_en_have_the_same_keys_in_every_area() {
    for a in AREAS {
        assert_eq!(keys(a.ko), keys(a.en), "area {}", a.name);
        assert_eq!(a.ko.len(), keys(a.ko).len(), "area {} (ko) repeats a key", a.name);
        assert_eq!(a.en.len(), keys(a.en).len(), "area {} (en) repeats a key", a.name);
    }
}

#[test]
fn placeholders_match_between_ko_and_en() {
    for a in AREAS {
        for (k, ko) in a.ko {
            assert_eq!(placeholder_set(ko), placeholder_set(value(Lang::En, k)), "area {} key {k}", a.name);
        }
    }
}

#[test]
fn values_are_not_empty() {
    for lang in [Lang::Ko, Lang::En] {
        for (k, v) in all(lang) {
            assert!(!v.trim().is_empty(), "{lang:?} {k}");
        }
    }
}

#[test]
fn keys_belong_to_one_area_and_its_prefixes() {
    let mut owner: HashMap<&str, &str> = HashMap::new();
    for a in AREAS {
        for k in keys(a.ko).into_iter().chain(keys(a.en)) {
            if let Some(prev) = owner.insert(k, a.name) {
                assert_eq!(prev, a.name, "key {k} is in areas {prev} and {}", a.name);
            }
            assert!(a.prefixes.iter().any(|p| k.starts_with(p)), "area {} key {k}", a.name);
        }
    }
    for (i, a) in AREAS.iter().enumerate() {
        for b in &AREAS[i + 1..] {
            for p in a.prefixes {
                for q in b.prefixes {
                    assert!(!p.starts_with(q) && !q.starts_with(p), "{p} ({}) vs {q} ({})", a.name, b.name);
                }
            }
        }
    }
}

#[test]
fn english_values_have_no_hangul() {
    for (k, v) in all(Lang::En) {
        assert!(!v.chars().any(is_hangul), "{k}: {v}");
    }
}

/// The same text in both languages is in `text.rs`, except a template made of placeholders and marks.
#[test]
fn values_differ_between_languages() {
    let same_allowed = [
        "common.shortcut_tip",
        "msg.text",
        "msg.netcfg_nmcli_failed",
        "msg.netcfg_with_detail",
        "model.text",
        "model.sum_join",
        "model.sum_timeout",
        "model.open_failed",
        "msg.ssh_kind_mac",
    ];
    for (k, ko) in all(Lang::Ko) {
        if ko == value(Lang::En, k) {
            assert!(same_allowed.contains(&k), "{k}: {ko}");
        }
    }
}

/// U-10: a button's key ends in `btn_`. WRD-2: button keys of one language never share a value.
#[test]
fn button_keys_start_with_btn_and_differ() {
    for lang in [Lang::Ko, Lang::En] {
        let mut seen: HashMap<&str, &str> = HashMap::new();
        let mut n = 0;
        for (k, v) in all(lang).filter(|(k, _)| last_segment(k).starts_with("btn_")) {
            n += 1;
            if let Some(prev) = seen.insert(v, k) {
                panic!("{lang:?}: {prev} and {k} are both {v:?}");
            }
        }
        assert!(n >= 8, "{n}");
    }
}

/// The keys that appear on the status bar (STS-1).
fn is_status_line_key(key: &str) -> bool {
    matches!(key, "status.no_session" | "status.waiting_password" | "status.waiting_passphrase" | "status.flow")
        || key.starts_with("state.")
        || key.starts_with("error.")
}

/// STS-1: items join with " · "; no colon, no full stop at the end; no em dash anywhere.
#[test]
fn status_line_texts_follow_sts_1() {
    for lang in [Lang::Ko, Lang::En] {
        let mut checked = 0;
        for (k, v) in all(lang).filter(|(k, _)| is_status_line_key(k)) {
            checked += 1;
            assert!(!v.contains(':'), "{lang:?} {k}: colon in {v:?}");
            assert!(!v.trim_end().ends_with('.'), "{lang:?} {k}: period at the end of {v:?}");
            assert!(!v.contains(". \u{b7}"), "{lang:?} {k}: \". ·\" in {v:?}");
        }
        assert!(checked >= 10, "{checked}");
        for (k, v) in all(lang) {
            assert!(!v.contains('\u{2014}'), "{lang:?} {k}: em dash in {v:?}");
        }
    }
}

/// WRD-3: no "(?)", and no "만/천/억" right after a digit in Korean.
#[test]
fn values_follow_wrd_3() {
    for lang in [Lang::Ko, Lang::En] {
        for (k, v) in all(lang) {
            assert!(!v.contains("(?)"), "{lang:?} {k}: {v}");
        }
    }
    for (k, v) in all(Lang::Ko) {
        let chars: Vec<char> = v.chars().collect();
        for (i, c) in chars.iter().enumerate() {
            if c.is_ascii_digit() {
                let next = chars[i + 1..].iter().find(|c| **c != ' ');
                assert!(!matches!(next, Some('만' | '천' | '억')), "{k}: {v}");
            }
        }
    }
}

/// GLOSSARY: the words used as written, and the words not to use.
#[test]
fn screen_words_follow_the_glossary() {
    for (k, v) in all(Lang::Ko) {
        for word in [
            "접속",
            "연결 해제",
            "송신",
            "수신",
            "완료",
            "재개",
            "다크",
            "라이트",
            "장치",
            "전송",
            "접두사",
            "제한 시간",
        ] {
            assert!(!v.contains(word), "{k}: {word} in {v}");
        }
    }
    for (key, ko, en) in [
        ("common.btn_new_session", "새 세션", "New session"),
        ("common.btn_cancel", "취소", "Cancel"),
        ("common.btn_delete", "삭제", "Delete"),
        ("state.connecting", "연결하는 중", "Connecting"),
        ("state.connected", "연결됨", "Connected"),
        ("state.disconnected", "연결 끊김", "Disconnected"),
        ("tab.close_tip", "탭 닫기", "Close tab"),
        ("log.btn_log", "로그", "Log"),
        ("menu.copy", "복사", "Copy"),
        ("menu.clear_scrollback", "스크롤백 지우기", "Clear scrollback"),
    ] {
        assert_eq!(value(Lang::Ko, key), ko, "{key}");
        assert_eq!(value(Lang::En, key), en, "{key}");
    }
}

#[test]
fn lookup_prefers_the_language_then_english() {
    assert_eq!(lookup(Lang::En, "state.connected"), Some("Connected"));
    assert_eq!(lookup(Lang::Ko, "state.connected"), Some("연결됨"));
    assert_eq!(lookup(Lang::Ko, "no.such.key"), None);
}

#[test]
fn missing_keys_return_the_key_and_stay_the_same_string() {
    let a = missing("test.missing.key");
    let b = missing("test.missing.key");
    assert_eq!(a, "test.missing.key");
    assert!(std::ptr::eq(a, b));
    assert_eq!(t("test.another.missing"), "test.another.missing");
}

#[test]
fn set_lang_switches_t_and_tf() {
    assert_eq!(current(), Lang::En);
    {
        let _lang = test_lang(Lang::Ko);
        assert_eq!(current(), Lang::Ko);
        assert_eq!(t("common.btn_close"), "닫기");
        assert_eq!(tf("sidebar.connect_tip", &[("name", "COM3")]), "COM3 연결");
        let other = std::thread::spawn(current).join().unwrap();
        assert_eq!(other, Lang::En, "other threads keep their language");
    }
    assert_eq!(t("common.btn_close"), "Close");
}

#[test]
fn substitute_rules() {
    assert_eq!(substitute("a {x} b {y}", &[("x", "1"), ("y", "2")]), "a 1 b 2");
    assert_eq!(substitute("{x}{x}", &[("x", "{y}")]), "{y}{y}", "values are not rescanned");
    assert_eq!(substitute("a {z} b", &[("x", "1")]), "a {z} b");
    assert_eq!(substitute("open { brace", &[]), "open { brace");
}

#[test]
fn env_language_rules() {
    let env = |pairs: &'static [(&'static str, &'static str)]| {
        move |n: &str| pairs.iter().find(|(k, _)| *k == n).map(|(_, v)| v.to_string())
    };
    assert_eq!(lang_from_env(env(&[("LANG", "ko_KR.UTF-8")])), Lang::Ko);
    assert_eq!(lang_from_env(env(&[("LANG", "en_US.UTF-8")])), Lang::En);
    assert_eq!(lang_from_env(env(&[])), Lang::En);
    assert_eq!(lang_from_env(env(&[("LC_ALL", "en_US"), ("LANG", "ko_KR")])), Lang::En);
    assert_eq!(lang_from_env(env(&[("LC_ALL", ""), ("LC_MESSAGES", "ko_KR"), ("LANG", "en_US")])), Lang::Ko);
    assert!(!is_korean_locale("kok_IN"), "Konkani is not Korean");
    assert!(is_korean_locale("ko@euro"));
}

// ---- the code ----

fn source_files() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                // The terminal widget (`term/`) belongs to another part and has no UI text of its own.
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push(p);
            }
        }
    }
    let mut out = Vec::new();
    walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut out);
    out
}

/// No Korean text in the code outside the dictionary (and its tests).
#[test]
fn no_korean_text_in_the_code() {
    for p in source_files() {
        if p.components().any(|c| c.as_os_str() == "i18n") {
            continue;
        }
        let text = std::fs::read_to_string(&p).unwrap();
        for (n, line) in text.lines().enumerate() {
            assert!(!line.chars().any(is_hangul), "{}:{}: {line}", p.display(), n + 1);
        }
    }
}

/// Every `t("key")` and `tf("key", ..)` in the code is a key of the dictionary.
#[test]
fn every_key_the_code_uses_exists() {
    let mut used = 0;
    for p in source_files() {
        if p.components().any(|c| c.as_os_str() == "i18n") {
            continue;
        }
        let text = std::fs::read_to_string(&p).unwrap();
        for call in ["t(\"", "tf(\""] {
            let mut rest = text.as_str();
            while let Some(at) = rest.find(call) {
                let before = rest[..at].chars().last();
                let after = &rest[at + call.len()..];
                rest = after;
                if before.is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    continue; // `format("`, `set("` ...
                }
                let key = &after[..after.find('"').unwrap()];
                used += 1;
                assert!(lookup(Lang::En, key).is_some(), "{}: key {key}", p.display());
                assert!(!value(Lang::Ko, key).is_empty());
            }
        }
    }
    assert!(used > 20, "{used}");
}

/// GM-54 / G-112: seconds are "10 s" / "10초"; a minute or more is words, never a clock.
#[test]
fn durations_are_written_per_language() {
    {
        let _lang = test_lang(Lang::En);
        assert_eq!(
            [duration(2000), duration(65_000), duration(120_000), duration(3_720_000), seconds(10.34), seconds(65.2)],
            ["2 s", "1 min 5 s", "2 min", "1 h 2 min", "10.3 s", "1 min 5 s"]
        );
    }
    let _lang = test_lang(Lang::Ko);
    assert_eq!(
        [duration(2000), duration(65_000), duration(120_000), duration(3_720_000), seconds(10.34), duration(3_600_000)],
        ["2초", "1분 5초", "2분", "1시간 2분", "10.3초", "1시간"]
    );
}
