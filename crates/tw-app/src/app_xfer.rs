//! The app's side of file transfer and HDLC: what the Transfer menu and the HDLC panel ask for, the answers
//! of the file dialogs, the ZMODEM question and the progress panel. A child module of `app` so that it works
//! on the app's own state; the screens are in `ui/transfer.rs`, `ui/zmodem_dialog.rs` and
//! `ui/hdlc_panel.rs`, the tab's part in `xfer.rs`.

use std::path::PathBuf;

use tw_core::transfer::Protocol;
use tw_core::Direction;

use super::*;
use crate::ui::hdlc_panel::HdlcAction;
use crate::ui::transfer::{self as transfer_ui, TransferCmd};
use crate::ui::zmodem_dialog::{self, ZmodemAnswer};
use crate::xfer::{self, Pick, Progress};

impl App {
    /// The status bar's transfer and HDLC entries. Returns whether `action` was one of them.
    pub(super) fn xfer_status(&mut self, action: &StatusAction) -> bool {
        match action {
            StatusAction::Transfer(cmd) => {
                self.transfer_menu(*cmd);
                true
            }
            StatusAction::HdlcPanel => {
                let core = self.core.clone();
                if let Some(tab) = self.active_tab() {
                    let open = !tab.xfer.hdlc.open;
                    tab.set_hdlc_panel(&core, open);
                }
                true
            }
            _ => false,
        }
    }

    /// A Send or Receive entry was chosen: the file dialog opens (Windows); where there is none, a receive
    /// goes into the remembered folder at once and a send has nothing to choose from.
    pub(super) fn transfer_menu(&mut self, cmd: TransferCmd) {
        let Some(tab) = self.active.and_then(|i| self.tabs.get(i)) else { return };
        if !tab.can_transfer() {
            return;
        }
        let uid = tab.uid;
        match cmd {
            TransferCmd::Send(protocol) => {
                let title = tf("transfer.send_title", &[("protocol", xfer::protocol_name(protocol))]);
                files::pick_open(&self.bus, &title, xfer::is_batch(protocol), None, move |paths| AppEvent::Xfer {
                    pick: Pick::SendFiles { uid, protocol },
                    paths,
                });
            }
            TransferCmd::Receive(protocol) => {
                let dir = xfer::download_dir(&self.core);
                if !FILE_DIALOGS {
                    let dest = if xfer::is_batch(protocol) {
                        PathBuf::from(&dir)
                    } else {
                        xfer::unique_in(std::path::Path::new(&dir), "received.bin")
                    };
                    self.begin_transfer(uid, protocol, Direction::Receive, Vec::new(), Some(dest), false);
                    return;
                }
                let name = xfer::protocol_name(protocol);
                if xfer::is_batch(protocol) {
                    let title = tf("transfer.receive_dir_title", &[("protocol", name)]);
                    files::pick_folder(&self.bus, &title, Some(PathBuf::from(&dir)), move |paths| AppEvent::Xfer {
                        pick: Pick::ReceiveDir { uid, protocol },
                        paths,
                    });
                } else {
                    let title = tf("transfer.receive_file_title", &[("protocol", name)]);
                    let suggested = PathBuf::from(xfer::join_path(&dir, "received.bin"));
                    files::pick_save(&self.bus, &title, suggested, move |paths| AppEvent::Xfer {
                        pick: Pick::ReceiveFile { uid, protocol },
                        paths,
                    });
                }
            }
        }
    }

    /// Starts a transfer on tab `uid`; a refusal of the core is a toast.
    pub(super) fn begin_transfer(
        &mut self,
        uid: u64,
        protocol: Protocol,
        direction: Direction,
        files: Vec<PathBuf>,
        dest: Option<PathBuf>,
        remote_ready: bool,
    ) {
        let core = self.core.clone();
        let Some(tab) = self.tab_by_uid(uid) else { return };
        if let Err(e) = tab.start_transfer(&core, protocol, direction, files, dest, remote_ready) {
            self.toasts.push(ToastLevel::Error, tf("transfer.err_start", &[("reason", &e)]), None, None);
        }
    }

