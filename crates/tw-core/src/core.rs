//! [`Core`]: the application backend a UI host drives. Holds the sessions, tabs,
//! script runs and the TFTP server, and owns the logic that used to sit inside the
//! Tauri command bodies (default paths, file checks, port list, known hosts ...).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use crate::config::{Connection, TerminalOptions};
use crate::events::{CoreEvent, CoreSink, SessionSink};
use crate::hdlc::HdlcConfig;
use crate::logger::LogMode;
use crate::msg::{self, Msg, MsgResult};
use crate::netcfg;
use crate::profiles;
use crate::script::{self, Scripts, Tap};
use crate::session::{OpenParams, Session};
use crate::tftp::{self, LocalAddress, ServerStatus, TftpConfig, TftpServer, TransferInfo};
use crate::transfer::{Job, Protocol};
use crate::transport::serial::{self, PortInfo};
use crate::transport::{HostKeyDecision, LinkState};

type R<T> = Result<T, String>;
/// The calls whose errors are shown to the user come back as a message (`crate::msg`).
type M<T> = MsgResult<T>;

struct Inner {
    sessions: Mutex<HashMap<u32, Arc<Session>>>,
    next_id: AtomicU32,
    config_dir: PathBuf,
    /// UI tab → its current backend session (a reconnect replaces it).
    tabs: Mutex<HashMap<String, u32>>,
    /// UI tab → what scripts watching it receive.
    taps: Mutex<HashMap<String, Arc<Tap>>>,
    scripts: Scripts,
    tftp: TftpServer,
    events: CoreSink,
}

