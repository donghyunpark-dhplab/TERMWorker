//! What reaches the UI thread from other threads: session events, app-wide core events (scripts, TFTP)
//! and the answers of file dialogs. They go through one channel that the app drains every frame; the
//! sender asks egui for a repaint when it sends.

use std::path::PathBuf;
use std::sync::mpsc::Sender;

use eframe::egui;
use tw_core::events::{CoreEvent, SessionSink};
use tw_core::logger::LogMode;
use tw_core::session::SessionEvent;

pub enum AppEvent {
    /// A backend session's event. `generation` tells a reconnect's events from the old session's.
    Session { uid: u64, generation: u64, event: SessionEvent },
    /// Script runs and the TFTP server (T3 to T5 draw them; for now they are only drained).
    Core(CoreEvent),
    /// The user answered a file dialog (`None`: cancelled).
    File { purpose: FilePurpose, path: Option<PathBuf> },
    /// A file dialog has no system window to use (Linux: no desktop portal, or the portal failed): ask for
    /// the path in the app.
    #[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
    FileAsk(Box<crate::files::Ask>),
    /// An answer of a network adapter call (the adapters dialog).
    Net(Box<crate::netcfg::NetEvent>),
    /// The answer of a file or folder dialog of the transfer screens (no path: cancelled).
    Xfer { pick: crate::xfer::Pick, paths: Vec<PathBuf> },
    /// The answer of a file dialog a script asked for: the path, or `null` when cancelled.
    ScriptReply { reply: tw_core::events::Reply, value: serde_json::Value },
    /// One event of an "Upload to board" run of tab `uid`; `run` tells the runs of a tab apart.
    Upload { uid: u64, run: u64, event: tw_core::upload::UploadEvent },
    /// The files [Browse…] of the upload settings chose (none: cancelled).
    UploadFiles(Vec<PathBuf>),
}

/// What a file dialog was opened for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilePurpose {
    /// The private key file of the session dialog.
    KeyFile,
    /// The log file of a tab.
    LogFile {
        uid: u64,
        mode: LogMode,
    },
    /// The folder the TFTP server shares.
    TftpFolder,
    /// The Simulator of tab `uid`: rules to open, a path to save to, a path to export the script to.
    SimOpen {
        uid: u64,
    },
    SimSave {
        uid: u64,
    },
    SimExport {
        uid: u64,
    },
    /// The script to run (the tab it is run from, if any).
    ScriptFile {
        uid: Option<u64>,
    },
}

/// The ends a worker thread sends through. Cheap to clone.
#[derive(Clone)]
pub struct Bus {
    tx: Sender<AppEvent>,
    ctx: egui::Context,
}

impl Bus {
    pub fn new(tx: Sender<AppEvent>, ctx: egui::Context) -> Bus {
        Bus { tx, ctx }
    }

    /// False once the app is gone.
    pub fn send(&self, event: AppEvent) -> bool {
        let ok = self.tx.send(event).is_ok();
        if ok {
            self.ctx.request_repaint();
        }
        ok
    }

    /// The sink of one tab's backend session.
    pub fn session_sink(&self, uid: u64, generation: u64) -> SessionSink {
        let bus = self.clone();
        SessionSink::new(move |event| bus.send(AppEvent::Session { uid, generation, event }))
    }

    /// The sink for the app-wide events.
    pub fn core_sink(&self) -> tw_core::CoreSink {
        let bus = self.clone();
        std::sync::Arc::new(move |event| {
            bus.send(AppEvent::Core(event));
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use super::*;

    /// How many repaints egui was asked for while `send` ran on a worker thread (a fresh context, no frame yet).
    fn repaints(send: impl FnOnce(&Bus) + Send + 'static) -> (usize, usize) {
        let ctx = egui::Context::default();
        let asked = Arc::new(AtomicUsize::new(0));
        let count = asked.clone();
        ctx.set_request_repaint_callback(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
        });
        let (tx, rx) = std::sync::mpsc::channel();
        let bus = Bus::new(tx, ctx);
        std::thread::spawn(move || send(&bus)).join().unwrap();
        (asked.load(Ordering::SeqCst), rx.try_iter().count())
    }

    /// Text that arrives while nobody touches the window is drawn: every event from a worker thread
    /// (session data, and core events such as transfer, upload and HDLC news) asks egui for a frame.
    #[test]
    fn an_event_from_a_worker_thread_asks_for_a_repaint() {
        let data = repaints(|bus| {
            bus.session_sink(1, 0).send(tw_core::session::SessionEvent::Data { text: "tick 1\r\n".into() }).unwrap();
        });
        assert_eq!(data, (1, 1), "session data");
        let core = repaints(|bus| {
            bus.core_sink()(tw_core::events::CoreEvent::ScriptOutput {
                run: 1,
                stream: "out".into(),
                text: "x".into(),
            });
        });
        assert_eq!(core, (1, 1), "core event");
    }
}
