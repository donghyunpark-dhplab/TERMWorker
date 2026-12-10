//! The saved sessions: `sessions.json` in the app config folder (the same folder and file as 0.3.2),
//! natural order, search and the quick-connect hint of the sidebar.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use tw_model::profiles::{
    self, describe_connection, new_id, parse_quick_connect, Connection, ConnectionKind, Profile, SessionsFile,
};

/// The identifier of the 0.3.x app; its config folder is kept (`sessions.json` and `known_hosts`).
pub const APP_IDENTIFIER: &str = "com.dhplab.termworker";

/// `<OS config folder>/com.dhplab.termworker`: `%APPDATA%\com.dhplab.termworker` or
/// `~/.config/com.dhplab.termworker`, where the Tauri app kept its files. `TERMWORKER_CONFIG_DIR`
/// overrides it for a test or demo run.
pub fn config_dir() -> PathBuf {
    match std::env::var_os(CONFIG_DIR_ENV).filter(|v| !v.is_empty()) {
        Some(dir) => PathBuf::from(dir),
        None => dirs::config_dir().unwrap_or_else(std::env::temp_dir).join(APP_IDENTIFIER),
    }
}

/// Names a config folder for a test or demo run instead of the user's own (never set by the installer).
pub const CONFIG_DIR_ENV: &str = "TERMWORKER_CONFIG_DIR";

/// Case-insensitive order in which digit runs compare as numbers ("COM2" before "COM10"), like
/// `localeCompare(.., { numeric: true })` of the 0.3.2 list.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let mut a = a.chars().peekable();
    let mut b = b.chars().peekable();
    loop {
        match (a.peek().copied(), b.peek().copied()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let take = |it: &mut std::iter::Peekable<std::str::Chars>| {
                    let mut s = String::new();
                    while let Some(c) = it.next_if(char::is_ascii_digit) {
                        s.push(c);
                    }
                    s
                };
                let (da, db) = (take(&mut a), take(&mut b));
                let (ta, tb) = (da.trim_start_matches('0'), db.trim_start_matches('0'));
                // More digits is the bigger number; the same length compares digit by digit.
                let ord = ta.len().cmp(&tb.len()).then_with(|| ta.cmp(tb));
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (Some(x), Some(y)) => {
                let (lx, ly) = (x.to_lowercase().next().unwrap_or(x), y.to_lowercase().next().unwrap_or(y));
                if lx != ly {
                    return lx.cmp(&ly);
                }
                a.next();
                b.next();
            }
        }
    }
}

pub struct Store {
    dir: PathBuf,
    file: SessionsFile,
    /// The last load or save problem, for a toast.
    pub error: Option<tw_model::msg::Msg>,
}

impl Store {
    /// A missing file is an empty list; a file that cannot be read is left alone and the list starts empty
    /// (the problem is in `error`; nothing is saved over it until the user changes the list).
    pub fn load(dir: &Path) -> Store {
        match profiles::load_sessions(dir) {
            Ok(file) => Store { dir: dir.to_path_buf(), file, error: None },
            Err(e) => Store { dir: dir.to_path_buf(), file: SessionsFile::default(), error: Some(e) },
        }
    }

    pub fn profiles(&self) -> &[Profile] {
        &self.file.sessions
    }

    pub fn get(&self, id: &str) -> Option<&Profile> {
        self.file.sessions.iter().find(|p| p.id == id)
    }

    fn save(&mut self) {
        self.error = profiles::save_sessions(&self.dir, &self.file).err();
    }

    /// Adds the profile, or replaces the one with the same id.
    pub fn upsert(&mut self, profile: Profile) {
        match self.file.sessions.iter_mut().find(|p| p.id == profile.id) {
            Some(slot) => *slot = profile,
            None => self.file.sessions.push(profile),
        }
        self.save();
    }

    pub fn delete(&mut self, id: &str) {
        self.file.sessions.retain(|p| p.id != id);
        self.save();
    }

    /// A copy with a new id; the name is made by `copy_name`. Returns the new id.
    pub fn duplicate(&mut self, id: &str, copy_name: impl FnOnce(&str) -> String) -> Option<String> {
        let mut copy = self.get(id)?.clone();
        copy.id = new_id();
        copy.name = copy_name(&copy.name);
        let new = copy.id.clone();
        self.upsert(copy);
        Some(new)
    }

    /// The sessions in natural order of their names that match `query` (name or summary, case-insensitive).
    pub fn filtered(&self, query: &str) -> Vec<&Profile> {
        let q = query.trim().to_lowercase();
        let mut list: Vec<&Profile> = self
            .file
            .sessions
            .iter()
            .filter(|p| {
                q.is_empty()
                    || p.name.to_lowercase().contains(&q)
                    || describe_connection(&p.connection).to_lowercase().contains(&q)
            })
            .collect();
        list.sort_by(|a, b| natural_cmp(&a.name, &b.name));
        list
    }
}

