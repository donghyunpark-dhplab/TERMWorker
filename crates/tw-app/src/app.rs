//! The app: the window layout, the tabs, and the glue between the screens (`ui/`), the tabs
//! (`tab.rs`) and the core.
//!
//! One frame ([`App::show`]): drain the events other threads sent, take the shortcuts, draw the status
//! bar, the sidebar, the tab bar and the terminal (or the welcome screen), then the dialogs and toasts.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, Context, Event, Key, Modifiers, Rect, Ui};
use tw_core::events::CoreEvent;
use tw_core::logger::LogMode;
use tw_core::transport::LinkState;
use tw_core::Core;
use tw_model::profiles::{new_id, profile_from_connection, Connection, ConnectionKind, Profile};
use worker_ui::dialog::{confirm_with_focus, Answer, ConfirmFocus, ConfirmTexts};
use worker_ui::panel::SidePanel;
use worker_ui::toast::{ToastLevel, ToastTexts, Toasts};

use crate::events::{AppEvent, Bus, FilePurpose};
use crate::i18n::{t, tf};
use crate::netcfg::{NetBackend, NetcfgDialog, RealNet};
use crate::script_host::ScriptHost;
use crate::settings_store::SettingsHandle;
use crate::store::Store;
use crate::tab::{FindBar, Tab};
use crate::tftp::{Outward, TftpModel};
use crate::ui::find_bar::{self, FindActions};
use crate::ui::path_ask::{self, AskAnswer, PathAsk};
use crate::ui::prompts::{self, SecretAnswer};
use crate::ui::session_dialog::{Outcome, SessionDialog};
use crate::ui::sidebar::{self, SidebarAction, SidebarState};
use crate::ui::status_bar::{self, StatusAction, TftpState};
use crate::ui::tab_bar::{self, TabAction, TabItem};
use crate::ui::tftp_panel::{self, PanelEnv};
use crate::ui::welcome::{self, WelcomeAction};
use crate::{files, files::SUPPORTED as FILE_DIALOGS, util};

/// Below this window width the sidebar starts closed (the width of `SidePanel::fold_below`).
const SIDEBAR_FOLD_BELOW: f32 = 900.0;

pub struct App {
    core: Core,
    bus: Bus,
    rx: Receiver<AppEvent>,
    store: Store,
    tabs: Vec<Tab>,
    active: Option<usize>,
    next_uid: u64,
    sidebar: SidebarState,
    sidebar_open: bool,
    sidebar_decided: bool,
    dialog: Option<SessionDialog>,
    delete_ask: Option<String>,
    /// File dialogs the system could not show, asked in the app one at a time (first is on screen).
    path_asks: std::collections::VecDeque<PathAsk>,
    toasts: Toasts,
    settings: SettingsHandle,
    net: Arc<dyn NetBackend>,
    tftp: TftpModel,
    netcfg: Option<NetcfgDialog>,
    /// The Simulator's rules, questions and files (`app_sim.rs`).
    sim: sim_app::SimUi,
    /// Scripts: runs, output, questions (`app_script.rs`).
    script: ScriptHost,
    /// Upload to board: the run of each tab and its window (`app_upload.rs`).
    upload: upload_app::UploadHost,
    /// The terminal's rectangle of the last frame (toasts keep clear of it).
    terminal_rect: Rect,
    /// What the last frame drew, for the screen tests.
    #[cfg(test)]
    last: FrameInfo,
}

/// What a frame drew, for the screen tests.
#[cfg(test)]
#[derive(Default, Clone)]
struct FrameInfo {
    tab_bar: Option<Vec<Rect>>,
    status: Option<(u8, bool, Vec<status_bar::Item>, Rect)>,
    terminal: Option<Rect>,
    welcome: bool,
}

impl App {
    /// `config_dir`: where `sessions.json` and `known_hosts` live (the same folder as 0.3.2).
    pub fn new(ctx: &Context, config_dir: PathBuf) -> App {
        App::with_net(ctx, config_dir, Arc::new(RealNet))
    }

