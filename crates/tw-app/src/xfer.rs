//! File transfer and HDLC state of a tab, and the rules around them that need no drawing: the numbers of the
//! progress panel, hex input, the frame buffer (2,000 kept, 500 drawn, refreshed every 0.1 s), where the HDLC
//! panel goes, the lines written into the terminal, and the settings kept in `settings.json`.
//!
//! The screens are `ui/transfer.rs` (menu and progress panel), `ui/zmodem_dialog.rs` and
//! `ui/hdlc_panel.rs`; `app_xfer.rs` joins them to the app. What a tab shows of the core's transfer state
//! (`SessionState`) is read from the core; this file adds what the core does not keep (the frames, the
//! panel's inputs, the wait before the first progress event).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use tw_core::hdlc::{Fcs as CoreFcs, HdlcConfig as CoreHdlc};
use tw_core::session::{HdlcFrameEvent, HdlcSendStatus, Outcome, SessionEvent, TransferStatus};
use tw_core::session_state::{format_bytes, protocol_label, DoneFile, Span, Tone};
use tw_core::transfer::Protocol;
use tw_core::transport::LinkState;
use tw_core::{Core, Direction, Msg, TransferRequest};
use tw_model::settings::{self, Fcs, HdlcConfig, HdlcFormat, Settings};

use crate::i18n::{t, tf};
use crate::tab::Tab;

pub const HDLC: &str = "HDLC";

/// The protocols of the Send entries and of the Receive entries, in the order of the menu (0.3.2).
pub const SEND_PROTOCOLS: [Protocol; 4] = [Protocol::Zmodem, Protocol::Ymodem, Protocol::Xmodem, Protocol::Xmodem1k];
pub const RECEIVE_PROTOCOLS: [Protocol; 3] = [Protocol::Zmodem, Protocol::Ymodem, Protocol::Xmodem];

/// Protocols that carry file names, so the receiver only needs a folder.
pub fn is_batch(p: Protocol) -> bool {
    matches!(p, Protocol::Zmodem | Protocol::Ymodem)
}

pub fn protocol_name(p: Protocol) -> &'static str {
    protocol_label(p)
}

/// The key of a protocol's hint in the menu.
pub fn hint_key(p: Protocol, sending: bool) -> &'static str {
    match (sending, p) {
        (true, Protocol::Zmodem) => "transfer.hint_send_zmodem",
        (true, Protocol::Ymodem) => "transfer.hint_send_ymodem",
        (true, Protocol::Xmodem) => "transfer.hint_send_xmodem",
        (true, Protocol::Xmodem1k) => "transfer.hint_send_xmodem1k",
        (false, Protocol::Zmodem) => "transfer.hint_receive_zmodem",
        (false, Protocol::Ymodem) => "transfer.hint_receive_ymodem",
        (false, _) => "transfer.hint_receive_xmodem",
    }
}

/// What a file or folder dialog of the transfer screens was opened for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    /// The files to send with `protocol` (Transfer menu).
    SendFiles { uid: u64, protocol: Protocol },
    /// The folder to receive into (ZMODEM, YMODEM).
    ReceiveDir { uid: u64, protocol: Protocol },
    /// The file to receive into (XMODEM, which carries no name).
    ReceiveFile { uid: u64, protocol: Protocol },
    /// The folder of the ZMODEM question (kept even if the question is declined).
    ZmodemFolder { uid: u64 },
    /// The files of the ZMODEM question (none: the request is declined).
    ZmodemFiles { uid: u64 },
    /// The file to send as HDLC frames.
    HdlcFile { uid: u64 },
    /// The file the received HDLC payloads are recorded into.
    HdlcRecord { uid: u64 },
}

// ------------------------------------------------------------------ settings.json

/// `settings.json` as it is now. It is read afresh each time so that what another screen saved is kept.
pub fn load_settings(core: &Core) -> Settings {
    settings::load(core.config_dir()).settings
}

/// Reads `settings.json`, lets `change` edit it and writes it back (a failure is logged; the panels keep
/// working with what is in memory).
pub fn update_settings(core: &Core, change: impl FnOnce(&mut Settings)) {
    // The same read-modify-write as the TFTP and adapters screens use (`settings_store`).
    if let (_, Err(e)) = crate::settings_store::update_file(core.config_dir(), change) {
        log::warn!("cannot save settings.json: {e}");
    }
}

