//! "Upload to board" runner: steps in exec channels and an SCP copy over the tab's own SSH
//! connection (no second login).
//!
//! CONTRACT (T5): the app uses the items below as they are; signatures change only with the main
//! session's OK. Bodies are filled in by the core worker.

use std::path::PathBuf;
use std::time::SystemTime;

use crate::msg::Msg;

pub use tw_model::upload::{UploadConfig, UploadStep};

/// Which list a step belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Before,
    After,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Stdout,
    Stderr,
}

/// What a run reports, in order, through the sink given to [`crate::Core::upload_start`].
#[derive(Debug, Clone)]
pub enum UploadEvent {
    /// A PC file was chosen (a wildcard picks the newest match).
    Picked { pattern: String, path: PathBuf, modified: SystemTime, size: u64 },
    /// `index` counts within its phase; `command` is after `{file}`/`{files}` replacement.
    StepStarted { phase: Phase, index: usize, command: String },
    /// Output of the running step (the app keeps the last 64 KB per stream and step).
    Output { phase: Phase, index: usize, stream: Stream, bytes: Vec<u8> },
    /// `code` is None when the board sent no exit status: that counts as a failure.
    StepDone { phase: Phase, index: usize, code: Option<u32>, ok: bool, skipped_failure: bool },
    /// SCP progress of one file.
    Copy { file: String, sent: u64, total: u64 },
    /// The board path of a copied file.
    Copied { remote_path: String },
    /// The end. `error` is None on success.
    Finished { ok: bool, stopped: bool, error: Option<Msg> },
}

pub type UploadSink = std::sync::Arc<dyn Fn(UploadEvent) + Send + Sync>;

/// A running upload; dropping it does not stop it.
#[derive(Clone)]
pub struct UploadHandle {
    pub(crate) stop: tokio::sync::watch::Sender<bool>,
}

impl UploadHandle {
    /// Stop: the running step's channel is closed and no further step runs.
    pub fn stop(&self) {
        let _ = self.stop.send(true);
    }
}

/// The result of one `exec` (also the script API `tab.exec`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecResult {
    pub code: Option<u32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

// ======================================================================= the runner

use std::collections::VecDeque;
use std::io::Read;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use russh::ChannelMsg;
use tokio::sync::watch;

use crate::msg::{self, MsgResult};
use crate::session::Session;
use crate::transport::ExecChannel;

/// Size of one SCP data write.
const CHUNK: usize = 32 * 1024;
/// After the channel's EOF: how long to wait for the board's close.
const CLOSE_WAIT: Duration = Duration::from_secs(10);
/// Copy progress is reported at most this often (and at the end).
const PROGRESS_EVERY: Duration = Duration::from_millis(100);

/// Waits until `stop` turns true; never ends when the sender is gone.
async fn stop_signal(stop: &mut watch::Receiver<bool>) {
    if stop.wait_for(|v| *v).await.is_err() {
        std::future::pending::<()>().await;
    }
}

fn lost(e: impl std::fmt::Display) -> Msg {
    Msg::new("msg.connection_lost").with("reason", Msg::text(e.to_string()))
}

