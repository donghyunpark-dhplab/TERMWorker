//! Texts that are the same in both languages (names of protocols and signals, key names, units):
//! not in the dictionary (see `i18n.rs`).

pub const SERIAL_FLOW_HARDWARE: &str = "RTS/CTS";
pub const SERIAL_FLOW_SOFTWARE: &str = "XON/XOFF";
pub const KIND_SSH: &str = "SSH";
pub const KIND_TELNET: &str = "Telnet";
pub const KIND_RAW: &str = "Raw TCP";
pub const DTR: &str = "DTR";
pub const RTS: &str = "RTS";
pub const BREAK: &str = "Break";
pub const NEWLINE_CR: &str = "CR";
pub const NEWLINE_LF: &str = "LF";
pub const NEWLINE_CRLF: &str = "CR+LF";
pub const REC: &str = "REC";
pub const MATCH_CASE: &str = "Aa";
pub const PRODUCT: &str = "TermWorker";
pub const TFTP: &str = "TFTP";
pub const DHCP: &str = "DHCP";
pub const TO_PC: &str = "→ PC";
/// The serial example of the quick-connect hint: the port name of this OS and a baud rate.
pub const SERIAL_EXAMPLE: &str = if cfg!(windows) { "COM3 115200" } else { "/dev/ttyUSB0 115200" };