/// The folder received files go to: the remembered one, else the Downloads folder.
pub fn download_dir(core: &Core) -> String {
    load_settings(core)
        .download_dir
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| core.default_download_dir().unwrap_or_default())
}

pub fn remember_download_dir(core: &Core, dir: &str) {
    update_settings(core, |s| s.download_dir = Some(dir.to_string()));
}

/// `name` in `dir`, or `name (1).ext`, `name (2).ext` ... when that exists (nothing is overwritten).
pub fn unique_in(dir: &std::path::Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rfind('.') {
        Some(i) if i > 0 => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    (1..).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|p| !p.exists()).unwrap_or(first)
}

/// The folder part of a path typed or picked with `/` or `\`.
pub fn parent_dir(path: &str) -> Option<&str> {
    let cut = path.rfind(['\\', '/'])?;
    (cut > 0).then(|| &path[..cut])
}

/// `dir` and a file name, with the separator `dir` already uses.
pub fn join_path(dir: &str, name: &str) -> String {
    let sep = if dir.contains('\\') { '\\' } else { '/' };
    if dir.ends_with(['\\', '/']) {
        format!("{dir}{name}")
    } else {
        format!("{dir}{sep}{name}")
    }
}

// ------------------------------------------------------------------ numbers of the progress panel

/// What the progress panel shows, worked out from the core's status.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub sending: bool,
    pub protocol: Protocol,
    /// The file being moved; `None` while the other side has not answered yet.
    pub file: Option<String>,
    pub path: Option<String>,
    pub files_done: u32,
    pub bytes: u64,
    pub size: Option<u64>,
    /// Bytes per second, once the transfer has run for half a second.
    pub rate: Option<u64>,
    /// Milliseconds left in the current file, when its size and the rate are known.
    pub left_ms: Option<u64>,
    pub elapsed_ms: u64,
}

impl Progress {
    /// `wall_ms`: the time since the transfer was asked for (the clock runs while the remote side is silent).
    pub fn of(st: &TransferStatus, wall_ms: u64) -> Progress {
        let secs = st.elapsed_ms as f64 / 1000.0;
        let rate = (secs > 0.5).then(|| (st.total_bytes as f64 / secs) as u64).filter(|r| *r > 0);
        let left_ms = match (st.size, rate) {
            (Some(size), Some(rate)) => Some((size.saturating_sub(st.bytes) as f64 / rate as f64 * 1000.0) as u64),
            _ => None,
        };
        Progress {
            sending: st.sending,
            protocol: st.protocol,
            file: st.file.clone(),
            path: st.path.clone(),
            files_done: st.files_done,
            bytes: st.bytes,
            size: st.size,
            rate,
            left_ms,
            elapsed_ms: st.elapsed_ms.max(wall_ms),
        }
    }

    /// The share done, or `None` when the size is not known (the bar is then indeterminate).
    pub fn fraction(&self) -> Option<f32> {
        self.size.map(|s| if s == 0 { 1.0 } else { (self.bytes as f64 / s as f64).clamp(0.0, 1.0) as f32 })
    }

    pub fn waiting(&self) -> bool {
        self.file.is_none()
    }

    /// "12 KB of 340 KB", or "12 KB" when the size is not known.
    pub fn bytes_text(&self) -> String {
        match self.size {
            Some(size) => tf("transfer.of", &[("bytes", &format_bytes(self.bytes)), ("size", &format_bytes(size))]),
            None => format_bytes(self.bytes),
        }
    }

    pub fn rate_text(&self) -> Option<String> {
        self.rate.map(|r| format!("{}/s", format_bytes(r)))
    }

    /// The time left, or the time gone while it cannot be told.
    pub fn time_text(&self) -> String {
        match self.left_ms {
            Some(ms) => tf("transfer.left", &[("time", &crate::i18n::duration(ms))]),
            None => crate::i18n::duration(self.elapsed_ms),
        }
    }
}

