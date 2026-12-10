//! TermWorker's lucide icons: the subset font `assets/lucide-subset.ttf` and its table `lucide.gen.rs`
//! (`tools/gen-icon-font.mjs`). The icons the parts of `worker_ui` already have (chevrons, x, copy,
//! folder-open ...) come from `worker_ui::icons::Icon`.

use eframe::egui;
use tw_model::profiles::ConnectionKind;
use worker_ui::fonts::FontReport;
use worker_ui::icons::IconGlyph;

#[path = "lucide.gen.rs"]
#[rustfmt::skip]
// The generated table has helpers (`ALL`, `lucide_name`) that the screens do not call.
#[allow(dead_code)]
mod lucide;

pub use lucide::Icon;

/// Lets the parts of `worker_ui` (buttons, tabs, toolbars) draw the product's icons too.
impl IconGlyph for Icon {
    fn glyph(self) -> char {
        self.char()
    }
}

/// The icons only TermWorker draws.
const PRODUCT_ICONS_TTF: &[u8] = include_bytes!("../assets/lucide-subset.ttf");

/// The OS fonts and the lucide subsets, into `ctx`.
pub fn install_fonts(ctx: &egui::Context) -> FontReport {
    let report = worker_ui::fonts::install(ctx, Some(PRODUCT_ICONS_TTF));
    add_symbol_fallback(ctx);
    report
}

/// Symbols the monospace and Korean fonts lack (✓ ✗ ★ arrows), as the last terminal fallback:
/// Segoe UI Symbol on Windows, DejaVu Sans on Linux. Missing file: nothing added.
fn add_symbol_fallback(ctx: &egui::Context) {
    use egui::epaint::text::{FontInsert, FontPriority, InsertFontFamily};
    let path = if cfg!(windows) {
        std::env::var_os("WINDIR").map(|w| std::path::Path::new(&w).join("Fonts").join("seguisym.ttf"))
    } else {
        Some(std::path::PathBuf::from("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"))
    };
    let Some(bytes) = path.and_then(|p| std::fs::read(p).ok()) else { return };
    ctx.add_font(FontInsert::new(
        "symbol-fallback",
        egui::FontData::from_owned(bytes),
        vec![InsertFontFamily { family: egui::FontFamily::Monospace, priority: FontPriority::Lowest }],
    ));
}

/// The icon of a connection kind (BRAND "Product UI icons": a plug-like glyph per transport).
pub fn kind_icon(kind: ConnectionKind) -> Icon {
    match kind {
        ConnectionKind::Serial => Icon::Usb,
        ConnectionKind::Ssh => Icon::Terminal,
        ConnectionKind::Telnet => Icon::Network,
        ConnectionKind::Raw => Icon::Plug,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The product's subset comes from the same lucide package as the crate's (codepoints agree).
    #[test]
    fn the_subset_comes_from_the_crates_lucide_package() {
        worker_ui::test_support::assert_same_lucide_source(include_str!("lucide.gen.rs"));
    }

    #[test]
    fn installed_fonts_lay_out_korean_text() {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        let mut width = 0.0;
        worker_ui::test_support::run_frame(&ctx, |ui| {
            width = ui.label("TermWorker \u{c138}\u{c158}").rect.width();
        });
        assert!(width > 10.0, "{width}");
    }
}
