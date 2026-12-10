//! `settings.json` shared by the screens that keep settings (TFTP, adapters). Other parts of the app
//! write the same file (download folder, HDLC, panel heights), so nothing here keeps a whole copy to save:
//! a change is read-modify-write (load the file, change one section, save). Reads use a copy that is
//! reloaded when the file's time changes, so a screen can ask every frame.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use tw_model::settings::{self, Settings};

struct Inner {
    dir: PathBuf,
    cache: Settings,
    stamp: Option<SystemTime>,
}

#[derive(Clone)]
pub struct SettingsHandle(Arc<Mutex<Inner>>);

fn stamp(dir: &Path) -> Option<SystemTime> {
    std::fs::metadata(settings::path(dir)).and_then(|m| m.modified()).ok()
}

/// The one way to change `settings.json`: read the file as it is now, let `f` change it, write it back.
/// Returns the changed settings and whether they could be saved.
pub fn update_file(dir: &Path, f: impl FnOnce(&mut Settings)) -> (Settings, Result<(), tw_model::msg::Msg>) {
    let mut fresh = settings::load(dir).settings;
    f(&mut fresh);
    let saved = settings::save(dir, &fresh);
    (fresh, saved)
}

impl SettingsHandle {
    /// Loads `settings.json` of `dir`; the second value says what was wrong with it, if anything.
    pub fn load(dir: &Path) -> (SettingsHandle, Option<tw_model::msg::Msg>) {
        let loaded = settings::load(dir);
        let inner = Inner { dir: dir.to_path_buf(), cache: loaded.settings, stamp: stamp(dir) };
        (SettingsHandle(Arc::new(Mutex::new(inner))), loaded.note)
    }

    pub fn get<R>(&self, f: impl FnOnce(&Settings) -> R) -> R {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let now = stamp(&g.dir);
        if now != g.stamp {
            g.cache = settings::load(&g.dir).settings;
            g.stamp = now;
        }
        f(&g.cache)
    }

    /// Reads the file again, changes the settings and saves; the error says why it could not be written.
    pub fn update(&self, f: impl FnOnce(&mut Settings)) -> Result<(), tw_model::msg::Msg> {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let (fresh, result) = update_file(&g.dir, f);
        g.stamp = stamp(&g.dir);
        g.cache = fresh;
        result
    }
}
