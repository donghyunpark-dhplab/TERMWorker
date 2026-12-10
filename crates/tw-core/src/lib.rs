//! TermWorker core: everything that is not the user interface.
//!
//! Transports (serial, SSH, Telnet, raw TCP), sessions, file transfer, HDLC,
//! scripts, the TFTP server and network-adapter changes. No UI toolkit is
//! linked: a host (the Tauri app, the egui app, a test) drives a [`Core`] and
//! receives what happens through event sinks it provides.
//!
//! - [`SessionSink`]: per-session output (text, link state, transfers, ...).
//! - [`CoreSink`] / [`CoreEvent`]: app-wide news (script runs, TFTP).
//! - [`UiRequest`]: what a running script asks the UI to do; answered through
//!   the [`Reply`] that comes with it.
//! - [`rt`]: the tokio runtime behind it all (owned here, or a handle the host passes in).

pub mod codec;
pub mod config;
pub mod core;
pub mod events;
pub mod hdlc;
pub mod logger;
pub mod msg;
pub mod netcfg;
pub mod profiles;
pub mod rt;
pub mod script;
pub mod session;
pub mod session_state;
pub mod tftp;
pub mod transfer;
pub mod transport;
pub mod upload;

pub use crate::core::{AppInfo, Core, Direction, FileEntry, TftpSnapshot, TransferRequest};
pub use events::{CoreEvent, CoreSink, Reply, ScriptRequest, SessionSink, SinkClosed};
pub use msg::{Msg, MsgResult};
pub use script::request::UiRequest;
