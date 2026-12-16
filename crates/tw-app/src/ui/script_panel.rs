//! Scripts on the screen (0.3.2 `ScriptMenu` and `ScriptPanel`): the Script menu of the status bar (run a
//! file, the last 8 files, what runs and a Stop for each, show or hide the output) and the output panel
//! docked above the status bar: the running scripts with their status, the lines coloured by stream, Stop,
//! Clear. The panel's top edge is dragged to change its height; the height is remembered
//! (`settings.json`, `panelHeight.scriptOutput`).

use eframe::egui::{
    self, text::LayoutJob, Align, Color32, Layout, Rect, RichText, TextFormat, TextStyle, TextWrapMode, Ui,
};
use worker_ui::icons::{Icon as WIcon, ICON_SMALL};
use worker_ui::widgets::{icon_only_button, paint_dot, state_color, text_width, StateColor};

use crate::i18n::{t, tf};
use crate::script_host::{base_name, short_path, ScriptHost, Stream};
use crate::ui::status_bar::StatusAction;
use crate::xfer::TERMINAL_MIN_HEIGHT;

/// The panel's height at first.
pub const OUTPUT_HEIGHT: f32 = 190.0;
/// The panel is never lower than this: the header and a few lines.
pub const OUTPUT_MIN: f32 = 80.0;
/// Path text in the menu keeps this many characters (its end).
const PATH_CHARS: usize = 40;
/// A file name in the menu keeps this many characters.
const NAME_CHARS: usize = 28;

/// What the user chose in the Script menu or the panel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScriptAction {
    /// "Run script…": a file is asked for.
    Pick,
    /// A file of the recent list.
    Run(String),
    /// Take a file off the recent list.
    Forget(String),
    Stop(u64),
    /// Show or hide the output panel.
    TogglePanel,
    Clear,
}

/// What the button and its menu show.
#[derive(Debug, Clone)]
pub struct MenuState {
    /// The button's text: "Script", or the running script with its status.
    pub chip: String,
    pub tip: String,
    pub running: bool,
    /// The running scripts: (run, name).
    pub runs: Vec<(u64, String)>,
    pub recent: Vec<String>,
    /// The title of the tab a script is run from; none: the script opens its own sessions.
    pub tab_title: Option<String>,
    pub panel_open: bool,
}

impl Default for MenuState {
    /// Nothing runs, no recent files, no tab.
    fn default() -> Self {
        MenuState::of(&ScriptHost::default(), Vec::new(), None)
    }
}

impl MenuState {
    pub fn of(host: &ScriptHost, recent: Vec<String>, tab_title: Option<String>) -> MenuState {
        MenuState {
            chip: host.chip(),
            tip: host.running_tip().unwrap_or_else(|| t("script.tip").to_string()),
            running: !host.running().is_empty(),
            runs: host.running().iter().map(|r| (r.run, r.name.clone())).collect(),
            recent,
            tab_title,
            panel_open: host.panel_open,
        }
    }
}

// ------------------------------------------------------------------ the status bar

/// The width of the button in the bar.
pub fn button_width(ui: &Ui, m: &MenuState) -> f32 {
    text_width(ui, &m.chip, TextStyle::Button) + 2.0 * ui.spacing().button_padding.x + 12.0
}

/// The Script button with its menu.
pub fn menu(ui: &mut Ui, m: &MenuState, actions: &mut Vec<StatusAction>) {
    let label = if m.running {
        worker_ui::widgets::button_text(ui, &m.chip).color(state_color(StateColor::Green))
    } else {
        worker_ui::widgets::button_text(ui, &m.chip)
    };
    ui.menu_button(label, |ui| menu_body(ui, m, actions)).response.on_hover_text(&m.tip);
}

