//! The app's side of scripts: what the Script menu asks for, and what a running script asks of the window
//! (`UiRequest`, 17 kinds). A child module of `app` so that it works on the app's own tabs and state; the
//! state is `script_host.rs`, the screens are `ui/script_panel.rs` and `ui/script_dialogs.rs`.
//!
//! Every request is carried out as `src/lib/script.ts` of 0.3.2 did, and answered through its `Reply`: at
//! once, or later (a tab still connecting, a transfer still going, a question the user has not answered).
//! The errors go back to the script as English exception text.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tw_core::events::{CoreEvent, Reply, ScriptRequest};
use tw_core::logger::LogMode;
use tw_core::script::request::UiRequest;
use tw_core::transfer::Protocol;
use tw_core::Direction;
use tw_core::Msg;
use tw_model::profiles::ENCODINGS;

use super::*;
use crate::script_host::{seconds_text, DialogKind, ScriptDialog, Stream, Wait, WaitFor};
use crate::script_target::resolve_target;
use crate::ui::script_dialogs::DialogAnswer;
use crate::ui::script_panel::ScriptAction;
use crate::xfer::{self, model_hdlc};

/// The panel's name in `settings.json` (`panelHeight.scriptOutput`, as 0.3.2 wrote it).
pub const PANEL_KEY: &str = "scriptOutput";

fn english(m: &Msg) -> String {
    m.english()
}

impl App {
    // ---------------------------------------------------------------- events of the core

    /// Script runs, their output, their requests and their news.
    pub(super) fn on_script_event(&mut self, ev: CoreEvent) {
        match ev {
            CoreEvent::ScriptState(s) => {
                self.script.on_state(&s, Instant::now());
                self.sim_run_state(s.run, s.running);
            }
            CoreEvent::ScriptOutput { run, stream, text } => {
                let stream = if stream == "err" { Stream::Err } else { Stream::Out };
                self.script.print(run, stream, &text);
            }
            CoreEvent::ScriptRequest(req) => self.script_request(req),
            CoreEvent::ScriptNotify { run, kind, data } => {
                if kind == "sim" {
                    self.on_sim_notify(run, data);
                }
            }
            CoreEvent::Tftp(ev) => self.tftp.on_event(ev),
        }
    }

    // ---------------------------------------------------------------- the Script menu

    /// The Script menu's entries. Returns whether `action` was one of them.
    pub(super) fn script_status(&mut self, action: &StatusAction) -> bool {
        let StatusAction::Script(a) = action else { return false };
        match a {
            ScriptAction::Pick => self.pick_script(),
            ScriptAction::Run(path) => {
                let path = path.clone();
                let uid = self.active_tab().map(|t| t.uid);
                self.run_script(&path, uid);
            }
            ScriptAction::Forget(path) => {
                let path = path.clone();
                self.update_settings(|s| s.forget_script(&path));
            }
            ScriptAction::Stop(run) => self.core.script_stop(*run),
            ScriptAction::TogglePanel => self.script.panel_open = !self.script.panel_open,
            ScriptAction::Clear => self.script.clear_output(),
        }
        true
    }

    /// What the status bar's Script button shows.
    pub(super) fn script_menu(&self) -> crate::ui::script_panel::MenuState {
        let recent = self.settings.get(|s| s.recent_scripts.clone());
        let tab = self.active.and_then(|i| self.tabs.get(i)).map(Tab::title);
        crate::ui::script_panel::MenuState::of(&self.script, recent, tab)
    }

    /// The output panel above the status bar.
    pub(super) fn script_panel(&mut self, ui: &mut Ui, blocked: bool) {
        if self.script.saved_height.is_none() {
            self.script.saved_height = self.settings.get(|s| s.panel_height.get(PANEL_KEY).map(|h| *h as f32));
        }
        let saved = self.script.saved_height;
        let out = crate::ui::script_panel::dock(ui, &mut self.script, saved, blocked);
        if let Some(h) = out.save_height {
            self.save_script_height(h);
        }
        for a in out.actions {
            self.script_status(&StatusAction::Script(a));
        }
    }

    /// The file dialog for "Run script…".
    fn pick_script(&mut self) {
        let uid = self.active_tab().map(|t| t.uid);
        files::pick_open_filtered(
            &self.bus,
            t("script.pick_title"),
            false,
            None,
            files::Filter::scripts(),
            files::one(FilePurpose::ScriptFile { uid }),
        );
    }

