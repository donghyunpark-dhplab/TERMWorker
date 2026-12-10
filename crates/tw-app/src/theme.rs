//! Colours and styles. The colours common to the Worker series, the four text sizes and the widget shape
//! come from `worker_ui::theme`; TermWorker gives it its accent, the series blue of SockWorker
//! (`SOCK_ACCENT`; the owner confirms it on screen in T7). The accent is for what is chosen, on or
//! selected only; green is for state only.

use eframe::egui::{Color32, Context, ThemePreference};
use worker_ui::theme::{Accent, ThemeColor};

const ACCENT_FILL_LIGHT: Color32 = Color32::from_rgb(0xDB, 0xEA, 0xFE);
const ACCENT_TEXT_LIGHT: Color32 = Color32::from_rgb(0x1D, 0x4E, 0xD8);
const ACCENT_HOVER_LIGHT: Color32 = Color32::from_rgb(0xBF, 0xDB, 0xFE);
const ACCENT_SOFT_LIGHT: Color32 = Color32::from_rgb(0xEF, 0xF6, 0xFF);
const ACCENT_FILL_DARK: Color32 = Color32::from_rgb(0x1E, 0x3A, 0x8A);
const ACCENT_TEXT_DARK: Color32 = Color32::from_rgb(0x93, 0xC5, 0xFD);
const ACCENT_HOVER_DARK: Color32 = Color32::from_rgb(0x1E, 0x40, 0xAF);
const ACCENT_SOFT_DARK: Color32 = Color32::from_rgb(0x17, 0x25, 0x54);

/// TermWorker's accent (the same values as SockWorker's), for `worker_ui::theme::apply`.
pub const TW_ACCENT: Accent = Accent {
    fill: ThemeColor::new(ACCENT_FILL_LIGHT, ACCENT_FILL_DARK),
    text: ThemeColor::new(ACCENT_TEXT_LIGHT, ACCENT_TEXT_DARK),
    hover: ThemeColor::new(ACCENT_HOVER_LIGHT, ACCENT_HOVER_DARK),
    soft: ThemeColor::new(ACCENT_SOFT_LIGHT, ACCENT_SOFT_DARK),
};

/// Follows the OS theme (a settings screen comes later).
pub fn apply(ctx: &Context) {
    worker_ui::theme::apply(ctx, ThemePreference::System, TW_ACCENT);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_accent_is_apart_from_state_green() {
        let d = worker_ui::test_support::accent_hue_distance(&TW_ACCENT).expect("not a grey");
        assert!((d - 72.2).abs() < 0.1, "{d}");
    }
}
