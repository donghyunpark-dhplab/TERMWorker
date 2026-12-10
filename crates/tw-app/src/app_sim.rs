//! The app's side of the Simulator: the rules of every tab, what the panel and the status bar ask for,
//! the file dialogs, the questions before unsaved rules are thrown away, and the simulator's runs. A child
//! module of `app` so that it works on the app's own state; the screens are `ui/sim_panel.rs` and
//! `ui/sim_rule_editor.rs`, the decisions are `tw_model::simstore`.
//!
//! A simulator is an ordinary script run (`Core::script_run_source` with the generated JavaScript): its
//! output and its UI requests are the script screens' business. What the simulator needs from the run's
//! events is [`SimUi::on_notify`] (`tw.notify("sim")`: the hit counts) and [`App::sim_run_state`] (the run
//! began or ended).

use std::collections::VecDeque;
use std::path::PathBuf;

use serde_json::Value;
use tw_model::simstore::{SaveStep, SimStore};

use super::*;
use crate::ui::sim_panel::{self, Env, HeightMemo, SimAction, DEFAULT_HEIGHT};
use crate::ui::sim_rule_editor::remove_rule;
use crate::ui::status_bar::SimState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dialog {
    Open,
    Save,
}

/// What is being done when unsaved rules would be lost.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Doing {
    New,
    /// Open this file, or ask for one.
    Open(Option<String>),
    CloseTab,
    CloseWindow,
}

/// A question waiting for the user.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SimAsk {
    Discard { tab: String, doing: Doing },
    DeleteRule { tab: String, rule: usize },
}

/// The simulator state of the app. Tabs are keyed by their core id.
pub(crate) struct SimUi {
    pub store: SimStore,
    ask: VecDeque<SimAsk>,
    /// Tabs to start again as soon as their run has ended (Restart).
    restart: Vec<String>,
    /// The generated script waiting for the path the user picks (tab uid, code).
    export: Option<(u64, String)>,
    /// The window is closing for good: the close request is not cancelled again.
    closing: bool,
    memo: HeightMemo,
    /// The panel of the last frame, for the screen tests.
    #[cfg(test)]
    pub rect: Rect,
    /// The file dialogs asked for (kind, title, suggested path): the tests answer them by hand.
    #[cfg(test)]
    pub asked: Vec<(&'static str, String, Option<PathBuf>)>,
}

impl SimUi {
    pub fn new(settings: &SettingsHandle) -> SimUi {
        let recent = settings.get(|s| s.recent_sims.clone());
        SimUi {
            store: SimStore::new(recent),
            ask: VecDeque::new(),
            restart: Vec::new(),
            export: None,
            closing: false,
            memo: HeightMemo::default(),
            #[cfg(test)]
            rect: Rect::NOTHING,
            #[cfg(test)]
            asked: Vec::new(),
        }
    }

    pub fn has_ask(&self) -> bool {
        !self.ask.is_empty()
    }

    /// A `tw.notify("sim")` of a script run: the hit counts of the rules, for the run's tab. This is what
    /// the script screens call for the `"sim"` kind. Returns whether a simulator took it.
    pub fn on_notify(&mut self, run: u64, data: &Value) -> bool {
        let Some(list) = data.get("hits").and_then(Value::as_array) else { return false };
        let hits: Vec<(usize, u64)> =
            list.iter().filter_map(|h| Some((h.get("rule")?.as_u64()? as usize, h.get("hits")?.as_u64()?))).collect();
        self.store.sim_notify(run, &hits)
    }
}

impl App {
    fn sim_core_id(&self, uid: u64) -> Option<String> {
        self.tabs.iter().find(|t| t.uid == uid).map(|t| t.core_id.clone())
    }

    /// The Simulator button of the active tab.
    pub(super) fn sim_button_state(&self) -> SimState {
        let Some(tab) = self.active.and_then(|i| self.tabs.get(i)) else { return SimState::default() };
        match self.sim.store.peek(&tab.core_id) {
            Some(s) => SimState { open: s.panel_open, running: s.running, name: sim_panel::file_title(s) },
            None => SimState::default(),
        }
    }

