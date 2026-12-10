//! What the result window of "Upload to board" shows, built from the `UploadEvent`s of one run: the
//! picked files, one row per step (status, exit code, the last 64 KB of stdout and stderr), the SCP copies
//! and the overall result. Plain data: it draws nothing and knows no core; `ui/upload_window.rs` draws it.

use std::path::PathBuf;
use std::time::SystemTime;

use tw_core::upload::{Phase, Stream, UploadConfig, UploadEvent, UploadHandle};
use tw_core::Msg;

/// Output kept per stream and step.
pub const KEEP: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepStatus {
    /// Planned from the settings, not started (yet).
    NotRun,
    Running,
    Ok,
    Failed,
    /// Failed, and the run went on because the step says "continue on failure".
    Continued,
    /// The run was stopped while it ran.
    Stopped,
}

#[derive(Debug, Clone)]
pub struct StepRow {
    pub phase: Phase,
    /// The index within its phase, as the core counts it (the position in the settings' list).
    pub index: usize,
    pub command: String,
    pub status: StepStatus,
    pub code: Option<u32>,
    /// The board sent no exit status (counts as a failure).
    pub no_code: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// Older output was dropped.
    pub cut: bool,
}

#[derive(Debug, Clone)]
pub struct Picked {
    pub pattern: String,
    pub path: PathBuf,
    pub modified: SystemTime,
    pub size: u64,
}

#[derive(Debug, Clone)]
pub struct CopyRow {
    pub file: String,
    pub sent: u64,
    pub total: u64,
    pub remote_path: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Outcome {
    Running,
    Ok,
    Failed(Option<Msg>),
    Stopped,
}

/// One run of one tab.
pub struct RunView {
    pub uid: u64,
    /// Told apart from the run before it ("Run again"): events of another run are dropped.
    pub run: u64,
    pub tab_title: String,
    /// The settings the run started with (Run again uses the tab's current ones).
    pub config: UploadConfig,
    pub picked: Vec<Picked>,
    pub steps: Vec<StepRow>,
    pub copies: Vec<CopyRow>,
    pub outcome: Outcome,
    pub handle: Option<UploadHandle>,
}

fn planned(config: &UploadConfig, phase: Phase) -> impl Iterator<Item = StepRow> + '_ {
    let list = match phase {
        Phase::Before => &config.before,
        Phase::After => &config.after,
    };
    list.iter().enumerate().filter(|(_, s)| !s.command.trim().is_empty()).map(move |(index, s)| StepRow {
        phase,
        index,
        command: s.command.clone(),
        status: StepStatus::NotRun,
        code: None,
        no_code: false,
        stdout: Vec::new(),
        stderr: Vec::new(),
        cut: false,
    })
}

impl RunView {
    /// A run that has just been started: every step with a command is listed as "not run" until it starts (a
    /// disabled one stays so; the core numbers steps by their place in the settings, disabled ones included).
    pub fn new(uid: u64, run: u64, tab_title: String, config: UploadConfig) -> RunView {
        let mut steps: Vec<StepRow> = planned(&config, Phase::Before).collect();
        steps.extend(planned(&config, Phase::After));
        RunView {
            uid,
            run,
            tab_title,
            config,
            picked: Vec::new(),
            steps,
            copies: Vec::new(),
            outcome: Outcome::Running,
            handle: None,
        }
    }

    pub fn running(&self) -> bool {
        matches!(self.outcome, Outcome::Running)
    }

    fn step(&mut self, phase: Phase, index: usize) -> &mut StepRow {
        let at = match self.steps.iter().position(|s| s.phase == phase && s.index == index) {
            Some(at) => at,
            None => {
                // A step the settings did not predict (the settings changed): after the last of its phase.
                let row = StepRow {
                    phase,
                    index,
                    command: String::new(),
                    status: StepStatus::NotRun,
                    code: None,
                    no_code: false,
                    stdout: Vec::new(),
                    stderr: Vec::new(),
                    cut: false,
                };
                let at =
                    self.steps.iter().rposition(|s| s.phase == phase || s.phase == Phase::Before).map_or(0, |p| p + 1);
                self.steps.insert(at, row);
                at
            }
        };
        &mut self.steps[at]
    }

