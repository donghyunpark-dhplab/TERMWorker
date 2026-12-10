//! The non-UI half of a terminal tab, as a plain state machine a UI drives.
//!
//! Ported from the TypeScript `TermSession` of the 0.3.x app: link state, the
//! "press Enter to reconnect" rule, asking for a password before connecting,
//! the notice lines written into the terminal, log continuation across manual
//! reconnects, and "keyboard held while a transfer runs".
//!
//! Nothing here touches a terminal, a clock or the backend: the UI feeds it
//! [`SessionEvent`]s and user input, and acts on what comes back. Notices are
//! data ([`Notice`]: lines of toned spans); the UI picks the colours.

use std::time::Duration;

use crate::config::{Connection, SshAuth};
use crate::hdlc::HdlcConfig;
use crate::logger::LogMode;
use crate::msg::Msg;
use crate::session::{Outcome, SessionEvent, TransferStatus};
use crate::transfer::Protocol;
use crate::transport::{HostKeyPrompt, LinkState};

/// Terminal size changes reach the backend at most this often (the last one always does).
pub const RESIZE_DEBOUNCE: Duration = Duration::from_millis(100);

/// How a span of notice text should look. The UI maps tones to colours
/// (the 0.3 app used dim grey, yellow, red and green).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Dim,
    Ok,
    Warn,
    Error,
}

/// A span of text the host has made (already in its language).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub tone: Tone,
    pub text: String,
}

/// A span of a core notice: a message the host puts into its language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoticeSpan {
    pub tone: Tone,
    pub msg: Msg,
}

/// An informational message written into the terminal, clearly not remote output.
/// Each line is a list of spans; the UI starts it on a fresh line if the cursor is mid-line.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Notice {
    pub lines: Vec<Vec<NoticeSpan>>,
}

impl Notice {
    fn line(spans: Vec<(Tone, Msg)>) -> Self {
        Notice { lines: vec![spans.into_iter().map(|(tone, msg)| NoticeSpan { tone, msg }).collect()] }
    }

    fn one(tone: Tone, msg: Msg) -> Self {
        Self::line(vec![(tone, msg)])
    }

    /// The text in English without styling, lines joined by `\n`.
    pub fn plain(&self) -> String {
        self.lines.iter().map(|l| l.iter().map(|s| s.msg.english()).collect::<String>()).collect::<Vec<_>>().join("\n")
    }

    /// The lines as spans of text, each message turned into text by `render` (the host's dictionary).
    pub fn spans(&self, render: &dyn Fn(&Msg) -> String) -> Vec<Vec<Span>> {
        self.lines.iter().map(|l| l.iter().map(|s| Span { tone: s.tone, text: render(&s.msg) }).collect()).collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretKind {
    Password,
    Passphrase,
}

/// A password or key passphrase the UI must ask for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretPrompt {
    pub kind: SecretKind,
    pub error: Option<Msg>,
}

/// What `begin_connect` decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Connect {
    /// Ask the user first; call `provide_secret` or `cancel_secret`.
    NeedSecret(SecretPrompt),
    /// Open a backend session now. Pass `generation` back with its events.
    Open { generation: u64 },
}

/// What to do right after the backend session opened.
#[derive(Debug, Clone, PartialEq)]
pub struct Opened {
    /// HDLC mode was on before: switch it on for the new session.
    pub hdlc: Option<HdlcConfig>,
    /// Logging was on before: continue into the same file.
    pub resume_log: Option<(String, LogMode)>,
}

/// What a key press should do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Input {
    /// Disconnected and Enter pressed: connect again.
    Reconnect,
    /// Not connected, or a transfer is running: drop the input.
    Ignore,
    /// Send it. `echo` is what to show locally (local echo on, text input).
    Send { echo: Option<String> },
}

/// A file finished in the running transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoneFile {
    pub name: String,
    pub path: Option<String>,
    pub bytes: u64,
}

/// How a finished transfer ended, for whoever waits on it (a script).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferEnd {
    Done { files: Vec<DoneFile>, bytes: u64, elapsed_ms: u64 },
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HdlcRecording {
    pub path: String,
    pub bytes: u64,
    pub frames: u64,
}

