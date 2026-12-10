//! A section of `settings.json` with the wrong shape is reset to its defaults and says so in the log.
//! One test only: the `log` crate takes one logger per process.

use std::fs;
use std::sync::Mutex;

use log::{Level, Log, Metadata, Record};
use tw_model::settings::{self, Settings};

static LINES: Mutex<Vec<(Level, String)>> = Mutex::new(Vec::new());

struct Capture;

impl Log for Capture {
    fn enabled(&self, _: &Metadata) -> bool {
        true
    }
    fn log(&self, r: &Record) {
        LINES.lock().unwrap().push((r.level(), r.args().to_string()));
    }
    fn flush(&self) {}
}

#[test]
fn a_wrong_shaped_hdlc_section_is_logged() {
    log::set_logger(&Capture).unwrap();
    log::set_max_level(log::LevelFilter::Trace);
    let dir = std::env::temp_dir().join(format!("tw-model-hdlc-log-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();

    // A good section, and a missing one, say nothing.
    fs::write(dir.join("settings.json"), r#"{"hdlc":{"chunk":64}}"#).unwrap();
    assert_eq!(settings::load(&dir).settings.hdlc.chunk, 64);
    fs::write(dir.join("settings.json"), "{}").unwrap();
    settings::load(&dir);
    assert!(LINES.lock().unwrap().is_empty());

    fs::write(dir.join("settings.json"), r#"{"hdlc":{"chunk":5,"format":"bin"}}"#).unwrap();
    let l = settings::load(&dir);
    assert_eq!(l.settings.hdlc, Settings::default().hdlc);
    let lines = LINES.lock().unwrap();
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(lines[0].0, Level::Warn);
    assert!(lines[0].1.contains("hdlc") && lines[0].1.contains("defaults"), "{}", lines[0].1);
}
