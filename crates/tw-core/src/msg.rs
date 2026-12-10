//! Messages the core makes for people to read, as data: an id and values.
//!
//! The core never decides the language. A status line ("Connecting to …"), a notice, an error shown in
//! the terminal or a toast is a [`Msg`]; the host looks the id up in its own dictionary and fills the
//! values in (`{name}` placeholders). [`EN`] is the English table: the Tauri host and the scripts
//! (whose errors are English) use [`Msg::english`]; the egui app uses the same table as its English text
//! and adds a Korean one.
//!
//! Protocol and debug lines (the `log` crate, wire-level error packets, log file contents) are not
//! messages: they stay English and stay out of this table.
//!
//! A value is plain text (a host name, a path, an OS error text) or another message (the reason in
//! "Could not connect to …: connection refused"), so a reason is translated too.

use serde::{Serialize, Serializer};

/// One value of a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum Arg {
    Text(String),
    Msg(Msg),
}

impl From<String> for Arg {
    fn from(s: String) -> Self {
        Arg::Text(s)
    }
}

impl From<&str> for Arg {
    fn from(s: &str) -> Self {
        Arg::Text(s.to_string())
    }
}

impl From<Msg> for Arg {
    fn from(m: Msg) -> Self {
        Arg::Msg(m)
    }
}

/// A message: the id of a text and the values for its `{name}` placeholders.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Msg {
    pub id: &'static str,
    pub args: Vec<(&'static str, Arg)>,
}

impl Msg {
    pub fn new(id: &'static str) -> Self {
        Msg { id, args: Vec::new() }
    }

    /// Text that is not made by the core (an OS or library error text, a name): shown as it is.
    pub fn text(text: impl Into<String>) -> Self {
        Msg::new("msg.text").with("text", text.into())
    }

    /// Adds a value: text (anything printable) or another message.
    pub fn with(mut self, name: &'static str, value: impl Into<Arg>) -> Self {
        self.args.push((name, value.into()));
        self
    }

    /// Adds a printable value (a number, a path).
    pub fn with_str(self, name: &'static str, value: impl std::fmt::Display) -> Self {
        self.with(name, value.to_string())
    }

    /// The message in English.
    pub fn english(&self) -> String {
        self.render(&|id| template(id))
    }

    /// The message with `lookup` giving the template of an id (the host's dictionary). A missing id shows as itself.
    pub fn render(&self, lookup: &dyn Fn(&str) -> Option<String>) -> String {
        let template = lookup(self.id).unwrap_or_else(|| self.id.to_string());
        let values: Vec<(&str, String)> = self
            .args
            .iter()
            .map(|(k, v)| {
                let text = match v {
                    Arg::Text(t) => t.clone(),
                    Arg::Msg(m) => m.render(lookup),
                };
                (*k, text)
            })
            .collect();
        fill(&template, &values)
    }
}

impl std::fmt::Display for Msg {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.english())
    }
}

impl std::error::Error for Msg {}

/// What a script or a legacy host that wants a plain string sees.
impl From<Msg> for String {
    fn from(m: Msg) -> String {
        m.english()
    }
}

/// `Result` of the calls that can fail with a message.
pub type MsgResult<T> = Result<T, Msg>;

/// `serde(serialize_with)` for a message that a legacy JSON consumer (the 0.3.2 React app) reads as an English string.
pub fn serialize_english_opt<S: Serializer>(m: &Option<Msg>, s: S) -> Result<S::Ok, S::Error> {
    match m {
        Some(m) => s.serialize_some(&m.english()),
        None => s.serialize_none(),
    }
}

/// [`serialize_english_opt`] for a message that is always there.
pub fn serialize_english<S: Serializer>(m: &Msg, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&m.english())
}

/// The English template of `id`.
pub fn template(id: &str) -> Option<String> {
    EN.iter().find(|(k, _)| *k == id).map(|(_, v)| (*v).to_string())
}

