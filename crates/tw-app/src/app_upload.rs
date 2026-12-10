//! The app's side of "Upload to board": the status bar button and the shortcut, the question for a tab that
//! was never saved, the runs (one per tab) with their result windows, and the events of the core's runner.
//! A child module of `app`, so that it works on the app's own state; the screens are `ui/upload_settings.rs`
//! (settings group of the session dialog) and `ui/upload_window.rs` (result window), the data of a run is
//! `upload_run.rs`.

use std::collections::BTreeMap;

use tw_core::upload::{UploadEvent, UploadHandle};
use worker_ui::dialog::{Answer, Dialog, DialogButtons};

use super::*;
use crate::ui::status_bar::UploadBtn;
use crate::ui::upload_window::{self, UploadAction};
use crate::upload_run::RunView;

/// What the app keeps of uploads.
#[derive(Default)]
pub struct UploadHost {
    /// The latest run of each tab, by tab uid (the window shows it).
    pub runs: BTreeMap<u64, RunView>,
    next_run: u64,
    /// A tab that was never saved asked for [Upload to board] without settings.
    setup_ask: Option<u64>,
    /// The tabs [Upload to board] was pressed on and went on (the tests read it).
    #[cfg(test)]
    pub presses: Vec<u64>,
}

impl UploadHost {
    pub fn running(&self, uid: u64) -> bool {
        self.runs.get(&uid).is_some_and(RunView::running)
    }

    pub fn has_ask(&self) -> bool {
        self.setup_ask.is_some()
    }
}

impl App {
    /// The status bar's button for the active tab: shown on SSH tabs only, off with the reason while the
    /// link is down, [Stop] while a run goes.
    pub(super) fn upload_button(&self) -> UploadBtn {
        let Some(tab) = self.active.and_then(|i| self.tabs.get(i)) else { return UploadBtn::default() };
        if tab.kind() != ConnectionKind::Ssh {
            return UploadBtn::default();
        }
        let running = self.upload.running(tab.uid);
        let blocked = (tab.state.link() != LinkState::Connected).then(|| t("status.not_connected").to_string());
        UploadBtn { visible: true, running, blocked }
    }

    /// The button's entries. Returns whether `action` was one of them.
    pub(super) fn upload_status(&mut self, action: &StatusAction) -> bool {
        match action {
            StatusAction::Upload => {
                if let Some(uid) = self.active_tab().map(|t| t.uid) {
                    self.upload_press(uid);
                }
                true
            }
            StatusAction::UploadStop => {
                if let Some(uid) = self.active_tab().map(|t| t.uid) {
                    self.upload_stop(uid);
                }
                true
            }
            _ => false,
        }
    }

    /// [Upload to board] or its shortcut on tab `uid`: runs it, or opens the settings when there are none.
    pub fn upload_press(&mut self, uid: u64) {
        let Some(tab) = self.tabs.iter().find(|t| t.uid == uid) else { return };
        let Connection::Ssh(ssh) = &tab.profile.connection else { return };
        if self.upload.running(uid) {
            return;
        }
        if tab.state.link() != LinkState::Connected {
            let why = t("status.not_connected").to_string();
            self.toasts.push(ToastLevel::Error, why, None, None);
            return;
        }
        if ssh.upload.is_empty() {
            let id = tab.profile.id.clone();
            if self.store.get(&id).is_some() {
                self.open_edit_dialog(&id);
                if let Some(d) = &mut self.dialog {
                    d.focus_upload();
                }
            } else {
                self.upload.setup_ask = Some(uid);
            }
            return;
        }
        #[cfg(test)]
        self.upload.presses.push(uid);
        self.upload_start(uid);
    }

    fn upload_start(&mut self, uid: u64) {
        let Some(tab) = self.tabs.iter().find(|t| t.uid == uid) else { return };
        let Connection::Ssh(ssh) = &tab.profile.connection else { return };
        let (Some(backend), config, title) = (tab.backend, ssh.upload.clone(), tab.title()) else { return };
        let run = self.upload.next_run + 1;
        let bus = self.bus.clone();
        let sink: tw_core::upload::UploadSink = Arc::new(move |event| {
            bus.send(AppEvent::Upload { uid, run, event });
        });
        match self.core.upload_start(backend, &config, sink) {
            Ok(handle) => {
                self.register_run(uid, config, title, Some(handle));
            }
            Err(e) => {
                let reason = crate::i18n::msg(&e);
                self.toasts.push(ToastLevel::Error, tf("upload.err_start", &[("reason", &reason)]), None, None);
            }
        }
    }

