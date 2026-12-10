//! `settings.json`: the settings 0.3.x kept in the WebView's localStorage
//! (parity list E2). One file in the config directory.
//!
//! Mirrors: `termworker.hdlc` (`src/components/HdlcPanel.tsx` lines 10-29),
//! `termworker.tftp` (`src/lib/tftp.ts`, see [`crate::tftp`]),
//! `termworker.downloadDir` (`src/lib/transfer.ts` 18-25),
//! `termworker.recentScripts` (`src/lib/script.ts`), `termworker.recentSims`
//! (`src/lib/simstore.ts`), `termworker.netcfg.applied` (`src/lib/netcfg.ts`,
//! see [`crate::netcfg`]) and `termworker.panelHeight.<name>`
//! (`src/components/PanelResizer.tsx` 11-26).
//!
//! Loading never fails: a missing file gives the defaults; a file that is not
//! JSON is copied to `settings.json.bak` and the defaults are used; a section of
//! the wrong shape takes its defaults on its own. Saving writes a temp file and
//! renames it, like `sessions.json`.

use std::collections::BTreeMap;
use std::fs;

use crate::msg::{file_reason, Msg};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::netcfg::{applied_from_value, Applied};
use crate::simstore::{push_recent, MAX_RECENT};
use crate::tftp::TftpSettings;

const FILE: &str = "settings.json";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fcs {
    None,
    #[default]
    Fcs16,
    Fcs32,
}

/// RFC 1662 asynchronous HDLC framing settings (`HdlcConfig`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HdlcConfig {
    pub fcs: Fcs,
    /// Prefix FF 03 on send, strip it on receive.
    pub address_control: bool,
    /// Also escape 00-1F (otherwise only 7E and 7D).
    pub escape_control_chars: bool,
    pub max_frame: u32,
}

