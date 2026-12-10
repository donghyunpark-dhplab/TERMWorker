//! One terminal tab: the profile it opened, the `SessionState` of `tw-core` that decides how to
//! connect, reconnect and ask, the terminal view, and the backend session behind it.
//!
//! The tab is plain data and methods; it draws nothing. `app.rs` and `ui/` draw it.

use std::path::Path;
use std::time::{Duration, Instant};

use tw_core::config::{Connection as CoreConnection, TerminalOptions as CoreOptions};
use tw_core::logger::LogMode;
use tw_core::session::SessionEvent;
use tw_core::session_state::{Connect, Input, Notice, SecretKind, SessionState, Span, Tone, RESIZE_DEBOUNCE};
use tw_core::transport::{HostKeyDecision, LinkState};
use tw_core::Core;
use tw_core::Msg;
use tw_model::profiles::{Connection, ConnectionKind, FlowControl, Profile};

use crate::events::Bus;
use crate::i18n::{t, tf};
use crate::term::{TermOptions, TermView};

/// The find bar of a tab.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FindBar {
    pub query: String,
    pub case_sensitive: bool,
    pub not_found: bool,
    /// Select the text and give the field the focus (the frame it opens).
    pub focus: bool,
}

/// A tab's serial lines as the user sees them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Signals {
    pub dtr: bool,
    pub rts: bool,
}

pub struct Tab {
    pub uid: u64,
    /// The name the core knows the tab by (scripts, taps).
    pub core_id: String,
    pub profile: Profile,
    pub state: SessionState,
    pub view: TermView,
    pub backend: Option<u32>,
    /// What the secret dialog's field holds.
    pub secret_input: String,
    /// Give the password field the keyboard once when a question opens (set again after each answer).
    pub secret_focus: bool,
    pub find: Option<FindBar>,
    pub signals: Signals,
    /// File transfer and HDLC panel state (`xfer.rs`).
    pub xfer: crate::xfer::TabXfer,
    /// The size to tell the backend once the debounce time has passed.
    resize_due: Option<((u16, u16), Instant)>,
    /// Session text not yet given to the view (fed a bit each frame, see [`Tab::pump`]).
    incoming: String,
}

/// A connection of the model as the core's type (the JSON shapes are the same).
pub fn core_connection(c: &Connection) -> Result<CoreConnection, String> {
    let value = serde_json::to_value(c).map_err(|e| e.to_string())?;
    serde_json::from_value(value).map_err(|e| e.to_string())
}

fn core_options(p: &Profile) -> Result<CoreOptions, String> {
    let value = serde_json::to_value(&p.options).map_err(|e| e.to_string())?;
    serde_json::from_value(value).map_err(|e| e.to_string())
}

fn span(tone: Tone, text: impl Into<String>) -> Span {
    Span { tone, text: text.into() }
}

impl Tab {
    /// `secret`: the password or key passphrase typed in the session dialog (kept in memory only).
    pub fn new(uid: u64, profile: Profile, secret: Option<String>) -> Tab {
        let core_conn = core_connection(&profile.connection)
            .unwrap_or_else(|_| CoreConnection::Raw(tw_core::config::TcpConfig { host: String::new(), port: 0 }));
        let state = SessionState::new(&core_conn, profile.options.local_echo, secret.filter(|s| !s.is_empty()));
        let signals = match &profile.connection {
            Connection::Serial(s) => Signals { dtr: s.dtr, rts: s.rts && s.flow_control != FlowControl::Hardware },
            _ => Signals { dtr: false, rts: false },
        };
        let view = TermView::new(TermOptions { convert_eol: profile.options.implicit_cr, ..TermOptions::default() });
        Tab {
            uid,
            core_id: format!("tab{uid}"),
            profile,
            state,
            view,
            backend: None,
            secret_input: String::new(),
            secret_focus: true,
            find: None,
            signals,
            xfer: Default::default(),
            resize_due: None,
            incoming: String::new(),
        }
    }

    pub fn kind(&self) -> ConnectionKind {
        self.profile.connection.kind()
    }

    /// The title the remote side set (OSC), else the session's name.
    pub fn title(&self) -> String {
        match self.view.title().map(str::trim) {
            Some(t) if !t.is_empty() => t.to_string(),
            _ => self.profile.name.clone(),
        }
    }

