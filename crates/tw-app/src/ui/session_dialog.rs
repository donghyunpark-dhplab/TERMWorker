//! The New/Edit session dialog (0.3.2 `ConnectDialog`): kind, name, the fields of the kind, terminal
//! options, and Connect or Save. Passwords and passphrases stay in this struct and go to the tab; they are
//! never part of the saved profile.

use eframe::egui::{self, Context, TextEdit, Ui};
use tw_core::transport::serial::PortInfo;
use tw_model::profiles::{
    auto_name, default_connection, new_id, Connection, ConnectionKind, EnterSends, FlowControl, Parity, Profile,
    SshAuth, TerminalOptions, BAUD_RATES, ENCODINGS,
};
use worker_ui::dialog::{right_row, Answer, Dialog, DialogButtons};
use worker_ui::fold::Fold;
use worker_ui::icons::{icon_text, Icon as WIcon, ICON_SMALL};
use worker_ui::widgets::{icon_only_button, segmented, text_input, Choice, FormGrid};

use crate::i18n::t;
use crate::icons::{kind_icon, Icon};
use crate::tab::kind_name;
use crate::text;
use crate::ui::upload_settings::{self, UploadUi};

/// The content width of the dialog, whatever the kind and the language (WIN-2).
pub const WIDTH: f32 = 560.0;

/// What a port is called on screen: the device's own name, else a text of the screen's language for its kind.
fn port_description(p: &PortInfo) -> String {
    if !p.description.is_empty() {
        return p.description.clone();
    }
    let key = match p.kind {
        "usb" => "session.port_kind_usb",
        "pci" => "session.port_kind_pci",
        "bluetooth" => "session.port_kind_bluetooth",
        _ => "session.port_kind_unknown",
    };
    t(key).to_string()
}

const KINDS: [ConnectionKind; 4] =
    [ConnectionKind::Serial, ConnectionKind::Ssh, ConnectionKind::Telnet, ConnectionKind::Raw];

fn slot(kind: ConnectionKind) -> usize {
    KINDS.iter().position(|k| *k == kind).unwrap_or(0)
}

/// What the user asked for when the dialog closed.
// One value per closed dialog: the size difference does not matter.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    Cancel,
    Submit {
        profile: Profile,
        /// Password or key passphrase for this tab only (never saved).
        secret: Option<String>,
        /// Put the profile in the saved sessions.
        save: bool,
        /// Open a tab.
        connect: bool,
    },
}

/// Which field a problem belongs to, so the message sits under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    SerialPort,
    Baud,
    Host,
    Port,
    User,
    KeyFile,
}

/// The first problem of a connection, like `validate_connection` but as a field and a dictionary key.
pub fn first_error(c: &Connection) -> Option<(Field, &'static str)> {
    let blank = |s: &str| s.trim().is_empty();
    match c {
        Connection::Serial(s) => {
            if blank(&s.port) {
                Some((Field::SerialPort, "session.err_port"))
            } else if s.baud_rate == 0 {
                Some((Field::Baud, "session.err_baud"))
            } else {
                None
            }
        }
        Connection::Ssh(s) => {
            if blank(&s.host) {
                Some((Field::Host, "session.err_host"))
            } else if blank(&s.username) {
                Some((Field::User, "session.err_user"))
            } else if s.auth == SshAuth::PublicKey && blank(s.key_path.as_deref().unwrap_or("")) {
                Some((Field::KeyFile, "session.err_key"))
            } else if s.port == 0 {
                Some((Field::Port, "session.err_port_range"))
            } else {
                None
            }
        }
        Connection::Telnet(s) | Connection::Raw(s) => {
            if blank(&s.host) {
                Some((Field::Host, "session.err_host"))
            } else if s.port == 0 {
                Some((Field::Port, "session.err_port_range"))
            } else {
                None
            }
        }
    }
}

pub struct SessionDialog {
    /// `Some` when editing a saved session.
    edit_id: Option<String>,
    id: String,
    pub kind: ConnectionKind,
    drafts: [Connection; 4],
    /// The text of the number fields, so half-typed text is kept: the port of each kind, then the baud rate.
    port_text: [String; 4],
    baud_text: String,
    name: String,
    options: TerminalOptions,
    secret: String,
    save: bool,
    ports: Vec<PortInfo>,
    /// The "Upload to board" group (SSH): the text of its files field and what it asks the app for.
    pub upload: UploadUi,
    /// Field errors show once the user has changed something.
    touched: bool,
    /// The first field takes the keyboard (when the dialog opens and when the kind changes), as in 0.3.2.
    focus_first: bool,
    open: bool,
    /// The window and whether its body scrolled, as last drawn.
    #[cfg(test)]
    last: (eframe::egui::Rect, bool),
}

fn port_text_of(c: &Connection) -> String {
    match c {
        Connection::Serial(_) => String::new(),
        Connection::Ssh(s) => s.port.to_string(),
        Connection::Telnet(t) | Connection::Raw(t) => t.port.to_string(),
    }
}

/// " · 10C4:EA60" for a port with a USB id, else nothing.
fn port_ids(p: &PortInfo) -> String {
    match (p.vid, p.pid) {
        (Some(v), Some(pid)) => format!(" · {v:04X}:{pid:04X}"),
        _ => String::new(),
    }
}