/// One pass over `template`: a value that holds `{x}` is not scanned again. A placeholder without a value stays.
fn fill(template: &str, values: &[(&str, String)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}') {
            Some(close) => {
                let name = &after[..close];
                match values.iter().find(|(k, _)| *k == name) {
                    Some((_, v)) => out.push_str(v),
                    None => {
                        out.push('{');
                        out.push_str(name);
                        out.push('}');
                    }
                }
                rest = &after[close + 1..];
            }
            None => {
                out.push_str(&rest[open..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------- shared reasons

/// The words for common network errors (the OS text is localised by the OS, which reads badly next to our own).
pub fn io_error(e: &std::io::Error) -> Msg {
    use std::io::ErrorKind::*;
    let id = match e.kind() {
        ConnectionRefused => "msg.io_refused",
        ConnectionReset => "msg.io_reset",
        ConnectionAborted => "msg.io_aborted",
        NotConnected => "msg.io_not_connected",
        TimedOut => "msg.timed_out",
        AddrNotAvailable => "msg.io_addr_unavailable",
        HostUnreachable => "msg.io_host_unreachable",
        NetworkUnreachable => "msg.io_network_unreachable",
        NetworkDown => "msg.io_network_down",
        BrokenPipe => "msg.io_closed",
        UnexpectedEof => "msg.io_closed_unexpectedly",
        NotFound => "msg.io_not_found",
        PermissionDenied => "msg.io_permission_denied",
        _ => return Msg::text(e.to_string()),
    };
    with_os_code(Msg::new(id), e.raw_os_error())
}

/// A reason for a file that could not be read, written or created.
pub fn file_error(e: &std::io::Error) -> Msg {
    use std::io::ErrorKind::*;
    match e.kind() {
        NotFound => Msg::new("msg.file_not_found"),
        PermissionDenied => Msg::new("msg.permission_denied"),
        AlreadyExists => Msg::new("msg.file_exists"),
        _ => match e.raw_os_error() {
            Some(code) => Msg::new("msg.io_error").with_str("code", code),
            None => Msg::text(e.to_string()),
        },
    }
}

/// `reason (os error N)` when the OS gave a code.
pub fn with_os_code(reason: Msg, code: Option<i32>) -> Msg {
    match code {
        Some(code) => Msg::new("msg.os_error").with("reason", reason).with_str("code", code),
        None => reason,
    }
}

// ---------------------------------------------------------------- the English table

/// Every message id with its English text. The app's English dictionary is this table, and a test checks that
/// its Korean table has the same ids and placeholders and no English words left.
pub const EN: &[(&str, &str)] = &[
    ("msg.text", "{text}"),
    // ---- reasons
    ("msg.timed_out", "timed out"),
    ("msg.os_error", "{reason} (os error {code})"),
    ("msg.io_refused", "connection refused"),
    ("msg.io_reset", "connection reset by the remote host"),
    ("msg.io_aborted", "connection aborted"),
    ("msg.io_not_connected", "not connected"),
    ("msg.io_addr_unavailable", "address not available"),
    ("msg.io_host_unreachable", "host unreachable"),
    ("msg.io_network_unreachable", "network unreachable"),
    ("msg.io_network_down", "network is down"),
    ("msg.io_closed", "connection closed"),
    ("msg.io_closed_unexpectedly", "connection closed unexpectedly"),
    ("msg.io_not_found", "not found"),
    ("msg.io_permission_denied", "permission denied"),
    ("msg.file_not_found", "file not found"),
    ("msg.permission_denied", "permission denied"),
    ("msg.file_exists", "file already exists"),
    ("msg.io_error", "I/O error (os error {code})"),
    // ---- TCP, Telnet, SSH
    ("msg.connecting", "Connecting to {target}…"),
    ("msg.connect_failed", "Could not connect to {target}: {reason}"),
    ("msg.connection_lost", "Connection lost: {reason}"),
    ("msg.closed_by_remote", "Connection closed by remote host"),
    ("msg.ssh_host_key_refused", "Host key was not accepted. Connection closed."),
    ("msg.ssh_handshake_failed", "SSH handshake with {target} failed: {reason}"),
    ("msg.ssh_no_key_file", "No private key file selected."),
    ("msg.ssh_key_encrypted", "The private key is encrypted. Enter its passphrase."),
    ("msg.ssh_key_load_failed", "Cannot load private key {path}: {reason}"),
    ("msg.ssh_auth_failed", "Authentication failed for {user}@{host}"),
    ("msg.ssh_channel_failed", "Could not open a session channel: {reason}"),
    ("msg.ssh_pty_failed", "PTY request failed: {reason}"),
    ("msg.ssh_shell_failed", "Shell request failed: {reason}"),
    ("msg.ssh_shell_exited", "Remote shell ended with exit code {code}"),
    (
        "msg.ssh_host_key_changed",
        "WARNING: the host key for {host}:{port} has CHANGED. This may be a man-in-the-middle attack.\r\nIf the server was legitimately reinstalled, remove line {line} of {file} and reconnect.",
    ),
    ("msg.ssh_host_key_save_failed", "Could not save host key: {reason}"),
    ("msg.ssh_no_common_algo", "{target}: the board and TermWorker share no SSH {kind} method. For an old device, turn on \"Old device compatibility (old SSH algorithms)\" in this session's SSH settings."),
    ("msg.ssh_kind_kex", "key exchange"),
    ("msg.ssh_kind_cipher", "cipher"),
    ("msg.ssh_kind_mac", "MAC"),
    ("msg.ssh_kind_host_key", "host key"),
    ("msg.ssh_kind_compression", "compression"),
    // ---- upload to board
    ("msg.upload_not_ssh", "Upload to board needs an SSH session"),
    ("msg.upload_running", "An upload is already running in this tab"),
    ("msg.upload_stopped", "Stopped"),
    ("msg.upload_no_match", "No PC file matches {pattern}"),
    ("msg.upload_bad_name", "The file name \"{name}\" cannot be sent with scp"),
    (
        "msg.upload_file_needs_one",
        "A command uses {name}, which needs exactly one PC file (this run has {count}). Use {other} instead.",
    ),
    ("msg.upload_before_n", "Before upload {n}"),
    ("msg.upload_after_n", "After upload {n}"),
    ("msg.upload_step_failed", "Step \"{step}\" failed ({reason})"),
    ("msg.upload_exit_code", "exit code {code}"),
    ("msg.upload_signal", "ended by signal {signal}"),
    ("msg.upload_exec_refused", "the board refused to run the command"),
    (
        "msg.upload_no_exit_status",
        "the board closed the channel without an exit status, so the result is unknown (counted as a failure)",
    ),
    ("msg.upload_no_scp", "The board has no scp. Install scp on the board, or copy the file another way."),
    ("msg.upload_scp_error", "The board refused the file: {text}. Check that the folder {dir} exists and can be written to."),
    ("msg.upload_scp_failed", "The upload failed ({reason}): {text}"),
    // ---- serial
    ("msg.serial_opening", "Opening {port}…"),
    ("msg.serial_open_failed", "Cannot open {port}: {reason}"),
    ("msg.serial_not_found", "port not found"),
    ("msg.serial_in_use", "the port is in use by another application"),
    (
        "msg.serial_no_permission",
        "permission denied. Add your user to the \"dialout\" group ({command}), then log out and back in",
    ),
    ("msg.serial_unplugged", "the device was unplugged"),
    ("msg.serial_link_lost", "connection lost ({reason})"),
    ("msg.serial_disconnected", "{port}: {reason}."),
    ("msg.serial_waiting", "{port}: {reason}. Waiting for it to come back…"),
    ("msg.serial_reconnected", "{settings} (reconnected)"),
    ("msg.serial_stalled", "Sending stalled. Check the flow control (CTS/XON) settings."),
    (
        "msg.serial_shared",
        "{port} is also open in {programs}. Incoming data will be split between the programs; close the other one.",
    ),
    ("msg.serial_bad_settings", "the adapter does not support these settings (baud rate, frame or flow control; os error {code})"),
    ("msg.os_device_not_found", "device not found (os error {code})"),
    ("msg.os_access_denied", "access denied (os error {code})"),
    ("msg.os_invalid_handle", "invalid handle (os error {code})"),
    ("msg.os_device_stopped", "device stopped responding (os error {code})"),
    ("msg.os_invalid_parameter", "invalid parameter (os error {code})"),
    ("msg.os_timed_out", "timed out (os error {code})"),
    ("msg.os_aborted", "operation aborted (os error {code})"),
    ("msg.os_system_error", "system error (os error {code})"),
    // ---- session
    ("msg.no_session", "No session {id}"),
    ("msg.not_connected", "The session is not connected"),
    ("msg.session_closed", "Session is closed"),
    ("msg.unknown_signal", "Unknown signal {signal}"),
    ("msg.unknown_encoding", "Unknown encoding: {label}"),
    ("msg.no_host_key_question", "No host key question is pending"),
    ("msg.attempt_ended", "Connection attempt already ended"),
    ("msg.log_open_failed", "Cannot open log file {path}: {reason}"),
    ("msg.logging_stopped", "Logging stopped: {reason}"),
    ("msg.transfer_running", "A file transfer is already running in this session"),
    ("msg.transfer_start_failed", "Cannot start the transfer: {reason}"),
    ("msg.hdlc_off", "HDLC mode is off"),
    ("msg.hdlc_transfer_running", "A file transfer is running in this session"),
    ("msg.hdlc_bad_frame_size", "Frame size must be between 1 and 65536 bytes"),
    ("msg.hdlc_sending", "A file is already being sent as HDLC frames"),
    ("msg.read_failed", "Cannot read {path}: {reason}"),
    ("msg.hdlc_start_failed", "Cannot start sending: {reason}"),
    ("msg.hdlc_session_closed", "the session closed"),
    ("msg.create_failed", "Cannot create {path}: {reason}"),
    ("msg.hdlc_save_stopped", "Recording frames stopped: {reason}"),
    // ---- core calls
    ("msg.send_none", "Choose at least one file to send"),
    ("msg.not_a_file", "Not a file: {path}"),
    ("msg.xmodem_one_file", "XMODEM sends one file at a time; use YMODEM or ZMODEM for several"),
    ("msg.receive_no_dest", "Choose where to save the received files"),
    ("msg.folder_unusable", "Cannot use folder {path}: {reason}"),
    ("msg.no_documents_dir", "No documents folder found"),
    ("msg.no_download_dir", "No download folder found"),
    // ---- file transfer
    ("msg.xfer_cancelled", "cancelled"),
    ("msg.xfer_remote_cancelled", "cancelled by the remote side"),
    ("msg.xfer_timeout", "timed out waiting for the remote side"),
    ("msg.xfer_link_closed", "connection closed"),
    ("msg.xfer_file_error", "{path}: {reason}"),
    ("msg.xfer_xmodem_one_file", "XMODEM sends exactly one file"),
    ("msg.xfer_too_many_retries", "too many retries: the receiver keeps rejecting blocks"),
    ("msg.xfer_no_end_ack", "the receiver did not acknowledge the end of the file"),
    ("msg.xfer_name_too_long", "file name too long for YMODEM: {name}"),
    ("msg.xfer_lost_sync", "lost block synchronization with the sender"),
    ("msg.xfer_too_many_errors", "too many errors in a row"),
    ("msg.xfer_expected_header", "expected a YMODEM header block"),
    ("msg.xfer_receiver_aborted", "the receiver aborted the file"),
    ("msg.xfer_receiver_refused", "the receiver refused the file"),
    ("msg.xfer_sender_ended", "the sender ended the session before the file was complete"),
    ("msg.xfer_no_progress", "no progress for a minute: too many errors on the line"),
    // ---- session state (what the terminal and the status line say)
    ("msg.waiting_password", "Waiting for password…"),
    ("msg.cancelled", "Cancelled"),
    ("msg.cancelled_retry", "Cancelled. Press Enter to try again."),
    ("msg.auth_retry", "Authentication failed. Please try again."),
    ("msg.hdlc_saved", "Recorded {frames} HDLC frame payloads ({size}) → {path}"),
    ("msg.connected", "Connected"),
    ("msg.connected_to", "Connected · {target}"),
    ("msg.reconnecting", "Connection lost. Reconnecting…"),
    ("msg.disconnected", "Disconnected"),
    ("msg.press_enter", "Press Enter to reconnect."),
    ("msg.files_count", "{n} files"),
    ("msg.transfer_sent", "Sent {what} ({size}) in {time} · {protocol}"),
    ("msg.transfer_received", "Received {what} ({size}) in {time} · {protocol}"),
    ("msg.transfer_cancelled_after", "Transfer cancelled after {size}."),
    ("msg.transfer_cancelled", "{protocol} transfer cancelled"),
    ("msg.transfer_failed", "{protocol} transfer failed: {reason}"),
    ("msg.unknown_error", "unknown error"),
    // ---- files and scripts
    ("msg.write_failed", "Cannot write {path}: {reason}"),
    ("msg.not_sim_file", "Not a simulator file: {path}"),
    ("msg.script_start_failed", "Cannot start the script: {reason}"),
    // ---- TFTP server
    ("msg.tftp_folder_missing", "The folder does not exist: {path}"),
    ("msg.tftp_bad_ip", "Not an IP address: {text}"),
    ("msg.tftp_start_failed", "Cannot start the TFTP server: {reason}"),
    ("msg.tftp_alt_port", "a port above 1023 such as 6969 (U-Boot: setenv tftpdstp 6969)"),
    ("msg.tftp_low_port", "Port {port} needs extra permission on Linux. Use {alt}."),
    (
        "msg.tftp_low_port_setcap",
        "Port {port} needs extra permission on Linux. Use {alt}, or allow port 69 for TermWorker's helper with: sudo setcap cap_net_bind_service=+ep '{exe}'. Installing the .deb package does this for you.",
    ),
    ("msg.tftp_port_in_use", "Port {port} is already in use, probably by another TFTP server. Close it, or use {alt}."),
    ("msg.tftp_port_reserved", "Port {port} is in use or reserved by another program. Close it, or use {alt}."),
    ("msg.tftp_listen_failed", "Cannot open port {port}: {reason}"),
    ("msg.tftp_no_reason", "no reason given"),
    ("msg.tftp_device_cancelled", "the board cancelled: {reason}"),
    ("msg.tftp_leaves_folder", "Access violation: the name leaves the TFTP folder"),
    ("msg.tftp_not_plain", "Access violation: not a plain file name"),
    ("msg.tftp_no_file_name", "No file name"),
    ("msg.tftp_network_error", "Network error: {reason}"),
    ("msg.tftp_stopped", "The TFTP server was stopped"),
    ("msg.tftp_timed_out", "Timed out: the board stopped answering"),
    ("msg.tftp_file_not_found", "File not found"),
    ("msg.tftp_read_failed", "Cannot read the file: {reason}"),
    ("msg.tftp_open_failed", "Cannot open the file: {reason}"),
    ("msg.tftp_mkdir_failed", "Cannot create the folder: {reason}"),
    ("msg.tftp_create_failed", "Cannot create the file: {reason}"),
    ("msg.tftp_write_failed", "Cannot write the file: {reason}"),
    ("msg.tftp_save_failed", "Cannot save the file: {reason}"),
    ("msg.tftp_uploads_off", "Receiving files is turned off in TermWorker's TFTP server"),
    ("msg.tftp_file_exists", "File already exists"),
    ("msg.tftp_block_too_big", "Block larger than agreed"),
    // ---- network adapters
    ("msg.netcfg_bad_ip", "Not an IPv4 address: {text}"),
    ("msg.netcfg_bad_prefix", "The prefix length must be between 1 and 30 (24 = 255.255.255.0)"),
    ("msg.netcfg_bad_addr", "{addr} cannot be an adapter address"),
    (
        "msg.netcfg_network_address",
        "{addr}/{prefix} is a network or broadcast address; pick another host number",
    ),
    ("msg.netcfg_gateway_off", "The gateway {gateway} is not on {addr}/{prefix}"),
    ("msg.netcfg_uac_cancelled", "Cancelled: Windows did not get administrator permission"),
    ("msg.netcfg_elevate_failed", "Could not run netsh as administrator (error {code})"),
    ("msg.netcfg_elevate_failed_plain", "Could not run netsh as administrator"),
    ("msg.netcfg_unknown_adapter", "Unknown adapter {id}"),
    ("msg.netcfg_needs_nm", "Changing the address needs NetworkManager (nmcli), which is not installed"),
    ("msg.netcfg_nmcli_failed", "nmcli: {reason}"),
    ("msg.netcfg_nmcli_exit", "nmcli failed ({status})"),
    ("msg.netcfg_not_wifi", "{id} is not connected to a Wi-Fi network"),
    ("msg.netcfg_with_detail", "{what}: {detail}"),
    ("msg.netcfg_not_applied", "The address was not applied"),
    ("msg.netcfg_still_not_dhcp", "The adapter is still not on DHCP"),
    ("msg.netcfg_adapter_gone", "The adapter is gone"),
    ("msg.netcfg_not_restored", "The adapter was not restored"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_fills_values_and_nested_reasons() {
        let m = Msg::new("msg.connect_failed")
            .with("target", "10.0.0.1:23")
            .with("reason", io_error(&std::io::Error::from(std::io::ErrorKind::ConnectionRefused)));
        assert_eq!(m.english(), "Could not connect to 10.0.0.1:23: connection refused");
        let coded = io_error(&std::io::Error::from_raw_os_error(10061));
        assert!(coded.english().contains("os error 10061"), "{coded}");
    }

    #[test]
    fn a_value_with_braces_is_not_scanned_again() {
        assert_eq!(Msg::text("{x} {text}").english(), "{x} {text}");
    }

    #[test]
    fn every_id_is_listed_once_and_has_text() {
        let mut seen = std::collections::BTreeSet::new();
        for (k, v) in EN {
            assert!(seen.insert(*k), "{k} twice");
            assert!(k.starts_with("msg."), "{k}");
            assert!(!v.trim().is_empty(), "{k}");
        }
    }

    /// Every id written in the core's code is in the table, and every id of the table is used.
    #[test]
    fn the_table_and_the_code_agree() {
        fn walk(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        let mut files = Vec::new();
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut files);
        let mut used = std::collections::BTreeSet::new();
        for f in &files {
            let text = std::fs::read_to_string(f).unwrap();
            // In this file the table itself is not a use.
            let text =
                if f.ends_with("msg.rs") { text.split("pub const EN").next().unwrap().to_string() } else { text };
            let mut rest = text.as_str();
            while let Some(i) = rest.find("\"msg.") {
                let after = &rest[i + 1..];
                let end = after.find('"').unwrap();
                used.insert(after[..end].to_string());
                rest = &after[end..];
            }
        }
        let known: std::collections::BTreeSet<String> = EN.iter().map(|(k, _)| k.to_string()).collect();
        let unknown: Vec<_> = used.difference(&known).collect();
        assert!(unknown.is_empty(), "ids used but not in EN: {unknown:?}");
        // Ids made from a table of codes (the OS error ids) are spelled out in the code too, so this holds.
        let unused: Vec<_> = known.difference(&used).filter(|k| k.as_str() != "msg.text").collect();
        assert!(unused.is_empty(), "ids in EN but never used: {unused:?}");
    }

    #[test]
    fn serializes_as_id_and_values() {
        let m = Msg::new("msg.no_session").with_str("id", 3);
        assert_eq!(
            serde_json::to_value(&m).unwrap(),
            serde_json::json!({"id": "msg.no_session", "args": [["id", "3"]]})
        );
    }
}