/// POSIX single quotes: `it's` becomes `'it'\''s'`.
pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// Replaces `{file}` (the board path of the one uploaded file) and `{files}` (all board paths, each
/// quoted, separated by spaces) in a command. Every other brace goes to the board as it is: board
/// commands are shell, where `awk '{print $1}'`, `${VAR}` and `find -exec {} \;` are common.
pub fn expand(command: &str, remote: &[String]) -> MsgResult<String> {
    let mut out = String::new();
    let mut rest = command;
    while let Some(at) = rest.find('{') {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        if let Some(after) = tail.strip_prefix("{files}") {
            out.push_str(&remote.iter().map(|r| shell_quote(r)).collect::<Vec<_>>().join(" "));
            rest = after;
        } else if let Some(after) = tail.strip_prefix("{file}") {
            if remote.len() != 1 {
                return Err(Msg::new("msg.upload_file_needs_one")
                    .with("name", "{file}")
                    .with("other", "{files}")
                    .with_str("count", remote.len()));
            }
            out.push_str(&shell_quote(&remote[0]));
            rest = after;
        } else {
            out.push('{');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    Ok(out)
}

// ------------------------------------------------------------------ PC files

/// A PC file chosen for the copy.
#[derive(Debug, Clone)]
pub(crate) struct LocalFile {
    pub path: PathBuf,
    pub name: String,
    pub modified: SystemTime,
    pub size: u64,
}

fn has_wildcard(s: &str) -> bool {
    s.contains('*') || s.contains('?')
}

/// `*` (any run) and `?` (one character); file names are compared without case on Windows.
fn wildcard_match(pattern: &str, name: &str) -> bool {
    let fold = |s: &str| -> Vec<char> {
        if cfg!(windows) {
            s.to_lowercase().chars().collect()
        } else {
            s.chars().collect()
        }
    };
    let (p, n) = (fold(pattern), fold(name));
    let (mut pi, mut ni) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || (p[pi] != '*' && p[pi] == n[ni])) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some((pi, ni));
            pi += 1;
        } else if let Some((sp, sn)) = star {
            pi = sp + 1;
            ni = sn + 1;
            star = Some((sp, sn + 1));
        } else {
            return false;
        }
    }
    p[pi..].iter().all(|c| *c == '*')
}

fn local_file(path: PathBuf) -> MsgResult<LocalFile> {
    let meta = std::fs::metadata(&path).map_err(|e| {
        Msg::new("msg.read_failed").with("path", path.display().to_string()).with("reason", msg::file_error(&e))
    })?;
    if !meta.is_file() {
        return Err(Msg::new("msg.not_a_file").with("path", path.display().to_string()));
    }
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if name.is_empty() || name.contains('\n') || name.contains('/') {
        return Err(Msg::new("msg.upload_bad_name").with("name", name));
    }
    Ok(LocalFile { modified: meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), size: meta.len(), name, path })
}

/// A path as it is, or a wildcard in its file name part: the newest matching file.
pub(crate) fn resolve_file(pattern: &str) -> MsgResult<LocalFile> {
    let path = Path::new(pattern);
    let name_part = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if !has_wildcard(&name_part) {
        return local_file(path.to_path_buf());
    }
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    let entries = std::fs::read_dir(dir).map_err(|e| {
        Msg::new("msg.read_failed").with("path", dir.display().to_string()).with("reason", msg::file_error(&e))
    })?;
    let mut best: Option<LocalFile> = None;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !wildcard_match(&name_part, &name) {
            continue;
        }
        let Ok(found) = local_file(entry.path()) else { continue };
        if best.as_ref().is_none_or(|b| (found.modified, &found.name) > (b.modified, &b.name)) {
            best = Some(found);
        }
    }
    best.ok_or_else(|| Msg::new("msg.upload_no_match").with("pattern", pattern))
}

fn remote_dir(cfg: &UploadConfig) -> String {
    let d = cfg.remote_dir.trim();
    if d.is_empty() {
        "/tmp".to_string()
    } else {
        d.to_string()
    }
}

fn join_remote(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

// ------------------------------------------------------------------ one channel, read as a stream

/// Why a read or write on the channel ended early.
enum Wire {
    Stopped,
    Closed,
}

/// An exec channel: the board's stdout in `buf`, its stderr in `stderr`, and how the command ended.
struct Pipe<'a> {
    chan: &'a mut ExecChannel,
    buf: VecDeque<u8>,
    stderr: Vec<u8>,
    code: Option<u32>,
    signal: Option<String>,
    refused: bool,
    closed: bool,
    eof: bool,
}

impl<'a> Pipe<'a> {
    fn new(chan: &'a mut ExecChannel) -> Self {
        Pipe {
            chan,
            buf: VecDeque::new(),
            stderr: Vec::new(),
            code: None,
            signal: None,
            refused: false,
            closed: false,
            eof: false,
        }
    }