pub struct SessionState {
    auth: Option<SshAuth>,
    needs_secret: bool,
    local_echo: bool,
    link: LinkState,
    message: Option<Msg>,
    generation: u64,
    backend: bool,
    secret: Option<String>,
    secret_prompt: Option<SecretPrompt>,
    host_key: Option<HostKeyPrompt>,
    log_path: Option<String>,
    log_mode: Option<LogMode>,
    hdlc: Option<HdlcConfig>,
    hdlc_recording: Option<HdlcRecording>,
    transfer: Option<TransferStatus>,
    transfer_done: Vec<DoneFile>,
    last_transfer_end: Option<TransferEnd>,
    zmodem_request: Option<bool>,
}

impl SessionState {
    /// `secret`: a password or passphrase the profile already carries (kept in memory only).
    pub fn new(connection: &Connection, local_echo: bool, secret: Option<String>) -> Self {
        let auth = match connection {
            Connection::Ssh(c) => Some(c.auth),
            _ => None,
        };
        SessionState {
            auth,
            needs_secret: auth == Some(SshAuth::Password),
            local_echo,
            link: LinkState::Disconnected,
            message: None,
            generation: 0,
            backend: false,
            secret,
            secret_prompt: None,
            host_key: None,
            log_path: None,
            log_mode: None,
            hdlc: None,
            hdlc_recording: None,
            transfer: None,
            transfer_done: Vec::new(),
            last_transfer_end: None,
            zmodem_request: None,
        }
    }

    // ---------------------------------------------------------------- accessors

    pub fn link(&self) -> LinkState {
        self.link
    }

    pub fn message(&self) -> Option<&Msg> {
        self.message.as_ref()
    }

    pub fn secret(&self) -> Option<&str> {
        self.secret.as_deref()
    }

    pub fn secret_prompt(&self) -> Option<&SecretPrompt> {
        self.secret_prompt.as_ref()
    }

    pub fn host_key(&self) -> Option<&HostKeyPrompt> {
        self.host_key.as_ref()
    }

    pub fn log_path(&self) -> Option<&str> {
        self.log_path.as_deref()
    }

    pub fn log_mode(&self) -> Option<LogMode> {
        self.log_mode
    }

    pub fn hdlc(&self) -> Option<&HdlcConfig> {
        self.hdlc.as_ref()
    }

    pub fn hdlc_recording(&self) -> Option<&HdlcRecording> {
        self.hdlc_recording.as_ref()
    }

    /// Keystrokes are held back while this is true.
    pub fn transfer_running(&self) -> bool {
        self.transfer.is_some()
    }

    pub fn transfer(&self) -> Option<&TransferStatus> {
        self.transfer.as_ref()
    }

    /// The remote side started `sz` (`Some(true)`) or `rz` (`Some(false)`) and the UI has not answered.
    pub fn zmodem_request(&self) -> Option<bool> {
        self.zmodem_request
    }

    pub fn clear_zmodem_request(&mut self) {
        self.zmodem_request = None;
    }

    /// Takes how the last finished transfer ended (for a script waiting on it).
    pub fn take_transfer_end(&mut self) -> Option<TransferEnd> {
        self.last_transfer_end.take()
    }

    /// HDLC sending needs HDLC on, a connection and no running transfer.
    pub fn can_hdlc_send(&self) -> bool {
        self.hdlc.is_some() && self.backend && self.link == LinkState::Connected && self.transfer.is_none()
    }

    /// Events of an older backend session (before a reconnect) must be dropped.
    pub fn accepts(&self, generation: u64) -> bool {
        generation == self.generation
    }

    pub fn has_backend(&self) -> bool {
        self.backend
    }

    // ---------------------------------------------------------------- connecting

    fn secret_kind(&self) -> Option<SecretKind> {
        (self.needs_secret && self.secret.is_none()).then_some(SecretKind::Password)
    }

