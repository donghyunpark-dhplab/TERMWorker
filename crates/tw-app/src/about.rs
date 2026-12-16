//! The About window (G-12) and the app icon. The window is `worker_ui::about::About` as in the other
//! products: app icon, version, tagline, the company logo for the theme, then the 0.3.2 content (the
//! feature lines, the note, licence, copyright, website, support e-mail) and the third-party licences row
//! (G-33), which opens `THIRD-PARTY-NOTICES.txt` shipped with the program.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Context, IconData, Id, RichText, TextureHandle, TextureOptions, Ui};
use worker_ui::about::{self, About, AboutTexts};
use worker_ui::dialog::PlainDialogResponse;
use worker_ui::theme::palette_of;
use worker_ui::widgets::FactsGrid;

use crate::i18n::{t, tf};

const LICENSE: &str = "MIT OR Apache-2.0";
const COPYRIGHT: &str = "\u{a9} 2026 DHPLab Consulting";
const WEBSITE: &str = "dhplab.com";
const SUPPORT_EMAIL: &str = "donghyun.park@dhplab.com";
/// The third-party notices shipped with the program.
pub const NOTICES_FILE: &str = "THIRD-PARTY-NOTICES.txt";
/// The window class on Linux: `StartupWMClass` of `TermWorker.desktop` and the icon name (0.3.2 deb).
pub const LINUX_APP_ID: &str = "termworker";
/// Width of the content of the window.
const ABOUT_W: f32 = 480.0;

/// The icon of 0.3.2 as delivered: 512 px for the window, 128 px for the About window, 32 px beside the name.
const WINDOW_ICON_PNG: &[u8] = include_bytes!("../assets/app-icon/termworker-icon-512.png");
const ABOUT_ICON_PNG: &[u8] = include_bytes!("../assets/app-icon/termworker-icon-128.png");
const BRAND_ICON_PNG: &[u8] = include_bytes!("../assets/app-icon/termworker-icon-32.png");

const NAMES: [&str; 5] = ["about.license", "about.copyright", "about.website", "about.support", "about.third_party"];

/// The window icon; `None` (logged) when the embedded PNG cannot be decoded (eframe then draws its own).
pub fn window_icon() -> Option<IconData> {
    match eframe::icon_data::from_png_bytes(WINDOW_ICON_PNG) {
        Ok(icon) => Some(icon),
        Err(e) => {
            log::warn!("cannot decode the embedded app icon: {e}");
            None
        }
    }
}

/// The small icon beside the name in the sidebar, loaded once per context.
pub fn brand_texture(ctx: &Context) -> Option<TextureHandle> {
    let id = Id::unique("termworker_brand_icon");
    if let Some(cached) = ctx.data(|d| d.get_temp::<Option<TextureHandle>>(id)) {
        return cached;
    }
    let texture = match eframe::icon_data::from_png_bytes(BRAND_ICON_PNG) {
        Ok(icon) => {
            let image =
                egui::ColorImage::from_rgba_unmultiplied([icon.width as usize, icon.height as usize], &icon.rgba);
            Some(ctx.load_texture("brand_icon", image, TextureOptions::LINEAR))
        }
        Err(e) => {
            log::warn!("cannot decode the embedded 32 px icon: {e}");
            None
        }
    };
    ctx.data_mut(|d| d.insert_temp(id, texture.clone()));
    texture
}

fn open_id() -> Id {
    Id::unique("termworker_about_open")
}

/// Opens the window (from the sidebar's name or the welcome screen's link).
pub fn open(ctx: &Context) {
    ctx.data_mut(|d| d.insert_temp(open_id(), true));
}

pub fn is_open(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(open_id())).unwrap_or(false)
}

