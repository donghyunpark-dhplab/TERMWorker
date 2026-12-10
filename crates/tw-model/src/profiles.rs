//! Saved sessions and connections: the types of `sessions.json`, quick-connect
//! parsing, validation and display names.
//!
//! Mirrors `src/lib/profiles.ts` (156 lines) and the `Connection`, `Profile`,
//! `TerminalOptions` types of `src/lib/types.ts` (lines 3-52); the file handling
//! mirrors `src-tauri/src/profiles.rs` (`sessions.json`, atomic write).
//!
//! The JSON is camelCase with the same field names as the TS. Fields the TS
//! keeps by spreading (`normalizeProfile`) are kept in `extra` maps, so a file
//! written by a newer version loses nothing when this one saves it. Missing
//! fields get the defaults `normalizeProfile` filled in. Passwords are never part
//! of these types.

use std::collections::BTreeMap;
use std::fs;

use crate::msg::{file_reason, Msg};
use std::hash::{BuildHasher, Hasher};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const BAUD_RATES: [u32; 17] = [
    300, 1200, 2400, 4800, 9600, 14400, 19200, 38400, 57600, 115200, 230400, 460800, 921600, 1000000, 1500000, 2000000,
    3000000,
];

/// (value, label) of the encodings the terminal offers.
pub const ENCODINGS: [(&str, &str); 7] = [
    ("utf-8", "UTF-8"),
    ("euc-kr", "Korean (CP949 / EUC-KR)"),
    ("gb18030", "Chinese Simplified (GB18030)"),
    ("big5", "Chinese Traditional (Big5)"),
    ("windows-1252", "Western (Latin-1 / CP1252)"),
    ("iso-8859-2", "Central European (ISO-8859-2)"),
    ("windows-1251", "Cyrillic (CP1251)"),
];