    /// A password, passphrase or host-key question waits for the user.
    pub fn needs_attention(&self) -> bool {
        self.state.secret_prompt().is_some() || self.state.host_key().is_some() || self.state.zmodem_request().is_some()
    }

    pub fn is_recording(&self) -> bool {
        self.state.log_path().is_some()
    }

    /// The lines of a core notice, in the language of the screens.
    fn write_notice(&mut self, n: &Notice) {
        for line in n.spans(&crate::i18n::msg) {
            self.view.notice(&line);
        }
    }

    // ---------------------------------------------------------------- connecting

    /// Connects (or reconnects): asks for the password first when one is needed and unknown.
    pub fn connect(&mut self, core: &Core, bus: &Bus) {
        match self.state.begin_connect() {
            Connect::NeedSecret(_) => {}
            Connect::Open { generation } => self.open_backend(core, bus, generation),
        }
    }

    fn open_backend(&mut self, core: &Core, bus: &Bus, generation: u64) {
        if let Some(id) = self.backend.take() {
            core.session_close(id);
        }
        let opened = (|| {
            let conn = core_connection(&self.profile.connection).map_err(Msg::text)?;
            let opts = core_options(&self.profile).map_err(Msg::text)?;
            let sink = bus.session_sink(self.uid, generation);
            let size = self.view.size();
            core.session_open(&self.core_id, conn, opts, self.state.secret().map(String::from), size, sink)
        })();
        match opened {
            Err(e) => {
                let n = self.state.open_failed(e);
                self.write_notice(&n);
            }
            Ok(id) => match self.state.opened(generation) {
                None => core.session_close(id),
                Some(after) => {
                    self.backend = Some(id);
                    if let Some(cfg) = after.hdlc {
                        let _ = core.hdlc_set(id, Some(cfg));
                    }
                    if let Some((path, mode)) = after.resume_log {
                        // Keep logging into the same file across a manual reconnect.
                        match core.log_start(id, Path::new(&path), mode) {
                            Ok(p) => self.state.log_started(Some(p), mode),
                            Err(e) => {
                                self.state.on_event(&SessionEvent::Log { path: None });
                                self.view.notice(&[span(Tone::Error, format!("✖ {e}"))]);
                            }
                        }
                    }
                }
            },
        }
    }

    /// The secret dialog was answered.
    pub fn provide_secret(&mut self, core: &Core, bus: &Bus) {
        self.secret_focus = true;
        let secret = std::mem::take(&mut self.secret_input);
        self.state.provide_secret(secret);
        self.connect(core, bus);
    }

    pub fn cancel_secret(&mut self) {
        self.secret_input.clear();
        self.secret_focus = true;
        self.state.cancel_secret();
        self.view.notice(&[span(Tone::Dim, format!("{}.", t("notice.cancelled")))]);
    }

    pub fn answer_host_key(&mut self, core: &Core, decision: HostKeyDecision) {
        self.state.answer_host_key();
        if let Some(id) = self.backend {
            let _ = core.session_hostkey_answer(id, decision);
        }
    }

    // ---------------------------------------------------------------- events

    /// One event of the backend session; events of an older one (before a reconnect) are dropped.
    pub fn on_event(&mut self, generation: u64, ev: SessionEvent) {
        if !self.state.accepts(generation) {
            return;
        }
        if self.xfer_event(&ev) {
            return;
        }
        match &ev {
            SessionEvent::Data { text } => self.incoming.push_str(text),
            SessionEvent::Status { state: link, message } => {
                let prev = self.state.link();
                self.state.on_event(&ev);
                self.status_notice(prev, *link, message.as_ref());
            }
            _ => {
                for n in self.state.on_event(&ev) {
                    self.write_notice(&n);
                }
            }
        }
    }

    /// The notice a link change writes into the terminal, in the language of the screens.
    fn status_notice(&mut self, prev: LinkState, link: LinkState, message: Option<&Msg>) {
        let message = message.map(crate::i18n::msg);
        let message = message.as_deref();
        match link {
            LinkState::Connecting => {
                if let Some(m) = message {
                    self.view.notice(&[span(Tone::Dim, m)]);
                }
            }
            LinkState::Connected => {
                let text = match message {
                    Some(m) => format!("{} · {m}", t("notice.connected")),
                    None => t("notice.connected").to_string(),
                };
                self.view.notice(&[span(Tone::Ok, "● "), span(Tone::Dim, text)]);
            }
            LinkState::Reconnecting => {
                let text = message.map_or_else(|| t("notice.reconnecting").to_string(), String::from);
                self.view.notice(&[span(Tone::Warn, format!("◌ {text}"))]);
            }
            LinkState::Disconnected if prev != LinkState::Disconnected => {
                let text = message.map_or_else(|| t("notice.disconnected").to_string(), String::from);
                self.view.notice(&[span(Tone::Error, "● "), span(Tone::Plain, text)]);
                self.view.notice(&[span(Tone::Dim, format!("{}.", t("notice.press_enter")))]);
            }
            LinkState::Disconnected => {}
        }
    }