    /// [`App::new` with the system's network calls given (a fake in the tests).
    pub fn with_net(ctx: &Context, config_dir: PathBuf, net: Arc<dyn NetBackend>) -> App {
        let (tx, rx) = channel();
        let bus = Bus::new(tx, ctx.clone());
        let core = Core::new(config_dir.clone(), bus.core_sink());
        let store = Store::load(&config_dir);
        let mut toasts = Toasts::new();
        let (settings, note) = SettingsHandle::load(&config_dir);
        if let Some(note) = note {
            toasts.push(ToastLevel::Error, crate::i18n::model_msg(&note), None, None);
        }
        let tftp = TftpModel::new(core.clone(), bus.clone(), settings.clone(), net.clone());
        let sim = sim_app::SimUi::new(&settings);
        if let Some(e) = &store.error {
            toasts.push(
                ToastLevel::Error,
                tf("error.read_sessions", &[("reason", &crate::i18n::model_msg(e))]),
                None,
                None,
            );
        }
        App {
            core,
            bus,
            rx,
            store,
            tabs: Vec::new(),
            active: None,
            next_uid: 1,
            sidebar: SidebarState::default(),
            sidebar_open: true,
            sidebar_decided: false,
            dialog: None,
            delete_ask: None,
            path_asks: Default::default(),
            toasts,
            settings,
            net,
            tftp,
            netcfg: None,
            sim,
            script: ScriptHost::default(),
            upload: Default::default(),
            terminal_rect: Rect::NOTHING,
            #[cfg(test)]
            last: FrameInfo::default(),
        }
    }

    // ---------------------------------------------------------------- tabs

    /// Opens a tab for `profile` and connects it.
    pub fn open_profile(&mut self, profile: Profile, secret: Option<String>) {
        let uid = self.next_uid;
        self.next_uid += 1;
        let mut tab = Tab::new(uid, profile, secret);
        tab.connect(&self.core, &self.bus);
        self.tabs.push(tab);
        let last = self.tabs.len() - 1;
        self.select(last);
    }

    pub fn select(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        if self.active != Some(index) {
            // The find bar closes when the tab changes (0.3.2).
            if let Some(old) = self.active.and_then(|i| self.tabs.get_mut(i)) {
                if old.find.take().is_some() {
                    old.view.clear_find();
                }
            }
        }
        self.active = Some(index);
    }

    pub fn close_tab(&mut self, index: usize) {
        if index >= self.tabs.len() {
            return;
        }
        let mut tab = self.tabs.remove(index);
        tab.close(&self.core);
        self.sim_tab_closed(&tab.core_id);
        self.upload_tab_closed(tab.uid);
        self.active = if self.tabs.is_empty() {
            None
        } else {
            let was = self.active.unwrap_or(0);
            let next = if index < was { was - 1 } else { was.min(self.tabs.len() - 1) };
            Some(next)
        };
    }

    fn cycle(&mut self, step: isize) {
        let n = self.tabs.len() as isize;
        if n < 2 {
            return;
        }
        let from = self.active.unwrap_or(0) as isize;
        self.select((from + step).rem_euclid(n) as usize);
    }

    fn active_tab(&mut self) -> Option<&mut Tab> {
        self.active.and_then(|i| self.tabs.get_mut(i))
    }