    /// Stop: asks the board to end the command (a signal request; an exec without a terminal has no other way),
    /// then closes the channel. A board may ignore the request.
    async fn terminate(&mut self) {
        let _ = self.chan.signal(russh::Sig::TERM).await;
        let _ = self.chan.close().await;
    }

    async fn start(&mut self, command: &str) -> MsgResult<()> {
        self.chan.exec(true, command.as_bytes().to_vec()).await.map_err(lost)
    }

    /// Takes one message from the channel.
    async fn pull(&mut self, stop: &mut watch::Receiver<bool>) -> Result<(), Wire> {
        let next = async {
            if self.eof {
                // The board has been told we are done: do not wait for its close for ever.
                tokio::time::timeout(CLOSE_WAIT, self.chan.wait()).await.unwrap_or(None)
            } else {
                self.chan.wait().await
            }
        };
        let msg = tokio::select! {
            m = next => m,
            _ = stop_signal(stop) => {
                self.terminate().await;
                return Err(Wire::Stopped);
            }
        };
        match msg {
            Some(ChannelMsg::Data { data }) => self.buf.extend(data.iter()),
            Some(ChannelMsg::ExtendedData { data, .. }) => self.stderr.extend_from_slice(&data),
            Some(ChannelMsg::ExitStatus { exit_status }) => self.code = Some(exit_status),
            Some(ChannelMsg::ExitSignal { signal_name, .. }) => self.signal = Some(format!("{signal_name:?}")),
            Some(ChannelMsg::Eof) => self.eof = true,
            Some(ChannelMsg::Failure) => {
                self.refused = true;
                self.closed = true;
                let _ = self.chan.close().await;
            }
            Some(ChannelMsg::Close) | None => self.closed = true,
            Some(_) => {}
        }
        Ok(())
    }

    async fn byte(&mut self, stop: &mut watch::Receiver<bool>) -> Result<u8, Wire> {
        loop {
            if let Some(b) = self.buf.pop_front() {
                return Ok(b);
            }
            if self.closed {
                return Err(Wire::Closed);
            }
            self.pull(stop).await?;
        }
    }

    /// SCP's answer to a step: `Ok(None)` for 0, the board's text for a warning (1) or error (2).
    async fn ack(&mut self, stop: &mut watch::Receiver<bool>) -> Result<Option<String>, Wire> {
        let first = self.byte(stop).await?;
        if first == 0 {
            return Ok(None);
        }
        let mut line = Vec::new();
        if first > 2 {
            line.push(first);
        }
        loop {
            match self.byte(stop).await {
                Ok(b'\n') | Err(Wire::Closed) => break,
                Ok(b) => line.push(b),
                Err(e) => return Err(e),
            }
        }
        Ok(Some(String::from_utf8_lossy(&line).trim().to_string()))
    }

    async fn send(&mut self, bytes: Vec<u8>, stop: &mut watch::Receiver<bool>) -> Result<(), Fail> {
        tokio::select! {
            r = self.chan.data_bytes(bytes) => r.map_err(|e| Fail::Msg(lost(e))),
            _ = stop_signal(stop) => {
                self.terminate().await;
                Err(Fail::Stopped)
            }
        }
    }

    fn ok(&self) -> bool {
        self.code == Some(0) && self.signal.is_none() && !self.refused
    }

    /// Why the command did not succeed.
    fn reason(&self) -> Msg {
        if self.refused {
            Msg::new("msg.upload_exec_refused")
        } else if let Some(signal) = &self.signal {
            Msg::new("msg.upload_signal").with("signal", signal.as_str())
        } else if let Some(code) = self.code {
            Msg::new("msg.upload_exit_code").with_str("code", code)
        } else {
            Msg::new("msg.upload_no_exit_status")
        }
    }
}

enum Fail {
    Stopped,
    Msg(Msg),
}