    /// Decide how to (re)connect: ask for the password first when one is needed and not known.
    pub fn begin_connect(&mut self) -> Connect {
        if let Some(kind) = self.secret_kind() {
            let prompt = SecretPrompt { kind, error: None };
            self.secret_prompt = Some(prompt.clone());
            self.set_link(LinkState::Connecting, Some(Msg::new("msg.waiting_password")));
            return Connect::NeedSecret(prompt);
        }
        self.backend = false;
        self.generation += 1;
        self.host_key = None;
        self.set_link(LinkState::Connecting, None);
        Connect::Open { generation: self.generation }
    }

    /// The user typed the secret; follow with `begin_connect`.
    pub fn provide_secret(&mut self, secret: String) {
        self.secret = Some(secret);
        self.secret_prompt = None;
    }

    pub fn cancel_secret(&mut self) -> Notice {
        self.secret_prompt = None;
        self.set_link(LinkState::Disconnected, Some(Msg::new("msg.cancelled")));
        Notice::one(Tone::Dim, Msg::new("msg.cancelled_retry"))
    }

    /// The backend session exists. `None` when `generation` is stale (close that session).
    pub fn opened(&mut self, generation: u64) -> Option<Opened> {
        if !self.accepts(generation) {
            return None;
        }
        self.backend = true;
        Some(Opened { hdlc: self.hdlc.clone(), resume_log: self.log_path.clone().zip(self.log_mode) })
    }

    /// Opening failed.
    pub fn open_failed(&mut self, error: Msg) -> Notice {
        self.set_link(LinkState::Disconnected, Some(error.clone()));
        Notice::line(vec![(Tone::Error, Msg::text("✖ ")), (Tone::Error, error)])
    }

    /// The backend session was closed by the UI.
    pub fn backend_closed(&mut self) {
        self.backend = false;
    }

    pub fn answer_host_key(&mut self) {
        self.host_key = None;
    }

    // ---------------------------------------------------------------- logging, HDLC

    /// The UI started logging (the backend confirms with a `Log` event).
    pub fn log_started(&mut self, path: Option<String>, mode: LogMode) {
        self.log_path = path;
        self.log_mode = Some(mode);
    }

    pub fn set_hdlc(&mut self, config: Option<HdlcConfig>) {
        if config.is_none() {
            self.hdlc_recording = None;
        }
        self.hdlc = config;
    }

    // ---------------------------------------------------------------- input

    pub fn on_input(&self, data: &str, binary: bool) -> Input {
        if self.link == LinkState::Disconnected {
            return if data.contains('\r') && self.secret_prompt.is_none() { Input::Reconnect } else { Input::Ignore };
        }
        // Keystrokes would corrupt a running transfer.
        if !self.backend || self.link != LinkState::Connected || self.transfer.is_some() {
            return Input::Ignore;
        }
        let echo = (self.local_echo && !binary).then(|| data.replace('\r', "\r\n"));
        Input::Send { echo }
    }

    pub fn set_local_echo(&mut self, on: bool) {
        self.local_echo = on;
    }

    // ---------------------------------------------------------------- events

    fn set_link(&mut self, state: LinkState, message: Option<Msg>) {
        self.link = state;
        self.message = message;
    }