/// Cheap to clone: all clones are the same backend.
#[derive(Clone)]
pub struct Core(Arc<Inner>);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: &'static str,
    pub config_dir: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    Send,
    Receive,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TransferRequest {
    pub protocol: Protocol,
    pub direction: Direction,
    /// Files to send.
    #[serde(default)]
    pub files: Vec<String>,
    /// Where received files go: a folder (YMODEM/ZMODEM) or a file (XMODEM).
    pub dest: Option<String>,
    /// ZMODEM: the remote `rz` already announced itself.
    #[serde(default)]
    pub remote_ready: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TftpSnapshot {
    pub status: ServerStatus,
    pub transfers: Vec<TransferInfo>,
    pub addresses: Vec<LocalAddress>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FileEntry {
    pub name: String,
    pub size: u64,
}

impl Core {
    /// `events` receives app-wide events (scripts, TFTP) from any thread.
    pub fn new(config_dir: PathBuf, events: CoreSink) -> Self {
        let tftp_events = events.clone();
        let tftp = TftpServer::new(Arc::new(move |ev| tftp_events(CoreEvent::Tftp(ev))));
        Core(Arc::new(Inner {
            sessions: Mutex::new(HashMap::new()),
            next_id: AtomicU32::new(1),
            config_dir,
            tabs: Mutex::new(HashMap::new()),
            taps: Mutex::new(HashMap::new()),
            scripts: Scripts::default(),
            tftp,
            events,
        }))
    }

    pub fn config_dir(&self) -> &Path {
        &self.0.config_dir
    }

    pub(crate) fn emit(&self, ev: CoreEvent) {
        (self.0.events)(ev);
    }

    pub(crate) fn scripts(&self) -> &Scripts {
        &self.0.scripts
    }

    pub fn tftp(&self) -> &TftpServer {
        &self.0.tftp
    }

    pub fn app_info(&self, version: &'static str) -> AppInfo {
        AppInfo { version, config_dir: self.0.config_dir.display().to_string() }
    }

    // ---------------------------------------------------------------- sessions

    fn get(&self, id: u32) -> M<Arc<Session>> {
        self.0.sessions.lock().unwrap().get(&id).cloned().ok_or_else(|| Msg::new("msg.no_session").with_str("id", id))
    }

    pub fn session_for_tab(&self, tab: &str) -> M<Arc<Session>> {
        let id = self.0.tabs.lock().unwrap().get(tab).copied();
        id.and_then(|id| self.0.sessions.lock().unwrap().get(&id).cloned()).ok_or_else(|| Msg::new("msg.not_connected"))
    }

    pub(crate) fn tap(&self, tab: &str) -> Arc<Tap> {
        self.0.taps.lock().unwrap().entry(tab.to_string()).or_insert_with(|| Arc::new(Tap::new(tab))).clone()
    }

    pub fn list_serial_ports(&self) -> Vec<PortInfo> {
        serial::list_ports()
    }

    /// Opens a session for the UI tab `tab`; its events go to `events`. Returns the session id.
    pub fn session_open(
        &self,
        tab: &str,
        connection: Connection,
        options: TerminalOptions,
        secret: Option<String>,
        size: (u16, u16),
        events: SessionSink,
    ) -> M<u32> {
        log::info!("open session: {}", connection.describe());
        let session = Session::open(
            OpenParams {
                connection,
                options,
                secret,
                cols: size.0,
                rows: size.1,
                known_hosts: self.0.config_dir.join("known_hosts"),
                tap: self.tap(tab),
            },
            events,
        )?;
        let id = self.0.next_id.fetch_add(1, Ordering::Relaxed);
        self.0.sessions.lock().unwrap().insert(id, session);
        self.0.tabs.lock().unwrap().insert(tab.to_string(), id);
        Ok(id)
    }

    /// `binary`: the text carries one byte per char (xterm.js reports some mouse sequences so).
    pub fn session_write(&self, id: u32, data: &str, binary: bool) -> M<()> {
        let s = self.get(id)?;
        if binary {
            s.write_bytes(data.chars().map(|c| c as u32 as u8).collect())
        } else {
            s.write_text(data)
        }
    }

    pub fn session_resize(&self, id: u32, cols: u16, rows: u16) -> M<()> {
        self.get(id)?.resize(cols, rows)
    }

    pub fn session_close(&self, id: u32) {
        self.0.tabs.lock().unwrap().retain(|_, v| *v != id);
        if let Some(s) = self.0.sessions.lock().unwrap().remove(&id) {
            s.close();
        }
    }

    /// The tab is gone for good (not just reconnecting): scripts stop hearing from it.
    pub fn tab_closed(&self, tab: &str) {
        if let Some(tap) = self.0.taps.lock().unwrap().remove(tab) {
            tap.status(LinkState::Disconnected, Some("the tab was closed"));
        }
    }

    pub fn session_set_signal(&self, id: u32, signal: &str, value: bool) -> M<()> {
        let s = self.get(id)?;
        match signal {
            "dtr" => s.set_dtr(value),
            "rts" => s.set_rts(value),
            other => Err(Msg::new("msg.unknown_signal").with("signal", other)),
        }
    }

    pub fn session_send_break(&self, id: u32) -> M<()> {
        self.get(id)?.send_break()
    }

    pub fn session_set_encoding(&self, id: u32, encoding: &str) -> M<String> {
        self.get(id)?.set_encoding(encoding)
    }

    pub fn session_hostkey_answer(&self, id: u32, decision: HostKeyDecision) -> M<()> {
        self.get(id)?.answer_hostkey(decision)
    }

    pub fn log_start(&self, id: u32, path: &Path, mode: LogMode) -> M<String> {
        self.get(id)?.start_log(path, mode)
    }

    pub fn log_stop(&self, id: u32) -> M<()> {
        self.get(id)?.stop_log();
        Ok(())
    }

    /// Suggested log file: `Documents/TermWorker/logs/<name>_<YYYYmmdd_HHMMSS>.log`.
    pub fn default_log_path(&self, name: &str) -> M<String> {
        let base = documents_dir()?;
        let stamp = chrono::Local::now().format("%Y%m%d_%H%M%S");
        let file = format!("{}_{stamp}.log", log_file_stem(name));
        Ok(base.join("TermWorker").join("logs").join(file).display().to_string())
    }

    /// Suggested folder for received files: `Downloads`, or the home folder.
    pub fn default_download_dir(&self) -> M<String> {
        let dir = dirs::download_dir().or_else(dirs::home_dir).ok_or_else(|| Msg::new("msg.no_download_dir"))?;
        Ok(dir.display().to_string())
    }

    // ---------------------------------------------------------------- stored data

    pub fn profiles_load(&self) -> R<serde_json::Value> {
        profiles::load(&self.0.config_dir)
    }

    pub fn profiles_save(&self, data: &serde_json::Value) -> R<()> {
        profiles::save(&self.0.config_dir, data)
    }

    // ---------------------------------------------------------------- transfers, HDLC

    pub fn transfer_start(&self, id: u32, request: TransferRequest) -> M<()> {
        let session = self.get(id)?;
        let job = match request.direction {
            Direction::Send => {
                if request.files.is_empty() {
                    return Err(Msg::new("msg.send_none"));
                }
                let files: Vec<PathBuf> = request.files.iter().map(PathBuf::from).collect();
                if let Some(missing) = files.iter().find(|p| !p.is_file()) {
                    return Err(Msg::new("msg.not_a_file").with("path", missing.display().to_string()));
                }
                if matches!(request.protocol, Protocol::Xmodem | Protocol::Xmodem1k) && files.len() > 1 {
                    return Err(Msg::new("msg.xmodem_one_file"));
                }
                Job::Send { protocol: request.protocol, files, remote_ready: request.remote_ready }
            }
            Direction::Receive => {
                let dest = PathBuf::from(request.dest.ok_or_else(|| Msg::new("msg.receive_no_dest"))?);
                if !matches!(request.protocol, Protocol::Xmodem | Protocol::Xmodem1k) {
                    std::fs::create_dir_all(&dest).map_err(|e| {
                        Msg::new("msg.folder_unusable")
                            .with("path", dest.display().to_string())
                            .with("reason", msg::file_error(&e))
                    })?;
                }
                Job::Receive { protocol: request.protocol, dest }
            }
        };
        log::info!("transfer: {job:?}");
        session.start_transfer(job)
    }

    pub fn transfer_cancel(&self, id: u32) -> M<()> {
        self.get(id)?.cancel_transfer();
        Ok(())
    }

    pub fn zmodem_decline(&self, id: u32) -> M<()> {
        self.get(id)?.decline_zmodem()
    }

    pub fn hdlc_set(&self, id: u32, config: Option<HdlcConfig>) -> M<()> {
        self.get(id)?.set_hdlc(config);
        Ok(())
    }

    pub fn hdlc_send(&self, id: u32, payload: Vec<u8>) -> M<()> {
        self.get(id)?.hdlc_send(payload)
    }

    pub fn hdlc_send_file(&self, id: u32, path: &Path, chunk: usize, gap_ms: u64) -> M<()> {
        self.get(id)?.hdlc_send_file(path, chunk, gap_ms)
    }

    pub fn hdlc_cancel_send(&self, id: u32) -> M<()> {
        self.get(id)?.hdlc_cancel_send();
        Ok(())
    }

    pub fn hdlc_record(&self, id: u32, path: Option<&Path>) -> M<()> {
        self.get(id)?.hdlc_record(path)
    }

    // ---------------------------------------------------------------- simulator files

    pub fn sim_file_read(&self, path: &str) -> M<String> {
        sim_file_ok(path, false)?;
        std::fs::read_to_string(path)
            .map_err(|e| Msg::new("msg.read_failed").with("path", path).with("reason", msg::file_error(&e)))
    }

    pub fn sim_file_write(&self, path: &str, text: &str) -> M<()> {
        sim_file_ok(path, true)?;
        std::fs::write(path, text)
            .map_err(|e| Msg::new("msg.write_failed").with("path", path).with("reason", msg::file_error(&e)))
    }

    // ---------------------------------------------------------------- scripts

    /// Starts the script file at `path`; `tab` is the tab the user ran it from (id, title).
    pub fn script_run(&self, path: &str, tab: Option<(String, Option<String>)>) -> M<u64> {
        script::run_file(self, path, tab)
    }

    /// Starts JavaScript given as text (the simulator's generated code).
    pub fn script_run_source(
        &self,
        name: String,
        source: String,
        dir: Option<String>,
        tab: Option<(String, Option<String>)>,
        path: Option<String>,
    ) -> M<u64> {
        script::run_source(self, name, source, dir, tab, path)
    }

    pub fn script_stop(&self, run: u64) {
        script::stop(self, run);
    }

    // ---------------------------------------------------------------- TFTP

    pub fn tftp_snapshot(&self) -> TftpSnapshot {
        TftpSnapshot {
            status: self.0.tftp.status(),
            transfers: self.0.tftp.transfers(),
            addresses: tftp::local_addresses(),
        }
    }

    pub fn tftp_start(&self, config: TftpConfig) -> M<ServerStatus> {
        self.0.tftp.start(config)
    }

    pub fn tftp_stop(&self) {
        self.0.tftp.stop()
    }

    pub fn tftp_addresses(&self) -> Vec<LocalAddress> {
        tftp::local_addresses()
    }

    /// `Documents/TermWorker/tftp`, created if missing.
    pub fn tftp_default_folder(&self) -> M<String> {
        let dir = documents_dir()?.join("TermWorker").join("tftp");
        std::fs::create_dir_all(&dir).map_err(|e| {
            Msg::new("msg.create_failed").with_str("path", dir.display()).with("reason", msg::file_error(&e))
        })?;
        Ok(dir.display().to_string())
    }

    /// Files directly in the folder (not hidden ones), for the panel's list.
    pub fn tftp_list_files(&self, folder: &str) -> M<Vec<FileEntry>> {
        let mut out: Vec<FileEntry> = std::fs::read_dir(folder)
            .map_err(|e| Msg::new("msg.read_failed").with("path", folder).with("reason", msg::file_error(&e)))?
            .filter_map(Result::ok)
            .filter_map(|e| {
                let name = e.file_name().to_string_lossy().into_owned();
                let meta = e.metadata().ok()?;
                (meta.is_file() && !name.starts_with('.')).then_some(FileEntry { name, size: meta.len() })
            })
            .collect();
        out.sort_by_key(|f| f.name.to_lowercase());
        out.truncate(500);
        Ok(out)
    }

    // ---------------------------------------------------------------- network adapters (blocking work off the caller's thread)

    // ------------------------------------------------------------ upload to board (T5 contract)

    /// Starts [Upload to board] on SSH session `id` over its own connection. Errors before
    /// anything ran (not SSH, not connected, a run already going) come back as `Err`.
    pub fn upload_start(
        &self,
        id: u32,
        config: &crate::upload::UploadConfig,
        sink: crate::upload::UploadSink,
    ) -> Result<crate::upload::UploadHandle, crate::msg::Msg> {
        let session = self.get(id)?;
        let guard = session.begin_upload()?;
        let (stop, stop_rx) = tokio::sync::watch::channel(false);
        // The task keeps a sender too, so the run goes on when the caller drops its handle.
        let keep = stop.clone();
        let config = config.clone();
        crate::rt::spawn(async move {
            let _guard = guard;
            let _keep = keep;
            crate::upload::run(session, config, sink, stop_rx).await;
        });
        Ok(crate::upload::UploadHandle { stop })
    }

    /// Runs one command on SSH session `id` in its own exec channel (script API `tab.exec`).
    pub async fn session_exec(&self, id: u32, command: &str) -> Result<crate::upload::ExecResult, crate::msg::Msg> {
        let session = self.get(id)?;
        let (_keep, mut stop) = tokio::sync::watch::channel(false);
        crate::upload::exec(&session, command, &mut stop).await
    }

    pub async fn netcfg_adapters(&self) -> Vec<netcfg::Adapter> {
        crate::rt::spawn_blocking(netcfg::adapters).await.unwrap_or_default()
    }

    /// Blocks on the UAC prompt (Windows) or polkit (Linux): off the main thread.
    pub async fn netcfg_set_static(
        &self,
        id: String,
        ip: String,
        prefix: u8,
        gateway: Option<String>,
    ) -> M<netcfg::Changed> {
        crate::rt::spawn_blocking(move || netcfg::set_static(&id, &ip, prefix, gateway.as_deref()))
            .await
            .map_err(|e| Msg::text(e.to_string()))?
    }

    pub async fn netcfg_set_dhcp(&self, id: String, board_link: bool) -> M<netcfg::Changed> {
        crate::rt::spawn_blocking(move || netcfg::set_dhcp(&id, board_link))
            .await
            .map_err(|e| Msg::text(e.to_string()))?
    }

    pub async fn netcfg_restore(&self, id: String, saved: netcfg::Saved) -> M<netcfg::Adapter> {
        crate::rt::spawn_blocking(move || netcfg::restore(&id, &saved)).await.map_err(|e| Msg::text(e.to_string()))?
    }
}

fn documents_dir() -> M<PathBuf> {
    dirs::document_dir().or_else(dirs::home_dir).ok_or_else(|| Msg::new("msg.no_documents_dir"))
}

/// A tab title made safe for a file name: "/dev/ttyUSB0" → "ttyUSB0", "root@10.0.0.1" → "root_10.0.0.1".
pub fn log_file_stem(name: &str) -> String {
    let name = name.trim();
    let name = name.strip_prefix("/dev/").unwrap_or(name);
    let safe: String =
        name.chars().map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '_' }).collect();
    let safe = safe.trim_matches(|c| c == '_' || c == '.');
    if safe.is_empty() {
        "session".into()
    } else {
        safe.into()
    }
}