    /// The status bar's Simulator entry. Returns whether `action` was it.
    pub(super) fn sim_status(&mut self, action: &StatusAction) -> bool {
        if *action != StatusAction::ToggleSim {
            return false;
        }
        if let Some(id) = self.active.and_then(|i| self.tabs.get(i)).map(|t| t.core_id.clone()) {
            let open = self.sim.store.peek(&id).is_some_and(|s| s.panel_open);
            self.sim.store.set_panel(&id, !open);
        }
        true
    }

    // ---------------------------------------------------------------- the panel

    /// The active tab's Simulator panel above the terminal, if it is open.
    pub(super) fn sim_panel(&mut self, ui: &mut Ui) {
        let Some(tab) = self.active.and_then(|i| self.tabs.get(i)) else { return };
        let id = tab.core_id.clone();
        let title = tab.title();
        let connected = tab.state.link() == LinkState::Connected;
        if !self.sim.store.peek(&id).is_some_and(|s| s.panel_open) {
            return;
        }
        let recent = self.sim.store.recent.clone();
        let default_height = self.settings.get(|s| s.panel_height("sim", f64::from(DEFAULT_HEIGHT))) as f32;
        let env = Env { tab_id: &id, tab_title: &title, connected, recent: &recent, default_height };
        let out = sim_panel::show(ui, self.sim.store.get(&id), &env, &mut self.sim.memo);
        #[cfg(test)]
        {
            self.sim.rect = out.rect;
        }
        if let Some(h) = out.save_height {
            if let Err(e) = self.settings.update(|s| s.set_panel_height("sim", Some(f64::from(h)))) {
                self.toasts.push(ToastLevel::Error, crate::i18n::model_msg(&e), None, None);
            }
        }
        for a in out.actions {
            self.apply_sim(&id, a);
        }
    }

    fn apply_sim(&mut self, id: &str, action: SimAction) {
        let dirty = self.sim.store.peek(id).is_some_and(|s| s.dirty());
        match action {
            SimAction::Start => self.sim_start(id),
            SimAction::Stop => {
                if let Some(run) = self.sim.store.stop_target(id) {
                    self.core.script_stop(run);
                }
            }
            SimAction::Restart => match self.sim.store.stop_target(id) {
                Some(run) => {
                    self.sim.restart.push(id.to_string());
                    self.core.script_stop(run);
                }
                None => self.sim_start(id),
            },
            SimAction::New if dirty => self.ask_discard(id, Doing::New),
            SimAction::New => self.sim.store.new_file(id),
            SimAction::Open if dirty => self.ask_discard(id, Doing::Open(None)),
            SimAction::Open => self.sim_pick_open(id),
            SimAction::OpenRecent(p) if dirty => self.ask_discard(id, Doing::Open(Some(p))),
            SimAction::OpenRecent(p) => self.sim_open(id, &p),
            SimAction::Save => self.sim_save(id, false),
            SimAction::SaveAs => self.sim_save(id, true),
            SimAction::Export => self.sim_export(id),
            SimAction::Hide => self.sim.store.set_panel(id, false),
            SimAction::DeleteRule(rule) => self.sim.ask.push_back(SimAsk::DeleteRule { tab: id.to_string(), rule }),
        }
    }

    fn ask_discard(&mut self, id: &str, doing: Doing) {
        let ask = SimAsk::Discard { tab: id.to_string(), doing };
        if !self.sim.ask.contains(&ask) {
            self.sim.ask.push_back(ask);
        }
    }

    // ---------------------------------------------------------------- running