/// The short name of an encoding: its label up to " (", else the value upper-cased.
pub fn encoding_label(value: &str) -> String {
    match ENCODINGS.iter().find(|(v, _)| *v == value) {
        Some((_, label)) => label.split(" (").next().unwrap_or(label).to_string(),
        None => value.to_uppercase(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionKind {
    Serial,
    Ssh,
    Telnet,
    Raw,
}

impl ConnectionKind {
    /// `KIND_LABEL` of the TS.
    pub fn label(self) -> &'static str {
        match self {
            ConnectionKind::Serial => "Serial",
            ConnectionKind::Ssh => "SSH",
            ConnectionKind::Telnet => "Telnet",
            ConnectionKind::Raw => "Raw TCP",
        }
    }
}

type Extra = BTreeMap<String, Value>;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Parity {
    #[default]
    None,
    Odd,
    Even,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FlowControl {
    #[default]
    None,
    /// XON/XOFF
    Software,
    /// RTS/CTS
    Hardware,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SshAuth {
    #[default]
    Password,
    PublicKey,
}

fn yes() -> bool {
    true
}
fn data_bits() -> u8 {
    8
}
fn stop_bits() -> u8 {
    1
}
fn baud() -> u32 {
    115_200
}
fn ssh_port() -> u16 {
    22
}
fn telnet_port() -> u16 {
    23
}
fn keepalive() -> u32 {
    30
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SerialConnection {
    #[serde(default)]
    pub port: String,
    #[serde(default = "baud")]
    pub baud_rate: u32,
    #[serde(default = "data_bits")]
    pub data_bits: u8,
    #[serde(default)]
    pub parity: Parity,
    #[serde(default = "stop_bits")]
    pub stop_bits: u8,
    #[serde(default)]
    pub flow_control: FlowControl,
    #[serde(default = "yes")]
    pub auto_reconnect: bool,
    #[serde(default = "yes")]
    pub dtr: bool,
    #[serde(default = "yes")]
    pub rts: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SshConnection {
    #[serde(default)]
    pub host: String,
    #[serde(default = "ssh_port")]
    pub port: u16,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub auth: SshAuth,
    /// Path of the private key; a passphrase is never stored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_path: Option<String>,
    #[serde(default = "keepalive")]
    pub keepalive_secs: u32,
    /// Also offer old SSH algorithms (SHA-1 key exchange, CBC ciphers, HMAC-SHA1) for old boards.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub legacy_algorithms: bool,
    /// [Upload to board] settings (0.4.0).
    #[serde(default, skip_serializing_if = "crate::upload::UploadConfig::is_empty")]
    pub upload: crate::upload::UploadConfig,
    #[serde(flatten)]
    pub extra: Extra,
}

/// Telnet and raw TCP.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TcpConnection {
    #[serde(default)]
    pub host: String,
    #[serde(default = "telnet_port")]
    pub port: u16,
    #[serde(flatten)]
    pub extra: Extra,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Connection {
    Serial(SerialConnection),
    Ssh(SshConnection),
    Telnet(TcpConnection),
    Raw(TcpConnection),
}

impl Connection {
    pub fn kind(&self) -> ConnectionKind {
        match self {
            Connection::Serial(_) => ConnectionKind::Serial,
            Connection::Ssh(_) => ConnectionKind::Ssh,
            Connection::Telnet(_) => ConnectionKind::Telnet,
            Connection::Raw(_) => ConnectionKind::Raw,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EnterSends {
    #[default]
    Cr,
    Lf,
    Crlf,
}

fn utf8() -> String {
    "utf-8".to_string()
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TerminalOptions {
    #[serde(default = "utf8")]
    pub encoding: String,
    #[serde(default)]
    pub enter_sends: EnterSends,
    /// Echo typed characters locally (for devices that don't echo).
    #[serde(default)]
    pub local_echo: bool,
    /// Treat a bare LF as CR+LF when displaying.
    #[serde(default)]
    pub implicit_cr: bool,
    #[serde(flatten)]
    pub extra: Extra,
}

impl Default for TerminalOptions {
    /// `defaultOptions()`.
    fn default() -> Self {
        TerminalOptions {
            encoding: utf8(),
            enter_sends: EnterSends::Cr,
            local_echo: false,
            implicit_cr: false,
            extra: Extra::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub connection: Connection,
    #[serde(default)]
    pub options: TerminalOptions,
    #[serde(flatten)]
    pub extra: Extra,
}

/// `defaultConnection(kind, serialPort)`.
pub fn default_connection(kind: ConnectionKind, serial_port: &str) -> Connection {
    match kind {
        ConnectionKind::Serial => Connection::Serial(SerialConnection {
            port: serial_port.to_string(),
            baud_rate: baud(),
            data_bits: 8,
            parity: Parity::None,
            stop_bits: 1,
            flow_control: FlowControl::None,
            auto_reconnect: true,
            dtr: true,
            rts: true,
            extra: Extra::new(),
        }),
        ConnectionKind::Ssh => Connection::Ssh(SshConnection {
            host: String::new(),
            port: 22,
            username: String::new(),
            auth: SshAuth::Password,
            key_path: Some(String::new()),
            keepalive_secs: 30,
            legacy_algorithms: false,
            upload: crate::upload::UploadConfig::default(),
            extra: Extra::new(),
        }),
        ConnectionKind::Telnet => {
            Connection::Telnet(TcpConnection { host: String::new(), port: 23, extra: Extra::new() })
        }
        ConnectionKind::Raw => Connection::Raw(TcpConnection { host: String::new(), port: 23, extra: Extra::new() }),
    }
}

/// A random version-4 UUID (`newId()`), from the standard library's random hasher.
pub fn new_id() -> String {
    let rs = std::collections::hash_map::RandomState::new();
    let mut bytes = [0u8; 16];
    for (i, chunk) in bytes.chunks_mut(8).enumerate() {
        let mut h = rs.build_hasher();
        h.write_u64(
            i as u64
                ^ std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64),
        );
        chunk.copy_from_slice(&h.finish().to_le_bytes());
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

/// `describeConnection`: the one-line summary in the session list.
pub fn describe_connection(c: &Connection) -> String {
    match c {
        Connection::Serial(s) => {
            let port = if s.port.is_empty() { "?" } else { &s.port };
            let parity = match s.parity {
                Parity::None => 'N',
                Parity::Odd => 'O',
                Parity::Even => 'E',
            };
            format!("{port} · {} {}{parity}{}", s.baud_rate, s.data_bits, s.stop_bits)
        }
        Connection::Ssh(s) => {
            let user = if s.username.is_empty() { String::new() } else { format!("{}@", s.username) };
            let port = if s.port != 22 { format!(":{}", s.port) } else { String::new() };
            format!("{user}{}{port}", s.host)
        }
        Connection::Telnet(t) | Connection::Raw(t) => format!("{}:{}", t.host, t.port),
    }
}

/// `autoName`: the name a session gets when none is typed.
pub fn auto_name(c: &Connection) -> String {
    match c {
        Connection::Serial(s) => {
            if s.port.is_empty() {
                "Serial".to_string()
            } else {
                s.port.clone()
            }
        }
        Connection::Ssh(s) => {
            if s.host.is_empty() {
                "SSH".to_string()
            } else if s.username.is_empty() {
                s.host.clone()
            } else {
                format!("{}@{}", s.username, s.host)
            }
        }
        Connection::Telnet(t) | Connection::Raw(t) => {
            if t.host.is_empty() {
                c.kind().label().to_string()
            } else {
                format!("{}:{}", t.host, t.port)
            }
        }
    }
}

fn blank(s: &str) -> bool {
    crate::sim::js_trim(s).is_empty()
}

fn valid_port(p: u16) -> Option<Msg> {
    (p == 0).then(|| Msg::new("model.v_port"))
}

/// `validateConnection`: the message to show, or `None` when it can connect.
pub fn validate_connection(c: &Connection) -> Option<Msg> {
    match c {
        Connection::Serial(s) => {
            if blank(&s.port) {
                Some(Msg::new("model.v_serial_port"))
            } else if s.baud_rate == 0 {
                Some(Msg::new("model.v_baud_rate"))
            } else {
                None
            }
        }
        Connection::Ssh(s) => {
            if blank(&s.host) {
                Some(Msg::new("model.v_host"))
            } else if blank(&s.username) {
                Some(Msg::new("model.v_user"))
            } else if s.auth == SshAuth::PublicKey && blank(s.key_path.as_deref().unwrap_or("")) {
                Some(Msg::new("model.v_key_file"))
            } else {
                valid_port(s.port)
            }
        }
        Connection::Telnet(t) | Connection::Raw(t) => {
            if blank(&t.host) {
                Some(Msg::new("model.v_host"))
            } else {
                valid_port(t.port)
            }
        }
    }
}

/// `host[:port]` of quick connect: `\[[^\]]+\]` or `[^:\s]+`, then `(?::(\d+))?`
/// to the end. Returns the host as written and the port digits.
fn host_port(s: &str) -> Option<(&str, Option<&str>)> {
    let tail = |rest: &str| -> Option<Option<String>> {
        if rest.is_empty() {
            Some(None)
        } else {
            let d = rest.strip_prefix(':')?;
            (!d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())).then(|| Some(d.to_string()))
        }
    };
    if let Some(inner) = s.strip_prefix('[') {
        if let Some(close) = inner.find(']') {
            if close > 0 {
                if let Some(port) = tail(&inner[close + 1..]) {
                    let end = close + 2;
                    return Some((&s[..end], port.map(|p| &s[s.len() - p.len()..])));
                }
            }
        }
    }
    let host_end = s.find(':').unwrap_or(s.len());
    if host_end == 0 {
        return None;
    }
    let port = tail(&s[host_end..])?;
    Some((&s[..host_end], port.map(|p| &s[s.len() - p.len()..])))
}

/// `parseQuickConnect`. Accepted forms:
/// `COM3`, `COM3 115200`, `/dev/ttyUSB0 9600`, `user@host`, `user@host:2222`,
/// `ssh host`, `telnet host`, `telnet host:2323`, `raw host:5000`, `host:port` (raw).
///
/// Differences: a port or baud rate that does not fit (above 65535 / 4294967295)
/// gives `None` / is ignored, where the TS kept the big number and the dialog
/// complained later.
pub fn parse_quick_connect(input: &str) -> Option<Connection> {
    let parts: Vec<&str> = input.split(crate::sim::is_js_space).filter(|p| !p.is_empty()).collect();
    let first = *parts.first()?;

    let upper = first.to_uppercase();
    let is_com = upper.len() > 3 && upper.starts_with("COM") && upper[3..].bytes().all(|b| b.is_ascii_digit());
    let is_dev = first.len() > 5 && first.get(..5).is_some_and(|p| p.eq_ignore_ascii_case("/dev/"));
    if is_com || is_dev {
        let Connection::Serial(mut s) = default_connection(ConnectionKind::Serial, if is_com { &upper } else { first })
        else {
            unreachable!()
        };
        if let Some(b) = parts.get(1).filter(|b| b.bytes().all(|c| c.is_ascii_digit())).and_then(|b| b.parse().ok()) {
            s.baud_rate = b;
        }
        return Some(Connection::Serial(s));
    }

    let mut kind = None;
    let mut target = first;
    if let Some(second) = parts.get(1) {
        kind = match first.to_lowercase().as_str() {
            "ssh" => Some(ConnectionKind::Ssh),
            "telnet" => Some(ConnectionKind::Telnet),
            "raw" => Some(ConnectionKind::Raw),
            _ => None,
        };
        if kind.is_some() {
            target = second;
        }
    }

    // `^(?:([^@\s]+)@)?host(?::port)?$`: with the user first, else without.
    let with_user = target
        .split_once('@')
        .filter(|(u, _)| !u.is_empty())
        .and_then(|(u, rest)| host_port(rest).map(|hp| (Some(u), hp)));
    let (user, (raw_host, port)) = match with_user {
        Some(x) => x,
        None => (None, host_port(target)?),
    };
    let host = raw_host.strip_prefix('[').unwrap_or(raw_host);
    let host = host.strip_suffix(']').unwrap_or(host);
    let kind = kind.unwrap_or(if user.is_some() || port.is_none() { ConnectionKind::Ssh } else { ConnectionKind::Raw });
    let port: Option<u16> = match port {
        Some(p) => Some(p.parse().ok()?),
        None => None,
    };

    let mut c = default_connection(kind, "");
    match &mut c {
        Connection::Ssh(s) => {
            s.host = host.to_string();
            s.username = user.unwrap_or("").to_string();
            if let Some(p) = port {
                s.port = p;
            }
        }
        Connection::Telnet(t) | Connection::Raw(t) => {
            t.host = host.to_string();
            if let Some(p) = port {
                t.port = p;
            }
        }
        Connection::Serial(_) => return None,
    }
    Some(c)
}

/// `profileFromConnection` with the id passed in (see [`new_id`]).
pub fn profile_from_connection(id: String, connection: Connection, name: Option<&str>) -> Profile {
    let typed = name.map(str::trim).filter(|n| !n.is_empty());
    let name = typed.map_or_else(|| auto_name(&connection), String::from);
    Profile { id, name, connection, options: TerminalOptions::default(), extra: Extra::new() }
}

// ------------------------------------------------------------------ sessions.json

const FILE: &str = "sessions.json";

/// The file: `{ "version": 1, "sessions": [...] }`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionsFile {
    #[serde(default = "one")]
    pub version: u32,
    #[serde(default)]
    pub sessions: Vec<Profile>,
    #[serde(flatten)]
    pub extra: Extra,
}

fn one() -> u32 {
    1
}

impl Default for SessionsFile {
    fn default() -> Self {
        SessionsFile { version: 1, sessions: Vec::new(), extra: Extra::new() }
    }
}

pub fn sessions_path(config_dir: &Path) -> PathBuf {
    config_dir.join(FILE)
}

/// Loads `sessions.json`; a missing file is an empty list. A file that cannot be
/// read or parsed is an error (and is left alone).
pub fn load_sessions(config_dir: &Path) -> Result<SessionsFile, Msg> {
    let p = sessions_path(config_dir);
    match fs::read_to_string(&p) {
        Ok(text) => serde_json::from_str(&text)
            .map_err(|e| Msg::new("model.corrupt_short").with_str("path", p.display()).with("reason", e.to_string())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(SessionsFile::default()),
        Err(e) => Err(Msg::new("model.read_failed").with_str("path", p.display()).with("reason", file_reason(&e))),
    }
}

/// Saves `sessions.json`, write-then-rename so a crash never leaves a half-written file.
pub fn save_sessions(config_dir: &Path, data: &SessionsFile) -> Result<(), Msg> {
    let text = serde_json::to_string_pretty(data).map_err(|e| Msg::text(e.to_string()))?;
    crate::settings::write_atomic(&sessions_path(config_dir), &text)
}
