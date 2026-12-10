//! TermWorker 0.4.0: the egui app (replaces the Tauri/React app of 0.3.x).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod about;
mod app;
mod events;
mod files;
mod i18n;
mod icons;
mod netcfg;
mod script_host;
mod script_target;
mod settings_store;
mod store;
mod tab;
mod term;
#[cfg(test)]
mod testkit;
mod text;
mod tftp;
mod theme;
mod ui;
mod upload_run;
mod util;
mod xfer;

use eframe::egui;

/// The default and the least window size (0.3.2: 1200x760, minimum 720x420).
pub const WINDOW_SIZE: [f32; 2] = [1200.0, 760.0];
pub const WINDOW_MIN_SIZE: [f32; 2] = [720.0, 420.0];

/// The AppUserModelID of the 0.3.x installer shortcuts, so that a taskbar pin of 0.3.2 and the window of
/// 0.4.0 group as one icon. Must be set before the first window is created.
#[cfg(windows)]
fn set_app_user_model_id() {
    let id: Vec<u16> = "com.dhplab.termworker".encode_utf16().chain(Some(0)).collect();
    // SAFETY: `id` is a NUL-terminated UTF-16 string that outlives the call.
    unsafe {
        windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(id.as_ptr());
    }
}

fn main() -> eframe::Result {
    #[cfg(windows)]
    set_app_user_model_id();
    i18n::set_lang(i18n::chosen_lang());
    let mut viewport = egui::ViewportBuilder::default()
        .with_title(text::PRODUCT)
        // The Wayland app id and X11 WM class: the same as StartupWMClass of TermWorker.desktop.
        .with_app_id(about::LINUX_APP_ID)
        .with_inner_size(WINDOW_SIZE)
        .with_min_inner_size(WINDOW_MIN_SIZE);
    if let Some(icon) = about::window_icon() {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native(
        text::PRODUCT,
        options,
        Box::new(|cc| {
            let report = icons::install_fonts(&cc.egui_ctx);
            for w in &report.warnings {
                log::warn!("{w}");
            }
            theme::apply(&cc.egui_ctx);
            Ok(Box::new(app::App::new(&cc.egui_ctx, store::config_dir())))
        }),
    )
}