/// The entries of the Script menu (also a submenu of More when the bar is narrow).
pub fn menu_body(ui: &mut Ui, m: &MenuState, actions: &mut Vec<StatusAction>) {
    worker_ui::widgets::menu_items(ui);
    {
        let hint = match &m.tab_title {
            Some(tab) => tf("script.run_hint_tab", &[("tab", tab)]),
            None => t("script.run_hint_none").to_string(),
        };
        // The menu is as wide as its longest line (a menu has no width of its own, and a right-to-left row
        // would take all the room there is).
        let width = menu_width(ui, m, &hint);
        ui.set_min_width(width);
        ui.set_max_width(width);
        let full = ui.available_width();
        if item(ui, t("script.menu_run"), &hint, None, full).clicked() {
            actions.push(StatusAction::Script(ScriptAction::Pick));
            ui.close();
        }
        if !m.recent.is_empty() {
            ui.separator();
            ui.label(RichText::new(t("script.recent")).small().weak());
            for path in &m.recent {
                let hint = short_path(path, PATH_CHARS);
                let mut forget = false;
                ui.horizontal(|ui| {
                    // The file on the left like the Run line, the forget button after it.
                    let room =
                        (full - crate::util::icon_button_side(ui, ICON_SMALL) - ui.spacing().item_spacing.x).max(0.0);
                    let r = item(ui, &shown_name(path), &hint, Some(path), room);
                    if r.clicked() {
                        actions.push(StatusAction::Script(ScriptAction::Run(path.clone())));
                        ui.close();
                    }
                    forget = icon_only_button(ui, WIcon::X, ICON_SMALL, t("script.forget_tip")).clicked();
                });
                if forget {
                    actions.push(StatusAction::Script(ScriptAction::Forget(path.clone())));
                }
            }
        }
        if !m.runs.is_empty() {
            ui.separator();
            ui.label(RichText::new(t("script.running")).small().weak());
            for (run, name) in &m.runs {
                if worker_ui::widgets::button(ui, tf("script.stop_item", &[("name", name)])).clicked() {
                    actions.push(StatusAction::Script(ScriptAction::Stop(*run)));
                    ui.close();
                }
            }
        }
        ui.separator();
        if worker_ui::widgets::button(ui, t(if m.panel_open { "script.hide_output" } else { "script.show_output" }))
            .clicked()
        {
            actions.push(StatusAction::Script(ScriptAction::TogglePanel));
            ui.close();
        }
    }
}

/// The widest the menu gets: a longer hint wraps.
const MENU_MAX: f32 = 320.0;

/// The width of the Script menu: its longest line (name, hint, recent file with its forget button, Stop
/// line) and the padding, at least as wide as the shortest useful line and at most [`MENU_MAX`].
pub fn menu_width(ui: &Ui, m: &MenuState, run_hint: &str) -> f32 {
    let pad = 2.0 * ui.spacing().button_padding.x;
    let name = |s: &str| text_width(ui, s, TextStyle::Button) + pad;
    let small = |s: &str| text_width(ui, s, TextStyle::Small) + pad;
    let mut w = name(t("script.menu_run")).max(small(run_hint));
    let forget = crate::util::icon_button_side(ui, ICON_SMALL) + ui.spacing().item_spacing.x;
    for path in &m.recent {
        w = w.max(name(&shown_name(path)).max(small(&short_path(path, PATH_CHARS))) + forget);
    }
    for (_, run_name) in &m.runs {
        w = w.max(name(&tf("script.stop_item", &[("name", run_name)])));
    }
    w = w.max(name(t("script.hide_output"))).max(name(t("script.show_output"))).max(small(t("script.recent")));
    w.clamp(160.0, MENU_MAX)
}

/// A menu line of two rows: the name, and a hint small and weak under it.
fn item(ui: &mut Ui, name: &str, hint: &str, tip: Option<&str>, width: f32) -> egui::Response {
    let style = ui.style().clone();
    let mut job = LayoutJob::default();
    job.wrap.max_width = width.min(MENU_MAX);
    job.append(
        name,
        0.0,
        TextFormat {
            font_id: TextStyle::Button.resolve(&style),
            color: style.visuals.text_color(),
            ..Default::default()
        },
    );
    job.append(
        &format!("\n{hint}"),
        0.0,
        TextFormat {
            font_id: TextStyle::Small.resolve(&style),
            color: style.visuals.weak_text_color(),
            ..Default::default()
        },
    );
    let r = ui.add(egui::Button::new(job).frame(false).min_size(egui::vec2(width, 0.0)));
    match tip {
        Some(tip) => r.on_hover_text(tip),
        None => r,
    }
}

// ------------------------------------------------------------------ the panel

/// What `dock` drew.
#[derive(Debug, Clone)]
pub struct DockOut {
    pub actions: Vec<ScriptAction>,
    pub rect: Rect,
    /// The height to remember (the user let go of the top edge).
    pub save_height: Option<f32>,
}