impl From<Msg> for Fail {
    fn from(m: Msg) -> Self {
        Fail::Msg(m)
    }
}

impl From<Wire> for Fail {
    fn from(w: Wire) -> Self {
        match w {
            Wire::Stopped => Fail::Stopped,
            // Callers that know more map `Closed` themselves.
            Wire::Closed => Fail::Msg(Msg::new("msg.upload_no_exit_status")),
        }
    }
}

// ------------------------------------------------------------------ exec

/// How an exec ended.
struct ExecEnd {
    code: Option<u32>,
    ok: bool,
    reason: Msg,
    stopped: bool,
    refused: bool,
}

/// Runs `command` in `chan`, handing stdout and stderr to `out` as they arrive.
async fn drive_exec(
    chan: &mut ExecChannel,
    command: &str,
    stop: &mut watch::Receiver<bool>,
    mut out: impl FnMut(Stream, &[u8]),
) -> MsgResult<ExecEnd> {
    let mut pipe = Pipe::new(chan);
    pipe.start(command).await?;
    let mut stopped = false;
    while !pipe.closed {
        if pipe.pull(stop).await.is_err() {
            stopped = true;
            break;
        }
        if !pipe.buf.is_empty() {
            let bytes: Vec<u8> = pipe.buf.drain(..).collect();
            out(Stream::Stdout, &bytes);
        }
        if !pipe.stderr.is_empty() {
            out(Stream::Stderr, &std::mem::take(&mut pipe.stderr));
        }
    }
    Ok(ExecEnd { code: pipe.code, ok: pipe.ok(), reason: pipe.reason(), stopped, refused: pipe.refused })
}

/// Runs one command in its own channel on the session's SSH connection and collects its output
/// (the script API `tab.exec`).
pub(crate) async fn exec(session: &Session, command: &str, stop: &mut watch::Receiver<bool>) -> MsgResult<ExecResult> {
    let mut chan = session.open_exec_channel().await?;
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let end = drive_exec(&mut chan, command, stop, |stream, bytes| match stream {
        Stream::Stdout => stdout.extend_from_slice(bytes),
        Stream::Stderr => stderr.extend_from_slice(bytes),
    })
    .await?;
    if end.stopped {
        return Err(Msg::new("msg.upload_stopped"));
    }
    if end.refused {
        return Err(Msg::new("msg.upload_exec_refused"));
    }
    Ok(ExecResult { code: end.code, stdout, stderr })
}

// ------------------------------------------------------------------ SCP

/// The message for an scp that ended before it answered: the board has no scp, or it died.
fn scp_ended(pipe: &Pipe<'_>) -> Msg {
    let text = String::from_utf8_lossy(&pipe.stderr).trim().to_string();
    if pipe.refused {
        Msg::new("msg.upload_exec_refused")
    } else if pipe.code == Some(127) || text.to_lowercase().contains("not found") {
        Msg::new("msg.upload_no_scp")
    } else if pipe.code.is_none() && pipe.signal.is_none() {
        Msg::new("msg.upload_no_exit_status")
    } else {
        Msg::new("msg.upload_scp_failed").with("reason", pipe.reason()).with("text", text)
    }
}