    /// Records a run that has started: the window shows it from the next frame. Returns its number.
    pub(super) fn register_run(
        &mut self,
        uid: u64,
        config: tw_core::upload::UploadConfig,
        title: String,
        handle: Option<UploadHandle>,
    ) -> u64 {
        self.upload.next_run += 1;
        let run = self.upload.next_run;
        let mut view = RunView::new(uid, run, title, config);
        view.handle = handle;
        self.upload.runs.insert(uid, view);
        run
    }

    fn upload_stop(&mut self, uid: u64) {
        if let Some(handle) = self.upload.runs.get(&uid).and_then(|r| r.handle.as_ref()) {
            handle.stop();
        }
    }

    /// An event of a run reached the UI thread. Events of an older run of the tab are dropped.
    pub(super) fn on_upload_event(&mut self, uid: u64, run: u64, event: UploadEvent) {
        if let Some(view) = self.upload.runs.get_mut(&uid).filter(|v| v.run == run) {
            view.apply(event);
        }
    }

    /// The tab is closing: its run is stopped and its window goes.
    pub(super) fn upload_tab_closed(&mut self, uid: u64) {
        self.upload_stop(uid);
        self.upload.runs.remove(&uid);
        if self.upload.setup_ask == Some(uid) {
            self.upload.setup_ask = None;
        }
    }

    /// A session was saved: the open tabs of it use its upload settings from now on (the connection itself,
    /// and so the old-algorithms box, is read when the tab connects).
    pub(super) fn upload_profile_saved(&mut self, profile: &Profile) {
        let Connection::Ssh(saved) = &profile.connection else { return };
        for tab in self.tabs.iter_mut().filter(|t| t.profile.id == profile.id) {
            if let Connection::Ssh(open) = &mut tab.profile.connection {
                open.upload = saved.upload.clone();
            }
        }
    }

    /// The result windows, and the question for a tab that was never saved. Rule: a tab's window is drawn only
    /// while that tab is active; on another tab it is hidden (the run is kept) and comes back with the tab.
    pub(super) fn upload_windows(&mut self, ctx: &Context) {
        let active = self.active_tab().map(|t| t.uid);
        let uids: Vec<u64> = self.upload.runs.keys().copied().filter(|u| Some(*u) == active).collect();
        for uid in uids {
            let connected = self.tabs.iter().find(|t| t.uid == uid).map(|t| t.state.link() == LinkState::Connected);
            let blocked = match connected {
                Some(true) => None,
                _ => Some(t("status.not_connected").to_string()),
            };
            let Some(run) = self.upload.runs.get(&uid) else { continue };
            for action in upload_window::show(ctx, run, blocked.as_deref()) {
                match action {
                    UploadAction::Stop => self.upload_stop(uid),
                    UploadAction::Close => {
                        self.upload.runs.remove(&uid);
                    }
                    UploadAction::RunAgain => self.upload_press(uid),
                }
            }
        }
        self.upload_setup_ask(ctx);
    }

    /// "Save as a session to set this up." for a tab opened from quick connect.
    fn upload_setup_ask(&mut self, ctx: &Context) {
        let Some(uid) = self.upload.setup_ask else { return };
        let buttons = DialogButtons::new(t("upload.btn_save_session"), t("common.btn_cancel"));
        let mut open = true;
        let shown = Dialog::new("upload-setup", t("upload.setup_title"), 420.0).show(ctx, &mut open, &buttons, |ui| {
            ui.add(egui::Label::new(t("upload.save_first")).wrap());
        });
        let Some(shown) = shown else { return };
        match shown.answer {
            Some(Answer::Primary) => {
                self.upload.setup_ask = None;
                if let Some(profile) = self.tabs.iter().find(|t| t.uid == uid).map(|t| t.profile.clone()) {
                    let ports = self.ports();
                    let mut d = SessionDialog::edit(&profile, ports);
                    d.focus_upload();
                    self.dialog = Some(d);
                }
            }
            Some(Answer::Cancel) => self.upload.setup_ask = None,
            None => {}
        }
    }
}

#[cfg(test)]
#[path = "app_upload_tests.rs"]
mod tests;