fn digits(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

impl SessionDialog {
    /// A new session of `kind` (or of the first kind).
    pub fn new(kind: ConnectionKind, ports: Vec<PortInfo>) -> SessionDialog {
        Self::build(None, new_id(), default_connection(kind, ""), String::new(), TerminalOptions::default(), ports)
    }

    /// Edits a saved session.
    pub fn edit(profile: &Profile, ports: Vec<PortInfo>) -> SessionDialog {
        Self::build(
            Some(profile.id.clone()),
            profile.id.clone(),
            profile.connection.clone(),
            profile.name.clone(),
            profile.options.clone(),
            ports,
        )
    }

    /// A new session filled in from a connection (quick connect that needs more, e.g. a user name).
    pub fn from_connection(connection: Connection, ports: Vec<PortInfo>) -> SessionDialog {
        Self::build(None, new_id(), connection, String::new(), TerminalOptions::default(), ports)
    }

    fn build(
        edit_id: Option<String>,
        id: String,
        connection: Connection,
        name: String,
        options: TerminalOptions,
        ports: Vec<PortInfo>,
    ) -> SessionDialog {
        let kind = connection.kind();
        let mut drafts = KINDS.map(|k| default_connection(k, ""));
        drafts[slot(kind)] = connection;
        let port_text = std::array::from_fn(|i| port_text_of(&drafts[i]));
        let baud_text = match &drafts[0] {
            Connection::Serial(s) => s.baud_rate.to_string(),
            _ => String::new(),
        };
        let upload = match &drafts[1] {
            Connection::Ssh(s) => UploadUi::new(&s.upload),
            _ => UploadUi::default(),
        };
        let mut d = SessionDialog {
            save: true,
            edit_id,
            id,
            kind,
            drafts,
            port_text,
            baud_text,
            name,
            options,
            secret: String::new(),
            ports: Vec::new(),
            upload,
            touched: false,
            focus_first: true,
            open: true,
            #[cfg(test)]
            last: (eframe::egui::Rect::NOTHING, false),
        };
        d.set_ports(ports);
        d
    }

    /// The list of serial ports (again after a rescan). An empty serial port field takes the first one.
    pub fn set_ports(&mut self, ports: Vec<PortInfo>) {
        if let Connection::Serial(s) = &mut self.drafts[0] {
            if s.port.is_empty() {
                if let Some(p) = ports.first() {
                    s.port = p.name.clone();
                }
            }
        }
        self.ports = ports;
    }

    pub fn set_key_path(&mut self, path: &str) {
        if let Connection::Ssh(s) = &mut self.drafts[1] {
            s.key_path = Some(path.to_string());
            self.touched = true;
        }
    }

    /// Opens the dialog at the "Upload to board" group: SSH, the group unfolded and scrolled into view.
    pub fn focus_upload(&mut self) {
        self.kind = ConnectionKind::Ssh;
        self.upload.focus = true;
    }

    /// Files the user chose with the group's [Browse…] are added to its files field.
    pub fn add_upload_files(&mut self, paths: &[std::path::PathBuf]) {
        if let Connection::Ssh(s) = &mut self.drafts[1] {
            self.upload.add_files(&mut s.upload, paths);
        }
    }

    pub fn connection(&self) -> &Connection {
        &self.drafts[slot(self.kind)]
    }

    pub fn is_edit(&self) -> bool {
        self.edit_id.is_some()
    }

    fn secret_for(&self) -> Option<String> {
        (!self.secret.is_empty() && matches!(self.connection(), Connection::Ssh(_))).then(|| self.secret.clone())
    }

    /// The profile the dialog describes: the typed name, else the automatic one.
    pub fn profile(&self) -> Profile {
        let c = self.connection().clone();
        let typed = self.name.trim();
        Profile {
            id: self.id.clone(),
            name: if typed.is_empty() { auto_name(&c) } else { typed.to_string() },
            connection: c,
            options: self.options.clone(),
            extra: Default::default(),
        }
    }

    /// New session: Connect (saves when "Save to sessions" is checked). Edit: [Save] or [Save and connect].
    fn outcome(&self, connect: bool) -> Outcome {
        Outcome::Submit {
            profile: self.profile(),
            secret: self.secret_for(),
            save: if self.is_edit() { true } else { self.save },
            connect,
        }
    }

    /// Draws the dialog. `rescan` is set when the user asks for a new port list; `browse` when the key file
    /// button was pressed.
    pub fn show(&mut self, ctx: &Context, rescan: &mut bool, browse: &mut bool) -> Option<Outcome> {
        let title = if self.is_edit() { t("session.title_edit") } else { t("session.title_new") };
        let error = first_error(self.connection());
        let blocked = error.map(|(_, key)| t(key));
        let mut open = self.open;
        let dialog = Dialog::new("session-dialog", title, WIDTH);
        if self.is_edit() {
            // The card's bottom row holds two buttons: [Cancel] [Save and connect]. [Save] sits at the right
            // under the body, above that row.
            let mut save_only = false;
            let buttons = DialogButtons::new(t("session.btn_save_connect"), t("common.btn_cancel")).blocked(blocked);
            let shown = dialog.show_with_header(ctx, &mut open, &buttons, |ui, body| {
                self.kind_row(ui);
                body.show(ui, |ui| self.form(ui, rescan, browse));
                ui.add_space(8.0);
                right_row(ui, |ui| {
                    let save = ui.add_enabled(
                        blocked.is_none(),
                        egui::Button::new(worker_ui::widgets::button_text(ui, t("session.btn_save"))),
                    );
                    let save = match blocked {
                        Some(why) => save.on_disabled_hover_text(why),
                        None => save,
                    };
                    if save.clicked() {
                        save_only = true;
                    }
                });
            });
            self.open = open;
            let shown = shown?;
            #[cfg(test)]
            {
                self.last = (shown.window, shown.scrolls);
            }
            match shown.answer {
                Some(Answer::Primary) if error.is_none() => Some(self.outcome(true)),
                Some(_) => Some(Outcome::Cancel),
                None if save_only && error.is_none() => Some(self.outcome(false)),
                None => None,
            }
        } else {
            let buttons = DialogButtons::new(t("session.btn_connect"), t("common.btn_cancel")).blocked(blocked);
            let shown = dialog.show_with_header(ctx, &mut open, &buttons, |ui, body| {
                self.kind_row(ui);
                body.show(ui, |ui| self.form(ui, rescan, browse));
            });
            self.open = open;
            let shown = shown?;
            #[cfg(test)]
            {
                self.last = (shown.window, shown.scrolls);
            }
            match shown.answer? {
                Answer::Primary if error.is_none() => Some(self.outcome(true)),
                _ => Some(Outcome::Cancel),
            }
        }
    }

    fn kind_row(&mut self, ui: &mut Ui) {
        let mut kind = self.kind;
        let names: Vec<&str> = KINDS.iter().map(|k| kind_name(*k)).collect();
        let choices: Vec<Choice<'_, ConnectionKind>> =
            KINDS.iter().zip(&names).map(|(k, n)| Choice::new(*k, n).icon(kind_icon(*k))).collect();
        if segmented(ui, "kind", &mut kind, &choices).response.changed() {
            self.kind = kind;
            self.touched = false;
            self.focus_first = true;
        }
        ui.add_space(8.0);
    }

    fn grid(&self, ui: &Ui) -> FormGrid {
        // The label column is as wide as the widest label of any kind, so the inputs keep their line.
        let labels = [
            t("session.name"),
            t("session.port"),
            t("session.baud"),
            t("session.data_bits"),
            t("session.parity"),
            t("session.stop_bits"),
            t("session.flow"),
            t("session.host"),
            t("session.user"),
            t("session.auth"),
            t("session.password"),
            t("session.key_file"),
            t("session.passphrase"),
            t("session.encoding"),
            t("session.enter_sends"),
        ];
        let label_w = FormGrid::label_width_for(ui, &labels);
        let offset = label_w + ui.spacing().item_spacing.x;
        FormGrid::new(label_w, WIDTH - offset)
    }

    fn field_error(&self, ui: &mut Ui, grid: &FormGrid, field: Field) {
        if !self.touched {
            return;
        }
        if let Some((f, key)) = first_error(self.connection()) {
            if f == field {
                grid.error(ui, t(key));
            }
        }
    }

    fn form(&mut self, ui: &mut Ui, rescan: &mut bool, browse: &mut bool) {
        let grid = self.grid(ui);
        let focus = std::mem::take(&mut self.focus_first);
        let hint = auto_name(self.connection());
        grid.row(ui, t("session.name"), None, None, |ui| text_input(ui, &mut self.name, &hint, false));
        let before = self.connection().clone();
        match self.kind {
            ConnectionKind::Serial => self.serial_fields(ui, &grid, rescan, focus),
            ConnectionKind::Ssh => self.ssh_fields(ui, &grid, browse, focus),
            ConnectionKind::Telnet | ConnectionKind::Raw => self.tcp_fields(ui, &grid, focus),
        }
        if *self.connection() != before {
            self.touched = true;
        }
        ui.add_space(6.0);
        self.terminal_options(ui, &grid);
        if let (ConnectionKind::Ssh, Connection::Ssh(c)) = (self.kind, &mut self.drafts[1]) {
            ui.add_space(2.0);
            upload_settings::group(ui, &mut self.upload, &mut c.upload, &grid);
        }
        if !self.is_edit() {
            ui.add_space(6.0);
            worker_ui::widgets::checkbox(ui, &mut self.save, t("session.save_to_sessions"));
        }
    }

    fn serial_fields(&mut self, ui: &mut Ui, grid: &FormGrid, rescan: &mut bool, focus: bool) {
        let ports = self.ports.clone();
        let Connection::Serial(c) = &mut self.drafts[0] else { return };
        grid.row(ui, t("session.port"), None, None, |ui| {
            let button_w = 2.0 * (ICON_SMALL + 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x);
            let edit = worker_ui::widgets::text_edit(
                ui,
                TextEdit::singleline(&mut c.port)
                    .hint_text(t("session.port_hint"))
                    .desired_width(ui.available_width() - button_w),
                false,
            );
            let r = ui.add(edit);
            if focus {
                r.request_focus();
            }
            ui.menu_button(icon_text(WIcon::ChevronDown, ICON_SMALL), |ui| {
                worker_ui::widgets::menu_items(ui);
                if ports.is_empty() {
                    ui.label(t("session.no_ports"));
                }
                for p in &ports {
                    let label = format!("{} · {}{}", p.name, port_description(p), port_ids(p));
                    if ui.add(egui::Button::selectable(c.port == p.name, label)).clicked() {
                        c.port = p.name.clone();
                        ui.close();
                    }
                }
            })
            .response
            .on_hover_text(t("session.port_list_tip"));
            if icon_only_button(ui, Icon::RefreshCw, ICON_SMALL, t("session.port_rescan_tip")).clicked() {
                *rescan = true;
            }
        });
        if let Some(p) = ports.iter().find(|p| p.name == c.port) {
            grid.hint(ui, &format!("{}{}", port_description(p), port_ids(p)));
        } else if ports.is_empty() {
            grid.hint(ui, t("session.no_ports"));
        }
        self.field_error(ui, grid, Field::SerialPort);

        let Connection::Serial(c) = &mut self.drafts[0] else { return };
        let baud_text = &mut self.baud_text;
        grid.row(ui, t("session.baud"), None, None, |ui| {
            let button_w = ICON_SMALL + 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x;
            let r = ui.add(worker_ui::widgets::text_edit(
                ui,
                TextEdit::singleline(baud_text).desired_width(ui.available_width() - button_w),
                false,
            ));
            if r.changed() {
                *baud_text = digits(baud_text);
                c.baud_rate = baud_text.parse().unwrap_or(0);
            }
            ui.menu_button(icon_text(WIcon::ChevronDown, ICON_SMALL), |ui| {
                worker_ui::widgets::menu_items(ui);
                for b in BAUD_RATES {
                    if ui.add(egui::Button::selectable(c.baud_rate == b, b.to_string())).clicked() {
                        c.baud_rate = b;
                        *baud_text = b.to_string();
                        ui.close();
                    }
                }
            });
        });
        self.field_error(ui, grid, Field::Baud);

        let Connection::Serial(c) = &mut self.drafts[0] else { return };
        let bits: Vec<String> = [8u8, 7, 6, 5].iter().map(u8::to_string).collect();
        let bit_choices: Vec<Choice<'_, u8>> =
            [8u8, 7, 6, 5].iter().zip(&bits).map(|(v, s)| Choice::new(*v, s)).collect();
        grid.row(ui, t("session.data_bits"), None, None, |ui| {
            segmented(ui, "data_bits", &mut c.data_bits, &bit_choices);
        });
        let parity_choices = [
            Choice::new(Parity::None, t("session.parity_none")),
            Choice::new(Parity::Even, t("session.parity_even")),
            Choice::new(Parity::Odd, t("session.parity_odd")),
        ];
        grid.row(ui, t("session.parity"), None, None, |ui| {
            segmented(ui, "parity", &mut c.parity, &parity_choices);
        });
        let stop_choices = [Choice::new(1u8, "1"), Choice::new(2u8, "2")];
        grid.row(ui, t("session.stop_bits"), None, None, |ui| {
            segmented(ui, "stop_bits", &mut c.stop_bits, &stop_choices);
        });
        let flow_choices = [
            Choice::new(FlowControl::None, t("session.flow_none")),
            Choice::new(FlowControl::Hardware, text::SERIAL_FLOW_HARDWARE),
            Choice::new(FlowControl::Software, text::SERIAL_FLOW_SOFTWARE),
        ];
        grid.row(ui, t("session.flow"), None, None, |ui| {
            segmented(ui, "flow", &mut c.flow_control, &flow_choices);
        });

        // The check boxes under the input column (FRM-1).
        let hardware = c.flow_control == FlowControl::Hardware;
        grid.below(ui, |ui| {
            worker_ui::widgets::checkbox(ui, &mut c.auto_reconnect, t("session.auto_reconnect"))
                .on_hover_text(t("session.auto_reconnect_tip"));
            // DTR and RTS on one line: the Serial dialog has to fit the default window without a scroll bar (WIN-1).
            ui.horizontal(|ui| {
                worker_ui::widgets::checkbox(ui, &mut c.dtr, t("session.dtr_on_open"));
                ui.add_enabled_ui(!hardware, |ui| {
                    worker_ui::widgets::checkbox(ui, &mut c.rts, t("session.rts_on_open"));
                })
                .response
                .on_disabled_hover_text(t("session.rts_hw_tip"));
            });
        });
    }

    fn ssh_fields(&mut self, ui: &mut Ui, grid: &FormGrid, browse: &mut bool, focus: bool) {
        let port_text = &mut self.port_text[1];
        let Connection::Ssh(c) = &mut self.drafts[1] else { return };
        grid.row(ui, t("session.host"), None, None, |ui| {
            let r = text_input(ui, &mut c.host, t("session.host_hint"), false);
            if focus {
                r.request_focus();
            }
            if r.changed() {
                c.host = c.host.trim().to_string();
            }
        });
        grid.row(ui, t("session.port"), None, None, |ui| {
            if text_input(ui, port_text, "", false).changed() {
                *port_text = digits(port_text);
                c.port = port_text.parse().unwrap_or(0);
            }
        });
        grid.row(ui, t("session.user"), None, None, |ui| {
            if text_input(ui, &mut c.username, "root", false).changed() {
                c.username = c.username.trim().to_string();
            }
        });
        let auth_choices = [
            Choice::new(SshAuth::Password, t("session.auth_password")),
            Choice::new(SshAuth::PublicKey, t("session.auth_key")),
        ];
        grid.row(ui, t("session.auth"), None, None, |ui| {
            segmented(ui, "auth", &mut c.auth, &auth_choices);
        });
        let secret = &mut self.secret;
        match c.auth {
            SshAuth::Password => {
                grid.row(ui, t("session.password"), None, None, |ui| {
                    ui.add(worker_ui::widgets::text_edit(
                        ui,
                        TextEdit::singleline(secret)
                            .password(true)
                            .hint_text(t("session.password_hint"))
                            .desired_width(ui.available_width()),
                        false,
                    ));
                });
            }
            SshAuth::PublicKey => {
                let mut key = c.key_path.clone().unwrap_or_default();
                grid.row(ui, t("session.key_file"), None, None, |ui| {
                    let browse_w = if crate::files::SUPPORTED {
                        crate::util::button_width(ui, t("session.btn_browse"))
                    } else {
                        0.0
                    };
                    let edit = worker_ui::widgets::text_edit(
                        ui,
                        TextEdit::singleline(&mut key)
                            .font(egui::TextStyle::Monospace)
                            .desired_width(ui.available_width() - browse_w),
                        false,
                    );
                    ui.add(edit);
                    if crate::files::SUPPORTED && worker_ui::widgets::button(ui, t("session.btn_browse")).clicked() {
                        *browse = true;
                    }
                });
                c.key_path = Some(key);
                grid.row(ui, t("session.passphrase"), None, None, |ui| {
                    ui.add(worker_ui::widgets::text_edit(
                        ui,
                        TextEdit::singleline(secret)
                            .password(true)
                            .hint_text(t("session.passphrase_hint"))
                            .desired_width(ui.available_width()),
                        false,
                    ));
                });
            }
        }
        grid.hint(ui, t("session.secret_note"));
        grid.below(ui, |ui| {
            worker_ui::widgets::checkbox(ui, &mut c.legacy_algorithms, t("upload.legacy"))
                .on_hover_text(t("upload.legacy_tip"))
        });
        self.field_error(ui, grid, Field::Host);
        self.field_error(ui, grid, Field::User);
        self.field_error(ui, grid, Field::KeyFile);
        self.field_error(ui, grid, Field::Port);
    }

    fn tcp_fields(&mut self, ui: &mut Ui, grid: &FormGrid, focus: bool) {
        let i = slot(self.kind);
        let port_text = &mut self.port_text[i];
        let raw = self.kind == ConnectionKind::Raw;
        let (Connection::Telnet(c) | Connection::Raw(c)) = &mut self.drafts[i] else { return };
        grid.row(ui, t("session.host"), None, None, |ui| {
            let r = text_input(ui, &mut c.host, t("session.host_hint"), false);
            if focus {
                r.request_focus();
            }
            if r.changed() {
                c.host = c.host.trim().to_string();
            }
        });
        grid.row(ui, t("session.port"), None, None, |ui| {
            if text_input(ui, port_text, "", false).changed() {
                *port_text = digits(port_text);
                c.port = port_text.parse().unwrap_or(0);
            }
        });
        if raw {
            grid.hint(ui, t("session.raw_note"));
        }
        self.field_error(ui, grid, Field::Host);
        self.field_error(ui, grid, Field::Port);
    }

    fn terminal_options(&mut self, ui: &mut Ui, grid: &FormGrid) {
        let o = &mut self.options;
        Fold::new(t("session.terminal_options")).id_salt("terminal-options").show(ui, |ui| {
            // The fold indents its body; the form grid is as wide as the room left.
            let inner = FormGrid::new(grid.label_width, grid.input_width - 18.0);
            inner.row(ui, t("session.encoding"), None, None, |ui| {
                let current = ENCODINGS.iter().find(|(v, _)| *v == o.encoding).map_or(o.encoding.as_str(), |(_, l)| *l);
                egui::ComboBox::from_id_salt("encoding").selected_text(current).width(ui.available_width()).show_ui(
                    ui,
                    |ui| {
                        worker_ui::widgets::menu_items(ui);
                        for (value, label) in ENCODINGS {
                            if ui.add(egui::Button::selectable(o.encoding == value, label)).clicked() {
                                o.encoding = value.to_string();
                            }
                        }
                    },
                );
            });
            let enter = [
                Choice::new(EnterSends::Cr, text::NEWLINE_CR),
                Choice::new(EnterSends::Lf, text::NEWLINE_LF),
                Choice::new(EnterSends::Crlf, text::NEWLINE_CRLF),
            ];
            inner.row(ui, t("session.enter_sends"), None, None, |ui| {
                segmented(ui, "enter_sends", &mut o.enter_sends, &enter);
            });
            inner.below(ui, |ui| {
                // On one line: the Serial dialog has to fit the default window without a scroll bar (WIN-1).
                ui.horizontal_wrapped(|ui| {
                    worker_ui::widgets::checkbox(ui, &mut o.local_echo, t("session.local_echo"));
                    worker_ui::widgets::checkbox(ui, &mut o.implicit_cr, t("session.implicit_cr"));
                });
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tw_model::profiles::validate_connection;

    #[test]
    fn first_error_agrees_with_the_model_validation() {
        let mut cases = Vec::new();
        for kind in KINDS {
            let mut c = default_connection(kind, "");
            cases.push(c.clone());
            match &mut c {
                Connection::Serial(s) => {
                    s.port = "COM3".into();
                    cases.push(Connection::Serial(s.clone()));
                    s.baud_rate = 0;
                    cases.push(Connection::Serial(s.clone()));
                }
                Connection::Ssh(s) => {
                    s.host = "h".into();
                    cases.push(Connection::Ssh(s.clone()));
                    s.username = "u".into();
                    cases.push(Connection::Ssh(s.clone()));
                    s.auth = SshAuth::PublicKey;
                    s.key_path = Some("  ".into());
                    cases.push(Connection::Ssh(s.clone()));
                    s.key_path = Some("k".into());
                    cases.push(Connection::Ssh(s.clone()));
                    s.port = 0;
                    cases.push(Connection::Ssh(s.clone()));
                }
                Connection::Telnet(s) | Connection::Raw(s) => {
                    s.host = " h ".into();
                    cases.push(Connection::Telnet(s.clone()));
                    s.port = 0;
                    cases.push(Connection::Raw(s.clone()));
                }
            }
        }
        for c in cases {
            assert_eq!(first_error(&c).is_some(), validate_connection(&c).is_some(), "{c:?}");
        }
    }
    // ---- screens

    use crate::i18n::{self, Lang};
    use crate::testkit::{self, button};
    use eframe::egui::{vec2, Context, Role, Vec2};

    const WINDOW: Vec2 = vec2(1200.0, 760.0);

    struct Draw {
        ctx: Context,
        out: eframe::egui::FullOutput,
        result: Option<Outcome>,
    }

    impl Draw {
        fn new() -> Draw {
            Draw { ctx: testkit::ctx(), out: Default::default(), result: None }
        }

        fn run(&mut self, d: &mut SessionDialog, size: Vec2, events: Vec<eframe::egui::Event>) {
            let ctx = self.ctx.clone();
            let (mut rescan, mut browse) = (false, false);
            let mut result = None;
            self.out = testkit::frame(&self.ctx, size, events, |_ui| {
                result = d.show(&ctx, &mut rescan, &mut browse).or(result.take());
            });
            if result.is_some() {
                self.result = result;
            }
        }

        fn settle(&mut self, d: &mut SessionDialog, size: Vec2) {
            for _ in 0..3 {
                self.run(d, size, Vec::new());
            }
        }

        fn click(&mut self, d: &mut SessionDialog, name: &str) {
            let (at, disabled) =
                button(&self.out, name).unwrap_or_else(|| panic!("no {name}: {:?}", testkit::texts(&self.out)));
            assert!(!disabled, "{name} is disabled");
            for events in testkit::pointer_click(at) {
                self.run(d, WINDOW, events);
            }
        }
    }

    fn port(name: &str) -> PortInfo {
        PortInfo {
            name: name.into(),
            description: "USB Serial".into(),
            kind: "usb",
            vid: Some(0x10c4),
            pid: Some(0xea60),
            serial_number: None,
        }
    }

    fn ssh_with(host: &str, user: &str) -> Connection {
        let Connection::Ssh(mut s) = default_connection(ConnectionKind::Ssh, "") else { unreachable!() };
        s.host = host.into();
        s.username = user.into();
        Connection::Ssh(s)
    }

    #[test]
    fn the_dialog_has_one_width_for_every_kind_and_language_and_fits_the_default_window() {
        let mut widths = Vec::new();
        for lang in [Lang::En, Lang::Ko] {
            let _l = i18n::test_lang(lang);
            for kind in KINDS {
                let mut d = SessionDialog::new(kind, vec![port("COM7")]);
                let mut draw = Draw::new();
                draw.settle(&mut d, WINDOW);
                let (window, scrolls) = d.last;

                assert!(!scrolls, "{lang:?} {kind:?}: no scroll area in the default window (WIN-1)");
                assert!(window.top() >= 12.0 && window.bottom() <= WINDOW.y - 12.0, "{lang:?} {kind:?} {window:?}");
                widths.push(window.width());
            }
        }
        let first = widths[0];
        assert!(widths.iter().all(|w| (w - first).abs() < 0.5), "WIN-2: {widths:?}");
    }

    #[test]
    fn the_inputs_start_on_one_line_for_every_kind() {
        for lang in [Lang::En, Lang::Ko] {
            let _l = i18n::test_lang(lang);
            for kind in KINDS {
                let mut d = SessionDialog::new(kind, vec![port("COM7")]);
                let mut draw = Draw::new();
                draw.settle(&mut d, WINDOW);
                let lefts: Vec<f32> = testkit::nodes(&draw.out)
                    .into_iter()
                    .filter(|(role, _, _, _)| *role == Role::TextInput)
                    .map(|(_, _, r, _)| r.left())
                    .collect();
                assert!(lefts.len() >= 2, "{kind:?}");
                assert!(lefts.iter().all(|l| (l - lefts[0]).abs() < 0.6), "FRM-1 {lang:?} {kind:?}: {lefts:?}");
            }
        }
    }

    #[test]
    fn connect_waits_for_a_valid_connection_then_submits_the_profile_without_the_secret() {
        let mut d = SessionDialog::new(ConnectionKind::Ssh, vec![]);
        let mut draw = Draw::new();
        draw.settle(&mut d, WINDOW);
        let name = i18n::t("session.btn_connect");
        let (_, disabled) = button(&draw.out, name).unwrap();
        assert!(disabled, "an empty host cannot connect");
        d.drafts[1] = ssh_with("10.0.0.7", "root");
        d.secret = "s3cr3t-zz".into();
        draw.settle(&mut d, WINDOW);
        draw.click(&mut d, name);
        let Some(Outcome::Submit { profile, secret, save, connect }) = draw.result.take() else { panic!("no outcome") };
        assert_eq!((profile.name.as_str(), save, connect), ("root@10.0.0.7", true, true));
        assert_eq!(secret.as_deref(), Some("s3cr3t-zz"));
        assert!(
            !serde_json::to_string(&profile).unwrap().contains("s3cr3t-zz"),
            "the secret is not part of the profile"
        );
    }

    #[test]
    fn cancel_and_escape_close_without_a_result() {
        let mut d = SessionDialog::new(ConnectionKind::Telnet, vec![]);
        let mut draw = Draw::new();
        draw.settle(&mut d, WINDOW);
        draw.click(&mut d, i18n::t("common.btn_cancel"));
        assert_eq!(draw.result, Some(Outcome::Cancel));
        let mut d = SessionDialog::new(ConnectionKind::Telnet, vec![]);
        let mut draw = Draw::new();
        draw.settle(&mut d, WINDOW);
        for events in testkit::key(eframe::egui::Key::Escape, eframe::egui::Modifiers::NONE) {
            draw.run(&mut d, WINDOW, events);
        }
        assert_eq!(draw.result, Some(Outcome::Cancel));
    }

    #[test]
    fn editing_keeps_the_id_and_name_and_saves() {
        let profile = profile_from_connection_for_test();
        let mut d = SessionDialog::edit(&profile, vec![]);
        let mut draw = Draw::new();
        draw.settle(&mut d, WINDOW);
        assert!(testkit::has_text(&draw.out, i18n::t("session.title_edit")));
        draw.click(&mut d, i18n::t("session.btn_save"));
        let Some(Outcome::Submit { profile: out, save, connect, .. }) = draw.result.take() else { panic!() };
        assert_eq!((out.id.as_str(), out.name.as_str()), (profile.id.as_str(), "Lab router"));
        assert!(save && !connect, "[Save] only saves");
    }

    #[test]
    fn the_edit_dialog_has_cancel_save_and_save_and_connect_and_no_check_box() {
        for lang in [Lang::En, Lang::Ko] {
            let _l = i18n::test_lang(lang);
            let profile = profile_from_connection_for_test();
            let mk = || SessionDialog::edit(&profile, vec![]);
            let mut d = mk();
            let mut draw = Draw::new();
            draw.settle(&mut d, WINDOW);
            assert!(!d.last.1, "{lang:?}: no scroll in the default window");
            for key in ["common.btn_cancel", "session.btn_save", "session.btn_save_connect"] {
                assert!(button(&draw.out, i18n::t(key)).is_some(), "{lang:?} {key}");
            }
            assert!(!testkit::has_text(&draw.out, i18n::t("session.save_to_sessions")));
            // The card's bottom row: [Cancel] [Save and connect]; [Save] above it at the right, under the body.
            let at = |key: &str| button(&draw.out, i18n::t(key)).unwrap().0;
            assert!(at("common.btn_cancel").x < at("session.btn_save_connect").x);
            assert!((at("common.btn_cancel").y - at("session.btn_save_connect").y).abs() < 0.5, "{lang:?}");
            assert!(at("session.btn_save").y < at("session.btn_save_connect").y, "{lang:?}");
            assert!(at("session.btn_save").x > at("common.btn_cancel").x, "{lang:?}: at the right");
            draw.click(&mut d, i18n::t("session.btn_save_connect"));
            let Some(Outcome::Submit { save, connect, .. }) = draw.result.take() else { panic!() };
            assert!(save && connect, "{lang:?}");
            let mut d = mk();
            let mut draw = Draw::new();
            draw.settle(&mut d, WINDOW);
            draw.click(&mut d, i18n::t("common.btn_cancel"));
            assert_eq!(draw.result, Some(Outcome::Cancel));
            let mut d = mk();
            let mut draw = Draw::new();
            draw.settle(&mut d, WINDOW);
            draw.click(&mut d, i18n::t("session.btn_save"));
            let Some(Outcome::Submit { save, connect, .. }) = draw.result.take() else { panic!("{lang:?}: [Save]") };
            assert!(save && !connect, "{lang:?}");
        }
    }

    #[test]
    fn the_new_dialog_keeps_save_to_sessions_and_connect() {
        let mut d = SessionDialog::new(ConnectionKind::Ssh, vec![]);
        let mut draw = Draw::new();
        draw.settle(&mut d, WINDOW);
        assert!(testkit::has_text(&draw.out, i18n::t("session.save_to_sessions")));
        assert!(button(&draw.out, i18n::t("session.btn_save_connect")).is_none());
    }

    fn profile_from_connection_for_test() -> Profile {
        tw_model::profiles::profile_from_connection(new_id(), ssh_with("10.0.0.1", "root"), Some("Lab router"))
    }

    /// 0.3.2 fix, now on the card: an edit dialog in a short window scrolls its body; the card stays inside the window
    /// and nothing of the form sticks out at its right (the scroll bar takes room inside the card).
    #[test]
    fn the_edit_dialog_in_a_short_window_scrolls_inside_its_card() {
        let short = vec2(1200.0, 600.0);
        for lang in [Lang::En, Lang::Ko] {
            let _l = i18n::test_lang(lang);
            let profile = profile_from_connection_for_test();
            let mut d = SessionDialog::edit(&profile, vec![]);
            let mut draw = Draw::new();
            draw.settle(&mut d, short);
            let (window, scrolls) = d.last;
            assert!(scrolls, "{lang:?}: the body scrolls in a 600 high window");
            assert!(window.left() >= 12.0 && window.right() <= short.x - 12.0, "{lang:?}: {window:?}");
            assert!(window.top() >= 12.0 && window.bottom() <= short.y - 12.0, "{lang:?}: {window:?}");
            let inside = |r: eframe::egui::Rect| r.left() >= window.left() - 0.5 && r.right() <= window.right() + 0.5;
            for (role, label, r, _) in testkit::nodes(&draw.out) {
                if matches!(role, Role::TextInput | Role::Button | Role::CheckBox)
                    && r.height() > 0.0
                    && r.width() > 0.0
                {
                    if window.contains_rect(r.shrink(1.0)) || !window.intersects(r) {
                        continue;
                    }
                    assert!(inside(r), "{lang:?}: {label:?} {r:?} sticks out of the card {window:?}");
                }
            }
            // The bottom button is in view.
            let (at, _) = button(&draw.out, i18n::t("common.btn_cancel")).expect("the bottom button");
            assert!(window.contains(at), "{lang:?}: {at:?} not in {window:?}");
        }
    }

    #[test]
    fn the_serial_port_list_fills_an_empty_port_and_keeps_a_typed_one() {
        let mut d = SessionDialog::new(ConnectionKind::Serial, vec![]);
        assert!(first_error(d.connection()).is_some());
        d.set_ports(vec![port("COM7"), port("COM8")]);
        assert_eq!(d.profile().name, "COM7");
        assert!(first_error(d.connection()).is_none());
        // A rescan does not replace what the user has.
        if let Connection::Serial(s) = &mut d.drafts[0] {
            s.port = "COM99".into();
        }
        d.set_ports(vec![port("COM8")]);
        assert_eq!(d.profile().name, "COM99");
    }

    #[test]
    fn each_kind_keeps_its_own_draft_and_the_key_file_can_be_set() {
        let mut d = SessionDialog::new(ConnectionKind::Telnet, vec![]);
        if let Connection::Telnet(t) = &mut d.drafts[2] {
            t.host = "board".into();
        }
        d.kind = ConnectionKind::Ssh;
        d.set_key_path("keys/id_ed25519");
        d.kind = ConnectionKind::Telnet;
        assert!(matches!(d.connection(), Connection::Telnet(t) if t.host == "board"));
        let Connection::Ssh(s) = &d.drafts[1] else { unreachable!() };
        assert_eq!(s.key_path.as_deref(), Some("keys/id_ed25519"));
    }

    /// A port the core has no name for shows a text of the screen's language, never an English one from the core.
    #[test]
    fn nameless_ports_are_described_in_the_screens_language() {
        for kind in ["usb", "pci", "bluetooth", "unknown", "something new"] {
            let nameless = PortInfo {
                name: "COM9".into(),
                description: String::new(),
                kind: match kind {
                    "usb" => "usb",
                    "pci" => "pci",
                    "bluetooth" => "bluetooth",
                    "unknown" => "unknown",
                    _ => "other",
                },
                vid: None,
                pid: None,
                serial_number: None,
            };
            for lang in [Lang::En, Lang::Ko] {
                let _l = i18n::test_lang(lang);
                let mut d = SessionDialog::new(ConnectionKind::Serial, vec![nameless.clone()]);
                let mut draw = Draw::new();
                draw.settle(&mut d, WINDOW);
                let Connection::Serial(c) = &mut d.drafts[0] else { unreachable!() };
                c.port = "COM9".into();
                draw.settle(&mut d, WINDOW);
                let shown = port_description(&nameless);
                assert!(testkit::has_text(&draw.out, &shown), "{lang:?} {kind}: {:?}", testkit::texts(&draw.out));
                if lang == Lang::Ko {
                    assert!(shown.chars().any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c)), "{kind}: {shown}");
                    // None of the English words the core used to make up.
                    for old in ["Serial port", "PCI serial port", "Bluetooth serial", "USB serial"] {
                        assert!(!testkit::has_text(&draw.out, old), "{kind}: {old}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_dialog_shows_its_words_in_both_languages() {
        for lang in [Lang::En, Lang::Ko] {
            let _l = i18n::test_lang(lang);
            let mut d = SessionDialog::new(ConnectionKind::Serial, vec![port("COM7")]);
            let mut draw = Draw::new();
            draw.settle(&mut d, WINDOW);
            for key in [
                "session.title_new",
                "session.name",
                "session.baud",
                "session.parity",
                "session.terminal_options",
                "session.save_to_sessions",
            ] {
                assert!(testkit::has_text(&draw.out, i18n::t(key)), "{lang:?} {key}: {:?}", testkit::texts(&draw.out));
            }
        }
    }

    #[test]
    fn the_first_field_has_the_keyboard_when_the_dialog_opens_and_when_the_kind_changes() {
        for (kind, check) in [(ConnectionKind::Ssh, 1usize), (ConnectionKind::Telnet, 2), (ConnectionKind::Raw, 3)] {
            let mut d = SessionDialog::new(kind, vec![]);
            let mut draw = Draw::new();
            draw.settle(&mut d, WINDOW);
            for events in testkit::typing("lab-1") {
                draw.run(&mut d, WINDOW, events);
            }
            let (Connection::Ssh(tw_model::profiles::SshConnection { host, .. })
            | Connection::Telnet(tw_model::profiles::TcpConnection { host, .. })
            | Connection::Raw(tw_model::profiles::TcpConnection { host, .. })) = d.connection().clone()
            else {
                panic!("{check}")
            };
            assert_eq!(host, "lab-1", "{kind:?}");
        }
        // A serial dialog types into the port.
        let mut d = SessionDialog::new(ConnectionKind::Serial, vec![]);
        let mut draw = Draw::new();
        draw.settle(&mut d, WINDOW);
        for events in testkit::typing("COM9") {
            draw.run(&mut d, WINDOW, events);
        }
        let Connection::Serial(s) = d.connection() else { unreachable!() };
        assert_eq!(s.port, "COM9");
    }

    #[test]
    fn the_port_list_names_the_usb_id() {
        assert_eq!(port_ids(&port("COM7")), " · 10C4:EA60");
        let mut none = port("COM8");
        none.vid = None;
        assert_eq!(port_ids(&none), "");
    }
}