/// The status shown from the moment a transfer is asked for until the core's first progress event.
pub fn placeholder(protocol: Protocol, sending: bool) -> TransferStatus {
    TransferStatus {
        protocol,
        sending,
        file: None,
        path: None,
        size: None,
        bytes: 0,
        files_done: 0,
        total_bytes: 0,
        elapsed_ms: 0,
        outcome: None,
        message: None,
    }
}

// ------------------------------------------------------------------ the lines written into the terminal

fn span(tone: Tone, text: impl Into<String>) -> Span {
    Span { tone, text: text.into() }
}

/// What the end of a transfer says in the terminal (0.3.2): a summary line, and for a receive the paths.
pub fn end_lines(st: &TransferStatus, files: &[DoneFile]) -> Vec<Vec<Span>> {
    let label = protocol_name(st.protocol);
    match st.outcome {
        Some(Outcome::Done) => {
            let total: u64 = files.iter().map(|f| f.bytes).sum();
            // The core's texts (`msg.transfer_*`) are the ones the screen shows; the core's own notice is not drawn.
            let what = match files {
                [one] => Msg::text(one.name.clone()),
                _ => Msg::new("msg.files_count").with_str("n", files.len()),
            };
            let id = if st.sending { "msg.transfer_sent" } else { "msg.transfer_received" };
            let text = crate::i18n::msg(
                &Msg::new(id)
                    .with("what", what)
                    .with("size", format_bytes(total))
                    .with("time", crate::i18n::duration(st.elapsed_ms))
                    .with("protocol", label),
            );
            let mut lines = vec![vec![span(Tone::Ok, "✔ "), span(Tone::Plain, text)]];
            if !st.sending {
                for f in files.iter().filter_map(|f| f.path.as_deref()) {
                    lines.push(vec![span(Tone::Dim, format!("  → {f}"))]);
                }
            }
            lines
        }
        Some(Outcome::Cancelled) => {
            let text =
                crate::i18n::msg(&Msg::new("msg.transfer_cancelled_after").with("size", format_bytes(st.total_bytes)));
            vec![vec![span(Tone::Warn, text)]]
        }
        Some(Outcome::Failed) => {
            let why = message_text(st.message.as_ref());
            vec![vec![
                span(Tone::Error, "✖ "),
                span(
                    Tone::Plain,
                    crate::i18n::msg(&Msg::new("msg.transfer_failed").with("protocol", label).with("reason", why)),
                ),
            ]]
        }
        None => Vec::new(),
    }
}

/// The reason a transfer ended with, in the language of the screens.
fn message_text(m: Option<&tw_core::Msg>) -> String {
    m.map_or_else(|| t("msg.unknown_error").to_string(), crate::i18n::msg)
}

/// "Sending with ZMODEM…"
pub fn start_line(protocol: Protocol, sending: bool) -> Vec<Span> {
    let key = if sending { "transfer.notice_send" } else { "transfer.notice_receive" };
    vec![span(Tone::Dim, tf(key, &[("protocol", protocol_name(protocol))]))]
}

pub fn hdlc_send_end_line(st: &HdlcSendStatus) -> Option<Vec<Span>> {
    let size = format_bytes(st.bytes);
    Some(match st.outcome? {
        Outcome::Done => vec![
            span(Tone::Ok, "✔ "),
            span(
                Tone::Plain,
                tf(
                    "hdlc.notice_sent",
                    &[
                        ("file", &st.file),
                        ("frames", &st.frames.to_string()),
                        ("size", &size),
                        ("time", &crate::i18n::duration(st.elapsed_ms)),
                    ],
                ),
            ),
        ],
        Outcome::Cancelled => {
            vec![span(Tone::Warn, tf("hdlc.notice_cancelled", &[("frames", &st.frames.to_string()), ("size", &size)]))]
        }
        Outcome::Failed => vec![
            span(Tone::Error, "✖ "),
            span(Tone::Plain, tf("hdlc.notice_failed", &[("reason", &message_text(st.message.as_ref()))])),
        ],
    })
}

pub fn hdlc_record_end_line(path: &str, bytes: u64, frames: u64) -> Vec<Span> {
    vec![span(
        Tone::Dim,
        crate::i18n::msg(
            &Msg::new("msg.hdlc_saved").with_str("frames", frames).with("size", format_bytes(bytes)).with("path", path),
        ),
    )]
}