    /// Starts the script at `path`; `uid` is the tab it is run from (the script's `tab`).
    pub fn run_script(&mut self, path: &str, uid: Option<u64>) {
        self.update_settings(|s| s.remember_script(path));
        self.script.panel_open = true;
        let tab = uid.and_then(|u| self.tabs.iter().find(|t| t.uid == u)).map(|t| (t.core_id.clone(), Some(t.title())));
        if let Err(e) = self.core.script_run(path, tab) {
            self.script.print(0, Stream::Err, &crate::i18n::msg(&e));
        }
    }

    /// Reads, changes and writes `settings.json`; a failure is logged (the menu keeps working).
    fn update_settings(&mut self, change: impl FnOnce(&mut tw_model::settings::Settings)) {
        if let Err(e) = self.settings.update(change) {
            log::warn!("cannot save settings.json: {e}");
        }
    }

    /// The panel's height after a drag.
    pub(super) fn save_script_height(&mut self, h: f32) {
        self.update_settings(|s| s.set_panel_height(PANEL_KEY, Some(f64::from(h))));
    }

    // ---------------------------------------------------------------- the questions

    /// The front question of a script, if one waits.
    pub(super) fn script_dialog(&mut self, ctx: &Context) {
        let Some(front) = self.script.dialogs.front_mut() else { return };
        let Some(answer) = crate::ui::script_dialogs::show(ctx, front) else { return };
        let Some(d) = self.script.dialogs.pop_front() else { return };
        d.reply.ok(match answer {
            DialogAnswer::Text(s) => Value::String(s),
            DialogAnswer::Yes(b) => Value::Bool(b),
            DialogAnswer::Choice(s) => Value::String(s),
            DialogAnswer::Dismissed => {
                if d.kind == DialogKind::Confirm {
                    Value::Bool(false)
                } else {
                    Value::Null
                }
            }
        });
    }

    // ---------------------------------------------------------------- requests

    fn script_tab(&self, tab: &str) -> Result<usize, String> {
        self.tabs.iter().position(|t| t.core_id == tab).ok_or_else(|| "The tab was closed".to_string())
    }

    /// Carries out what a script asked and answers it (now, or later for the waits and the questions).
    pub fn script_request(&mut self, req: ScriptRequest) {
        let ScriptRequest { run, id, request, reply } = req;
        match self.script_dispatch(run, id, request, &reply) {
            Ok(Some(value)) => reply.ok(value),
            Ok(None) => {}
            Err(e) => reply.err(e),
        }
    }