/// Copies `file` into `dir` of the board with `scp -t` over `chan`; returns the board path.
async fn scp_send(
    chan: &mut ExecChannel,
    dir: &str,
    file: &LocalFile,
    stop: &mut watch::Receiver<bool>,
    mut progress: impl FnMut(u64),
) -> Result<String, Fail> {
    let mut pipe = Pipe::new(chan);
    pipe.start(&format!("scp -t {}", shell_quote(dir))).await?;

    // One step of the protocol: the board answers 0, or an error line.
    macro_rules! expect_ack {
        () => {
            match pipe.ack(stop).await {
                Ok(None) => {}
                Ok(Some(text)) => {
                    let _ = pipe.chan.close().await;
                    return Err(Fail::Msg(Msg::new("msg.upload_scp_error").with("text", text).with("dir", dir)));
                }
                Err(Wire::Closed) => return Err(Fail::Msg(scp_ended(&pipe))),
                Err(Wire::Stopped) => return Err(Fail::Stopped),
            }
        };
    }

    expect_ack!();
    pipe.send(format!("C0644 {} {}\n", file.size, file.name).into_bytes(), stop).await?;
    expect_ack!();

    let mut input = std::fs::File::open(&file.path).map_err(|e| read_failed(&file.path, &e))?;
    let mut buf = vec![0u8; CHUNK];
    let mut sent = 0u64;
    while sent < file.size {
        let want = CHUNK.min((file.size - sent) as usize);
        let n = input.read(&mut buf[..want]).map_err(|e| read_failed(&file.path, &e))?;
        if n == 0 {
            let _ = pipe.chan.close().await;
            return Err(Fail::Msg(read_failed(&file.path, &std::io::Error::from(std::io::ErrorKind::UnexpectedEof))));
        }
        pipe.send(buf[..n].to_vec(), stop).await?;
        sent += n as u64;
        progress(sent);
    }
    pipe.send(vec![0], stop).await?;
    expect_ack!();

    // Done: say so and let the board finish; its exit status is the final word.
    let _ = pipe.chan.eof().await;
    pipe.eof = true;
    while !pipe.closed {
        pipe.pull(stop).await?;
    }
    if pipe.ok() {
        Ok(join_remote(dir, &file.name))
    } else if pipe.code.is_some() {
        Err(Fail::Msg(scp_ended(&pipe)))
    } else {
        Err(Fail::Msg(Msg::new("msg.upload_no_exit_status")))
    }
}

fn read_failed(path: &Path, e: &std::io::Error) -> Msg {
    Msg::new("msg.read_failed").with("path", path.display().to_string()).with("reason", msg::file_error(e))
}

/// Copies one PC file to `remote_dir` of the board (the script API `tab.upload`); returns the board path.
pub(crate) async fn upload_file(
    session: &Session,
    local: &Path,
    remote_dir: &str,
    stop: &mut watch::Receiver<bool>,
) -> MsgResult<String> {
    let file = local_file(local.to_path_buf())?;
    let dir = if remote_dir.trim().is_empty() { "/tmp" } else { remote_dir.trim() };
    let mut chan = session.open_exec_channel().await?;
    match scp_send(&mut chan, dir, &file, stop, |_| {}).await {
        Ok(path) => Ok(path),
        Err(Fail::Msg(m)) => Err(m),
        Err(Fail::Stopped) => Err(Msg::new("msg.upload_stopped")),
    }
}

// ------------------------------------------------------------------ the run

enum Halt {
    Stopped,
    Failed(Msg),
}

impl From<Msg> for Halt {
    fn from(m: Msg) -> Self {
        Halt::Failed(m)
    }
}

impl From<Fail> for Halt {
    fn from(f: Fail) -> Self {
        match f {
            Fail::Stopped => Halt::Stopped,
            Fail::Msg(m) => Halt::Failed(m),
        }
    }
}

struct Planned {
    phase: Phase,
    index: usize,
    command: String,
    continue_on_fail: bool,
}

/// One run of [Upload to board]; ends with exactly one `Finished` event.
pub(crate) async fn run(session: Arc<Session>, cfg: UploadConfig, sink: UploadSink, mut stop: watch::Receiver<bool>) {
    let (ok, stopped, error) = match run_steps(&session, &cfg, &sink, &mut stop).await {
        Ok(()) => (true, false, None),
        Err(Halt::Stopped) => (false, true, None),
        Err(Halt::Failed(m)) => (false, false, Some(m)),
    };
    sink(UploadEvent::Finished { ok, stopped, error });
}

fn check_stop(stop: &watch::Receiver<bool>) -> Result<(), Halt> {
    if *stop.borrow() {
        Err(Halt::Stopped)
    } else {
        Ok(())
    }
}

