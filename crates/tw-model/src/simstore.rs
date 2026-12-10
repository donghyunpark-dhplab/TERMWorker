//! The Simulator panel's state: one rule set per tab, its file, and its run.
//!
//! Mirrors `src/lib/simstore.ts` (323 lines) without the Tauri dialogs and the
//! script host. Every place the TS asked the user (discard changes, pick a file,
//! show an error) is a decision in the return value: the UI asks, then calls
//! the next step. File access is `std::fs` through [`crate::sim::io`].

use std::collections::BTreeMap;

use crate::msg::Msg;
use crate::sim::io::{sim_file_read, sim_file_write};
use crate::sim::{blocking, check, generate, new_file, parse_sim_file, serialize_sim_file, Problem, SimFile};

/// How many recent files are kept (`MAX_RECENT`).
pub const MAX_RECENT: usize = 8;

/// File dialog filters of the TS (`FILTER`, and the export one).
pub const TWSIM_EXTENSIONS: &[&str] = &["twsim"];
pub const JS_EXTENSIONS: &[&str] = &["js"];

/// One tab's simulator.
#[derive(Debug, Clone)]
pub struct SimTab {
    pub file: SimFile,
    /// Where the rules were opened from or saved to.
    pub path: Option<String>,
    /// The file as last opened or saved: unsaved changes differ from it.
    pub saved: String,
    /// Index of the rule whose actions are being edited.
    pub selected: Option<usize>,
    /// The script run, while it runs (and after, for its hit counts).
    pub run: Option<u64>,
    pub running: bool,
    /// The rules as they were when the run started: a change needs a restart.
    pub started: Option<String>,
    /// Hits by rule number, of the current or last run.
    pub hits: BTreeMap<usize, u64>,
    pub panel_open: bool,
}

impl SimTab {
    fn new() -> SimTab {
        let file = new_file();
        SimTab {
            saved: serialize_sim_file(&file),
            file,
            path: None,
            selected: None,
            run: None,
            running: false,
            started: None,
            hits: BTreeMap::new(),
            panel_open: false,
        }
    }

    /// Unsaved changes.
    pub fn dirty(&self) -> bool {
        serialize_sim_file(&self.file) != self.saved
    }

    /// Edited since Start: the running rules are not these any more.
    pub fn stale(&self) -> bool {
        self.running && self.started.as_ref().is_some_and(|s| *s != serialize_sim_file(&self.file))
    }

    pub fn title(&self) -> String {
        self.path.as_deref().map_or_else(|| "Untitled".to_string(), |p| base_name(p).to_string())
    }

    pub fn problems(&self) -> Vec<Problem> {
        check(&self.file)
    }

    /// Why Start is not possible, or `None`. `connected`: the tab's link is up.
    pub fn cannot_start(&self, connected: bool) -> Option<Msg> {
        let p = blocking(&self.file, &check(&self.file));
        if !p.is_empty() {
            return Some(if p.len() == 1 {
                Msg::new("model.cannot_problem")
            } else {
                Msg::new("model.cannot_problems").with_str("n", p.len())
            });
        }
        if !self.file.rules.iter().any(|r| r.enabled) {
            return Some(Msg::new("model.cannot_no_rule"));
        }
        if !connected {
            return Some(Msg::new("model.cannot_not_connected"));
        }
        None
    }

    /// The question to ask before the rules are thrown away, or `None` when
    /// nothing unsaved would be lost. `doing` is e.g. "Open another file".
    pub fn discard_question(&self, doing: &str) -> Option<String> {
        self.dirty().then(|| {
            format!("The simulator rules \"{}\" have unsaved changes. {doing} anyway and lose them?", self.title())
        })
    }

    /// Other rules now: the last run's counts would sit on the wrong rows.
    fn forget_hits(&mut self) {
        self.hits.clear();
        if !self.running {
            self.run = None;
        }
    }
}

/// `baseName` of the TS: the last path component.
pub fn base_name(p: &str) -> &str {
    p.rsplit(['\\', '/']).next().unwrap_or(p)
}

/// `dirName` of the TS: the folder part, `None` when there is none.
pub fn dir_name(p: &str) -> Option<&str> {
    let n = p.len().saturating_sub(base_name(p).len() + 1);
    let d = &p[..n];
    (!d.is_empty()).then_some(d)
}