    /// `Ok(None)`: answered later.
    fn script_dispatch(
        &mut self,
        run: u64,
        id: u64,
        request: UiRequest,
        reply: &Reply,
    ) -> Result<Option<Value>, String> {
        let core = self.core.clone();
        let value = match request {
            UiRequest::Open { tab, target, wait, timeout } => {
                let resolved = resolve_target(&target, self.store.profiles())?;
                let uid = self.open_script_tab(resolved.profile, resolved.secret, tab);
                let tab = self.tab_by_uid(uid).expect("just opened");
                if !wait {
                    return Ok(Some(json!({ "tab": tab.core_id, "name": tab.title() })));
                }
                let for_ = WaitFor::Connected { uid, timeout: Duration::from_millis(timeout), since: Instant::now() };
                self.script.waits.push(Wait { reply: reply.clone(), for_ });
                // It may be settled already (a refused address fails at once).
                self.poll_script_waits(Instant::now());
                return Ok(None);
            }
            UiRequest::List => Value::Array(
                self.tabs
                    .iter()
                    .map(|t| json!({ "tab": t.core_id, "name": t.title(), "state": link_name(t.state.link()) }))
                    .collect(),
            ),
            UiRequest::Activate { tab } => {
                let i = self.script_tab(&tab)?;
                self.select(i);
                Value::Null
            }
            UiRequest::Close { tab } => {
                let i = self.script_tab(&tab)?;
                self.close_tab(i);
                Value::Null
            }
            UiRequest::Signal { tab, signal, value } => {
                let i = self.script_tab(&tab)?;
                let tab = &mut self.tabs[i];
                if tab.kind() != ConnectionKind::Serial {
                    return Err("DTR and RTS exist only on serial sessions".into());
                }
                tab.set_signal(&core, signal != "rts", value)?;
                Value::Null
            }
            UiRequest::Encoding { tab, encoding } => {
                let i = self.script_tab(&tab)?;
                let want = encoding.to_lowercase();
                let Some((value, _)) =
                    ENCODINGS.iter().find(|(v, l)| *v == want || l.to_lowercase().starts_with(&want))
                else {
                    let all: Vec<&str> = ENCODINGS.iter().map(|(v, _)| *v).collect();
                    return Err(format!("Unknown encoding \"{encoding}\". Use one of: {}", all.join(", ")));
                };
                self.tabs[i].set_encoding(&core, value)?;
                Value::String((*value).to_string())
            }
            UiRequest::Log { tab, path, mode } => {
                let i = self.script_tab(&tab)?;
                let tab = &mut self.tabs[i];
                match path {
                    None => tab.stop_log(&core),
                    Some(path) => {
                        tab.start_log(&core, std::path::Path::new(&path), mode.unwrap_or(LogMode::Timestamped))?
                    }
                }
                tab.state.log_path().map_or(Value::Null, |p| Value::String(p.to_string()))
            }
            UiRequest::Hdlc { tab, config } => {
                let i = self.script_tab(&tab)?;
                let tab = &mut self.tabs[i];
                tab.state.set_hdlc(config.clone());
                if config.is_none() {
                    tab.xfer.hdlc.sending = None;
                }
                if let Some(backend) = tab.backend {
                    core.hdlc_set(backend, config.clone()).map_err(|e| english(&e))?;
                }
                if let Some(cfg) = &config {
                    tab.set_hdlc_panel(&core, true);
                    tab.xfer.hdlc.config = model_hdlc(cfg);
                }
                Value::Null
            }
            UiRequest::Transfer { tab, protocol, direction, files, dest } => {
                let i = self.script_tab(&tab)?;
                self.script_transfer(i, protocol, direction, files, dest, reply)?;
                return Ok(None);
            }
            UiRequest::Status { text } => {
                self.script.set_status(run, text);
                Value::Null
            }
            UiRequest::ScriptResult { status, detail } => {
                self.script.result(run, status == "PASS", &detail);
                Value::Null
            }
            UiRequest::OpenFile { title, folder } => {
                let fallback = if folder { "script.folder_open_title" } else { "script.file_open_title" };
                let title = title.unwrap_or_else(|| t(fallback).to_string());
                let (reply, bus) = (reply.clone(), self.bus.clone());
                let answer = move |paths: Vec<PathBuf>| path_reply(reply, paths);
                if folder {
                    files::pick_folder(&bus, &title, None, answer);
                } else {
                    files::pick_open(&bus, &title, false, None, answer);
                }
                return Ok(None);
            }
            UiRequest::SaveFile { title, name } => {
                let title = title.unwrap_or_else(|| t("script.file_save_title").to_string());
                let (reply, bus) = (reply.clone(), self.bus.clone());
                let suggested = PathBuf::from(name.unwrap_or_default());
                files::pick_save(&bus, &title, suggested, move |paths| path_reply(reply, paths));
                return Ok(None);
            }
            UiRequest::Prompt { message, value } => {
                self.ask(run, id, DialogKind::Prompt, message, value.unwrap_or_default(), vec![], reply);
                return Ok(None);
            }
            UiRequest::Password { message } => {
                self.ask(run, id, DialogKind::Password, message, String::new(), vec![], reply);
                return Ok(None);
            }
            UiRequest::Confirm { message } => {
                self.ask(run, id, DialogKind::Confirm, message, String::new(), vec![], reply);
                return Ok(None);
            }
            UiRequest::Choose { message, options } => {
                self.ask(run, id, DialogKind::Choose, message, String::new(), options, reply);
                return Ok(None);
            }
        };
        Ok(Some(value))
    }

    #[allow(clippy::too_many_arguments)]
    fn ask(
        &mut self,
        run: u64,
        id: u64,
        kind: DialogKind,
        message: String,
        value: String,
        options: Vec<String>,
        reply: &Reply,
    ) {
        let script =
            self.script.run_by_id(run).map_or_else(|| t("script.dialog_title").to_string(), |r| r.name.clone());
        self.script.push_dialog(ScriptDialog {
            run,
            id,
            script,
            kind,
            message,
            value,
            options,
            focus: true,
            reply: reply.clone(),
        });
    }

    /// Opens a tab for a script: it is known to the core by the name the script gave.
    fn open_script_tab(&mut self, profile: Profile, secret: Option<String>, core_id: String) -> u64 {
        let uid = self.next_uid;
        self.next_uid += 1;
        let mut tab = Tab::new(uid, profile, secret);
        tab.core_id = core_id;
        tab.connect(&self.core, &self.bus);
        self.tabs.push(tab);
        let last = self.tabs.len() - 1;
        self.select(last);
        uid
    }

