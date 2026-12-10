//! Port 69 on Linux without giving the app itself a capability.
//!
//! Linux lets only privileged programs listen below 1024. TermWorker 0.3.x gave its own binary
//! `cap_net_bind_service`, but a process with file capabilities is not dumpable, and the desktop
//! portal then cannot open `/proc/<pid>/root`: every file dialog failed. So the capability goes to
//! this helper instead (the .deb's postinst sets it on [`HELPER`] only). The helper does one
//! thing: it binds UDP port [`PORT`] on the address it is given, passes the socket back over the
//! Unix socket on its standard input (`SCM_RIGHTS`) and exits. No shell, no other port.
//!
//! The protocol on the socket: one message of 4 bytes, an `i32` in native byte order. `0` comes
//! with the socket as ancillary data; anything else is the `errno` of the failed bind, with no
//! socket.

/// Where the .deb installs the helper. The AppImage has none (a capability cannot stick on its
/// read-only mount), and then the TFTP server explains how to use a port above 1023.
pub const HELPER: &str = "/usr/lib/TermWorker/termworker-bind69";

/// The only port the helper opens.
pub const PORT: u16 = 69;

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "linux")]
pub use linux::{bind_and_send, bind_via, bind_via_helper, recv_socket, send_result};