    /// Starts the tab's simulator: the generated script runs on the tab like any script.
    pub(super) fn sim_start(&mut self, id: &str) {
        let Some(tab) = self.tabs.iter().find(|t| t.core_id == id) else { return };
        let connected = tab.state.link() == LinkState::Connected;
        let title = tab.title();
        let plan = match self.sim.store.prepare_start(id, connected) {
            Ok(plan) => plan,
            Err(why) => {
                let reason = crate::i18n::model_msg(&why);
                self.toasts.push(ToastLevel::Error, tf("sim.err_start", &[("reason", &reason)]), None, None);
                return;
            }
        };
        // The run's name shows in the script panel: in the language of the screens (the generated code keeps its
        // English header).
        let shown = self.sim.store.peek(id).map_or_else(String::new, crate::ui::sim_panel::file_title);
        match self.core.script_run_source(
            tf("sim.run_name", &[("name", &shown)]),
            plan.code,
            plan.dir,
            Some((id.to_string(), Some(title))),
            plan.path,
        ) {
            Ok(run) => self.sim.store.started(id, Some(run), true),
            Err(e) => {
                self.sim.store.started(id, None, false);
                self.toasts.push(
                    ToastLevel::Error,
                    tf("sim.err_start", &[("reason", &crate::i18n::msg(&e))]),
                    None,
                    None,
                );
            }
        }
    }

    /// A script run began or ended (`CoreEvent::ScriptState`). A restart waits for the end of the old run.
    pub(crate) fn sim_run_state(&mut self, run: u64, running: bool) {
        if !self.sim.store.run_state(run, running) || running {
            return;
        }
        let ready: Vec<String> =
            self.sim.restart.iter().filter(|id| !self.sim.store.peek(id).is_some_and(|s| s.running)).cloned().collect();
        self.sim.restart.retain(|id| !ready.contains(id));
        for id in ready {
            self.sim_start(&id);
        }
    }

    /// The tab is gone: so are its rules, and its simulator stops.
    pub(super) fn sim_tab_closed(&mut self, id: &str) {
        self.sim.restart.retain(|x| x != id);
        self.sim
            .ask
            .retain(|a| !matches!(a, SimAsk::Discard { tab, .. } | SimAsk::DeleteRule { tab, .. } if tab == id));
        if let Some(run) = self.sim.store.tab_closed(id) {
            self.core.script_stop(run);
        }
    }

    // ---------------------------------------------------------------- files

    fn remember_recent(&mut self) {
        let recent = self.sim.store.recent.clone();
        if let Err(e) = self.settings.update(|s| s.recent_sims = recent) {
            self.toasts.push(ToastLevel::Error, crate::i18n::model_msg(&e), None, None);
        }
    }

    fn sim_pick_open(&mut self, id: &str) {
        let Some(uid) = self.tabs.iter().find(|t| t.core_id == id).map(|t| t.uid) else { return };
        let start = self.sim.store.recent.first().and_then(|p| tw_model::simstore::dir_name(p)).map(PathBuf::from);
        self.sim_dialog(Dialog::Open, t("sim.open_title"), start, FilePurpose::SimOpen { uid });
    }

    /// Shows a file dialog; its answer comes back as an `AppEvent::File` of `purpose`. (The tests only note it.)
    fn sim_dialog(&mut self, kind: Dialog, title: &str, start: Option<PathBuf>, purpose: FilePurpose) {
        #[cfg(test)]
        {
            let name = if kind == Dialog::Open { "open" } else { "save" };
            self.sim.asked.push((name, title.to_string(), start));
            let _ = purpose;
        }
        #[cfg(not(test))]
        {
            let filters = sim_filters(purpose);
            match kind {
                Dialog::Open => files::pick_open_filtered(&self.bus, title, false, start, filters, files::one(purpose)),
                Dialog::Save => {
                    files::pick_save_filtered(&self.bus, title, start.unwrap_or_default(), filters, files::one(purpose))
                }
            }
        }
    }

    fn sim_open(&mut self, id: &str, path: &str) {
        let result = self.sim.store.open_file(id, path);
        self.remember_recent();
        if let Err(e) = result {
            self.toasts.push(
                ToastLevel::Error,
                tf("sim.err_open", &[("reason", &crate::i18n::model_msg(&e))]),
                None,
                None,
            );
        }
    }