// ------------------------------------------------------------------ HDLC: input, text, settings

/// Why a hex input was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HexError {
    Empty,
    NotHex(String),
    OddAlone,
    Odd(String),
}

impl HexError {
    pub fn text(&self) -> String {
        match self {
            HexError::Empty => t("hdlc.err_hex_empty").to_string(),
            HexError::NotHex(v) => tf("hdlc.err_hex_bad", &[("value", v)]),
            HexError::OddAlone => t("hdlc.err_hex_odd").to_string(),
            HexError::Odd(v) => tf("hdlc.err_hex_odd_in", &[("value", v)]),
        }
    }
}

/// "01 02 0a", "0x01,0x02" and "01020A" are bytes (0.3.2 `parseHex`): `0x`, `,;:-_` and spaces separate;
/// a group of one or two digits is one byte, a longer one must have an even number of digits.
pub fn parse_hex(input: &str) -> Result<Vec<u8>, HexError> {
    let cleaned: String = input
        .replace("0x", " ")
        .replace("0X", " ")
        .chars()
        .map(|c| if matches!(c, ',' | ';' | ':' | '-' | '_') { ' ' } else { c })
        .collect();
    let groups: Vec<&str> = cleaned.split_whitespace().collect();
    if groups.is_empty() {
        return Err(HexError::Empty);
    }
    let mut out = Vec::new();
    for g in &groups {
        if !g.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(HexError::NotHex((*g).to_string()));
        }
        if g.len() % 2 != 0 && groups.len() == 1 {
            return Err(HexError::OddAlone);
        }
        if g.len() <= 2 {
            out.push(u8::from_str_radix(g, 16).unwrap_or(0));
        } else {
            if g.len() % 2 != 0 {
                return Err(HexError::Odd((*g).to_string()));
            }
            for i in (0..g.len()).step_by(2) {
                out.push(u8::from_str_radix(&g[i..i + 2], 16).unwrap_or(0));
            }
        }
    }
    Ok(out)
}

/// The bytes of a text input: UTF-8, with the typed `\r` and `\n` turned into CR and LF.
pub fn text_payload(input: &str) -> Vec<u8> {
    input.replace("\\r", "\r").replace("\\n", "\n").into_bytes()
}

/// The panel's settings as the core's type.
pub fn core_hdlc(c: &HdlcConfig) -> CoreHdlc {
    CoreHdlc {
        fcs: match c.fcs {
            Fcs::None => CoreFcs::None,
            Fcs::Fcs16 => CoreFcs::Fcs16,
            Fcs::Fcs32 => CoreFcs::Fcs32,
        },
        address_control: c.address_control,
        escape_control_chars: c.escape_control_chars,
        max_frame: c.max_frame as usize,
    }
}

pub fn model_hdlc(c: &CoreHdlc) -> HdlcConfig {
    HdlcConfig {
        fcs: match c.fcs {
            CoreFcs::None => Fcs::None,
            CoreFcs::Fcs16 => Fcs::Fcs16,
            CoreFcs::Fcs32 => Fcs::Fcs32,
        },
        address_control: c.address_control,
        escape_control_chars: c.escape_control_chars,
        max_frame: c.max_frame as u32,
    }
}

/// Space-separated upper-case hex of the first `max` bytes, "…" after it when there are more.
pub fn hex(bytes: &[u8], max: usize) -> String {
    let mut s = bytes.iter().take(max).map(|b| format!("{b:02X}")).collect::<Vec<_>>().join(" ");
    if bytes.len() > max {
        s.push_str(" …");
    }
    s
}

/// Printable ASCII of the first `max` bytes; anything else is a middle dot.
pub fn ascii(bytes: &[u8], max: usize) -> String {
    bytes.iter().take(max).map(|&b| if (0x20..0x7f).contains(&b) { char::from(b) } else { '·' }).collect()
}

/// `hh:mm:ss.mmm` in local time.
pub fn clock(ms: u64) -> String {
    use chrono::TimeZone;
    match chrono::Local.timestamp_millis_opt(ms as i64).single() {
        Some(t) => t.format("%H:%M:%S%.3f").to_string(),
        None => String::new(),
    }
}