    /// The answer of a file or folder dialog (no path: the user cancelled).
    pub(super) fn on_xfer_pick(&mut self, pick: Pick, paths: Vec<PathBuf>) {
        let core = self.core.clone();
        let first = paths.first().cloned();
        match pick {
            Pick::SendFiles { uid, protocol } => {
                if !paths.is_empty() {
                    self.begin_transfer(uid, protocol, Direction::Send, paths, None, false);
                }
            }
            Pick::ReceiveDir { uid, protocol } => {
                if let Some(dir) = first {
                    xfer::remember_download_dir(&core, &dir.display().to_string());
                    self.begin_transfer(uid, protocol, Direction::Receive, Vec::new(), Some(dir), false);
                }
            }
            Pick::ReceiveFile { uid, protocol } => {
                if let Some(file) = first {
                    if let Some(dir) = xfer::parent_dir(&file.display().to_string()) {
                        xfer::remember_download_dir(&core, dir);
                    }
                    self.begin_transfer(uid, protocol, Direction::Receive, Vec::new(), Some(file), false);
                }
            }
            Pick::ZmodemFolder { uid } => {
                if let Some(tab) = self.tab_by_uid(uid) {
                    tab.xfer.zmodem.picking = false;
                    if let Some(dir) = first {
                        // An explicit choice, kept even if the request is declined.
                        let dir = dir.display().to_string();
                        xfer::remember_download_dir(&core, &dir);
                        tab.xfer.zmodem.dir = Some(dir);
                    }
                }
            }
            Pick::ZmodemFiles { uid } => {
                let Some(tab) = self.tab_by_uid(uid) else { return };
                tab.xfer.zmodem.picking = false;
                if paths.is_empty() {
                    tab.zmodem_decline(&core);
                } else if let Err(e) = tab.zmodem_accept(&core, paths, None) {
                    self.toasts.push(ToastLevel::Error, tf("transfer.err_start", &[("reason", &e)]), None, None);
                }
            }
            Pick::HdlcFile { uid } => {
                let Some(file) = first else { return };
                let Some(tab) = self.tab_by_uid(uid) else { return };
                if let Err(e) = tab.send_hdlc_file(&core, &file) {
                    self.toasts.push(ToastLevel::Error, e, None, None);
                }
            }
            Pick::HdlcRecord { uid } => {
                let Some(file) = first else { return };
                let Some(tab) = self.tab_by_uid(uid) else { return };
                if let Err(e) = tab.record_hdlc(&core, Some(&file)) {
                    self.toasts.push(ToastLevel::Error, e, None, None);
                }
            }
        }
    }

    /// What the HDLC panel asked for this frame, and a height to remember.
    pub(super) fn apply_hdlc(&mut self, actions: Vec<HdlcAction>, save_height: Option<f32>) {
        let core = self.core.clone();
        if let Some(h) = save_height {
            xfer::update_settings(&core, |s| s.set_panel_height("hdlc", Some(f64::from(h))));
        }
        let Some(i) = self.active else { return };
        for action in actions {
            let tab = &mut self.tabs[i];
            match action {
                HdlcAction::Enable(on) => tab.apply_hdlc(&core, on),
                HdlcAction::Apply => {
                    let on = tab.state.hdlc().is_some();
                    tab.apply_hdlc(&core, on);
                }
                HdlcAction::Format => {
                    let format = tab.xfer.hdlc.format;
                    xfer::update_settings(&core, |s| s.hdlc.format = format);
                }
                HdlcAction::Close => tab.xfer.hdlc.open = false,
                HdlcAction::Send => tab.send_hdlc_input(&core),
                HdlcAction::CancelSend => tab.cancel_hdlc_send(&core),
                HdlcAction::SendFile => {
                    let uid = tab.uid;
                    files::pick_open(&self.bus, t("hdlc.send_file_title"), false, None, move |paths| AppEvent::Xfer {
                        pick: Pick::HdlcFile { uid },
                        paths,
                    });
                }
                HdlcAction::ToggleRecord => {
                    if tab.state.hdlc_recording().is_some() {
                        let _ = tab.record_hdlc(&core, None);
                        continue;
                    }
                    let uid = tab.uid;
                    let dir = xfer::download_dir(&core);
                    if FILE_DIALOGS {
                        let suggested = PathBuf::from(xfer::join_path(&dir, "hdlc-payload.bin"));
                        files::pick_save(&self.bus, t("hdlc.record_title"), suggested, move |paths| AppEvent::Xfer {
                            pick: Pick::HdlcRecord { uid },
                            paths,
                        });
                    } else {
                        let file = xfer::unique_in(std::path::Path::new(&dir), "hdlc-payload.bin");
                        self.on_xfer_pick(Pick::HdlcRecord { uid }, vec![file]);
                    }
                }
            }
        }
    }

