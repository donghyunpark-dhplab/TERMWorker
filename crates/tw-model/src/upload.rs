//! "Upload to board" settings of an SSH session (0.4.0, new; no TS source).
//!
//! CONTRACT (T5): the app and tw-core use these types as they are. Field changes only with the
//! main session's OK. Stored inside the SSH connection of sessions.json; every field has a serde
//! default so files without it (0.3.2) still load.

use serde::{Deserialize, Serialize};

/// One command run on the board in its own exec channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadStep {
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub command: String,
    /// A failure of this step does not stop the run.
    #[serde(default)]
    pub continue_on_fail: bool,
}

impl Default for UploadStep {
    fn default() -> Self {
        UploadStep { enabled: true, command: String::new(), continue_on_fail: false }
    }
}

/// What [Upload to board] does for one session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadConfig {
    /// PC files, one per entry: a path or a wildcard (the newest match by modification time).
    #[serde(default)]
    pub files: Vec<String>,
    /// Board folder the files go to.
    #[serde(default = "tmp")]
    pub remote_dir: String,
    /// Steps before the copy, in order.
    #[serde(default)]
    pub before: Vec<UploadStep>,
    /// Steps after the copy, in order. `{file}` / `{files}` are replaced (see tw-core upload).
    #[serde(default)]
    pub after: Vec<UploadStep>,
}

impl Default for UploadConfig {
    fn default() -> Self {
        UploadConfig { files: Vec::new(), remote_dir: tmp(), before: Vec::new(), after: Vec::new() }
    }
}

impl UploadConfig {
    /// Nothing set up yet: the button opens the settings instead of running.
    pub fn is_empty(&self) -> bool {
        self.files.iter().all(|f| f.trim().is_empty())
            && self.before.iter().all(|s| s.command.trim().is_empty())
            && self.after.iter().all(|s| s.command.trim().is_empty())
    }
}

fn yes() -> bool {
    true
}

fn tmp() -> String {
    "/tmp".to_string()
}