    /// Feeds one backend event (already checked with `accepts`). Returns the notices to write into the terminal.
    /// `Data` and the HDLC frame events carry no state and return nothing.
    pub fn on_event(&mut self, ev: &SessionEvent) -> Vec<Notice> {
        match ev {
            SessionEvent::Status { state, message } => self.on_status(*state, message.clone()),
            SessionEvent::Notice { msg } => vec![Notice::one(Tone::Warn, msg.clone())],
            SessionEvent::HostKey(p) => {
                self.host_key = Some(p.clone());
                vec![]
            }
            SessionEvent::AuthFailed => {
                let kind =
                    if self.auth == Some(SshAuth::PublicKey) { SecretKind::Passphrase } else { SecretKind::Password };
                self.secret = None;
                self.secret_prompt = Some(SecretPrompt { kind, error: Some(Msg::new("msg.auth_retry")) });
                vec![]
            }
            SessionEvent::Log { path } => {
                self.log_path = path.clone();
                if path.is_none() {
                    self.log_mode = None;
                }
                vec![]
            }
            SessionEvent::Transfer(st) => self.on_transfer(st),
            SessionEvent::Zmodem { remote_sends } => {
                if self.transfer.is_none() && self.zmodem_request.is_none() {
                    self.zmodem_request = Some(*remote_sends);
                }
                vec![]
            }
            SessionEvent::HdlcRecord { path, bytes, frames } => match path {
                Some(p) => {
                    self.hdlc_recording = Some(HdlcRecording { path: p.clone(), bytes: *bytes, frames: *frames });
                    vec![]
                }
                None => match self.hdlc_recording.take() {
                    Some(r) => vec![Notice::one(
                        Tone::Dim,
                        Msg::new("msg.hdlc_saved")
                            .with_str("frames", frames)
                            .with("size", format_bytes(*bytes))
                            .with("path", r.path),
                    )],
                    None => vec![],
                },
            },
            SessionEvent::Data { .. } | SessionEvent::HdlcFrame(_) | SessionEvent::HdlcSend(_) => vec![],
        }
    }

    fn on_status(&mut self, state: LinkState, message: Option<Msg>) -> Vec<Notice> {
        let prev = self.link;
        self.set_link(state, message.clone());
        match state {
            LinkState::Connecting => message.map(|m| Notice::one(Tone::Dim, m)).into_iter().collect(),
            LinkState::Connected => {
                let text = match message {
                    Some(m) => Msg::new("msg.connected_to").with("target", m),
                    None => Msg::new("msg.connected"),
                };
                vec![Notice::line(vec![(Tone::Ok, Msg::text("● ")), (Tone::Dim, text)])]
            }
            LinkState::Reconnecting => {
                let text = message.unwrap_or_else(|| Msg::new("msg.reconnecting"));
                vec![Notice::line(vec![(Tone::Warn, Msg::text("◌ ")), (Tone::Warn, text)])]
            }
            LinkState::Disconnected if prev != LinkState::Disconnected => {
                vec![Notice {
                    lines: vec![
                        vec![
                            NoticeSpan { tone: Tone::Error, msg: Msg::text("● ") },
                            NoticeSpan {
                                tone: Tone::Plain,
                                msg: message.unwrap_or_else(|| Msg::new("msg.disconnected")),
                            },
                        ],
                        vec![NoticeSpan { tone: Tone::Dim, msg: Msg::new("msg.press_enter") }],
                    ],
                }]
            }
            LinkState::Disconnected => vec![],
        }
    }

    fn on_transfer(&mut self, st: &TransferStatus) -> Vec<Notice> {
        if st.files_done as usize > self.transfer_done.len() {
            if let Some(name) = &st.file {
                self.transfer_done.push(DoneFile { name: name.clone(), path: st.path.clone(), bytes: st.bytes });
            }
        }
        let Some(outcome) = st.outcome else {
            self.transfer = Some(st.clone());
            return vec![];
        };
        self.transfer = None;
        let label = protocol_label(st.protocol);
        let files = std::mem::take(&mut self.transfer_done);
        let total: u64 = files.iter().map(|f| f.bytes).sum();
        let took = format_duration(st.elapsed_ms);
        let mut notices = Vec::new();
        match outcome {
            Outcome::Done => {
                let what = if files.len() == 1 {
                    Msg::text(files[0].name.clone())
                } else {
                    Msg::new("msg.files_count").with_str("n", files.len())
                };
                let id = if st.sending { "msg.transfer_sent" } else { "msg.transfer_received" };
                notices.push(Notice::line(vec![
                    (Tone::Ok, Msg::text("✔ ")),
                    (
                        Tone::Plain,
                        Msg::new(id)
                            .with("what", what)
                            .with("size", format_bytes(total))
                            .with("time", took.as_str())
                            .with("protocol", label),
                    ),
                ]));
                if !st.sending {
                    for f in files.iter().filter(|f| f.path.is_some()) {
                        notices.push(Notice::one(
                            Tone::Dim,
                            Msg::text(format!("  → {}", f.path.as_deref().unwrap_or(""))),
                        ));
                    }
                }
                self.last_transfer_end = Some(TransferEnd::Done { files, bytes: total, elapsed_ms: st.elapsed_ms });
            }
            Outcome::Cancelled => {
                notices.push(Notice::one(
                    Tone::Warn,
                    Msg::new("msg.transfer_cancelled_after").with("size", format_bytes(st.total_bytes)),
                ));
                self.last_transfer_end =
                    Some(TransferEnd::Failed(Msg::new("msg.transfer_cancelled").with("protocol", label).english()));
            }
            Outcome::Failed => {
                let why = st.message.clone().unwrap_or_else(|| Msg::new("msg.unknown_error"));
                let failed = Msg::new("msg.transfer_failed").with("protocol", label).with("reason", why);
                self.last_transfer_end = Some(TransferEnd::Failed(failed.english()));
                notices.push(Notice::line(vec![(Tone::Error, Msg::text("✖ ")), (Tone::Plain, failed)]));
            }
        }
        notices
    }
}