    fn sim_save(&mut self, id: &str, save_as: bool) {
        let Some(uid) = self.tabs.iter().find(|t| t.core_id == id).map(|t| t.uid) else { return };
        match self.sim.store.save_step(id, save_as) {
            SaveStep::Write(path) => self.sim_write(id, &path),
            SaveStep::AskPath { default_path } => self.sim_dialog(
                Dialog::Save,
                t("sim.save_title"),
                Some(PathBuf::from(default_path)),
                FilePurpose::SimSave { uid },
            ),
        }
    }

    fn sim_write(&mut self, id: &str, path: &str) {
        match self.sim.store.save_file(id, path) {
            Ok(()) => {
                self.remember_recent();
                let saved = self.sim.store.peek(id).and_then(|s| s.path.clone()).unwrap_or_else(|| path.to_string());
                self.saved_toast("sim.saved", &saved);
            }
            Err(e) => self.toasts.push(
                ToastLevel::Error,
                tf("sim.err_save", &[("reason", &crate::i18n::model_msg(&e))]),
                None,
                None,
            ),
        }
    }

    fn saved_toast(&mut self, key: &str, path: &str) {
        let shown = PathBuf::from(path);
        let folder = shown.parent().map(Path::to_path_buf);
        self.toasts.push_path(ToastLevel::Success, t(key).to_string(), &shown, None, folder);
    }

    fn sim_export(&mut self, id: &str) {
        let Some(uid) = self.tabs.iter().find(|t| t.core_id == id).map(|t| t.uid) else { return };
        match self.sim.store.export_plan(id) {
            Ok(plan) => {
                self.sim.export = Some((uid, plan.code));
                self.sim_dialog(
                    Dialog::Save,
                    t("sim.export_title"),
                    Some(PathBuf::from(plan.default_path)),
                    FilePurpose::SimExport { uid },
                );
            }
            Err(e) => self.toasts.push(
                ToastLevel::Error,
                tf("sim.err_export", &[("reason", &crate::i18n::model_msg(&e))]),
                None,
                None,
            ),
        }
    }

    /// The answer of a Simulator file dialog (`None`: cancelled). Returns whether `purpose` was one of its.
    pub(super) fn sim_on_file(&mut self, purpose: FilePurpose, path: &Option<PathBuf>) -> bool {
        match purpose {
            FilePurpose::SimOpen { uid } => {
                if let (Some(id), Some(p)) = (self.sim_core_id(uid), path) {
                    self.sim_open(&id, &p.display().to_string());
                }
            }
            FilePurpose::SimSave { uid } => {
                if let (Some(id), Some(p)) = (self.sim_core_id(uid), path) {
                    self.sim_write(&id, &p.display().to_string());
                }
            }
            FilePurpose::SimExport { uid } => {
                let code = self.sim.export.take().filter(|(u, _)| *u == uid).map(|(_, c)| c);
                if let (Some(code), Some(p)) = (code, path) {
                    let target = p.display().to_string();
                    match SimStore::export_write(&target, &code) {
                        Ok(()) => self.saved_toast("sim.exported", &target),
                        Err(e) => self.toasts.push(
                            ToastLevel::Error,
                            tf("sim.err_export", &[("reason", &crate::i18n::model_msg(&e))]),
                            None,
                            None,
                        ),
                    }
                }
            }
            _ => return false,
        }
        true
    }

    // ---------------------------------------------------------------- closing

    /// The user closes tab `index` (its button or the shortcut): unsaved rules ask first.
    pub(super) fn request_close_tab(&mut self, index: usize) {
        let Some(id) = self.tabs.get(index).map(|t| t.core_id.clone()) else { return };
        if self.sim.store.can_close_tab(&id).is_some() {
            self.ask_discard(&id, Doing::CloseTab);
        } else {
            self.close_tab(index);
        }
    }