/// Adds a path to the front of a recent list: no duplicates, at most `max`.
pub fn push_recent(list: &mut Vec<String>, path: &str, max: usize) {
    list.retain(|p| p != path);
    list.insert(0, path.to_string());
    list.truncate(max);
}

/// What Start needs once the checks pass.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartPlan {
    /// The script's name, `Simulator: <title>`.
    pub name: String,
    /// The generated JavaScript.
    pub code: String,
    /// Folder of the rules file, for the script's working directory.
    pub dir: Option<String>,
    pub path: Option<String>,
}

/// Save: what the UI has to do first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveStep {
    /// Write straight to this path.
    Write(String),
    /// Ask for a path; `default_path` is the suggestion.
    AskPath { default_path: String },
}

/// Export as script: the code and where to suggest saving it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportPlan {
    pub code: String,
    pub default_path: String,
}

/// `replace(/.twsim$/i, "")`.
fn strip_twsim(s: &str) -> &str {
    match s.len().checked_sub(6).and_then(|n| s.get(n..)) {
        Some(tail) if tail.eq_ignore_ascii_case(".twsim") => &s[..s.len() - 6],
        _ => s,
    }
}

/// Adds the extension unless the path already ends with `.ext` (any case).
fn with_extension(path: &str, ext: &str) -> String {
    let dot = format!(".{ext}");
    if path.len() >= dot.len() && path[path.len() - dot.len()..].eq_ignore_ascii_case(&dot) {
        path.to_string()
    } else {
        format!("{path}{dot}")
    }
}

/// All tabs' simulators, in the order they were first used, and the recent list.
#[derive(Debug, Default)]
pub struct SimStore {
    tabs: Vec<(String, SimTab)>,
    /// Recent `.twsim` files, newest first. Persist it in `settings.json`
    /// (`recentSims`) whenever it changes.
    pub recent: Vec<String>,
}

impl SimStore {
    pub fn new(recent: Vec<String>) -> SimStore {
        SimStore { tabs: Vec::new(), recent: recent.into_iter().take(MAX_RECENT).collect() }
    }

    pub fn peek(&self, tab_id: &str) -> Option<&SimTab> {
        self.tabs.iter().find(|(id, _)| id == tab_id).map(|(_, t)| t)
    }

    /// The tab's simulator, made on first use.
    pub fn get(&mut self, tab_id: &str) -> &mut SimTab {
        let i = match self.tabs.iter().position(|(id, _)| id == tab_id) {
            Some(i) => i,
            None => {
                self.tabs.push((tab_id.to_string(), SimTab::new()));
                self.tabs.len() - 1
            }
        };
        &mut self.tabs[i].1
    }

    pub fn set_panel(&mut self, tab_id: &str, open: bool) {
        self.get(tab_id).panel_open = open;
    }

    // ---- running

    /// Start, step 1: the checks and the code. `connected`: the tab's link is up.
    /// On success the tab is marked as started with no hits; call
    /// [`SimStore::started`] after the script run began. If a run is still going,
    /// stop it first (`stop_target`) and wait until `running` is false.
    pub fn prepare_start(&mut self, tab_id: &str, connected: bool) -> Result<StartPlan, Msg> {
        let t = self.get(tab_id);
        if let Some(why) = t.cannot_start(connected) {
            return Err(why);
        }
        let name = format!("Simulator: {}", t.title());
        let code = generate(&t.file, &name)?;
        t.started = Some(serialize_sim_file(&t.file));
        t.hits.clear();
        t.run = None;
        Ok(StartPlan { name, code, dir: t.path.as_deref().and_then(dir_name).map(String::from), path: t.path.clone() })
    }

    /// Start, step 2: the script run number. `running` is false when it has
    /// already ended (a quick failure).
    pub fn started(&mut self, tab_id: &str, run: Option<u64>, running: bool) {
        let t = self.get(tab_id);
        t.run = run;
        t.running = run.is_some() && running;
    }

    /// The run to stop for Stop, if the tab has one going.
    pub fn stop_target(&self, tab_id: &str) -> Option<u64> {
        self.peek(tab_id).filter(|t| t.running).and_then(|t| t.run)
    }

    /// The script host says a run began or ended. Returns whether anything changed.
    pub fn run_state(&mut self, run: u64, running: bool) -> bool {
        let mut any = false;
        for (_, t) in &mut self.tabs {
            if t.run == Some(run) && t.running != running {
                t.running = running;
                any = true;
            }
        }
        any
    }