/// Simulator rule files (`.twsim`, JSON) and scripts exported from them (`.js`).
/// Only these extensions: the UI has no other business reading or writing files.
pub fn sim_file_ok(path: &str, write: bool) -> M<()> {
    let ext = Path::new(path).extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    if ext == "twsim" || (write && ext == "js") {
        Ok(())
    } else {
        Err(Msg::new("msg.not_sim_file").with("path", path))
    }
}

#[cfg(test)]
mod tests {
    use super::{log_file_stem, sim_file_ok};

    #[test]
    fn sim_files_only() {
        assert!(sim_file_ok("/a/modem.twsim", false).is_ok());
        assert!(sim_file_ok("C:\\x\\M.TWSIM", true).is_ok());
        assert!(sim_file_ok("/a/modem.js", true).is_ok());
        assert!(sim_file_ok("/a/modem.js", false).is_err());
        assert!(sim_file_ok("/a/.ssh/id_rsa", false).is_err());
    }

    #[test]
    fn log_names_are_tidy() {
        assert_eq!(log_file_stem("/dev/ttyUSB2"), "ttyUSB2");
        assert_eq!(log_file_stem("COM4"), "COM4");
        assert_eq!(log_file_stem("root@10.0.0.1"), "root_10.0.0.1");
        assert_eq!(log_file_stem("/dev/serial/by-id/usb-FTDI"), "serial_by-id_usb-FTDI");
        assert_eq!(log_file_stem("라우터 콘솔"), "라우터_콘솔");
        assert_eq!(log_file_stem("///"), "session");
        assert_eq!(log_file_stem(""), "session");
    }
}
