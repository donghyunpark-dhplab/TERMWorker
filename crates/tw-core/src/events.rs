//! How a host hears from the core: plain callbacks, no UI toolkit types.

use std::sync::{Arc, Mutex};

use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

use crate::script::request::UiRequest;
use crate::script::ScriptState;
use crate::session::SessionEvent;
use crate::tftp::TftpEvent;

/// The receiving end of a session's events is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SinkClosed;

/// Where one session's events go. Cheap to clone; callable from any thread.
/// The callback returns `false` when nobody listens any more (the session then stops pumping).
#[derive(Clone)]
pub struct SessionSink(Arc<dyn Fn(SessionEvent) -> bool + Send + Sync>);

impl SessionSink {
    pub fn new(f: impl Fn(SessionEvent) -> bool + Send + Sync + 'static) -> Self {
        Self(Arc::new(f))
    }

    /// Events into a tokio channel (for a UI that polls or awaits).
    pub fn from_unbounded(tx: mpsc::UnboundedSender<SessionEvent>) -> Self {
        Self::new(move |ev| tx.send(ev).is_ok())
    }

    /// Discards everything.
    pub fn null() -> Self {
        Self::new(|_| true)
    }

    pub fn send(&self, ev: SessionEvent) -> Result<(), SinkClosed> {
        if (self.0)(ev) {
            Ok(())
        } else {
            Err(SinkClosed)
        }
    }
}

/// App-wide events: script runs and the TFTP server.
#[derive(Debug)]
pub enum CoreEvent {
    ScriptState(ScriptState),
    ScriptOutput {
        run: u64,
        /// `out` or `err`.
        stream: String,
        text: String,
    },
    /// A script asks the UI to do something; answer with `request.reply`.
    ScriptRequest(ScriptRequest),
    /// Fire-and-forget news from a script (`kind` "sim": rule hit counts).
    ScriptNotify {
        run: u64,
        kind: String,
        data: Value,
    },
    Tftp(TftpEvent),
}

pub type CoreSink = Arc<dyn Fn(CoreEvent) + Send + Sync>;

#[derive(Debug)]
pub struct ScriptRequest {
    pub run: u64,
    /// Unique within the run.
    pub id: u64,
    pub request: UiRequest,
    pub reply: Reply,
}

type Answer = Result<Value, String>;

/// The one-shot answer to a [`ScriptRequest`]. Clones share the same slot: the first answer counts.
#[derive(Clone, Debug)]
pub struct Reply(Arc<Mutex<Option<oneshot::Sender<Answer>>>>);

impl Reply {
    /// A reply and the receiver of its answer (the core hands one out with each request; a host's tests make their own).
    pub fn new() -> (Self, oneshot::Receiver<Answer>) {
        let (tx, rx) = oneshot::channel();
        (Self(Arc::new(Mutex::new(Some(tx)))), rx)
    }

    /// Answers the script. Does nothing if already answered or the run has ended.
    pub fn send(&self, answer: Result<Value, String>) {
        if let Some(tx) = self.0.lock().unwrap().take() {
            let _ = tx.send(answer);
        }
    }

    pub fn ok(&self, value: Value) {
        self.send(Ok(value));
    }

    pub fn err(&self, message: impl Into<String>) {
        self.send(Err(message.into()));
    }
}