    /// `tab.send` and `tab.receive` of a script: starts the transfer; the answer comes when it ends.
    fn script_transfer(
        &mut self,
        i: usize,
        protocol: Protocol,
        direction: Direction,
        files: Vec<String>,
        dest: Option<String>,
        reply: &Reply,
    ) -> Result<(), String> {
        let core = self.core.clone();
        let tab = &mut self.tabs[i];
        if !tab.can_transfer() {
            let why = if tab.transfer_active() {
                "A file transfer is already running"
            } else {
                "The session is not connected"
            };
            return Err(why.into());
        }
        let (files, dest) = match direction {
            Direction::Send => (files.into_iter().map(PathBuf::from).collect(), None),
            Direction::Receive => {
                let dest = match dest.filter(|d| !d.is_empty()) {
                    Some(d) => d,
                    None if !xfer::is_batch(protocol) => {
                        return Err("xmodem.receive needs { file: \"name\" }".into());
                    }
                    None => core.default_download_dir().map_err(|e| english(&e))?,
                };
                (Vec::new(), Some(PathBuf::from(dest)))
            }
        };
        // What an earlier transfer left is not this one's answer.
        let _ = tab.state.take_transfer_end();
        tab.start_transfer_msg(&core, protocol, direction, files, dest, false).map_err(|e| english(&e))?;
        let uid = tab.uid;
        self.script.waits.push(Wait { reply: reply.clone(), for_: WaitFor::Transfer { uid } });
        Ok(())
    }

    // ---------------------------------------------------------------- answers that come later

    /// Answers the requests whose time has come: a tab that is connected (or has given up, or ran out of
    /// time), a transfer that has ended. Asks for another frame while any is left.
    pub fn poll_script_waits(&mut self, now: Instant) {
        let waits = std::mem::take(&mut self.script.waits);
        let mut keep = Vec::new();
        for w in waits {
            match self.settle(&w.for_, now) {
                Some(answer) => w.reply.send(answer),
                None => keep.push(w),
            }
        }
        // Waits added while answering (none today) stay.
        keep.append(&mut self.script.waits);
        self.script.waits = keep;
    }

    fn settle(&mut self, what: &WaitFor, now: Instant) -> Option<Result<Value, String>> {
        match *what {
            WaitFor::Connected { uid, timeout, since } => {
                let Some(tab) = self.tabs.iter().find(|t| t.uid == uid) else {
                    return Some(Err("The tab was closed".into()));
                };
                match tab.state.link() {
                    LinkState::Connected => Some(Ok(json!({ "tab": tab.core_id, "name": tab.title() }))),
                    LinkState::Disconnected => {
                        let why = tab.state.message().map_or_else(|| "could not connect".to_string(), english);
                        Some(Err(format!("{}: {why}", tab.title())))
                    }
                    _ if !timeout.is_zero() && now.duration_since(since) >= timeout => Some(Err(format!(
                        "{}: not connected within {} s",
                        tab.title(),
                        seconds_text(timeout.as_millis() as u64)
                    ))),
                    _ => None,
                }
            }
            WaitFor::Transfer { uid } => {
                let Some(tab) = self.tabs.iter_mut().find(|t| t.uid == uid) else {
                    return Some(Err("The tab was closed".into()));
                };
                use tw_core::session_state::TransferEnd;
                match tab.state.take_transfer_end()? {
                    TransferEnd::Done { files, bytes, elapsed_ms } => {
                        let files: Vec<Value> =
                            files.iter().map(|f| json!({ "name": f.name, "path": f.path, "bytes": f.bytes })).collect();
                        Some(Ok(json!({ "files": files, "bytes": bytes, "elapsedMs": elapsed_ms })))
                    }
                    TransferEnd::Failed(why) => Some(Err(why)),
                }
            }
        }
    }

    /// Once a frame: answers what is due, and asks for the next check while something waits.
    pub(super) fn script_frame(&mut self, ctx: &Context) {
        self.poll_script_waits(Instant::now());
        if !self.script.waits.is_empty() {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }
}

/// The answer of a file dialog: the path, or `null` when cancelled.
fn path_reply(reply: Reply, paths: Vec<PathBuf>) -> AppEvent {
    let value = paths.first().map_or(Value::Null, |p| Value::String(p.display().to_string()));
    AppEvent::ScriptReply { reply, value }
}

fn link_name(link: LinkState) -> &'static str {
    match link {
        LinkState::Connecting => "connecting",
        LinkState::Connected => "connected",
        LinkState::Reconnecting => "reconnecting",
        LinkState::Disconnected => "disconnected",
    }
}

#[cfg(test)]
#[path = "app_script_tests.rs"]
mod tests;