    /// Feeds queued session text to the view until udget is used up (the parser runs on the UI
    /// thread; one unbounded drain of a large output would freeze a frame). Returns whether text is left.
    pub fn pump(&mut self, budget: Duration) -> bool {
        const CHUNK: usize = 16 * 1024;
        let start = Instant::now();
        let mut done = 0;
        while done < self.incoming.len() {
            let mut end = (done + CHUNK).min(self.incoming.len());
            while !self.incoming.is_char_boundary(end) {
                end += 1;
            }
            self.view.feed(&self.incoming[done..end]);
            done = end;
            if start.elapsed() >= budget {
                break;
            }
        }
        self.incoming.drain(..done);
        !self.incoming.is_empty()
    }

    // ---------------------------------------------------------------- input and size

    /// Bytes the user typed or pasted: sent, held back, or "press Enter to reconnect".
    pub fn input(&mut self, bytes: &[u8], core: &Core, bus: &Bus) {
        if self.xfer.pending.is_some() {
            return; // a transfer was asked for: the keyboard is held until it reports
        }
        let (text, binary) = match std::str::from_utf8(bytes) {
            Ok(s) => (s.to_string(), false),
            // Not text (e.g. a mouse report): one byte per char, as the core's `binary` mode expects.
            Err(_) => (bytes.iter().map(|&b| char::from(b)).collect::<String>(), true),
        };
        match self.state.on_input(&text, binary) {
            Input::Reconnect => self.connect(core, bus),
            Input::Ignore => {}
            Input::Send { echo } => {
                if let Some(id) = self.backend {
                    if let Err(e) = core.session_write(id, &text, binary) {
                        self.view.notice(&[span(Tone::Error, format!("✖ {e}"))]);
                    }
                }
                if let Some(echo) = echo {
                    self.view.feed(&echo);
                }
            }
        }
    }

    /// The view changed size: tell the backend after the debounce time.
    pub fn resized(&mut self, size: (u16, u16), now: Instant) {
        self.resize_due = Some((size, now + RESIZE_DEBOUNCE));
    }

    /// Sends the size when its time has come. Returns how long to wait for the next check, if one is due.
    pub fn flush_resize(&mut self, core: &Core, now: Instant) -> Option<Duration> {
        let (size, due) = self.resize_due?;
        if now < due {
            return Some(due - now);
        }
        self.resize_due = None;
        if let Some(id) = self.backend {
            let _ = core.session_resize(id, size.0, size.1);
        }
        None
    }

    // ---------------------------------------------------------------- the status bar's controls

    pub fn set_signal(&mut self, core: &Core, dtr: bool, value: bool) -> Result<(), String> {
        let id = self.backend.ok_or_else(|| t("status.not_connected").to_string())?;
        core.session_set_signal(id, if dtr { "dtr" } else { "rts" }, value).map_err(|e| crate::i18n::msg(&e))?;
        if dtr {
            self.signals.dtr = value;
        } else {
            self.signals.rts = value;
        }
        Ok(())
    }

    pub fn send_break(&mut self, core: &Core) -> Result<(), String> {
        let id = self.backend.ok_or_else(|| t("status.not_connected").to_string())?;
        core.session_send_break(id).map_err(|e| crate::i18n::msg(&e))
    }

    /// Switches the encoding of the running session and of the profile (kept for the next connect).
    pub fn set_encoding(&mut self, core: &Core, label: &str) -> Result<(), String> {
        if let Some(id) = self.backend {
            core.session_set_encoding(id, label).map_err(|e| crate::i18n::msg(&e))?;
        }
        self.profile.options.encoding = label.to_string();
        Ok(())
    }

    pub fn set_local_echo(&mut self, on: bool) {
        self.profile.options.local_echo = on;
        self.state.set_local_echo(on);
    }