    /// The ZMODEM question and the progress panel of the active tab, drawn over the terminal.
    pub(super) fn xfer_overlays(&mut self, ctx: &Context) {
        let Some(i) = self.active else { return };
        let (core, bus) = (self.core.clone(), self.bus.clone());
        let area = self.terminal_rect;
        let others = self.dialog.is_some() || self.delete_ask.is_some();
        let tab = &mut self.tabs[i];
        let uid = tab.uid;
        let asked = tab.state.secret_prompt().is_some() || tab.state.host_key().is_some();
        if let (Some(remote_sends), false, false) = (tab.state.zmodem_request(), asked, others) {
            if remote_sends && tab.xfer.zmodem.dir.is_none() {
                tab.xfer.zmodem.dir = Some(xfer::download_dir(&core));
            }
            match zmodem_dialog::show(ctx, remote_sends, &tab.xfer.zmodem) {
                Some(ZmodemAnswer::Accept) if remote_sends => {
                    let dir = tab.xfer.zmodem.dir.clone().unwrap_or_default();
                    xfer::remember_download_dir(&core, &dir);
                    if let Err(e) = tab.zmodem_accept(&core, Vec::new(), Some(PathBuf::from(dir))) {
                        self.toasts.push(ToastLevel::Error, tf("transfer.err_start", &[("reason", &e)]), None, None);
                    }
                }
                Some(ZmodemAnswer::Accept) => {
                    if FILE_DIALOGS {
                        tab.xfer.zmodem.picking = true;
                        let title = tf("transfer.send_title", &[("protocol", xfer::protocol_name(Protocol::Zmodem))]);
                        files::pick_open(&bus, &title, true, None, move |paths| AppEvent::Xfer {
                            pick: Pick::ZmodemFiles { uid },
                            paths,
                        });
                    } else {
                        // No file dialog here: there is nothing to choose from, so the request is declined.
                        tab.zmodem_decline(&core);
                    }
                }
                Some(ZmodemAnswer::Decline) => tab.zmodem_decline(&core),
                Some(ZmodemAnswer::PickFolder) if FILE_DIALOGS => {
                    tab.xfer.zmodem.picking = true;
                    let start = tab.xfer.zmodem.dir.clone().map(PathBuf::from);
                    files::pick_folder(&bus, t("zmodem.folder_title"), start, move |paths| AppEvent::Xfer {
                        pick: Pick::ZmodemFolder { uid },
                        paths,
                    });
                }
                Some(ZmodemAnswer::PickFolder) => {}
                None => {}
            }
        }
        let tab = &mut self.tabs[i];
        if let Some(st) = tab.transfer_status() {
            let wall = tab.xfer.started.map_or(0, |s| s.elapsed().as_millis() as u64);
            let out = transfer_ui::progress_panel(ctx, area, &Progress::of(&st, wall));
            if out.cancel {
                tab.cancel_transfer(&core);
            }
        }
    }
}

#[cfg(test)]
#[path = "app_xfer_tests.rs"]
mod tests;
