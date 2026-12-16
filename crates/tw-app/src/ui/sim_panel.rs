//! The Simulator panel (0.3.2 `SimulatorPanel.tsx`): docked under the terminal of the tab, resizable, with
//! its height remembered (`settings.json`, `panelHeight.sim`). A header with the file, the state and the
//! tools, then the rule table and the editor of the selected rule. The panel keeps its rules and a running
//! simulator when it is hidden; `app_sim.rs` carries out what the panel asks for.

use eframe::egui::{self, Label, Rect, RichText, Sense, Ui};
use tw_model::sim::{blocking, problem_map, Problem};
use tw_model::simstore::{base_name, SimTab};
use worker_ui::icons::{icon_text, Icon as WIcon, ICON_SMALL};
use worker_ui::theme::palette_of;
use worker_ui::widgets::{icon_only_button, paint_dot, primary_button, StateColor};

use crate::i18n::{t, tf};
use crate::ui::sim_rule_editor::{self as editor, type_of};

/// The height of the panel at first, and the least that still shows the tools and two or three rules.
pub const DEFAULT_HEIGHT: f32 = 350.0;
pub const MIN_HEIGHT: f32 = 150.0;
/// The terminal keeps at least this much height above the panel.
const TERMINAL_MIN_HEIGHT: f32 = 120.0;

/// What the user asked for in the panel this frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SimAction {
    Start,
    Stop,
    /// Stop, then start again with the changed rules.
    Restart,
    New,
    Open,
    OpenRecent(String),
    Save,
    SaveAs,
    Export,
    Hide,
    /// Delete the rule (it has actions: the app asks first).
    DeleteRule(usize),
}

/// What the panel needs besides the rules.
pub struct Env<'a> {
    pub tab_id: &'a str,
    pub tab_title: &'a str,
    /// The tab's link is up.
    pub connected: bool,
    pub recent: &'a [String],
    pub default_height: f32,
}

/// What `show` drew.
pub struct Out {
    pub actions: Vec<SimAction>,
    /// The panel (only the screen tests read it).
    #[cfg_attr(not(test), allow(dead_code))]
    pub rect: Rect,
    /// The height to remember (the user let go of the top edge).
    pub save_height: Option<f32>,
}

/// Drag memo of the top edge, kept by the app.
#[derive(Debug, Default, Clone, Copy)]
pub struct HeightMemo {
    resizing: bool,
    pub saved: Option<f32>,
}

/// The tab's title, or "Untitled".
pub fn file_title(tab: &SimTab) -> String {
    tab.path.as_deref().map_or_else(|| t("sim.untitled").to_string(), |p| base_name(p).to_string())
}

/// Why Start is not possible, in the language of the screens: the 0.3.2 sentences, with the number of
/// problems ("2 problems: fix the fields marked in red").
pub fn cannot_start(tab: &SimTab, connected: bool) -> Option<String> {
    tab.cannot_start(connected).map(|m| crate::i18n::model_msg(&m))
}

/// Draws the panel of one tab as a resizable panel at the bottom of `ui`.
pub fn show(ui: &mut Ui, tab: &mut SimTab, env: &Env, memo: &mut HeightMemo) -> Out {
    let mut actions = Vec::new();
    let height = ui.available_height();
    let max = (height - TERMINAL_MIN_HEIGHT).max(MIN_HEIGHT);
    let default = memo.saved.unwrap_or(env.default_height).clamp(MIN_HEIGHT, max);
    let shown = egui::Panel::bottom(("sim-panel", env.tab_id))
        .resizable(true)
        .size_range(MIN_HEIGHT..=max)
        .default_size(default)
        .show(ui, |ui| content(ui, tab, env, &mut actions));
    let rect = shown.response.rect;
    let save_height = height_to_save(ui, rect, memo);
    Out { actions, rect, save_height }
}

/// A drag that began on the panel's top edge ends: the new height is to be remembered.
fn height_to_save(ui: &Ui, rect: Rect, memo: &mut HeightMemo) -> Option<f32> {
    let (pressed, released, origin) =
        ui.input(|i| (i.pointer.any_pressed(), i.pointer.any_released(), i.pointer.press_origin()));
    if pressed && origin.is_some_and(|p| (p.y - rect.top()).abs() <= 8.0 && rect.x_range().contains(p.x)) {
        memo.resizing = true;
    }
    if released && std::mem::take(&mut memo.resizing) {
        let h = rect.height().round();
        if memo.saved != Some(h) {
            memo.saved = Some(h);
            return Some(h);
        }
    }
    None
}

fn content(ui: &mut Ui, tab: &mut SimTab, env: &Env, actions: &mut Vec<SimAction>) {
    let problems = tab.problems();
    // The messages are rendered here, once per frame, in the language of the screens.
    let marks: std::collections::HashMap<String, String> =
        problem_map(&problems).into_iter().map(|(k, m)| (k, crate::i18n::model_msg(&m))).collect();
    let blockers = blocking(&tab.file, &problems);
    header(ui, tab, env, &blockers, actions);
    ui.add_space(2.0);
    let room = ui.available_height();
    let table_h = (room * 0.42).clamp(60.0, 240.0);
    egui::ScrollArea::both()
        .id_salt(("sim-rules-scroll", env.tab_id))
        .max_height(table_h)
        .auto_shrink([false, true])
        .show(ui, |ui| editor::rule_table(ui, tab, &marks, actions));
    editor::add_rule_row(ui, tab);
    ui.separator();
    egui::ScrollArea::vertical()
        .id_salt(("sim-editor-scroll", env.tab_id))
        .auto_shrink([false, false])
        .show(ui, |ui| editor::action_editor(ui, tab, &marks));
}