    pub fn set_implicit_cr(&mut self, on: bool) {
        self.profile.options.implicit_cr = on;
        let mut opts = self.view.options().clone();
        opts.convert_eol = on;
        self.view.set_options(opts);
    }

    pub fn start_log(&mut self, core: &Core, path: &Path, mode: LogMode) -> Result<(), String> {
        let id = self.backend.ok_or_else(|| t("status.not_connected").to_string())?;
        let path = core.log_start(id, path, mode).map_err(|e| crate::i18n::msg(&e))?;
        self.state.log_started(Some(path), mode);
        Ok(())
    }

    pub fn stop_log(&mut self, core: &Core) {
        if let Some(id) = self.backend {
            let _ = core.log_stop(id);
        }
        self.state.on_event(&SessionEvent::Log { path: None });
    }

    /// The tab is closed for good.
    pub fn close(&mut self, core: &Core) {
        if let Some(id) = self.backend.take() {
            core.session_close(id);
        }
        core.tab_closed(&self.core_id);
    }

    // ---------------------------------------------------------------- what the screens show

    /// The word for the link state, or what the tab waits for.
    pub fn state_label(&self) -> &'static str {
        link_label(self.state.link())
    }

    /// The summary part of the status line: the connection, or why it is not connected.
    pub fn summary(&self) -> String {
        if let Some(p) = self.state.secret_prompt() {
            return match p.kind {
                SecretKind::Password => t("status.waiting_password"),
                SecretKind::Passphrase => t("status.waiting_passphrase"),
            }
            .to_string();
        }
        match (self.state.link(), self.state.message()) {
            (LinkState::Connected, _) | (_, None) => tw_model::profiles::describe_connection(&self.profile.connection),
            (_, Some(m)) => crate::i18n::msg(m),
        }
    }

    /// "Flow control RTS/CTS" for a serial tab that uses flow control.
    pub fn flow_part(&self) -> Option<String> {
        let Connection::Serial(s) = &self.profile.connection else { return None };
        let flow = match s.flow_control {
            FlowControl::None => return None,
            FlowControl::Hardware => crate::text::SERIAL_FLOW_HARDWARE,
            FlowControl::Software => crate::text::SERIAL_FLOW_SOFTWARE,
        };
        Some(tf("status.flow", &[("flow", flow)]))
    }
}

pub fn link_label(link: LinkState) -> &'static str {
    match link {
        LinkState::Connecting => t("state.connecting"),
        LinkState::Connected => t("state.connected"),
        LinkState::Reconnecting => t("state.reconnecting"),
        LinkState::Disconnected => t("state.disconnected"),
    }
}