/// Draws the output panel above the status bar when it is open. Call it before the panels that fill the
/// rest of the window.
pub fn dock(ui: &mut Ui, host: &mut ScriptHost, saved_height: Option<f32>, blocked: bool) -> DockOut {
    let mut out = DockOut { actions: Vec::new(), rect: Rect::NOTHING, save_height: None };
    if !host.panel_open {
        return out;
    }
    let height = ui.available_height();
    let max = (height - TERMINAL_MIN_HEIGHT).max(OUTPUT_MIN);
    let default = saved_height.unwrap_or(OUTPUT_HEIGHT).clamp(OUTPUT_MIN, max);
    let shown = egui::Panel::bottom("script_panel")
        .resizable(true)
        .size_range(OUTPUT_MIN..=max)
        .default_size(default)
        .show(ui, |ui| {
            if blocked {
                ui.disable();
            }
            content(ui, host, &mut out.actions)
        });
    out.rect = shown.response.rect;
    out.save_height = height_to_save(ui, out.rect, host);
    out
}

/// A drag that began on the panel's top edge ends: the new height is to be remembered.
fn height_to_save(ui: &Ui, rect: Rect, host: &mut ScriptHost) -> Option<f32> {
    let (pressed, released, origin) =
        ui.input(|i| (i.pointer.any_pressed(), i.pointer.any_released(), i.pointer.press_origin()));
    if pressed && origin.is_some_and(|p| (p.y - rect.top()).abs() <= 8.0 && rect.x_range().contains(p.x)) {
        host.resizing = true;
    }
    if released && std::mem::take(&mut host.resizing) {
        let h = rect.height().round();
        if host.saved_height != Some(h) {
            host.saved_height = Some(h);
            return Some(h);
        }
    }
    None
}

fn line_color(ui: &Ui, stream: Stream) -> Color32 {
    match stream {
        Stream::Out => ui.visuals().text_color(),
        Stream::Err | Stream::Fail => state_color(StateColor::Red),
        Stream::Info => ui.visuals().weak_text_color(),
        Stream::Pass => state_color(StateColor::Green),
    }
}

fn content(ui: &mut Ui, host: &ScriptHost, actions: &mut Vec<ScriptAction>) {
    // The panel is as high as it was given, not as high as its lines.
    ui.set_min_height(ui.available_height());
    ui.horizontal(|ui| {
        ui.label(RichText::new(t("script.panel_title")).strong());
        for r in host.running() {
            ui.add_space(6.0);
            paint_dot(ui, StateColor::Green);
            ui.label(&r.name);
            if let Some(status) = &r.status {
                ui.label(RichText::new(format!("\u{b7} {status}")).weak());
            }
            // The same word as the TFTP panel's button (one key for one button text).
            if worker_ui::widgets::button(ui, t("tftp.btn_stop")).clicked() {
                actions.push(ScriptAction::Stop(r.run));
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_only_button(ui, WIcon::X, ICON_SMALL, t("script.hide_tip")).clicked() {
                actions.push(ScriptAction::TogglePanel);
            }
            if ui
                .add_enabled(
                    !host.output.is_empty(),
                    egui::Button::new(worker_ui::widgets::button_text(ui, t("hdlc.btn_clear"))),
                )
                .clicked()
            {
                actions.push(ScriptAction::Clear);
            }
        });
    });
    ui.separator();
    if host.output.is_empty() {
        ui.label(RichText::new(t("script.empty")).weak());
        return;
    }
    // The source's name leads each line only when lines of more than one run are there.
    let several = host.output.iter().skip(1).any(|l| l.run != host.output[0].run);
    let row_h = ui.text_style_height(&TextStyle::Monospace) + ui.spacing().item_spacing.y;
    egui::ScrollArea::both().id_salt("script-lines").auto_shrink([false, false]).stick_to_bottom(true).show_rows(
        ui,
        row_h,
        host.output.len(),
        |ui, range| {
            let font = TextStyle::Monospace.resolve(ui.style());
            for line in host.output.range(range) {
                let mut job = LayoutJob::default();
                if several {
                    let name = host.run_by_id(line.run).map_or("", |r| r.name.as_str());
                    job.append(
                        &format!("{name}  "),
                        0.0,
                        TextFormat {
                            font_id: font.clone(),
                            color: ui.visuals().weak_text_color(),
                            ..Default::default()
                        },
                    );
                }
                let text = if line.text.is_empty() { " " } else { line.text.as_str() };
                job.append(
                    text,
                    0.0,
                    TextFormat { font_id: font.clone(), color: line_color(ui, line.stream), ..Default::default() },
                );
                ui.add(egui::Label::new(job).selectable(true).wrap_mode(TextWrapMode::Extend));
            }
        },
    );
}

/// The file name as the menu shows it: a very long one is cut at the end ("…"; the tooltip has the path).
fn shown_name(path: &str) -> String {
    let name = base_name(path);
    if name.chars().count() <= NAME_CHARS {
        name.to_string()
    } else {
        format!("{}\u{2026}", name.chars().take(NAME_CHARS - 1).collect::<String>())
    }
}