/// Where the notices file may be, for a program in `exe_dir`, in every shipped layout: next to the program
/// (the Windows installer and the zip), `usr/lib/TermWorker` (the deb installs it there and the AppImage copies it
/// into the same place of its AppDir, so `../lib/TermWorker` of `usr/bin` covers both), the AppDir given by
/// `$APPDIR`, and the doc folder of the shared lookup.
pub fn notices_candidates(exe_dir: &Path) -> Vec<PathBuf> {
    let mut v = about::notices_candidates(exe_dir, NOTICES_FILE, "termworker");
    if cfg!(target_os = "linux") {
        v.push(exe_dir.join("../lib/TermWorker").join(NOTICES_FILE));
        if let Some(appdir) = std::env::var_os("APPDIR").filter(|a| !a.is_empty()) {
            v.push(PathBuf::from(appdir).join("usr/lib/TermWorker").join(NOTICES_FILE));
        }
        v.push(PathBuf::from("/usr/lib/TermWorker").join(NOTICES_FILE));
        v.push(PathBuf::from("/usr/share/doc/term-worker").join(NOTICES_FILE));
    }
    v
}

/// The result of looking for the notices file.
#[derive(Clone, Debug, PartialEq)]
pub enum Notices {
    Found(PathBuf),
    /// Every place that was looked at.
    Missing(Vec<PathBuf>),
}

/// Looks through `candidates`; the first existing file wins.
pub fn find_notices(candidates: Vec<PathBuf>) -> Notices {
    match candidates.iter().find(|p| p.is_file()) {
        Some(p) => Notices::Found(p.clone()),
        None => Notices::Missing(candidates),
    }
}

/// The notices file, looked up once (not every frame).
fn notices() -> &'static Notices {
    static NOTICES: std::sync::OnceLock<Notices> = std::sync::OnceLock::new();
    NOTICES.get_or_init(|| match std::env::current_exe() {
        Ok(exe) => find_notices(notices_candidates(exe.parent().unwrap_or(Path::new("")))),
        Err(_) => Notices::Missing(Vec::new()),
    })
}

/// What the window drew, in screen coordinates (for the tests).
#[derive(Default)]
pub struct Drawn {
    /// The rect of every row (name column to value column) and of the features block.
    pub rows: Vec<egui::Rect>,
    /// The [Open] button.
    pub button: Option<egui::Rect>,
    /// The bottom of the content of the body (its scrolling content, margin included).
    pub content_bottom: f32,
}

/// Space under the last row, inside the scrolling body.
const BOTTOM_MARGIN: f32 = 12.0;

/// Draws the window while it is open. Called every frame so that the window forgets its place when it closes.
pub fn show(ctx: &Context) {
    draw(ctx, notices(), &mut Drawn::default());
}

fn draw(ctx: &Context, found: &Notices, drawn: &mut Drawn) -> Option<PlainDialogResponse<()>> {
    let mut open = ctx.data(|d| d.get_temp::<bool>(open_id())).unwrap_or(false);
    let version = tf("about.version", &[("version", env!("CARGO_PKG_VERSION"))]);
    let texts = AboutTexts {
        title: t("about.title"),
        version: &version,
        description: t("about.tagline"),
        close: t("common.btn_close"),
    };
    let names: Vec<&str> = NAMES.iter().map(|k| t(k)).collect();
    let resp = About::new("termworker_about", texts, ABOUT_W).app_icon(ABOUT_ICON_PNG).show(
        ctx,
        &mut open,
        &names,
        |ui, grid| {
            // The scroll bar of a scrolling body takes room from the content: keep the rows inside what is left.
            let value_width = (ui.available_width() - grid.name_width - ui.spacing().item_spacing.x).floor();
            let grid = &FactsGrid::new(grid.name_width, value_width.min(grid.value_width));
            let top = ui.cursor().min.y;
            features(ui);
            drawn.rows.push(egui::Rect::from_min_max(
                egui::pos2(ui.min_rect().left(), top),
                egui::pos2(ui.min_rect().right(), ui.cursor().min.y),
            ));
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(t("about.note")).weak()).wrap());
            ui.add_space(8.0);
            for (name, value) in [
                (t("about.license"), LICENSE),
                (t("about.copyright"), COPYRIGHT),
                (t("about.website"), WEBSITE),
                (t("about.support"), SUPPORT_EMAIL),
            ] {
                let row = grid.text_row(ui, name, value);
                drawn.rows.push(row.name.rect.union(row.value));
            }
            notices_row(ui, grid, found, drawn);
            ui.add_space(BOTTOM_MARGIN);
            drawn.content_bottom = ui.min_rect().bottom();
        },
    );
    ctx.data_mut(|d| d.insert_temp(open_id(), open));
    resp.map(|r| PlainDialogResponse { inner: (), ..r })
}