/// What Enter does in the quick-connect box, and what the line under it says.
#[derive(Debug, Clone, PartialEq)]
pub enum QuickHint {
    /// Nothing typed: show the examples.
    Examples,
    /// Opens this saved session (the first match).
    Open { id: String, name: String },
    /// No saved session matches, but the text is an address.
    Connect { kind: ConnectionKind, target: String, connection: Connection },
    /// Neither.
    Unknown,
}

pub fn quick_hint(store: &Store, query: &str) -> QuickHint {
    if query.trim().is_empty() {
        return QuickHint::Examples;
    }
    if let Some(first) = store.filtered(query).first() {
        return QuickHint::Open { id: first.id.clone(), name: first.name.clone() };
    }
    match parse_quick_connect(query) {
        Some(connection) => {
            QuickHint::Connect { kind: connection.kind(), target: describe_connection(&connection), connection }
        }
        None => QuickHint::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tw_model::profiles::profile_from_connection;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("tw-app-store-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn named(name: &str, text: &str) -> Profile {
        let c = parse_quick_connect(text).unwrap();
        profile_from_connection(new_id(), c, Some(name))
    }

    #[test]
    fn natural_order_compares_numbers_and_ignores_case() {
        let mut v = vec!["COM10", "com2", "COM1", "Board 10", "board 9", "b", "a2", "a10", "a02"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["a2", "a02", "a10", "b", "board 9", "Board 10", "COM1", "com2", "COM10"]);
        assert_eq!(natural_cmp("x", "x"), Ordering::Equal);
        assert_eq!(natural_cmp("x", "x1"), Ordering::Less);
    }

    #[test]
    fn the_config_folder_is_the_one_of_0_3_2() {
        assert!(config_dir().ends_with("com.dhplab.termworker"));
    }

    #[test]
    fn save_load_duplicate_delete_round_trip() {
        let dir = tmp("roundtrip");
        let mut s = Store::load(&dir);
        assert!(s.profiles().is_empty() && s.error.is_none());
        let p = named("Lab 10", "COM3 115200");
        let id = p.id.clone();
        s.upsert(p);
        s.upsert(named("Lab 2", "root@10.0.0.1"));
        assert!(s.error.is_none());
        let copy = s.duplicate(&id, |n| format!("{n} (copy)")).unwrap();
        assert_ne!(copy, id);
        assert_eq!(s.get(&copy).unwrap().name, "Lab 10 (copy)");
        // Reloaded from disk, in natural order.
        let s2 = Store::load(&dir);
        let names: Vec<&str> = s2.filtered("").iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Lab 2", "Lab 10", "Lab 10 (copy)"]);
        let mut s2 = s2;
        s2.delete(&copy);
        assert_eq!(Store::load(&dir).profiles().len(), 2);
        // Replacing keeps the id and the count.
        let mut edited = s2.get(&id).unwrap().clone();
        edited.name = "Renamed".into();
        s2.upsert(edited);
        assert_eq!(s2.profiles().len(), 2);
        assert_eq!(s2.get(&id).unwrap().name, "Renamed");
    }

    #[test]
    fn a_broken_file_is_reported_and_left_alone() {
        let dir = tmp("broken");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("sessions.json"), "{ not json").unwrap();
        let s = Store::load(&dir);
        assert!(s.profiles().is_empty());
        assert!(s.error.as_ref().unwrap().english().contains("corrupt"));
        assert_eq!(std::fs::read_to_string(dir.join("sessions.json")).unwrap(), "{ not json");
    }

    #[test]
    fn search_matches_name_or_summary() {
        let mut s = Store::load(&tmp("search"));
        s.upsert(named("Router", "root@10.0.0.1"));
        s.upsert(named("Console", "COM3 9600"));
        assert_eq!(s.filtered("rout").len(), 1);
        assert_eq!(s.filtered("com3").len(), 1, "the summary matches too");
        assert_eq!(s.filtered("  ").len(), 2);
        assert!(s.filtered("zzz").is_empty());
    }

    #[test]
    fn the_quick_hint_follows_the_parser_and_the_list() {
        let mut s = Store::load(&tmp("hint"));
        s.upsert(named("Router", "root@10.0.0.1"));
        assert_eq!(quick_hint(&s, ""), QuickHint::Examples);
        assert!(matches!(quick_hint(&s, "rout"), QuickHint::Open { name, .. } if name == "Router"));
        match quick_hint(&s, "COM7 9600") {
            QuickHint::Connect { kind, target, .. } => {
                assert_eq!(kind, ConnectionKind::Serial);
                assert_eq!(target, "COM7 · 9600 8N1");
            }
            other => panic!("{other:?}"),
        }
        assert_eq!(
            quick_hint(&s, "telnet"),
            QuickHint::Connect {
                kind: ConnectionKind::Ssh,
                target: "telnet".into(),
                connection: parse_quick_connect("telnet").unwrap(),
            }
        );
        assert_eq!(quick_hint(&s, "::"), QuickHint::Unknown);
    }
}