// ------------------------------------------------------------------ HDLC: the frame buffer

/// Frames kept per tab; older ones go.
pub const MAX_FRAMES: usize = 2000;
/// Frames drawn in the table (the newest).
pub const DRAWN_FRAMES: usize = 500;
/// Bytes of a frame shown in its row; the tooltip has more.
pub const LIST_BYTES: usize = 64;
/// Bytes of a frame kept (the tooltip shows them).
pub const KEEP_BYTES: usize = 4096;
/// The table is brought up to date at most this often, however fast frames arrive.
pub const REFRESH: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HdlcRow {
    pub seq: u64,
    pub received: bool,
    pub time_ms: u64,
    /// The real length (the payload kept is cut at [`KEEP_BYTES`]).
    pub len: usize,
    pub fcs_ok: bool,
    pub payload: Vec<u8>,
}

/// The HDLC panel of one tab: what the user typed, the settings, the frames and the file being sent.
pub struct HdlcState {
    /// The panel is shown (HDLC mode itself is the session's `hdlc()`).
    pub open: bool,
    loaded: bool,
    pub config: HdlcConfig,
    pub format: HdlcFormat,
    pub chunk: u32,
    pub gap_ms: u32,
    pub input: String,
    pub error: Option<String>,
    rows: VecDeque<HdlcRow>,
    next_seq: u64,
    shown_seq: u64,
    last_refresh: Option<Instant>,
    pub sending: Option<HdlcSendStatus>,
    /// The stacked panel's height as last saved.
    pub saved_height: Option<f32>,
    /// A drag of the panel's edge is going on.
    pub resizing: bool,
    /// The height the controls under the table took in the last frame.
    pub controls_height: f32,
}

impl Default for HdlcState {
    fn default() -> Self {
        let defaults = settings::HdlcSettings::default();
        HdlcState {
            open: false,
            loaded: false,
            config: defaults.config,
            format: defaults.format,
            chunk: defaults.chunk,
            gap_ms: defaults.gap_ms,
            input: String::new(),
            error: None,
            rows: VecDeque::new(),
            next_seq: 1,
            shown_seq: 0,
            last_refresh: None,
            sending: None,
            saved_height: None,
            resizing: false,
            controls_height: 0.0,
        }
    }
}