    /// A `tw.notify("sim")` of a run: its hits by rule number.
    pub fn sim_notify(&mut self, run: u64, hits: &[(usize, u64)]) -> bool {
        match self.tabs.iter_mut().find(|(_, t)| t.run == Some(run)) {
            Some((_, t)) => {
                t.hits = hits.iter().copied().collect();
                true
            }
            None => false,
        }
    }

    // ---- files

    /// New rules (after the discard question was answered yes).
    pub fn new_file(&mut self, tab_id: &str) {
        let t = self.get(tab_id);
        t.file = new_file();
        t.path = None;
        t.saved = serialize_sim_file(&t.file);
        t.selected = None;
        t.forget_hits();
    }

    /// Opens `path` (after the discard question was answered yes). The error is
    /// the text for the error dialog.
    pub fn open_file(&mut self, tab_id: &str, path: &str) -> Result<(), Msg> {
        let result = sim_file_read(path).and_then(|text| parse_sim_file(&text));
        match result {
            Ok(file) => {
                let t = self.get(tab_id);
                t.saved = serialize_sim_file(&file);
                t.selected = if file.rules.is_empty() { None } else { Some(0) };
                t.file = file;
                t.path = Some(path.to_string());
                t.forget_hits();
                self.remember(path);
                Ok(())
            }
            Err(e) => {
                if self.recent.iter().any(|p| p == path) && e.id == "model.read_failed" {
                    self.forget(path);
                }
                Err(Msg::new("model.open_failed").with("path", path).with("reason", e))
            }
        }
    }

    /// Save, step 1. `save_as`: Save as. Nothing is asked when the file has a path.
    pub fn save_step(&mut self, tab_id: &str, save_as: bool) -> SaveStep {
        let t = self.get(tab_id);
        match (&t.path, save_as) {
            (Some(p), false) => SaveStep::Write(p.clone()),
            (p, _) => SaveStep::AskPath { default_path: p.clone().unwrap_or_else(|| "simulator.twsim".into()) },
        }
    }

    /// Save, step 2: writes to `path` (`.twsim` is added when missing). The
    /// error is the text for the error dialog.
    pub fn save_file(&mut self, tab_id: &str, path: &str) -> Result<(), Msg> {
        let path = with_extension(path, "twsim");
        let t = self.get(tab_id);
        let text = serialize_sim_file(&t.file);
        sim_file_write(&path, &text)?;
        t.path = Some(path.clone());
        t.saved = text;
        self.remember(&path);
        Ok(())
    }

    /// Export as script, step 1: the code (the error says to fix the rules
    /// first) and the suggested path.
    pub fn export_plan(&mut self, tab_id: &str) -> Result<ExportPlan, Msg> {
        let t = self.get(tab_id);
        let title = t.title();
        let code = generate(&t.file, &format!("Simulator: {title}"))
            .map_err(|e| Msg::new("model.fix_rules_first").with("reason", e))?;
        let default_path = format!("{}.js", strip_twsim(t.path.as_deref().unwrap_or(&title)));
        Ok(ExportPlan { code, default_path })
    }

    /// Export as script, step 2: writes the code (`.js` is added when missing).
    pub fn export_write(path: &str, code: &str) -> Result<(), Msg> {
        sim_file_write(&with_extension(path, "js"), code)
    }

    fn remember(&mut self, path: &str) {
        push_recent(&mut self.recent, path, MAX_RECENT);
    }

    pub fn forget(&mut self, path: &str) {
        self.recent.retain(|p| p != path);
    }

    // ---- tabs

    /// Before the user closes a tab: the question to ask, `None` when it may
    /// close at once.
    pub fn can_close_tab(&self, tab_id: &str) -> Option<String> {
        self.peek(tab_id).and_then(|t| t.discard_question("Close the tab"))
    }

    /// Before the whole window closes: for each tab with unsaved rules, in order,
    /// the tab id and the question. Ask them one by one; stop at the first
    /// cancel. Empty: close at once.
    pub fn can_close_window(&self) -> Vec<(String, String)> {
        self.tabs.iter().filter_map(|(id, t)| t.discard_question("Close the window").map(|q| (id.clone(), q))).collect()
    }

    /// The tab is gone: so is its simulator. Returns the run to stop, if any.
    pub fn tab_closed(&mut self, tab_id: &str) -> Option<u64> {
        let i = self.tabs.iter().position(|(id, _)| id == tab_id)?;
        let (_, t) = self.tabs.remove(i);
        t.run.filter(|_| t.running)
    }
}