    /// Takes one event of the run.
    pub fn apply(&mut self, event: UploadEvent) {
        match event {
            UploadEvent::Picked { pattern, path, modified, size } => {
                self.picked.push(Picked { pattern, path, modified, size });
            }
            UploadEvent::StepStarted { phase, index, command } => {
                let row = self.step(phase, index);
                row.command = command;
                row.status = StepStatus::Running;
            }
            UploadEvent::Output { phase, index, stream, bytes } => {
                let row = self.step(phase, index);
                let (buf, cut) = match stream {
                    Stream::Stdout => (&mut row.stdout, &mut row.cut),
                    Stream::Stderr => (&mut row.stderr, &mut row.cut),
                };
                buf.extend_from_slice(&bytes);
                if buf.len() > KEEP {
                    let drop = buf.len() - KEEP;
                    buf.drain(..drop);
                    *cut = true;
                }
            }
            UploadEvent::StepDone { phase, index, code, ok, skipped_failure } => {
                let row = self.step(phase, index);
                row.code = code;
                row.no_code = code.is_none();
                // A missing exit code is a failure whatever the core says.
                row.status = match (ok && code.is_some(), skipped_failure) {
                    (true, _) => StepStatus::Ok,
                    (false, true) => StepStatus::Continued,
                    (false, false) => StepStatus::Failed,
                };
            }
            UploadEvent::Copy { file, sent, total } => match self.copies.iter_mut().find(|c| c.file == file) {
                Some(c) => {
                    c.sent = sent;
                    c.total = total;
                }
                None => self.copies.push(CopyRow { file, sent, total, remote_path: None }),
            },
            UploadEvent::Copied { remote_path } => {
                // The copy that is the furthest along and has no board path yet.
                if let Some(c) = self.copies.iter_mut().find(|c| c.remote_path.is_none()) {
                    c.remote_path = Some(remote_path);
                    c.sent = c.total.max(c.sent);
                }
            }
            UploadEvent::Finished { ok, stopped, error } => {
                self.outcome = if stopped {
                    Outcome::Stopped
                } else if ok {
                    Outcome::Ok
                } else {
                    Outcome::Failed(error)
                };
                for s in &mut self.steps {
                    if s.status == StepStatus::Running {
                        s.status = if stopped { StepStatus::Stopped } else { StepStatus::Failed };
                    }
                }
                self.handle = None;
            }
        }
    }

    /// The first step that failed and stopped the run, if any.
    pub fn failed_step(&self) -> Option<&StepRow> {
        self.steps.iter().find(|s| s.status == StepStatus::Failed)
    }
}

/// `text` of the kept bytes (a cut may have left half a character at the front).
pub fn lossy(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// A size as people read it: bytes, KB, MB.
pub fn size_text(n: u64) -> String {
    const KB: f64 = 1024.0;
    let f = n as f64;
    if f < KB {
        format!("{n} B")
    } else if f < KB * KB {
        format!("{:.1} KB", f / KB)
    } else {
        format!("{:.1} MB", f / (KB * KB))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tw_core::upload::UploadStep;

    fn config() -> UploadConfig {
        UploadConfig {
            files: vec!["fw.bin".into()],
            remote_dir: "/tmp".into(),
            before: vec![UploadStep { enabled: true, command: "sync".into(), continue_on_fail: false }],
            after: vec![
                UploadStep { enabled: false, command: "off".into(), continue_on_fail: false },
                UploadStep { enabled: true, command: "reboot".into(), continue_on_fail: true },
            ],
        }
    }

    #[test]
    fn steps_are_planned_as_not_run_by_their_position_in_the_settings_disabled_ones_included() {
        let r = RunView::new(1, 1, "t".into(), config());
        let planned: Vec<_> = r.steps.iter().map(|s| (s.phase, s.index, s.status)).collect();
        assert_eq!(
            planned,
            vec![
                (Phase::Before, 0, StepStatus::NotRun),
                (Phase::After, 0, StepStatus::NotRun),
                (Phase::After, 1, StepStatus::NotRun)
            ]
        );
    }

    #[test]
    fn output_keeps_the_last_64_kb_per_stream() {
        let mut r = RunView::new(1, 1, "t".into(), config());
        let ev =
            |stream, n: usize, b: u8| UploadEvent::Output { phase: Phase::Before, index: 0, stream, bytes: vec![b; n] };
        r.apply(ev(Stream::Stdout, KEEP, b'a'));
        r.apply(ev(Stream::Stdout, 10, b'b'));
        r.apply(ev(Stream::Stderr, 5, b'e'));
        let s = &r.steps[0];
        assert_eq!(s.stdout.len(), KEEP);
        assert!(s.stdout.ends_with(&[b'b'; 10]) && s.stdout[0] == b'a');
        assert_eq!(s.stderr, b"eeeee");
        assert!(s.cut);
    }

    #[test]
    fn a_missing_exit_code_is_a_failure_and_a_skipped_failure_continues() {
        let mut r = RunView::new(1, 1, "t".into(), config());
        r.apply(UploadEvent::StepDone { phase: Phase::Before, index: 0, code: None, ok: true, skipped_failure: false });
        assert_eq!(r.steps[0].status, StepStatus::Failed);
        assert!(r.steps[0].no_code);
        r.apply(UploadEvent::StepDone {
            phase: Phase::After,
            index: 1,
            code: Some(3),
            ok: false,
            skipped_failure: true,
        });
        assert_eq!(r.steps[2].status, StepStatus::Continued);
        assert_eq!(size_text(1536), "1.5 KB");
    }
}