impl HdlcState {
    /// Takes the remembered settings, once, the first time the panel is wanted.
    pub fn load(&mut self, saved: &settings::HdlcSettings, running: Option<&CoreHdlc>) {
        if self.loaded {
            return;
        }
        self.loaded = true;
        self.config = running.map_or_else(|| saved.config.clone(), model_hdlc);
        self.format = saved.format;
        self.chunk = saved.chunk;
        self.gap_ms = saved.gap_ms;
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    pub fn push_frame(&mut self, f: &HdlcFrameEvent) {
        let row = HdlcRow {
            seq: self.next_seq,
            received: f.received,
            time_ms: f.time_ms,
            len: f.payload.len(),
            fcs_ok: f.fcs_ok,
            payload: f.payload.iter().take(KEEP_BYTES).copied().collect(),
        };
        self.next_seq += 1;
        self.rows.push_back(row);
        while self.rows.len() > MAX_FRAMES {
            self.rows.pop_front();
        }
    }

    /// Brings the visible part up to date when [`REFRESH`] has passed; returns the wait until it is due
    /// when frames are still waiting to appear.
    pub fn refresh(&mut self, now: Instant) -> Option<Duration> {
        let newest = self.rows.back().map_or(0, |r| r.seq);
        if newest <= self.shown_seq {
            return None;
        }
        match self.last_refresh {
            Some(at) if now.duration_since(at) < REFRESH => Some(REFRESH - now.duration_since(at)),
            _ => {
                self.shown_seq = newest;
                self.last_refresh = Some(now);
                None
            }
        }
    }

    fn visible_end(&self) -> usize {
        self.rows.partition_point(|r| r.seq <= self.shown_seq)
    }

    /// The frames that are drawn: the newest [`DRAWN_FRAMES`] of those that have appeared.
    pub fn drawn(&self) -> impl ExactSizeIterator<Item = &HdlcRow> {
        let end = self.visible_end();
        self.rows.range(end.saturating_sub(DRAWN_FRAMES)..end)
    }

    /// Frames that have appeared and are kept.
    pub fn total(&self) -> usize {
        self.visible_end()
    }

    /// Of those, the ones whose FCS did not match.
    pub fn bad(&self) -> usize {
        self.rows.range(..self.visible_end()).filter(|r| !r.fcs_ok).count()
    }

    /// Frames kept but not drawn.
    pub fn not_drawn(&self) -> usize {
        self.total().saturating_sub(DRAWN_FRAMES)
    }

    pub fn clear(&mut self) {
        self.rows.clear();
        self.shown_seq = self.next_seq - 1;
    }

    pub fn on_send(&mut self, st: &HdlcSendStatus) {
        self.sending = if st.outcome.is_some() { None } else { Some(st.clone()) };
    }
}

pub fn frames_text(n: usize) -> String {
    if n == 1 {
        t("hdlc.frames_one").to_string()
    } else {
        tf("hdlc.frames_other", &[("n", &n.to_string())])
    }
}

pub fn errors_text(n: usize) -> String {
    if n == 1 {
        t("hdlc.errors_one").to_string()
    } else {
        tf("hdlc.errors_other", &[("n", &n.to_string())])
    }
}

// ------------------------------------------------------------------ HDLC: where the panel goes

/// Columns the terminal keeps next to the panel (0.3.2).
pub const SIDE_MIN_COLS: f32 = 60.0;
/// The panel's narrowest width beside the terminal.
pub const SIDE_PANEL_MIN: f32 = 300.0;
/// Room the terminal needs besides its cells (margins, the gap to the panel).
pub const SIDE_EXTRA: f32 = 20.0;
/// The terminal's least height when a panel under it grows.
pub const TERMINAL_MIN_HEIGHT: f32 = 112.0;
/// The panel under the terminal at first: this share of the area, until the user drags it.
pub const BELOW_SHARE: f32 = 0.48;
/// The panel under the terminal is never lower than this.
pub const BELOW_MIN_HEIGHT: f32 = 120.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Side,
    Below,
}

/// The terminal's least width beside the panel: [`SIDE_MIN_COLS`] cells of `cell_w` points.
pub fn side_terminal_min(cell_w: f32) -> f32 {
    (SIDE_MIN_COLS * cell_w).ceil() + SIDE_EXTRA
}

/// Beside the terminal while the terminal, with the panel at its narrowest, still keeps 60 columns; else
/// below it. `pane_w` is the whole width the two share.
pub fn placement(pane_w: f32, cell_w: f32) -> Placement {
    if pane_w < side_terminal_min(cell_w) + SIDE_PANEL_MIN {
        Placement::Below
    } else {
        Placement::Side
    }
}

// ------------------------------------------------------------------ the tab's part

/// What a ZMODEM question's dialog holds while it is open.
#[derive(Debug, Default, Clone)]
pub struct ZmodemUi {
    /// The folder shown for a receive.
    pub dir: Option<String>,
    /// A file or folder dialog is open (a second click must not open another).
    pub picking: bool,
}

/// A tab's transfer and HDLC state, beyond what the core's `SessionState` keeps.
#[derive(Default)]
pub struct TabXfer {
    /// Asked for, no progress event yet: the panel shows it and the keyboard is held.
    pub pending: Option<TransferStatus>,
    pub started: Option<Instant>,
    done: Vec<DoneFile>,
    pub hdlc: HdlcState,
    pub zmodem: ZmodemUi,
}

impl Tab {
    /// A transfer is asked for or running: the keyboard is held back.
    pub fn transfer_active(&self) -> bool {
        self.state.transfer_running() || self.xfer.pending.is_some()
    }

    /// Connected and not moving a file already.
    pub fn can_transfer(&self) -> bool {
        self.backend.is_some() && self.state.link() == LinkState::Connected && !self.transfer_active()
    }

    /// The status the progress panel draws.
    pub fn transfer_status(&self) -> Option<TransferStatus> {
        self.state.transfer().cloned().or_else(|| self.xfer.pending.clone())
    }

