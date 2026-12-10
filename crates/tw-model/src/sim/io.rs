//! `.twsim` and exported `.js` file access: the `sim_file_*` commands of
//! `src-tauri/src/commands.rs` (lines 310-331) on `std::fs`.

use std::path::Path;

use crate::msg::{file_reason, Msg};

/// Only these extensions: `.twsim` may be read; `.twsim` and `.js` may be written.
pub fn sim_file_ok(path: &str, write: bool) -> Result<(), Msg> {
    let ext = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ext == "twsim" || (write && ext == "js") {
        Ok(())
    } else {
        Err(Msg::new("model.not_sim_file").with("path", path))
    }
}

pub fn sim_file_read(path: &str) -> Result<String, Msg> {
    sim_file_ok(path, false)?;
    std::fs::read_to_string(path)
        .map_err(|e| Msg::new("model.read_failed").with("path", path).with("reason", file_reason(&e)))
}

pub fn sim_file_write(path: &str, text: &str) -> Result<(), Msg> {
    sim_file_ok(path, true)?;
    std::fs::write(path, text)
        .map_err(|e| Msg::new("model.write_failed").with("path", path).with("reason", file_reason(&e)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sim_files_only() {
        assert!(sim_file_ok("/a/modem.twsim", false).is_ok());
        assert!(sim_file_ok("C:\\x\\M.TWSIM", true).is_ok());
        assert!(sim_file_ok("/a/modem.js", true).is_ok());
        assert!(sim_file_ok("/a/modem.js", false).is_err());
        assert!(sim_file_ok("/a/.ssh/id_rsa", false).is_err());
    }
}