impl Default for HdlcConfig {
    fn default() -> Self {
        HdlcConfig { fcs: Fcs::Fcs16, address_control: false, escape_control_chars: false, max_frame: 4096 }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum HdlcFormat {
    #[default]
    Hex,
    Text,
}

/// Last used HDLC settings, shared by all tabs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HdlcSettings {
    pub config: HdlcConfig,
    pub chunk: u32,
    pub gap_ms: u32,
    pub format: HdlcFormat,
}

impl Default for HdlcSettings {
    fn default() -> Self {
        HdlcSettings { config: HdlcConfig::default(), chunk: 256, gap_ms: 0, format: HdlcFormat::Hex }
    }
}

impl HdlcSettings {
    /// `loadSettings()` of the TS: a zero chunk is 256, anything but "text" is hex.
    fn sanitized(mut self) -> HdlcSettings {
        if self.chunk == 0 {
            self.chunk = 256;
        }
        self
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetcfgSettings {
    pub applied: Vec<Applied>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    pub hdlc: HdlcSettings,
    pub tftp: TftpSettings,
    /// The last receive folder; `None`: use the default Downloads folder.
    pub download_dir: Option<String>,
    pub recent_scripts: Vec<String>,
    pub recent_sims: Vec<String>,
    pub netcfg: NetcfgSettings,
    /// Docked panel heights in pixels by name (`scriptOutput`, `simulator`).
    pub panel_height: BTreeMap<String, f64>,
}

/// The result of [`load`].
#[derive(Debug, Clone)]
pub struct Loaded {
    pub settings: Settings,
    /// Something went wrong and was handled (corrupt file backed up, unreadable file).
    pub note: Option<Msg>,
}

pub fn path(config_dir: &Path) -> PathBuf {
    config_dir.join(FILE)
}

fn recent_from(v: Option<&Value>) -> Vec<String> {
    v.and_then(Value::as_array)
        .map(|l| l.iter().filter_map(|p| p.as_str().map(String::from)).take(MAX_RECENT).collect())
        .unwrap_or_default()
}

/// A section of the wrong shape takes its defaults on its own; one log line says so.
fn section<T: serde::de::DeserializeOwned + Default>(v: &Value, key: &str) -> T {
    let Some(raw) = v.get(key) else { return T::default() };
    match serde_json::from_value(raw.clone()) {
        Ok(section) => section,
        Err(e) => {
            log::warn!("settings.json: section \"{key}\" has the wrong shape ({e}); using the defaults");
            T::default()
        }
    }
}

impl Settings {
    fn from_value(v: &Value) -> Settings {
        let panel_height = v
            .get("panelHeight")
            .and_then(Value::as_object)
            .map(|o| {
                o.iter()
                    .filter_map(|(k, h)| h.as_f64().filter(|h| h.is_finite() && *h > 0.0).map(|h| (k.clone(), h)))
                    .collect()
            })
            .unwrap_or_default();
        Settings {
            hdlc: section::<HdlcSettings>(v, "hdlc").sanitized(),
            tftp: v.get("tftp").map(TftpSettings::from_value).unwrap_or_default(),
            download_dir: v.get("downloadDir").and_then(Value::as_str).map(String::from),
            recent_scripts: recent_from(v.get("recentScripts")),
            recent_sims: recent_from(v.get("recentSims")),
            netcfg: NetcfgSettings {
                applied: v.get("netcfg").and_then(|n| n.get("applied")).map(applied_from_value).unwrap_or_default(),
            },
            panel_height,
        }
    }

    /// `recentScripts` after a script was run.
    pub fn remember_script(&mut self, path: &str) {
        push_recent(&mut self.recent_scripts, path, MAX_RECENT);
    }

    pub fn forget_script(&mut self, path: &str) {
        self.recent_scripts.retain(|p| p != path);
    }

    /// `recentSims` after a file was opened or saved.
    pub fn remember_sim(&mut self, path: &str) {
        push_recent(&mut self.recent_sims, path, MAX_RECENT);
    }

    pub fn forget_sim(&mut self, path: &str) {
        self.recent_sims.retain(|p| p != path);
    }

    /// A docked panel's remembered height, or `fallback`.
    pub fn panel_height(&self, name: &str, fallback: f64) -> f64 {
        self.panel_height.get(name).copied().filter(|h| h.is_finite() && *h > 0.0).unwrap_or(fallback)
    }

    /// Remembers a panel's height (rounded); `None` goes back to the default.
    pub fn set_panel_height(&mut self, name: &str, height: Option<f64>) {
        match height {
            Some(h) => {
                self.panel_height.insert(name.to_string(), h.round());
            }
            None => {
                self.panel_height.remove(name);
            }
        }
    }
}

/// Writes `text` to `path` through a temp file and a rename, creating the folder.
pub(crate) fn write_atomic(path: &Path, text: &str) -> Result<(), Msg> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).map_err(|e| {
            Msg::new("model.write_failed").with_str("path", dir.display()).with("reason", file_reason(&e))
        })?;
    }
    let tmp = path.with_extension("json.tmp");
    fs::write(&tmp, text)
        .map_err(|e| Msg::new("model.write_failed").with_str("path", tmp.display()).with("reason", file_reason(&e)))?;
    fs::rename(&tmp, path)
        .map_err(|e| Msg::new("model.replace_failed").with_str("path", path.display()).with("reason", file_reason(&e)))
}

/// Loads `settings.json` from the config directory; never fails.
pub fn load(config_dir: &Path) -> Loaded {
    let p = path(config_dir);
    let text = match fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Loaded { settings: Settings::default(), note: None }
        }
        Err(e) => {
            let note = Msg::new("model.read_failed").with_str("path", p.display()).with("reason", file_reason(&e));
            return Loaded { settings: Settings::default(), note: Some(note) };
        }
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(v) if v.is_object() => Loaded { settings: Settings::from_value(&v), note: None },
        other => {
            let why = other.err().map_or_else(|| Msg::new("model.not_json_object"), |e| Msg::text(e.to_string()));
            let bak = p.with_extension("json.bak");
            let note = match fs::copy(&p, &bak) {
                Ok(_) => Msg::new("model.corrupt")
                    .with_str("path", p.display())
                    .with("why", why)
                    .with_str("backup", bak.display()),
                Err(e) => Msg::new("model.corrupt_no_backup")
                    .with_str("path", p.display())
                    .with("why", why)
                    .with("reason", file_reason(&e)),
            };
            Loaded { settings: Settings::default(), note: Some(note) }
        }
    }
}

/// Saves `settings.json` (temp file, then rename).
pub fn save(config_dir: &Path, settings: &Settings) -> Result<(), Msg> {
    let mut text = serde_json::to_string_pretty(settings).map_err(|e| Msg::text(e.to_string()))?;
    text.push('\n');
    write_atomic(&path(config_dir), &text)
}