    /// Sends `files`, or receives into `dest` (a folder; for XMODEM the file).
    pub fn start_transfer(
        &mut self,
        core: &Core,
        protocol: Protocol,
        direction: Direction,
        files: Vec<PathBuf>,
        dest: Option<PathBuf>,
        remote_ready: bool,
    ) -> Result<(), String> {
        if self.backend.is_none() {
            return Err(t("status.not_connected").to_string());
        }
        self.start_transfer_msg(core, protocol, direction, files, dest, remote_ready).map_err(|e| crate::i18n::msg(&e))
    }

    /// [`Tab::start_transfer`] with the core's own message as the error (a script is told it in English).
    pub fn start_transfer_msg(
        &mut self,
        core: &Core,
        protocol: Protocol,
        direction: Direction,
        files: Vec<PathBuf>,
        dest: Option<PathBuf>,
        remote_ready: bool,
    ) -> Result<(), tw_core::Msg> {
        let id = self.backend.ok_or_else(|| tw_core::Msg::new("msg.not_connected"))?;
        let sending = direction == Direction::Send;
        let request = TransferRequest {
            protocol,
            direction,
            files: files.iter().map(|p| p.display().to_string()).collect(),
            dest: dest.map(|d| d.display().to_string()),
            remote_ready,
        };
        self.xfer.done.clear();
        self.xfer.started = Some(Instant::now());
        self.xfer.pending = Some(placeholder(protocol, sending));
        self.view.notice(&start_line(protocol, sending));
        if let Err(e) = core.transfer_start(id, request) {
            self.xfer.pending = None;
            self.xfer.started = None;
            return Err(e);
        }
        Ok(())
    }

    pub fn cancel_transfer(&self, core: &Core) {
        if let Some(id) = self.backend {
            let _ = core.transfer_cancel(id);
        }
    }

    /// The question of a ZMODEM request is answered: files to send, or a folder to receive into.
    pub fn zmodem_accept(&mut self, core: &Core, files: Vec<PathBuf>, dir: Option<PathBuf>) -> Result<(), String> {
        let remote_sends = self.state.zmodem_request();
        self.state.clear_zmodem_request();
        self.xfer.zmodem = ZmodemUi::default();
        match remote_sends {
            Some(true) => self.start_transfer(core, Protocol::Zmodem, Direction::Receive, Vec::new(), dir, false),
            Some(false) => self.start_transfer(core, Protocol::Zmodem, Direction::Send, files, None, true),
            None => Ok(()),
        }
    }

    /// The ZMODEM request is turned down: the remote `sz` or `rz` is told to stop (the core keeps quiet for 3 s).
    pub fn zmodem_decline(&mut self, core: &Core) {
        self.state.clear_zmodem_request();
        self.xfer.zmodem = ZmodemUi::default();
        if let Some(id) = self.backend {
            let _ = core.zmodem_decline(id);
        }
    }

    // ---------------------------------------------------------------- HDLC

    /// Opens or closes the panel (HDLC mode stays as it is).
    pub fn set_hdlc_panel(&mut self, core: &Core, open: bool) {
        if open {
            self.load_hdlc(core);
        }
        self.xfer.hdlc.open = open;
    }

    /// The remembered settings are read the first time the panel is wanted.
    pub fn load_hdlc(&mut self, core: &Core) {
        if self.xfer.hdlc.is_loaded() {
            return;
        }
        let all = load_settings(core);
        self.xfer.hdlc.saved_height = all.panel_height.get("hdlc").map(|h| *h as f32);
        let saved = all.hdlc;
        let running = self.state.hdlc().cloned();
        self.xfer.hdlc.load(&saved, running.as_ref());
    }

    /// Turns HDLC mode on with the panel's settings, or off.
    pub fn apply_hdlc(&mut self, core: &Core, enable: bool) {
        let config = self.xfer.hdlc.config.clone();
        update_settings(core, |s| s.hdlc.config = config.clone());
        let core_cfg = enable.then(|| core_hdlc(&config));
        self.state.set_hdlc(core_cfg.clone());
        if !enable {
            self.xfer.hdlc.sending = None;
        }
        if let Some(id) = self.backend {
            if let Err(e) = core.hdlc_set(id, core_cfg) {
                self.xfer.hdlc.error = Some(crate::i18n::msg(&e));
            }
        }
    }