/// The kind's name in the language of the screens.
pub fn kind_name(kind: ConnectionKind) -> &'static str {
    match kind {
        ConnectionKind::Serial => t("kind.serial"),
        ConnectionKind::Ssh => crate::text::KIND_SSH,
        ConnectionKind::Telnet => crate::text::KIND_TELNET,
        ConnectionKind::Raw => crate::text::KIND_RAW,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{self, Lang};
    use tw_model::profiles::{default_connection, new_id, parse_quick_connect, profile_from_connection};

    fn tab(connection: Connection) -> Tab {
        Tab::new(1, profile_from_connection(new_id(), connection, None), None)
    }

    fn core() -> Core {
        let dir = std::env::temp_dir().join(format!("tw-app-tab-{}", std::process::id()));
        Core::new(dir, std::sync::Arc::new(|_| {}))
    }

    #[test]
    fn session_text_reaches_the_view_a_budget_at_a_time() {
        let mut t = tab(default_connection(ConnectionKind::Raw, ""));
        t.incoming.push_str("hello \u{d55c}\u{ae00}\r\n");
        assert!(!t.pump(Duration::from_millis(50)), "small text is fed in one go");
        t.view.select_all();
        assert!(t.view.selection_text().unwrap_or_default().contains("hello \u{d55c}\u{ae00}"));
        // A zero budget still feeds one chunk, so a big output always moves on.
        t.incoming = "x".repeat(100_000);
        assert!(t.pump(Duration::ZERO));
        assert!(t.incoming.len() < 100_000);
    }

    #[test]
    fn every_kind_converts_to_the_core_types() {
        for kind in [ConnectionKind::Serial, ConnectionKind::Ssh, ConnectionKind::Telnet, ConnectionKind::Raw] {
            let c = default_connection(kind, "COM1");
            let core = core_connection(&c).unwrap_or_else(|e| panic!("{kind:?}: {e}"));
            let want = match kind {
                ConnectionKind::Serial => "serial",
                ConnectionKind::Ssh => "ssh",
                ConnectionKind::Telnet => "telnet",
                ConnectionKind::Raw => "raw",
            };
            assert!(format!("{core:?}").to_lowercase().starts_with(want), "{core:?}");
        }
        let mut p = profile_from_connection(new_id(), parse_quick_connect("COM3").unwrap(), None);
        p.options.enter_sends = tw_model::profiles::EnterSends::Crlf;
        p.options.encoding = "euc-kr".into();
        let o = core_options(&p).unwrap();
        assert_eq!((o.encoding.as_str(), o.enter_sends), ("euc-kr", tw_core::config::Newline::Crlf));
    }

    #[test]
    fn hardware_flow_control_starts_with_rts_off_in_the_toggle_and_shows_in_the_status_line() {
        let _l = i18n::test_lang(Lang::En);
        let Connection::Serial(mut s) = default_connection(ConnectionKind::Serial, "COM3") else { unreachable!() };
        let plain = tab(Connection::Serial(s.clone()));
        assert_eq!(plain.signals, Signals { dtr: true, rts: true });
        assert_eq!(plain.flow_part(), None);
        s.flow_control = FlowControl::Hardware;
        let hw = tab(Connection::Serial(s.clone()));
        assert_eq!(hw.signals, Signals { dtr: true, rts: false });
        assert_eq!(hw.flow_part().as_deref(), Some("Flow control RTS/CTS"));
        s.flow_control = FlowControl::Software;
        assert_eq!(tab(Connection::Serial(s)).flow_part().as_deref(), Some("Flow control XON/XOFF"));
        assert_eq!(tab(parse_quick_connect("raw h:1").unwrap()).flow_part(), None);
    }

    #[test]
    fn the_summary_and_label_follow_the_link() {
        let _l = i18n::test_lang(Lang::En);
        let t = tab(parse_quick_connect("raw 10.0.0.1:5000").unwrap());
        assert_eq!(t.state_label(), "Disconnected");
        assert_eq!(t.summary(), "10.0.0.1:5000");
        assert_eq!(kind_name(t.kind()), "Raw TCP");
        assert_eq!(t.title(), t.profile.name, "the stub terminal has no OSC title");
    }

    #[test]
    fn a_size_reaches_the_backend_only_after_the_debounce_time() {
        let core = core();
        let mut t = tab(parse_quick_connect("raw 10.0.0.1:5000").unwrap());
        let now = Instant::now();
        assert_eq!(t.flush_resize(&core, now), None, "nothing pending");
        t.resized((100, 30), now);
        let wait = t.flush_resize(&core, now).expect("still waiting");
        assert!(wait <= RESIZE_DEBOUNCE && wait > Duration::ZERO);
        // A newer size restarts the wait: only the last one is sent.
        t.resized((120, 40), now + Duration::from_millis(60));
        assert!(t.flush_resize(&core, now + RESIZE_DEBOUNCE).is_some());
        assert_eq!(t.flush_resize(&core, now + Duration::from_millis(200)), None);
        assert_eq!(t.flush_resize(&core, now + Duration::from_millis(400)), None, "sent once");
    }

    #[test]
    fn an_event_of_an_older_session_is_dropped() {
        let mut t = tab(parse_quick_connect("raw 10.0.0.1:5000").unwrap());
        let Connect::Open { generation } = t.state.begin_connect() else { panic!() };
        t.on_event(generation + 1, SessionEvent::Status { state: LinkState::Connected, message: None });
        assert_eq!(t.state.link(), LinkState::Connecting);
        t.on_event(generation, SessionEvent::Status { state: LinkState::Connected, message: None });
        assert_eq!(t.state.link(), LinkState::Connected);
    }

    #[test]
    fn local_echo_and_lf_as_crlf_switch_live() {
        let mut t = tab(parse_quick_connect("raw 10.0.0.1:5000").unwrap());
        t.set_local_echo(true);
        assert!(t.profile.options.local_echo);
        t.set_implicit_cr(true);
        assert!(t.profile.options.implicit_cr && t.view.options().convert_eol);
        t.set_implicit_cr(false);
        assert!(!t.view.options().convert_eol);
    }
}
