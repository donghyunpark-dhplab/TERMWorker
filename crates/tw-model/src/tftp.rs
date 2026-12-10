//! The TFTP panel's saved settings: the store part of `src/lib/tftp.ts`
//! (lines 46-70, `termworker.tftp` in localStorage), now a section of
//! `settings.json`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const DEFAULT_PORT: u16 = 69;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TftpSettings {
    /// The served folder; empty until chosen (the UI then fills the default folder).
    pub folder: String,
    pub port: u16,
    pub allow_upload: bool,
}

impl Default for TftpSettings {
    fn default() -> Self {
        TftpSettings { folder: String::new(), port: DEFAULT_PORT, allow_upload: false }
    }
}

impl TftpSettings {
    /// `loadSettings()` of the TS: a field of the wrong type or a port outside
    /// 1-65535 takes its default.
    pub fn from_value(v: &Value) -> TftpSettings {
        let port =
            v.get("port").and_then(Value::as_u64).filter(|p| (1..65536).contains(p)).map_or(DEFAULT_PORT, |p| p as u16);
        TftpSettings {
            folder: v.get("folder").and_then(Value::as_str).unwrap_or("").to_string(),
            port,
            allow_upload: v.get("allowUpload") == Some(&Value::Bool(true)),
        }
    }
}