    fn tab_by_uid(&mut self, uid: u64) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.uid == uid)
    }

    // ---------------------------------------------------------------- sessions and dialogs

    fn ports(&self) -> Vec<tw_core::transport::serial::PortInfo> {
        self.core.list_serial_ports()
    }

    pub fn open_new_dialog(&mut self, kind: ConnectionKind) {
        let ports = self.ports();
        self.dialog = Some(SessionDialog::new(kind, ports));
    }

    fn open_edit_dialog(&mut self, id: &str) {
        if let Some(p) = self.store.get(id).cloned() {
            let ports = self.ports();
            self.dialog = Some(SessionDialog::edit(&p, ports));
        }
    }

    /// A saved session is opened by its id.
    fn open_saved(&mut self, id: &str) {
        if let Some(p) = self.store.get(id).cloned() {
            self.open_profile(p, None);
        }
    }

    /// An address typed in the quick-connect box: opens at once, except an SSH address without a user
    /// name, which needs the dialog (0.3.2).
    fn quick_connect(&mut self, connection: Connection) {
        if matches!(&connection, Connection::Ssh(s) if s.username.trim().is_empty()) {
            let ports = self.ports();
            self.dialog = Some(SessionDialog::from_connection(connection, ports));
            return;
        }
        let profile = profile_from_connection(new_id(), connection, None);
        self.open_profile(profile, None);
    }

    fn apply_outcome(&mut self, outcome: Outcome) {
        let Outcome::Submit { profile, secret, save, connect } = outcome else { return };
        if save {
            self.store.upsert(profile.clone());
            self.report_store_error();
        }
        self.upload_profile_saved(&profile);
        if connect {
            self.open_profile(profile, secret);
        }
    }

    fn report_store_error(&mut self) {
        if let Some(e) = self.store.error.take() {
            self.toasts.push(
                ToastLevel::Error,
                tf("error.save_sessions", &[("reason", &crate::i18n::model_msg(&e))]),
                None,
                None,
            );
        }
    }

    fn apply_sidebar(&mut self, action: SidebarAction) {
        match action {
            SidebarAction::Open(id) => self.open_saved(&id),
            SidebarAction::Quick(c) => self.quick_connect(c),
            SidebarAction::New => self.open_new_dialog(ConnectionKind::Serial),
            // Needs the egui context: handled where the sidebar is drawn.
            SidebarAction::About => {}
            SidebarAction::Edit(id) => self.open_edit_dialog(&id),
            SidebarAction::Duplicate(id) => {
                self.store.duplicate(&id, |name| tf("sidebar.copy_name", &[("name", name)]));
                self.report_store_error();
            }
            SidebarAction::Delete(id) => self.delete_ask = Some(id),
        }
    }

    // ---------------------------------------------------------------- events from other threads

    /// Takes every event that arrived. Returns whether there was any.
    pub fn drain_events(&mut self) -> bool {
        let mut any = false;
        while let Ok(ev) = self.rx.try_recv() {
            any = true;
            match ev {
                AppEvent::Session { uid, generation, event } => {
                    if let Some(tab) = self.tab_by_uid(uid) {
                        tab.on_event(generation, event);
                    }
                }
                AppEvent::Core(ev) => self.on_core_event(ev),
                AppEvent::Net(ev) => {
                    if let Some(d) = &mut self.netcfg {
                        d.on_event(*ev);
                    }
                }
                AppEvent::File { purpose, path } => self.on_file(purpose, path),
                AppEvent::FileAsk(ask) => self.path_asks.push_back(PathAsk::new(*ask)),
                AppEvent::Xfer { pick, paths } => self.on_xfer_pick(pick, paths),
                AppEvent::ScriptReply { reply, value } => reply.ok(value),
                AppEvent::Upload { uid, run, event } => self.on_upload_event(uid, run, event),
                AppEvent::UploadFiles(paths) => {
                    if let Some(d) = &mut self.dialog {
                        d.add_upload_files(&paths);
                    }
                }
            }
        }
        any
    }

    /// Script runs and the TFTP server (`app_script.rs`).
    fn on_core_event(&mut self, ev: CoreEvent) {
        self.on_script_event(ev);
    }

    fn on_file(&mut self, purpose: FilePurpose, path: Option<PathBuf>) {
        if self.sim_on_file(purpose, &path) {
            return;
        }
        let Some(path) = path else { return };
        match purpose {
            FilePurpose::KeyFile => {
                if let Some(d) = &mut self.dialog {
                    d.set_key_path(&path.display().to_string());
                }
            }
            FilePurpose::LogFile { uid, mode } => self.start_log(uid, &path, mode),
            FilePurpose::TftpFolder => self.tftp.set_folder(&path),
            FilePurpose::SimOpen { .. } | FilePurpose::SimSave { .. } | FilePurpose::SimExport { .. } => {}
            FilePurpose::ScriptFile { uid } => self.run_script(&path.display().to_string(), uid),
        }
    }

    fn start_log(&mut self, uid: u64, path: &Path, mode: LogMode) {
        let core = self.core.clone();
        let Some(tab) = self.tab_by_uid(uid) else { return };
        match tab.start_log(&core, path, mode) {
            Ok(()) => {
                let shown = tab.state.log_path().map(PathBuf::from).unwrap_or_else(|| path.to_path_buf());
                let folder = shown.parent().map(Path::to_path_buf);
                self.toasts.push_path(ToastLevel::Success, t("log.started").to_string(), &shown, None, folder);
            }
            Err(e) => {
                self.toasts.push(ToastLevel::Error, tf("log.err_start", &[("reason", &e)]), None, None);
            }
        }
    }

    // ---------------------------------------------------------------- shortcuts

    fn modal_open(&self) -> bool {
        self.dialog.is_some()
            || self.delete_ask.is_some()
            || self.netcfg.is_some()
            || !self.path_asks.is_empty()
            || self.sim.has_ask()
            || self.upload.has_ask()
            || !self.script.dialogs.is_empty()
            || self.active.and_then(|i| self.tabs.get(i)).is_some_and(Tab::needs_attention)
    }

    fn shortcuts(&mut self, ctx: &Context) {
        if self.modal_open() {
            return;
        }
        let both = Modifiers::CTRL | Modifiers::SHIFT;
        enum Key_ {
            Prev,
            Next,
            New,
            Close,
            Find,
            Sidebar,
            Copy,
            Paste,
            Quick,
            Upload,
        }
        // Ctrl+Shift+Enter is [Upload to board] on an SSH tab only (elsewhere it stays the terminal's). It is taken here,
        // before the terminal sees it (the terminal would send CR); no remote program or IBus uses it.
        let ssh_tab = self.active.and_then(|i| self.tabs.get(i)).is_some_and(|t| t.kind() == ConnectionKind::Ssh);
        let mut pressed = Vec::new();
        ctx.input_mut(|i| {
            // Shift variants first: `consume_key` ignores an extra Shift.
            if i.consume_key(both, Key::Tab) {
                pressed.push(Key_::Prev);
            } else if i.consume_key(Modifiers::CTRL, Key::Tab) {
                pressed.push(Key_::Next);
            }
            if i.consume_key(Modifiers::CTRL, Key::PageUp) {
                pressed.push(Key_::Prev);
            }
            if i.consume_key(Modifiers::CTRL, Key::PageDown) {
                pressed.push(Key_::Next);
            }
            for (key, what) in [
                (Key::T, Key_::New),
                (Key::W, Key_::Close),
                (Key::F, Key_::Find),
                (Key::B, Key_::Sidebar),
                (Key::C, Key_::Copy),
                (Key::V, Key_::Paste),
            ] {
                if i.consume_key(both, key) {
                    // The OS-level copy and paste events of the same press are ours too.
                    match what {
                        Key_::Copy => i.events.retain(|e| !matches!(e, Event::Copy)),
                        Key_::Paste => i.events.retain(|e| !matches!(e, Event::Paste(_))),
                        _ => {}
                    }
                    pressed.push(what);
                }
            }
            if i.consume_key(Modifiers::CTRL, Key::K) {
                pressed.push(Key_::Quick);
            }
            if ssh_tab && i.consume_key(both, Key::Enter) {
                pressed.push(Key_::Upload);
            }
        });
        for p in pressed {
            match p {
                Key_::Prev => self.cycle(-1),
                Key_::Next => self.cycle(1),
                Key_::New => self.open_new_dialog(ConnectionKind::Serial),
                Key_::Close => {
                    if let Some(i) = self.active {
                        self.request_close_tab(i);
                    }
                }
                Key_::Find => self.open_find(),
                Key_::Sidebar => self.sidebar_open = !self.sidebar_open,
                Key_::Copy => self.copy_selection(ctx),
                Key_::Paste => self.paste(),
                Key_::Quick => {
                    self.sidebar_open = true;
                    self.sidebar.focus_query = true;
                }
                Key_::Upload => {
                    if let Some(uid) = self.active_tab().map(|t| t.uid) {
                        self.upload_press(uid);
                    }
                }
            }
        }
    }

    // ---------------------------------------------------------------- terminal actions

    fn open_find(&mut self) {
        let Some(tab) = self.active_tab() else { return };
        let prefill = tab.view.selection_text().and_then(|s| s.lines().next().map(str::to_string)).unwrap_or_default();
        match &mut tab.find {
            Some(bar) => {
                if !prefill.is_empty() {
                    bar.query = prefill;
                }
                bar.focus = true;
            }
            None => tab.find = Some(FindBar { query: prefill, focus: true, ..FindBar::default() }),
        }
    }

    fn run_find(&mut self, backwards: bool) {
        let Some(tab) = self.active_tab() else { return };
        let Some(bar) = &mut tab.find else { return };
        if bar.query.is_empty() {
            bar.not_found = false;
            tab.view.clear_find();
            return;
        }
        let (query, case) = (bar.query.clone(), bar.case_sensitive);
        let found = tab.view.find(&query, case, backwards);
        if let Some(bar) = &mut tab.find {
            bar.not_found = !found;
        }
    }

    fn copy_selection(&mut self, ctx: &Context) {
        if let Some(text) = self.active_tab().and_then(|t| t.view.selection_text()).filter(|s| !s.is_empty()) {
            ctx.copy_text(text);
        }
    }

    /// Right click in the terminal (0.3.2): a selection is copied and cleared, else the clipboard is pasted.
    fn right_click(&mut self, ctx: &Context) {
        let has = self.active_tab().and_then(|t| t.view.selection_text()).is_some_and(|s| !s.is_empty());
        if has {
            self.copy_selection(ctx);
            if let Some(t) = self.active_tab() {
                t.view.clear_selection();
            }
        } else {
            self.paste();
        }
    }

    fn paste(&mut self) {
        let text = match arboard::Clipboard::new().and_then(|mut c| c.get_text()) {
            Ok(t) => t,
            Err(e) => {
                self.toasts.push(ToastLevel::Error, tf("error.paste", &[("reason", &e.to_string())]), None, None);
                return;
            }
        };
        let (core, bus) = (self.core.clone(), self.bus.clone());
        if let Some(tab) = self.active_tab() {
            let bytes = tab.view.paste_bytes(&text);
            tab.input(&bytes, &core, &bus);
        }
    }

    fn apply_status(&mut self, action: StatusAction) {
        if self.upload_status(&action) {
            return;
        }
        if self.xfer_status(&action) || self.script_status(&action) {
            return;
        }
        if self.sim_status(&action) {
            return;
        }
        if action == StatusAction::ToggleTftp {
            let open = !self.tftp.open;
            self.tftp.set_open(open);
            return;
        }
        let core = self.core.clone();
        let Some(tab) = self.active_tab() else { return };
        let result = match action {
            StatusAction::ToggleTftp => Ok(()),
            StatusAction::ToggleSignal { dtr } => {
                let now = if dtr { tab.signals.dtr } else { tab.signals.rts };
                tab.set_signal(&core, dtr, !now)
            }
            StatusAction::Break => tab.send_break(&core),
            StatusAction::SetEncoding(label) => tab.set_encoding(&core, &label),
            StatusAction::LocalEcho(on) => {
                tab.set_local_echo(on);
                Ok(())
            }
            StatusAction::ImplicitCr(on) => {
                tab.set_implicit_cr(on);
                Ok(())
            }
            StatusAction::ClearScrollback => {
                tab.view.clear_scrollback();
                Ok(())
            }
            StatusAction::Transfer(_)
            | StatusAction::HdlcPanel
            | StatusAction::ToggleSim
            | StatusAction::Script(_)
            | StatusAction::Upload
            | StatusAction::UploadStop => Ok(()),
            StatusAction::StopLog => {
                tab.stop_log(&core);
                Ok(())
            }
            StatusAction::StartLog(mode) => {
                let uid = tab.uid;
                let name = tab.title();
                match core.default_log_path(&name) {
                    Ok(path) => {
                        let path = PathBuf::from(path);
                        if FILE_DIALOGS {
                            files::pick_save(
                                &self.bus,
                                t("log.file_title"),
                                path,
                                files::one(FilePurpose::LogFile { uid, mode }),
                            );
                        } else {
                            self.start_log(uid, &path, mode);
                        }
                        Ok(())
                    }
                    Err(e) => Err(crate::i18n::msg(&e)),
                }
            }
        };
        if let Err(e) = result {
            self.toasts.push(ToastLevel::Error, e, None, None);
        }
    }

    // ---------------------------------------------------------------- the frame

    /// One frame of the whole window.
    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.drain_events();
        self.script_frame(&ctx);
        self.pump_text(&ctx);
        self.sim_window_close(&ctx);
        if !self.sidebar_decided {
            self.sidebar_decided = true;
            self.sidebar_open = ctx.content_rect().width() >= SIDEBAR_FOLD_BELOW;
        }
        self.shortcuts(&ctx);
        let force = self.netcfg.as_mut().is_some_and(|d| std::mem::take(&mut d.changed));
        self.tftp.tick(&ctx, force);
        #[cfg(test)]
        {
            self.last = FrameInfo::default();
        }

        // While a dialog or question is open the screen behind it takes no clicks and no focus (SRF-2).
        // Each panel disables its own content: a root `Ui` disabled before the panels would draw the
        // panel fills half transparent, and the window behind the scrim far darker than SRF-2.
        let modal = self.modal_open() || crate::about::is_open(&ctx);
        let block = move |ui: &mut Ui| {
            if modal {
                ui.disable();
            }
        };
        let status_resp = egui::Panel::bottom("status_bar").frame(worker_ui::theme::bar_frame(&ctx)).show(ui, |ui| {
            block(ui);
            let tftp = TftpState {
                open: self.tftp.open,
                running: self.tftp.running(),
                active: self.tftp.active_count(),
                port: self.tftp.shown_port(),
                folder: self.tftp.status.config.as_ref().map(|c| c.folder.clone()).unwrap_or_default(),
            };
            let sim = self.sim_button_state();
            let script = self.script_menu();
            let upload = self.upload_button();
            let out = status_bar::show(ui, self.active.and_then(|i| self.tabs.get(i)), tftp, &sim, &script, &upload);
            #[cfg(test)]
            {
                self.last.status = Some((out.tier, out.has_more, out.shown.clone(), out.left));
            }
            for a in out.actions {
                self.apply_status(a);
            }
        });
        let status_h = status_resp.response.rect.height();
        self.script_panel(ui, modal);

        if self.sidebar_open {
            let panel = SidePanel::default();
            egui::Panel::left("sidebar")
                .resizable(true)
                .size_range(panel.min_width..=panel.max_width)
                .default_size(panel.default_width)
                .show(ui, |ui| {
                    block(ui);
                    for a in sidebar::show(ui, &self.store, &mut self.sidebar) {
                        if a == SidebarAction::About {
                            crate::about::open(ui.ctx());
                        }
                        self.apply_sidebar(a);
                    }
                });
        }

        egui::CentralPanel::default().show(ui, |ui| {
            block(ui);
            self.central(ui);
        });

        self.dialogs(&ctx);
        crate::about::show(&ctx);
        self.script_dialog(&ctx);
        self.upload_windows(&ctx);
        self.adapters_dialog(&ctx);
        self.prompts(&ctx);
        self.xfer_overlays(&ctx);
        self.sim_dialogs(&ctx);
        self.path_ask_dialog(&ctx);
        self.flush_resizes(&ctx);
        let texts = ToastTexts { open_folder: t("toast.open_folder"), dismiss: t("toast.dismiss") };
        let out = self.toasts.show(&ctx, &texts, status_h, &[self.terminal_rect]);
        for folder in out.open_folder {
            util::open_folder(&folder);
        }
        worker_ui::focus::paint_ring(&ctx);
    }

    fn central(&mut self, ui: &mut Ui) {
        self.tftp_panel(ui);
        self.sim_panel(ui);
        let items: Vec<TabItem> = self
            .tabs
            .iter()
            .map(|t| TabItem {
                title: t.title(),
                kind: t.kind(),
                link: t.state.link(),
                attention: t.needs_attention(),
                recording: t.is_recording(),
            })
            .collect();
        let bar = tab_bar::show(ui, &items, self.active, self.sidebar_open);
        #[cfg(test)]
        {
            self.last.tab_bar = Some(bar.tabs.clone());
        }
        for a in bar.actions {
            match a {
                TabAction::Select(i) => self.select(i),
                TabAction::Close(i) => self.request_close_tab(i),
                TabAction::New => self.open_new_dialog(ConnectionKind::Serial),
                TabAction::ToggleSidebar => self.sidebar_open = !self.sidebar_open,
            }
        }
        ui.separator();
        if self.active.is_none() {
            #[cfg(test)]
            {
                self.last.welcome = true;
            }
            let sessions = self.store.filtered("");
            match welcome::show(ui, &sessions) {
                Some(WelcomeAction::New(kind)) => self.open_new_dialog(kind),
                Some(WelcomeAction::Open(id)) => self.open_saved(&id),
                Some(WelcomeAction::About) => crate::about::open(ui.ctx()),
                None => {}
            }
            return;
        }
        self.terminal(ui);
    }

    fn terminal(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let modal = self.modal_open();
        let now = Instant::now();
        let (core, bus) = (self.core.clone(), self.bus.clone());
        let Some(i) = self.active else { return };
        let tab = &mut self.tabs[i];
        let find_open = tab.find.is_some();
        let enabled = !modal && !tab.transfer_active();
        let docked = crate::ui::hdlc_panel::dock(ui, tab);
        let out = tab.view.show(ui, enabled);
        let rect = out.response.rect;
        self.terminal_rect = rect;
        #[cfg(test)]
        {
            self.last.terminal = Some(rect);
        }
        if !out.send.is_empty() {
            tab.input(&out.send, &core, &bus);
        }
        if let Some(size) = out.resized {
            tab.resized(size, now);
        }
        // Copy on select: when a drag ends with something selected (PuTTY style).
        if out.response.drag_stopped() {
            if let Some(text) = tab.view.selection_text().filter(|s| !s.is_empty()) {
                ctx.copy_text(text);
            }
        }
        // The terminal takes the keyboard unless a dialog, a menu or the find field has it.
        if !modal && !find_open && out.response.ctx.memory(|m| m.focused().is_none()) {
            out.response.request_focus();
        }
        // Right click as in 0.3.2: copy the selection and clear it, or paste when nothing is selected.
        if out.context_menu.is_some() {
            self.right_click(&ctx);
        }
        self.apply_hdlc(docked.actions, docked.save_height);
        self.find_bar(&ctx, rect);
    }

    fn find_bar(&mut self, ctx: &Context, area: Rect) {
        let Some(tab) = self.active_tab() else { return };
        let Some(bar) = &mut tab.find else { return };
        let FindActions { changed, next, prev, close } = find_bar::show(ctx, area, bar);
        if close {
            tab.find = None;
            tab.view.clear_find();
            return;
        }
        if changed {
            self.run_find(false);
        }
        if next {
            self.run_find(false);
        }
        if prev {
            self.run_find(true);
        }
    }

    /// The TFTP panel above the status bar.
    fn tftp_panel(&mut self, ui: &mut Ui) {
        let tab =
            self.active.and_then(|i| self.tabs.get(i)).map(|t| (t.title(), t.state.link() == LinkState::Connected));
        for o in tftp_panel::show_panel(ui, &mut self.tftp, &PanelEnv { tab }) {
            match o {
                Outward::Type(text) => self.type_into_active(&text),
                Outward::Adapters(ip) => self.open_adapters(ip),
            }
        }
    }

    /// Text typed into the active terminal like a paste (the user presses Enter).
    fn type_into_active(&mut self, text: &str) {
        let (core, bus) = (self.core.clone(), self.bus.clone());
        if let Some(tab) = self.active_tab() {
            let bytes = tab.view.paste_bytes(text);
            tab.input(&bytes, &core, &bus);
        }
    }

    fn open_adapters(&mut self, focus_ip: Option<String>) {
        self.netcfg = Some(NetcfgDialog::open(self.net.clone(), self.bus.clone(), self.settings.clone(), focus_ip));
    }

    fn adapters_dialog(&mut self, ctx: &Context) {
        if let Some(d) = &mut self.netcfg {
            crate::ui::netcfg_dialog::show(ctx, d);
            if !d.open {
                self.netcfg = None;
                self.tftp.tick(ctx, true);
            }
        }
    }

    fn dialogs(&mut self, ctx: &Context) {
        if let Some(dialog) = &mut self.dialog {
            let (mut rescan, mut browse) = (false, false);
            let result = dialog.show(ctx, &mut rescan, &mut browse);
            if rescan {
                let ports = self.core.list_serial_ports();
                if let Some(d) = &mut self.dialog {
                    d.set_ports(ports);
                }
            }
            if self.dialog.as_mut().is_some_and(|d| std::mem::take(&mut d.upload.browse)) && FILE_DIALOGS {
                files::pick_open(&self.bus, t("upload.browse_title"), true, None, AppEvent::UploadFiles);
            }
            if browse && FILE_DIALOGS {
                files::pick_open(&self.bus, t("session.browse_title"), false, None, files::one(FilePurpose::KeyFile));
            }
            if let Some(outcome) = result {
                self.dialog = None;
                self.apply_outcome(outcome);
            }
        }
        if let Some(id) = self.delete_ask.clone() {
            let name = self.store.get(&id).map(|p| p.name.clone()).unwrap_or_default();
            let text = tf("sidebar.delete_text", &[("name", &name)]);
            let texts = ConfirmTexts {
                title: t("sidebar.delete_title"),
                text: &text,
                primary: t("common.btn_delete"),
                cancel: t("common.btn_cancel"),
            };
            match confirm_with_focus(ctx, "delete-session", &texts, ConfirmFocus::Cancel).answer {
                Some(Answer::Primary) => {
                    self.store.delete(&id);
                    self.report_store_error();
                    self.delete_ask = None;
                }
                Some(Answer::Cancel) => self.delete_ask = None,
                None => {}
            }
        }
    }

    /// The password and host-key questions of the active tab.
    /// The in-app path entry of the file dialog that has no system window.
    fn path_ask_dialog(&mut self, ctx: &Context) {
        let Some(front) = self.path_asks.front_mut() else { return };
        let Some(answer) = path_ask::show(ctx, front) else { return };
        let Some(done) = self.path_asks.pop_front() else { return };
        let paths = match answer {
            AskAnswer::Ok(paths) => paths,
            AskAnswer::Cancel => Vec::new(),
        };
        self.bus.send((done.ask.reply)(paths));
    }

    fn prompts(&mut self, ctx: &Context) {
        if self.dialog.is_some() || self.delete_ask.is_some() {
            return;
        }
        let (core, bus) = (self.core.clone(), self.bus.clone());
        let Some(tab) = self.active_tab() else { return };
        if let Some(prompt) = tab.state.host_key().cloned() {
            if let Some(decision) = prompts::host_key_dialog(ctx, &prompt) {
                tab.answer_host_key(&core, decision);
            }
        } else if tab.state.secret_prompt().is_some() {
            match prompts::secret_dialog(ctx, tab) {
                Some(SecretAnswer::Submit) => tab.provide_secret(&core, &bus),
                Some(SecretAnswer::Cancel) => tab.cancel_secret(),
                None => {}
            }
        }
    }

    /// Gives queued session text to the views, about 6 ms per frame in all, active tab first;
    /// asks for another frame while text is left.
    fn pump_text(&mut self, ctx: &Context) {
        let mut left = Duration::from_millis(6);
        let mut more = false;
        let order: Vec<usize> =
            self.active.into_iter().chain((0..self.tabs.len()).filter(|i| Some(*i) != self.active)).collect();
        for i in order {
            let start = Instant::now();
            more |= self.tabs[i].pump(left);
            left = left.saturating_sub(start.elapsed());
            if left.is_zero() {
                more = true;
                break;
            }
        }
        if more {
            ctx.request_repaint();
        }
    }

    /// Sends the sizes whose debounce time has passed, and asks for a repaint when one is still due.
    fn flush_resizes(&mut self, ctx: &Context) {
        let now = Instant::now();
        let mut wait: Option<Duration> = None;
        for tab in &mut self.tabs {
            if let Some(d) = tab.flush_resize(&self.core, now) {
                wait = Some(wait.map_or(d, |w| w.min(d)));
            }
        }
        if let Some(d) = wait {
            ctx.request_repaint_after(d);
        }
    }

    /// The window is closing: every session is closed.
    pub fn shutdown(&mut self) {
        for tab in &mut self.tabs {
            tab.close(&self.core);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        self.shutdown();
    }
}

#[path = "app_xfer.rs"]
mod xfer;

#[path = "app_sim.rs"]
mod sim_app;

#[path = "app_script.rs"]
mod script_glue;

#[path = "app_upload.rs"]
mod upload_app;

#[path = "app_sim_hook.rs"]
mod sim_hook;

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "tools_tests.rs"]
mod tools_tests;