pub fn protocol_label(p: Protocol) -> &'static str {
    match p {
        Protocol::Zmodem => "ZMODEM",
        Protocol::Ymodem => "YMODEM",
        Protocol::Xmodem => "XMODEM",
        Protocol::Xmodem1k => "XMODEM-1K",
    }
}

pub fn format_bytes(n: u64) -> String {
    if n < 1024 {
        return format!("{n} B");
    }
    let units = ["KB", "MB", "GB"];
    let mut v = n as f64 / 1024.0;
    let mut i = 0;
    while v >= 1024.0 && i < units.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    if v < 10.0 {
        format!("{v:.1} {}", units[i])
    } else {
        format!("{} {}", v.round() as u64, units[i])
    }
}

pub fn format_duration(ms: u64) -> String {
    let s = (ms as f64 / 1000.0).round() as u64;
    if s < 60 {
        return format!("{s} s");
    }
    let m = s / 60;
    if m < 60 {
        return format!("{m}:{:02}", s % 60);
    }
    format!("{}:{:02}:{:02}", m / 60, m % 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn conn(v: serde_json::Value) -> Connection {
        serde_json::from_value(v).unwrap()
    }

    fn raw() -> SessionState {
        SessionState::new(&conn(json!({"kind":"raw","host":"h","port":1})), false, None)
    }

    fn ssh(auth: &str, secret: Option<&str>) -> SessionState {
        SessionState::new(
            &conn(json!({"kind":"ssh","host":"h","username":"u","auth":auth})),
            false,
            secret.map(String::from),
        )
    }

    fn status(state: LinkState, message: Option<&str>) -> SessionEvent {
        SessionEvent::Status { state, message: message.map(Msg::text) }
    }

    #[test]
    fn password_is_asked_before_connecting() {
        let mut s = ssh("password", None);
        let Connect::NeedSecret(p) = s.begin_connect() else { panic!() };
        assert_eq!(p, SecretPrompt { kind: SecretKind::Password, error: None });
        assert_eq!(s.link(), LinkState::Connecting);
        assert_eq!(s.message().map(Msg::english).as_deref(), Some("Waiting for password…"));
        // Enter while the prompt is open must not reconnect.
        s.link = LinkState::Disconnected;
        assert_eq!(s.on_input("\r", false), Input::Ignore);
        s.provide_secret("pw".into());
        assert_eq!(s.begin_connect(), Connect::Open { generation: 1 });
        // A key login or a known password goes straight to open.
        assert!(matches!(ssh("publicKey", None).begin_connect(), Connect::Open { .. }));
        assert!(matches!(ssh("password", Some("x")).begin_connect(), Connect::Open { .. }));
    }

    #[test]
    fn cancel_then_enter_retries() {
        let mut s = ssh("password", None);
        s.begin_connect();
        let n = s.cancel_secret();
        assert_eq!(n.plain(), "Cancelled. Press Enter to try again.");
        assert_eq!(s.link(), LinkState::Disconnected);
        assert_eq!(s.on_input("x", false), Input::Ignore);
        assert_eq!(s.on_input("\r", false), Input::Reconnect);
    }

    #[test]
    fn auth_failure_asks_again() {
        let mut s = ssh("publicKey", Some("old"));
        s.on_event(&SessionEvent::AuthFailed);
        assert_eq!(s.secret(), None);
        let p = s.secret_prompt().unwrap();
        assert_eq!(p.kind, SecretKind::Passphrase);
        assert!(p.error.as_ref().unwrap().english().starts_with("Authentication failed"));
        let mut s = ssh("password", Some("old"));
        s.on_event(&SessionEvent::AuthFailed);
        assert_eq!(s.secret_prompt().unwrap().kind, SecretKind::Password);
    }

    #[test]
    fn status_notices() {
        let mut s = raw();
        let Connect::Open { generation } = s.begin_connect() else { panic!() };
        assert!(s.accepts(generation) && !s.accepts(generation + 1));
        assert_eq!(s.on_event(&status(LinkState::Connecting, Some("Resolving…")))[0].plain(), "Resolving…");
        let n = s.on_event(&status(LinkState::Connected, Some("115200 8N1")));
        assert_eq!(n[0].plain(), "● Connected · 115200 8N1");
        assert_eq!(n[0].lines[0][0].tone, Tone::Ok);
        assert_eq!(s.on_event(&status(LinkState::Connected, None))[0].plain(), "● Connected");
        assert_eq!(s.on_event(&status(LinkState::Reconnecting, None))[0].plain(), "◌ Connection lost. Reconnecting…");
        let n = s.on_event(&status(LinkState::Disconnected, None));
        assert_eq!(n[0].plain(), "● Disconnected\nPress Enter to reconnect.");
        // A second disconnected status says nothing new.
        assert!(s.on_event(&status(LinkState::Disconnected, Some("again"))).is_empty());
        assert_eq!(s.on_event(&SessionEvent::Notice { msg: Msg::text("hi") })[0].lines[0][0].tone, Tone::Warn);
    }

    #[test]
    fn input_rules() {
        let mut s = SessionState::new(&conn(json!({"kind":"raw","host":"h","port":1})), true, None);
        assert_eq!(s.on_input("a", false), Input::Ignore); // disconnected, no Enter
        assert_eq!(s.on_input("a\r", false), Input::Reconnect);
        let Connect::Open { generation } = s.begin_connect() else { panic!() };
        assert_eq!(s.on_input("a", false), Input::Ignore); // connecting
        s.opened(generation).unwrap();
        s.on_event(&status(LinkState::Connected, None));
        assert_eq!(s.on_input("ls\r", false), Input::Send { echo: Some("ls\r\n".into()) });
        assert_eq!(s.on_input("ls\r", true), Input::Send { echo: None });
        // Held while a transfer runs, released when it ends.
        let st = |outcome| TransferStatus {
            protocol: Protocol::Zmodem,
            sending: true,
            file: Some("fw.bin".into()),
            path: Some("/tmp/fw.bin".into()),
            size: Some(2048),
            bytes: 2048,
            files_done: if outcome { 1 } else { 0 },
            total_bytes: 2048,
            elapsed_ms: 2400,
            outcome: outcome.then_some(Outcome::Done),
            message: None,
        };
        s.on_event(&SessionEvent::Transfer(st(false)));
        assert!(s.transfer_running());
        assert_eq!(s.on_input("x", false), Input::Ignore);
        assert!(!s.can_hdlc_send());
        let n = s.on_event(&SessionEvent::Transfer(st(true)));
        assert!(!s.transfer_running());
        assert_eq!(n[0].plain(), "✔ Sent fw.bin (2.0 KB) in 2 s · ZMODEM");
        assert!(matches!(s.take_transfer_end(), Some(TransferEnd::Done { bytes: 2048, .. })));
        assert!(matches!(s.on_input("x", false), Input::Send { .. }));
    }

    #[test]
    fn transfer_failure_and_cancel() {
        let mut s = raw();
        let mut st = TransferStatus {
            protocol: Protocol::Xmodem1k,
            sending: false,
            file: None,
            path: None,
            size: None,
            bytes: 0,
            files_done: 0,
            total_bytes: 3000,
            elapsed_ms: 0,
            outcome: Some(Outcome::Cancelled),
            message: None,
        };
        assert_eq!(s.on_event(&SessionEvent::Transfer(st.clone()))[0].plain(), "Transfer cancelled after 2.9 KB.");
        st.outcome = Some(Outcome::Failed);
        st.message = Some(Msg::text("timeout"));
        assert_eq!(s.on_event(&SessionEvent::Transfer(st))[0].plain(), "✖ XMODEM-1K transfer failed: timeout");
        assert_eq!(s.take_transfer_end(), Some(TransferEnd::Failed("XMODEM-1K transfer failed: timeout".into())));
    }

    #[test]
    fn log_continues_across_reconnect() {
        let mut s = raw();
        s.begin_connect();
        s.log_started(Some("/l/a.log".into()), LogMode::Raw);
        s.on_event(&SessionEvent::Log { path: Some("/l/a.log".into()) });
        let Connect::Open { generation } = s.begin_connect() else { panic!() };
        assert_eq!(s.opened(generation).unwrap().resume_log, Some(("/l/a.log".into(), LogMode::Raw)));
        // A stale generation is refused.
        assert!(s.opened(generation - 1).is_none());
        // Stopping clears the continuation.
        s.on_event(&SessionEvent::Log { path: None });
        let Connect::Open { generation } = s.begin_connect() else { panic!() };
        assert_eq!(s.opened(generation).unwrap().resume_log, None);
    }

    #[test]
    fn hdlc_is_restored_and_recording_summarised() {
        let mut s = raw();
        let cfg: HdlcConfig = serde_json::from_value(
            json!({"fcs":"fcs16","addressControl":false,"escapeControlChars":false,"maxFrame":4096}),
        )
        .unwrap_or_else(|_| panic!("config shape"));
        s.set_hdlc(Some(cfg.clone()));
        let Connect::Open { generation } = s.begin_connect() else { panic!() };
        assert_eq!(s.opened(generation).unwrap().hdlc, Some(cfg));
        assert!(s.on_event(&SessionEvent::HdlcRecord { path: Some("/r.bin".into()), bytes: 5, frames: 1 }).is_empty());
        let n = s.on_event(&SessionEvent::HdlcRecord { path: None, bytes: 1536, frames: 3 });
        assert_eq!(n[0].plain(), "Recorded 3 HDLC frame payloads (1.5 KB) → /r.bin");
        assert!(s.on_event(&SessionEvent::HdlcRecord { path: None, bytes: 0, frames: 0 }).is_empty());
    }

    #[test]
    fn zmodem_request_only_when_idle() {
        let mut s = raw();
        s.on_event(&SessionEvent::Zmodem { remote_sends: true });
        assert_eq!(s.zmodem_request(), Some(true));
        s.on_event(&SessionEvent::Zmodem { remote_sends: false });
        assert_eq!(s.zmodem_request(), Some(true));
        s.clear_zmodem_request();
        assert_eq!(s.zmodem_request(), None);
    }

    #[test]
    fn open_failure() {
        let mut s = raw();
        s.begin_connect();
        assert_eq!(s.open_failed(Msg::text("refused")).plain(), "✖ refused");
        assert_eq!(s.link(), LinkState::Disconnected);
        assert_eq!(s.on_input("\r", false), Input::Reconnect);
    }

    #[test]
    fn formats() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(1536), "1.5 KB");
        assert_eq!(format_bytes(20 * 1024), "20 KB");
        assert_eq!(format_bytes(5 << 20), "5.0 MB");
        assert_eq!(format_duration(500), "1 s");
        assert_eq!(format_duration(75_000), "1:15");
        assert_eq!(format_duration(3_725_000), "1:02:05");
        assert_eq!(RESIZE_DEBOUNCE, Duration::from_millis(100));
    }
}