    /// Sends what is in the input row as one frame.
    pub fn send_hdlc_input(&mut self, core: &Core) {
        self.xfer.hdlc.error = None;
        let payload = match self.xfer.hdlc.format {
            HdlcFormat::Hex => match parse_hex(&self.xfer.hdlc.input) {
                Ok(p) => p,
                Err(e) => {
                    self.xfer.hdlc.error = Some(e.text());
                    return;
                }
            },
            HdlcFormat::Text => {
                if self.xfer.hdlc.input.is_empty() {
                    self.xfer.hdlc.error = Some(t("hdlc.err_text_empty").to_string());
                    return;
                }
                text_payload(&self.xfer.hdlc.input)
            }
        };
        if let Some(id) = self.backend {
            if let Err(e) = core.hdlc_send(id, payload) {
                self.xfer.hdlc.error = Some(crate::i18n::msg(&e));
            }
        }
    }

    pub fn send_hdlc_file(&mut self, core: &Core, path: &std::path::Path) -> Result<(), String> {
        let id = self.backend.ok_or_else(|| t("status.not_connected").to_string())?;
        let (chunk, gap) = (self.xfer.hdlc.chunk, self.xfer.hdlc.gap_ms);
        update_settings(core, |s| {
            s.hdlc.chunk = chunk;
            s.hdlc.gap_ms = gap;
        });
        core.hdlc_send_file(id, path, chunk as usize, u64::from(gap)).map_err(|e| crate::i18n::msg(&e))
    }

    pub fn cancel_hdlc_send(&self, core: &Core) {
        if let Some(id) = self.backend {
            let _ = core.hdlc_cancel_send(id);
        }
    }

    /// Starts recording received payloads into `path`, or stops (`None`).
    pub fn record_hdlc(&mut self, core: &Core, path: Option<&std::path::Path>) -> Result<(), String> {
        let id = self.backend.ok_or_else(|| t("status.not_connected").to_string())?;
        core.hdlc_record(id, path).map_err(|e| crate::i18n::msg(&e))
    }

    // ---------------------------------------------------------------- events

    /// The events of a transfer and of HDLC. Returns true when the event was dealt with here (it needs
    /// nothing else); a status that ends the link only drops what was waiting for an answer.
    pub fn xfer_event(&mut self, ev: &SessionEvent) -> bool {
        match ev {
            SessionEvent::Transfer(st) => {
                self.xfer.pending = None;
                if st.files_done as usize > self.xfer.done.len() {
                    if let Some(name) = &st.file {
                        self.xfer.done.push(DoneFile { name: name.clone(), path: st.path.clone(), bytes: st.bytes });
                    }
                }
                // The core's state decides the keyboard and what a script waits for; its English summary is
                // left unused, the screens write their own in the language of the app.
                let _ = self.state.on_event(ev);
                if st.outcome.is_some() {
                    for line in end_lines(st, &self.xfer.done) {
                        self.view.notice(&line);
                    }
                    self.xfer.done.clear();
                    self.xfer.started = None;
                }
                true
            }
            SessionEvent::HdlcFrame(f) => {
                self.xfer.hdlc.push_frame(f);
                true
            }
            SessionEvent::HdlcSend(st) => {
                self.xfer.hdlc.on_send(st);
                if let Some(line) = hdlc_send_end_line(st) {
                    self.view.notice(&line);
                }
                true
            }
            SessionEvent::HdlcRecord { path, bytes, frames } => {
                let was = self.state.hdlc_recording().map(|r| r.path.clone());
                let _ = self.state.on_event(ev);
                if path.is_none() {
                    if let Some(p) = was {
                        self.view.notice(&hdlc_record_end_line(&p, *bytes, *frames));
                    }
                }
                true
            }
            SessionEvent::Status { state, .. } if *state != LinkState::Connected => {
                self.xfer.pending = None;
                false
            }
            _ => false,
        }
    }
}

#[cfg(test)]
#[path = "xfer_tests.rs"]
mod tests;