async fn run_steps(
    session: &Session,
    cfg: &UploadConfig,
    sink: &UploadSink,
    stop: &mut watch::Receiver<bool>,
) -> Result<(), Halt> {
    // 1. The PC side first: nothing touches the board when a file is missing or a command is wrong.
    let mut files = Vec::new();
    for pattern in cfg.files.iter().map(|f| f.trim()).filter(|f| !f.is_empty()) {
        let file = resolve_file(pattern)?;
        sink(UploadEvent::Picked {
            pattern: pattern.to_string(),
            path: file.path.clone(),
            modified: file.modified,
            size: file.size,
        });
        files.push(file);
    }
    let dir = remote_dir(cfg);
    let remote: Vec<String> = files.iter().map(|f| join_remote(&dir, &f.name)).collect();
    let mut plan = Vec::new();
    for (phase, steps) in [(Phase::Before, &cfg.before), (Phase::After, &cfg.after)] {
        for (index, step) in steps.iter().enumerate() {
            if step.enabled && !step.command.trim().is_empty() {
                let command = expand(&step.command, &remote)?;
                plan.push(Planned { phase, index, command, continue_on_fail: step.continue_on_fail });
            }
        }
    }

    // 2. Before-steps, the copy, after-steps.
    for step in plan.iter().filter(|s| s.phase == Phase::Before) {
        run_step(session, step, sink, stop).await?;
    }
    for file in &files {
        check_stop(stop)?;
        copy_file(session, &dir, file, sink, stop).await?;
    }
    for step in plan.iter().filter(|s| s.phase == Phase::After) {
        run_step(session, step, sink, stop).await?;
    }
    Ok(())
}

/// The name of a step as the result window shows it: "Before upload 1", "After upload 2".
fn step_name(phase: Phase, index: usize) -> Msg {
    let id = match phase {
        Phase::Before => "msg.upload_before_n",
        Phase::After => "msg.upload_after_n",
    };
    Msg::new(id).with_str("n", index + 1)
}

async fn run_step(
    session: &Session,
    step: &Planned,
    sink: &UploadSink,
    stop: &mut watch::Receiver<bool>,
) -> Result<(), Halt> {
    check_stop(stop)?;
    let mut chan = session.open_exec_channel().await?;
    let (phase, index) = (step.phase, step.index);
    sink(UploadEvent::StepStarted { phase, index, command: step.command.clone() });
    let end = drive_exec(&mut chan, &step.command, stop, |stream, bytes| {
        sink(UploadEvent::Output { phase, index, stream, bytes: bytes.to_vec() });
    })
    .await?;
    if end.stopped {
        return Err(Halt::Stopped);
    }
    sink(UploadEvent::StepDone {
        phase,
        index,
        code: end.code,
        ok: end.ok,
        skipped_failure: !end.ok && step.continue_on_fail,
    });
    if end.ok || step.continue_on_fail {
        Ok(())
    } else {
        Err(Halt::Failed(
            Msg::new("msg.upload_step_failed").with("step", step_name(phase, index)).with("reason", end.reason),
        ))
    }
}

async fn copy_file(
    session: &Session,
    dir: &str,
    file: &LocalFile,
    sink: &UploadSink,
    stop: &mut watch::Receiver<bool>,
) -> Result<(), Halt> {
    let mut chan = session.open_exec_channel().await?;
    let (name, total) = (file.name.clone(), file.size);
    sink(UploadEvent::Copy { file: name.clone(), sent: 0, total });
    let mut last = Instant::now();
    let remote_path = scp_send(&mut chan, dir, file, stop, |sent| {
        if sent == total || last.elapsed() >= PROGRESS_EVERY {
            last = Instant::now();
            sink(UploadEvent::Copy { file: name.clone(), sent, total });
        }
    })
    .await?;
    sink(UploadEvent::Copied { remote_path });
    Ok(())
}

#[cfg(test)]
#[path = "upload_tests.rs"]
mod tests;