/// The row of the third-party licences: the file name and [Open]. When the file was not found the button stays,
/// greyed out, and the places that were looked at are written under it in the error colour (COL-1).
fn notices_row(ui: &mut Ui, grid: &FactsGrid, found: &Notices, drawn: &mut Drawn) {
    let row = grid.row(ui, t("about.third_party"), |ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(NOTICES_FILE).strong());
            let path = match found {
                Notices::Found(p) => Some(p),
                Notices::Missing(_) => None,
            };
            let resp = ui
                .add_enabled(
                    path.is_some(),
                    egui::Button::new(worker_ui::widgets::button_text(ui, t("about.btn_open_file"))),
                )
                .on_disabled_hover_text(t("about.notices_missing_tip"));
            drawn.button = Some(resp.rect);
            if let Some(p) = path.filter(|_| resp.clicked()) {
                // Opening can fail (no program for .txt); there is nowhere else to show it.
                if let Err(e) = about::open_file(p) {
                    log::warn!("cannot open {}: {e}", p.display());
                }
            }
        });
        if let Notices::Missing(places) = found {
            let color = palette_of(ui).error_text;
            ui.add(egui::Label::new(RichText::new(t("about.notices_not_found")).color(color)).wrap());
            for p in places {
                ui.add(egui::Label::new(RichText::new(p.display().to_string()).color(color).small()).wrap());
            }
        }
    });
    drawn.rows.push(row.name.rect.union(row.value));
}

fn features(ui: &mut Ui) {
    for (title, text) in FEATURES {
        ui.add_space(4.0);
        ui.label(RichText::new(t(title)).strong());
        ui.add(egui::Label::new(RichText::new(t(text)).weak()).wrap());
    }
}