    /// A close request of the window: unsaved rules cancel it and ask, tab by tab; when all agreed the window
    /// closes for good.
    pub(super) fn sim_window_close(&mut self, ctx: &Context) {
        if self.sim.closing || !ctx.input(|i| i.viewport().close_requested()) {
            return;
        }
        let tabs = self.sim.store.can_close_window();
        if tabs.is_empty() {
            return;
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        let asking = self.sim.ask.iter().any(|a| matches!(a, SimAsk::Discard { doing: Doing::CloseWindow, .. }));
        if !asking {
            for (tab, _) in tabs {
                self.sim.ask.push_back(SimAsk::Discard { tab, doing: Doing::CloseWindow });
            }
        }
    }

    /// The question in front, as a confirmation window ([Cancel] is focused: the answer loses rules).
    pub(super) fn sim_dialogs(&mut self, ctx: &Context) {
        let Some(ask) = self.sim.ask.front().cloned() else { return };
        let (tab_id, texts) = match &ask {
            SimAsk::Discard { tab, doing } => {
                let Some(s) = self.sim.store.peek(tab) else {
                    self.sim.ask.pop_front();
                    return;
                };
                let key = match doing {
                    Doing::New => "sim.discard_new",
                    Doing::Open(_) => "sim.discard_open",
                    Doing::CloseTab => "sim.discard_close_tab",
                    Doing::CloseWindow => "sim.discard_close_window",
                };
                (tab, (t("sim.discard_title"), tf(key, &[("name", &sim_panel::file_title(s))]), t("sim.btn_discard")))
            }
            SimAsk::DeleteRule { tab, rule } => (
                tab,
                (
                    t("sim.delete_rule_title"),
                    tf("sim.delete_rule_text", &[("n", &(rule + 1).to_string())]),
                    t("common.btn_delete"),
                ),
            ),
        };
        let confirm = ConfirmTexts { title: texts.0, text: &texts.1, primary: texts.2, cancel: t("common.btn_cancel") };
        let answer = confirm_with_focus(ctx, "sim-ask", &confirm, ConfirmFocus::Cancel).answer;
        let tab_id = tab_id.clone();
        match answer {
            None => {}
            Some(Answer::Cancel) => {
                self.sim.ask.pop_front();
                if matches!(ask, SimAsk::Discard { doing: Doing::CloseWindow, .. }) {
                    // The first "no" keeps the window open.
                    self.sim.ask.retain(|a| !matches!(a, SimAsk::Discard { doing: Doing::CloseWindow, .. }));
                }
            }
            Some(Answer::Primary) => {
                self.sim.ask.pop_front();
                match ask {
                    SimAsk::Discard { doing: Doing::New, .. } => self.sim.store.new_file(&tab_id),
                    SimAsk::Discard { doing: Doing::Open(None), .. } => self.sim_pick_open(&tab_id),
                    SimAsk::Discard { doing: Doing::Open(Some(p)), .. } => self.sim_open(&tab_id, &p),
                    SimAsk::Discard { doing: Doing::CloseTab, .. } => {
                        if let Some(i) = self.tabs.iter().position(|t| t.core_id == tab_id) {
                            self.close_tab(i);
                        }
                    }
                    SimAsk::Discard { doing: Doing::CloseWindow, .. } => {
                        let more =
                            self.sim.ask.iter().any(|a| matches!(a, SimAsk::Discard { doing: Doing::CloseWindow, .. }));
                        if !more {
                            self.sim.closing = true;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    }
                    SimAsk::DeleteRule { rule, .. } => remove_rule(self.sim.store.get(&tab_id), rule),
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "app_sim_tests.rs"]
mod tests;

/// The filter box of a simulator file dialog: rules are .twsim files (open, save), an export is a script
/// (.js); "All files" stays pickable in both.
pub(super) fn sim_filters(purpose: FilePurpose) -> Vec<files::Filter> {
    if matches!(purpose, FilePurpose::SimExport { .. }) {
        files::Filter::scripts()
    } else {
        files::Filter::sim_rules()
    }
}
