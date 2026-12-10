//! Small helpers shared by the screens.

use eframe::egui::{TextStyle, Ui};
use worker_ui::widgets::text_width;

/// The width of a plain text button.
pub fn button_width(ui: &Ui, text: &str) -> f32 {
    text_width(ui, text, TextStyle::Button) + 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x
}

/// Shows a folder in the OS file manager (a toast's "open folder" button).
pub fn open_folder(folder: &std::path::Path) {
    let program = if cfg!(windows) { "explorer" } else { "xdg-open" };
    if let Err(e) = std::process::Command::new(program).arg(folder).spawn() {
        log::warn!("cannot open {}: {e}", folder.display());
    }
}
