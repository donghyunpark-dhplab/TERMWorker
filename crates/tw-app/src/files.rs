//! Native file and folder dialogs. Each picker runs on a thread of its own and answers through the event
//! bus: `reply` turns the chosen paths into the event to send. An empty list means cancelled. When the
//! system dialog cannot be used (Linux: no desktop portal, or the portal failed, e.g. AccessDenied) it
//! sends `AppEvent::FileAsk`: the app asks for the path in a small modal of its own (`ui/path_ask.rs`),
//! with the portal's error as a note when there was one, and answers through the same `reply`.
//!
//! - Windows: `rfd` (IFileDialog).
//! - Linux: the XDG desktop portal over zbus ([`portal`]), no GTK and no libdbus.
//! - Other systems: no dialog; the answer is an empty list and [`SUPPORTED`] is false.

use std::path::PathBuf;

use crate::events::{AppEvent, Bus, FilePurpose};

#[cfg(target_os = "linux")]
mod portal;

/// Whether the pickers show a dialog on this OS.
pub const SUPPORTED: bool = cfg!(any(windows, target_os = "linux"));

/// What a dialog asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    Open { multiple: bool },
    Save,
    Folder,
}

/// A kind of file the dialog lists: a name for the filter box and the extensions (without the dot) it matches.
/// No extensions: every file (the "All files" entry).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filter {
    pub name: String,
    pub exts: Vec<String>,
}

impl Filter {
    pub fn new(name: &str, exts: &[&str]) -> Filter {
        Filter { name: name.to_string(), exts: exts.iter().map(|e| (*e).to_string()).collect() }
    }

    /// "All files".
    pub fn all() -> Filter {
        Filter::new(crate::i18n::t("files.filter_all"), &[])
    }

    /// Scripts (*.js), then All files.
    pub fn scripts() -> Vec<Filter> {
        vec![Filter::new(crate::i18n::t("files.filter_scripts"), &["js"]), Filter::all()]
    }

    /// Simulator rules (*.twsim), then All files.
    pub fn sim_rules() -> Vec<Filter> {
        vec![Filter::new(crate::i18n::t("files.filter_sim"), &["twsim"]), Filter::all()]
    }
}

/// Asks for existing files (one, or several when `multiple`), starting in `start` when given.
pub fn pick_open(
    bus: &Bus,
    title: &str,
    multiple: bool,
    start: Option<PathBuf>,
    reply: impl FnOnce(Vec<PathBuf>) -> AppEvent + Send + 'static,
) {
    pick(bus, title, Pick::Open { multiple }, start, Vec::new(), reply);
}

/// [`pick_open`] with a filter box (the first filter is the one shown; none: no filter box).
pub fn pick_open_filtered(
    bus: &Bus,
    title: &str,
    multiple: bool,
    start: Option<PathBuf>,
    filters: Vec<Filter>,
    reply: impl FnOnce(Vec<PathBuf>) -> AppEvent + Send + 'static,
) {
    pick(bus, title, Pick::Open { multiple }, start, filters, reply);
}

/// Asks where to write a file, with a suggested folder and name.
pub fn pick_save(
    bus: &Bus,
    title: &str,
    suggested: PathBuf,
    reply: impl FnOnce(Vec<PathBuf>) -> AppEvent + Send + 'static,
) {
    pick(bus, title, Pick::Save, Some(suggested), Vec::new(), reply);
}

/// [`pick_save`] with a filter box. (The simulator screen tests do not open dialogs.)
#[cfg_attr(test, allow(dead_code))]
pub fn pick_save_filtered(
    bus: &Bus,
    title: &str,
    suggested: PathBuf,
    filters: Vec<Filter>,
    reply: impl FnOnce(Vec<PathBuf>) -> AppEvent + Send + 'static,
) {
    pick(bus, title, Pick::Save, Some(suggested), filters, reply);
}

/// Asks for a folder, starting in `start` when given.
pub fn pick_folder(
    bus: &Bus,
    title: &str,
    start: Option<PathBuf>,
    reply: impl FnOnce(Vec<PathBuf>) -> AppEvent + Send + 'static,
) {
    pick(bus, title, Pick::Folder, start, Vec::new(), reply);
}

/// A dialog the system could not show, to be asked in the app instead.
pub struct Ask {
    pub kind: Pick,
    pub title: String,
    pub start: Option<PathBuf>,
    /// Why the system dialog failed (shown as one line under the field); `None` when there is none.
    pub note: Option<String>,
    pub reply: Box<dyn FnOnce(Vec<PathBuf>) -> AppEvent + Send>,
}