/// The problems as lines: `#2 When received: message`.
pub fn problem_lines(tab: &SimTab, problems: &[Problem]) -> Vec<String> {
    let mut lines: Vec<String> = problems
        .iter()
        .take(12)
        .map(|p| {
            let place = match &p.path {
                None => t("sim.col_when").to_string(),
                Some(path) => {
                    let numbers: Vec<String> = path.iter().map(|i| (i + 1).to_string()).collect();
                    let mut list = tab.file.rules.get(p.rule).map(|r| r.actions.as_slice()).unwrap_or(&[]);
                    let mut what = None;
                    for &i in path {
                        what = list.get(i);
                        list = what.map_or(&[], |a| a.children());
                    }
                    let base = tf("sim.problem_where_action", &[("path", &numbers.join("."))]);
                    match what {
                        Some(a) => format!("{base} ({})", editor::action_label(type_of(a))),
                        None => base,
                    }
                }
            };
            format!("#{} {place}: {}", p.rule + 1, crate::i18n::model_msg(&p.message))
        })
        .collect();
    if problems.len() > lines.len() {
        lines.push(tf("sim.problems_more", &[("n", &(problems.len() - lines.len()).to_string())]));
    }
    lines
}

fn header(ui: &mut Ui, tab: &mut SimTab, env: &Env, blockers: &[Problem], actions: &mut Vec<SimAction>) {
    let dirty = tab.dirty();
    let stale = tab.stale();
    let running = tab.running;
    ui.horizontal(|ui| {
        ui.label(RichText::new(t("sim.status")).strong());
        let name = file_title(tab);
        let tip = tab.path.clone().unwrap_or_else(|| t("sim.not_saved_tip").to_string());
        ui.add(Label::new(RichText::new(name)).truncate()).on_hover_text(tip);
        if dirty {
            ui.label("●").on_hover_text(t("sim.dirty_tip"));
        }
        paint_dot(ui, if running { StateColor::Green } else { StateColor::Gray });
        ui.label(if running { t("sim.state_running") } else { t("sim.state_stopped") });
        if stale
            && worker_ui::widgets::button(ui, t("sim.btn_restart_apply")).on_hover_text(t("sim.restart_tip")).clicked()
        {
            actions.push(SimAction::Restart);
        }
        if running {
            if worker_ui::widgets::button(ui, t("sim.btn_stop")).clicked() {
                actions.push(SimAction::Stop);
            }
        } else {
            let why = cannot_start(tab, env.connected);
            let tip = tf("sim.start_tip", &[("tab", env.tab_title)]);
            let r = primary_button(ui, why.as_deref(), t("sim.btn_start"));
            let r = if why.is_none() { r.on_hover_text(tip) } else { r };
            if r.clicked() {
                actions.push(SimAction::Start);
            }
        }
        // The close button stays at the right end of the first row.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icon_only_button(ui, WIcon::X, ICON_SMALL, t("sim.hide_tip")).clicked() {
                actions.push(SimAction::Hide);
            }
        });
    });
    ui.horizontal_wrapped(|ui| {
        if worker_ui::widgets::button(ui, t("sim.btn_new")).clicked() {
            actions.push(SimAction::New);
        }
        if worker_ui::widgets::button(ui, t("sim.btn_open")).clicked() {
            actions.push(SimAction::Open);
        }
        let none = env.recent.is_empty();
        ui.add_enabled_ui(!none, |ui| {
            ui.menu_button(icon_text(WIcon::ChevronDown, ICON_SMALL), |ui| {
                worker_ui::widgets::menu_items(ui);
                ui.label(RichText::new(t("sim.recent_heading")).weak());
                for p in env.recent {
                    let r = worker_ui::widgets::button(ui, base_name(p)).on_hover_text(p);
                    if r.clicked() {
                        actions.push(SimAction::OpenRecent(p.clone()));
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text(t("sim.recent_tip"));
        });
        if worker_ui::widgets::button(ui, t("sim.btn_save")).clicked() {
            actions.push(SimAction::Save);
        }
        if worker_ui::widgets::button(ui, t("sim.btn_save_as")).clicked() {
            actions.push(SimAction::SaveAs);
        }
        let blocked = !blockers.is_empty();
        let r = ui.add_enabled(!blocked, egui::Button::new(worker_ui::widgets::button_text(ui, t("sim.btn_export"))));
        let r = if blocked {
            r.on_disabled_hover_text(t("sim.problems_tip"))
        } else {
            r.on_hover_text(t("sim.export_tip"))
        };
        if r.clicked() {
            actions.push(SimAction::Export);
        }
        worker_ui::widgets::checkbox(ui, &mut tab.file.log, t("sim.log")).on_hover_text(t("sim.log_tip"));
        if let Some(first) = blockers.first() {
            let n = blockers.len().to_string();
            let count =
                if blockers.len() == 1 { t("sim.problem_one").to_string() } else { tf("sim.problems_n", &[("n", &n)]) };
            let text = format!("{count}: #{} {}", first.rule + 1, crate::i18n::model_msg(&first.message));
            let mut lines = vec![t("sim.problems_tip").to_string()];
            lines.extend(problem_lines(tab, blockers));
            let colour = palette_of(ui).error_text;
            let r = ui
                .add(Label::new(RichText::new(text).color(colour)).truncate().sense(Sense::click()))
                .on_hover_text(lines.join("\n"));
            if r.clicked() {
                tab.selected = Some(first.rule);
            }
        }
    });
}