const FEATURES: [(&str, &str); 6] = [
    ("about.f1_title", "about.f1_text"),
    ("about.f2_title", "about.f2_text"),
    ("about.f3_title", "about.f3_text"),
    ("about.f4_title", "about.f4_text"),
    ("about.f5_title", "about.f5_text"),
    ("about.f6_title", "about.f6_text"),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{self, Lang};
    use eframe::egui::{Event, Modifiers, Pos2, Rect};

    /// Every key used through a table exists in both languages.
    #[test]
    fn every_about_key_exists() {
        for lang in [Lang::Ko, Lang::En] {
            let _l = i18n::test_lang(lang);
            for k in NAMES.iter().chain(FEATURES.iter().flat_map(|(a, b)| [a, b])) {
                assert_ne!(t(k), *k, "{k}");
            }
            for k in ["about.title", "about.tagline", "about.note", "about.btn_open", "about.open_tip"] {
                assert_ne!(t(k), k);
            }
        }
    }

    #[test]
    fn icons_decode() {
        assert!(window_icon().is_some());
        let ctx = Context::default();
        assert!(brand_texture(&ctx).is_some());
    }

    #[test]
    fn notices_are_looked_up_next_to_the_program() {
        let c = notices_candidates(Path::new("C:/Program Files/TermWorker"));
        assert_eq!(c[0], Path::new("C:/Program Files/TermWorker").join(NOTICES_FILE));
    }

    #[test]
    fn the_window_opens_and_draws_in_both_languages() {
        for lang in [Lang::Ko, Lang::En] {
            let _l = i18n::test_lang(lang);
            let ctx = Context::default();
            crate::theme::apply(&ctx);
            assert!(!is_open(&ctx));
            open(&ctx);
            assert!(is_open(&ctx));
            let mut out = ctx.run_ui(Default::default(), |ui| show(ui.ctx()));
            out.textures_delta.clear();
            assert!(is_open(&ctx));
        }
    }

    /// The window of `size` open in a settled state: what it drew and its response.
    fn settled(
        lang: Lang,
        size: egui::Vec2,
        found: &Notices,
    ) -> (Context, Drawn, PlainDialogResponse<()>, egui::FullOutput) {
        let _l = i18n::test_lang(lang);
        let ctx = crate::testkit::ctx();
        open(&ctx);
        let mut last = None;
        for _ in 0..4 {
            let mut drawn = Drawn::default();
            let mut resp = None;
            let out = crate::testkit::frame(&ctx, size, Vec::new(), |ui| resp = draw(ui.ctx(), found, &mut drawn));
            last = Some((drawn, resp.expect("open"), out));
        }
        let (drawn, resp, out) = last.unwrap();
        (ctx, drawn, resp, out)
    }

    fn missing() -> Notices {
        Notices::Missing(vec![
            PathBuf::from("C:/x/THIRD-PARTY-NOTICES.txt"),
            PathBuf::from("/usr/lib/TermWorker/THIRD-PARTY-NOTICES.txt"),
        ])
    }

    /// At the smallest window and at a large one: the dialog is on the screen, the rows are as wide as the body,
    /// the body scrolls when it has to, and [Open] keeps a margin under it (inside the scrolling content, and,
    /// scrolled to the end, inside the visible body too).
    #[test]
    fn nothing_is_clipped_at_the_smallest_and_a_large_window() {
        for lang in [Lang::En, Lang::Ko] {
            for (w, h) in [(720.0, 420.0), (1200.0, 760.0)] {
                for found in [Notices::Found(PathBuf::from("THIRD-PARTY-NOTICES.txt")), missing()] {
                    let size = egui::vec2(w, h);
                    let screen = Rect::from_min_size(Pos2::ZERO, size);
                    let (ctx, drawn, resp, _) = settled(lang, size, &found);
                    let what = format!("{lang:?} {w}x{h} {found:?}");
                    assert!(screen.expand(0.5).contains_rect(resp.window), "{what}: window {:?}", resp.window);
                    assert!(resp.window.contains_rect(resp.body), "{what}: body {:?}", resp.body);
                    if (w, h) == (720.0, 420.0) {
                        assert!(resp.scrolls, "{what}: the body must scroll");
                    }
                    let button = drawn.button.expect("the button is always drawn");
                    for r in drawn.rows.iter().chain([&button]) {
                        assert!(
                            r.left() >= resp.body.left() - 0.5 && r.right() <= resp.body.right() + 0.5,
                            "{what}: {r:?} / {:?}",
                            resp.body
                        );
                    }
                    assert!(
                        button.bottom() + BOTTOM_MARGIN <= drawn.content_bottom + 0.5,
                        "{what}: no margin under [Open]"
                    );
                    if !resp.scrolls {
                        for r in drawn.rows.iter().chain([&button]) {
                            assert!(resp.body.expand(0.5).contains_rect(*r), "{what}: {r:?} / {:?}", resp.body);
                        }
                        assert!(
                            button.bottom() + BOTTOM_MARGIN <= resp.body.bottom() + 0.5,
                            "{what}: [Open] on the edge"
                        );
                    } else {
                        // Scrolled to the end: the last row and the margin under it are in view.
                        let _l = i18n::test_lang(lang);
                        let at = resp.body.center();
                        for _ in 0..6 {
                            let events = vec![
                                Event::PointerMoved(at),
                                Event::MouseWheel {
                                    unit: egui::MouseWheelUnit::Point,
                                    delta: egui::vec2(0.0, -3000.0),
                                    modifiers: Modifiers::NONE,
                                    phase: egui::TouchPhase::Move,
                                    source: egui::MouseWheelSource::Wheel,
                                },
                            ];
                            let mut d = Drawn::default();
                            crate::testkit::frame(&ctx, size, events, |ui| {
                                draw(ui.ctx(), &found, &mut d);
                            });
                        }
                        let mut d = Drawn::default();
                        let mut r = None;
                        crate::testkit::frame(&ctx, size, Vec::new(), |ui| r = draw(ui.ctx(), &found, &mut d));
                        let body = r.unwrap().body;
                        let b = d.button.unwrap();
                        assert!(
                            b.bottom() + BOTTOM_MARGIN <= body.bottom() + 0.5,
                            "{what}: scrolled, [Open] {b:?} / body {body:?}"
                        );
                        assert!(b.top() >= body.top() - 0.5, "{what}: scrolled, [Open] {b:?} / body {body:?}");
                    }
                }
            }
        }
    }

    /// A missing notices file: the button is still there (greyed out) and every place looked at is written in the
    /// error colour; a found file shows neither.
    #[test]
    fn a_missing_notices_file_shows_where_it_was_looked_for() {
        for lang in [Lang::En, Lang::Ko] {
            let size = egui::vec2(1200.0, 1400.0);
            let (_, drawn, _, out) = settled(lang, size, &missing());
            assert!(drawn.button.is_some());
            let _l = i18n::test_lang(lang);
            let err = worker_ui::theme::ERROR_TEXT_LIGHT;
            let dark_err = worker_ui::theme::ERROR_TEXT_DARK;
            let red: Vec<String> = out
                .shapes
                .iter()
                .filter_map(|c| match &c.shape {
                    egui::Shape::Text(t)
                        if t.galley
                            .job
                            .sections
                            .iter()
                            .any(|s| s.format.color == err || s.format.color == dark_err) =>
                    {
                        Some(t.galley.text().to_string())
                    }
                    _ => None,
                })
                .collect();
            assert!(red.iter().any(|s| s.contains(t("about.notices_not_found"))), "{lang:?}: {red:?}");
            for p in ["C:/x/THIRD-PARTY-NOTICES.txt", "/usr/lib/TermWorker/THIRD-PARTY-NOTICES.txt"] {
                assert!(red.iter().any(|s| s.contains(p)), "{lang:?}: {p} in {red:?}");
            }
            let nodes = crate::testkit::nodes(&out);
            let open_btn =
                nodes.iter().find(|n| n.1.as_deref() == Some(t("about.btn_open_file"))).expect("the [Open] button");
            assert!(open_btn.3, "disabled when the file is missing");

            let found = Notices::Found(PathBuf::from("THIRD-PARTY-NOTICES.txt"));
            let (_, _, _, out) = settled(lang, size, &found);
            let _l = i18n::test_lang(lang);
            assert!(!crate::testkit::has_text(&out, t("about.notices_not_found")));
            let nodes = crate::testkit::nodes(&out);
            let open_btn =
                nodes.iter().find(|n| n.1.as_deref() == Some(t("about.btn_open_file"))).expect("the [Open] button");
            assert!(!open_btn.3);
        }
    }

    /// Every shipped layout is looked at: next to the program (Windows install, zip) and, on Linux, the deb's and
    /// the AppImage's `usr/lib/TermWorker`; the first existing file is taken.
    #[test]
    fn every_shipped_layout_is_looked_at() {
        let dir = std::env::temp_dir().join(format!("tw-notices-{}", std::process::id()));
        let bin = dir.join("usr/bin");
        std::fs::create_dir_all(&bin).unwrap();
        let c = notices_candidates(&bin);
        assert_eq!(c[0], bin.join(NOTICES_FILE));
        if cfg!(target_os = "linux") {
            assert!(c.contains(&bin.join("../lib/TermWorker").join(NOTICES_FILE)));
            assert!(c.contains(&PathBuf::from("/usr/lib/TermWorker").join(NOTICES_FILE)));
        }
        // The lookup itself, on the places under the test's folder only: the system's own
        // /usr/lib/TermWorker exists wherever the .deb is installed.
        let local = |c: Vec<PathBuf>| -> Vec<PathBuf> { c.into_iter().filter(|p| p.starts_with(&dir)).collect() };
        let c = local(c);
        assert_eq!(find_notices(c.clone()), Notices::Missing(c.clone()));
        let lib = dir.join("usr/lib/TermWorker");
        std::fs::create_dir_all(&lib).unwrap();
        std::fs::write(lib.join(NOTICES_FILE), "x").unwrap();
        if cfg!(target_os = "linux") {
            assert_eq!(find_notices(c), Notices::Found(bin.join("../lib/TermWorker").join(NOTICES_FILE)));
        }
        std::fs::write(bin.join(NOTICES_FILE), "x").unwrap();
        assert_eq!(find_notices(local(notices_candidates(&bin))), Notices::Found(bin.join(NOTICES_FILE)));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