/// How a system dialog ended.
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
pub enum Outcome {
    /// The paths chosen (empty: the user cancelled).
    Paths(Vec<PathBuf>),
    /// There is no desktop portal to ask.
    NoPortal(String),
    /// The portal answered with a failure.
    Failed(String),
}

/// Sends what follows from `outcome`: the answer (a cancel is an answer: no paths); otherwise the in-app
/// path entry, with the portal's error as a note when the portal answered with a failure.
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
pub fn finish(
    bus: &Bus,
    kind: Pick,
    title: String,
    start: Option<PathBuf>,
    reply: impl FnOnce(Vec<PathBuf>) -> AppEvent + Send + 'static,
    outcome: Outcome,
) {
    match outcome {
        Outcome::Paths(paths) => bus.send(reply(paths)),
        Outcome::NoPortal(why) => {
            log::warn!("file dialog: {why}; asking in the app");
            bus.send(AppEvent::FileAsk(Box::new(Ask { kind, title, start, note: None, reply: Box::new(reply) })))
        }
        Outcome::Failed(why) => {
            log::warn!("file dialog: {why}; asking in the app");
            bus.send(AppEvent::FileAsk(Box::new(Ask { kind, title, start, note: Some(why), reply: Box::new(reply) })))
        }
    };
}

/// A reply for a screen that wants one path: `AppEvent::File` for `purpose`.
pub fn one(purpose: FilePurpose) -> impl FnOnce(Vec<PathBuf>) -> AppEvent + Send + 'static {
    move |paths| AppEvent::File { purpose, path: paths.into_iter().next() }
}

#[cfg(windows)]
fn pick(
    bus: &Bus,
    title: &str,
    kind: Pick,
    start: Option<PathBuf>,
    filters: Vec<Filter>,
    reply: impl FnOnce(Vec<PathBuf>) -> AppEvent + Send + 'static,
) {
    let bus = bus.clone();
    let title = title.to_string();
    std::thread::spawn(move || {
        let mut dialog = rfd::FileDialog::new().set_title(&title);
        for f in &filters {
            let exts: Vec<&str> =
                if f.exts.is_empty() { vec!["*"] } else { f.exts.iter().map(String::as_str).collect() };
            dialog = dialog.add_filter(&f.name, &exts);
        }
        match (&start, kind) {
            (Some(path), Pick::Save) => {
                if let Some(dir) = path.parent() {
                    dialog = dialog.set_directory(dir);
                }
                if let Some(name) = path.file_name() {
                    dialog = dialog.set_file_name(name.to_string_lossy());
                }
            }
            (Some(dir), _) => dialog = dialog.set_directory(dir),
            (None, _) => {}
        }
        let paths = match kind {
            Pick::Open { multiple: true } => dialog.pick_files().unwrap_or_default(),
            Pick::Open { multiple: false } => dialog.pick_file().into_iter().collect(),
            Pick::Save => dialog.save_file().into_iter().collect(),
            Pick::Folder => dialog.pick_folder().into_iter().collect(),
        };
        bus.send(reply(paths));
    });
}

#[cfg(target_os = "linux")]
fn pick(
    bus: &Bus,
    title: &str,
    kind: Pick,
    start: Option<PathBuf>,
    filters: Vec<Filter>,
    reply: impl FnOnce(Vec<PathBuf>) -> AppEvent + Send + 'static,
) {
    let bus = bus.clone();
    let title = title.to_string();
    std::thread::spawn(move || {
        let outcome = match portal::pick(kind, &title, start.clone(), &filters) {
            Ok(paths) => Outcome::Paths(paths),
            Err(e @ portal::PortalError::Unavailable(_)) => Outcome::NoPortal(e.to_string()),
            Err(e) => Outcome::Failed(e.to_string()),
        };
        finish(&bus, kind, title, start, reply, outcome);
    });
}

#[cfg(not(any(windows, target_os = "linux")))]
fn pick(
    bus: &Bus,
    _title: &str,
    _kind: Pick,
    _start: Option<PathBuf>,
    _filters: Vec<Filter>,
    reply: impl FnOnce(Vec<PathBuf>) -> AppEvent + Send + 'static,
) {
    // No dialog: cancelled.
    bus.send(reply(Vec::new()));
}
