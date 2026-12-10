//! Transports move bytes between a remote endpoint and a session.
//!
//! Every transport runs as an independent actor: it receives [`TransportCmd`]s
//! on a channel and reports [`TransportEvent`]s through an [`EventSink`].
//! This keeps the session layer (decoding, logging, UI forwarding) identical
//! for Serial, SSH, Telnet and raw TCP – and is where file-transfer protocols
//! (X/Y/ZMODEM) will hook in later.

pub mod serial;
pub mod ssh;
#[cfg(test)]
pub(crate) mod ssh_testserver;
pub mod tcp;
pub mod telnet;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, oneshot};

use crate::config::Connection;
use crate::msg::Msg;

#[derive(Debug)]
pub enum TransportCmd {
    /// Keyboard input and other terminal text.
    Write(Vec<u8>),
    /// File-transfer data, which must reach the remote side byte for byte.
    /// Same as `Write` except on Telnet (see `Telnet::encode_data`).
    WriteData(Vec<u8>),
    Resize {
        cols: u16,
        rows: u16,
    },
    SetDtr(bool),
    SetRts(bool),
    SendBreak,
    /// Answered once every earlier command has been carried out (writes handed to
    /// the OS). File transfers use it to keep only a little data in flight.
    Sync(std::sync::mpsc::Sender<()>),
    /// SSH only: open one more session channel on the same connection (an exec channel for
    /// "Upload to board" and `tab.exec`). The channel is the caller's: nothing it carries reaches
    /// the shell's output.
    OpenChannel(oneshot::Sender<Result<ExecChannel, Msg>>),
    Close,
}

/// A session channel of an SSH connection, opened next to the shell.
pub type ExecChannel = russh::Channel<russh::client::Msg>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum LinkState {
    Connecting,
    Connected,
    /// The link dropped and the transport is trying to restore it (e.g. USB-serial unplugged).
    Reconnecting,
    Disconnected,
}

#[derive(Debug)]
pub enum TransportEvent {
    Data(Vec<u8>),
    State {
        state: LinkState,
        message: Option<Msg>,
    },
    /// Informational line shown in the terminal, not part of the remote output.
    Notice(Msg),
    HostKey(HostKeyPrompt),
    AuthFailed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostKeyPrompt {
    pub host: String,
    pub port: u16,
    pub algorithm: String,
    pub fingerprint: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HostKeyDecision {
    AcceptAndSave,
    AcceptOnce,
    Reject,
}

/// Where a pending host-key question waits for the user's answer.
pub type HostKeySlot = Arc<Mutex<Option<oneshot::Sender<HostKeyDecision>>>>;

#[derive(Clone)]
pub struct EventSink(mpsc::UnboundedSender<TransportEvent>);

impl EventSink {
    pub fn new(tx: mpsc::UnboundedSender<TransportEvent>) -> Self {
        Self(tx)
    }

    /// Returns `false` once the session is gone; transports should stop then.
    pub fn send(&self, ev: TransportEvent) -> bool {
        self.0.send(ev).is_ok()
    }

    pub fn data(&self, bytes: Vec<u8>) -> bool {
        self.send(TransportEvent::Data(bytes))
    }

    pub fn state(&self, state: LinkState, message: impl Into<Option<Msg>>) -> bool {
        self.send(TransportEvent::State { state, message: message.into() })
    }

    pub fn notice(&self, msg: Msg) -> bool {
        self.send(TransportEvent::Notice(msg))
    }

    pub fn is_closed(&self) -> bool {
        self.0.is_closed()
    }
}

/// "Could not connect to {target}: {reason}".
pub(crate) fn connect_failed(target: &str, reason: Msg) -> Msg {
    Msg::new("msg.connect_failed").with("target", target).with("reason", reason)
}

/// "Connection lost: {reason}" for an I/O error.
pub(crate) fn connection_lost(e: &std::io::Error) -> Msg {
    Msg::new("msg.connection_lost").with("reason", crate::msg::io_error(e))
}

pub struct SpawnContext {
    pub cols: u16,
    pub rows: u16,
    pub known_hosts: PathBuf,
    pub hostkey_slot: HostKeySlot,
    /// Password or key passphrase. Never persisted.
    pub secret: Option<String>,
}

pub fn spawn(conn: Connection, ctx: SpawnContext, cmd_rx: mpsc::UnboundedReceiver<TransportCmd>, sink: EventSink) {
    match conn {
        Connection::Serial(cfg) => serial::spawn(cfg, cmd_rx, sink),
        Connection::Ssh(cfg) => {
            crate::rt::spawn(ssh::run(cfg, ctx, cmd_rx, sink));
        }
        Connection::Telnet(cfg) => {
            crate::rt::spawn(tcp::run(cfg, true, ctx.cols, ctx.rows, cmd_rx, sink));
        }
        Connection::Raw(cfg) => {
            crate::rt::spawn(tcp::run(cfg, false, ctx.cols, ctx.rows, cmd_rx, sink));
        }
    }
}
