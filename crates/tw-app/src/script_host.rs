//! What the app keeps of scripts (0.3.2 `ScriptHost` of `src/lib/script.ts`): the runs and their status,
//! the output lines (5,000 kept), the questions waiting for an answer, and the requests that are answered
//! later (a tab that is still connecting, a transfer that is still going).
//!
//! Plain data and rules; `app_script.rs` joins it to the app's tabs, `ui/script_panel.rs` and
//! `ui/script_dialogs.rs` draw it.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use tw_core::events::Reply;
use tw_core::script::ScriptState;

use crate::i18n::{t, tf};

/// Output lines kept; older ones go.
pub const MAX_LINES: usize = 5000;

/// How a line of output is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stream {
    Out,
    Err,
    /// The host's own lines: a run started, finished, stopped.
    Info,
    Pass,
    Fail,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutputLine {
    pub seq: u64,
    pub run: u64,
    pub stream: Stream,
    pub text: String,
}

/// One run of a script, started or finished.
#[derive(Debug, Clone)]
pub struct ScriptRun {
    pub run: u64,
    pub name: String,
    pub path: String,
    pub running: bool,
    /// `done`, `failed` or `stopped` once finished.
    pub outcome: Option<&'static str>,
    pub message: Option<String>,
    /// Set by `ui.status()`.
    pub status: Option<String>,
    /// Set by `ui.result()`: `(passed, detail)`.
    pub result: Option<(bool, String)>,
    pub started: Instant,
    pub ended: Option<Instant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogKind {
    Prompt,
    Password,
    Confirm,
    Choose,
}

/// A question a script asked (`ui.prompt`, `ui.password`, `ui.confirm`, `ui.choose`).
#[derive(Debug, Clone)]
pub struct ScriptDialog {
    pub run: u64,
    pub id: u64,
    /// The script's name: the dialog's title.
    pub script: String,
    pub kind: DialogKind,
    pub message: String,
    /// What the text field holds (a prompt's default value at first).
    pub value: String,
    pub options: Vec<String>,
    /// Give the field (or the first button) the keyboard once, the frame the question opens.
    pub focus: bool,
    pub reply: Reply,
}

/// What a request that is answered later waits for.
#[derive(Debug)]
pub enum WaitFor {
    /// A tab opened by `sessions.open`: connected, or why not. `timeout` is 0 for none.
    Connected { uid: u64, timeout: Duration, since: Instant },
    /// A file transfer of the tab, run for a script.
    Transfer { uid: u64 },
}

#[derive(Debug)]
pub struct Wait {
    pub reply: Reply,
    pub for_: WaitFor,
}

#[derive(Default)]
pub struct ScriptHost {
    pub runs: Vec<ScriptRun>,
    pub output: VecDeque<OutputLine>,
    /// The first one is on the screen.
    pub dialogs: VecDeque<ScriptDialog>,
    pub panel_open: bool,
    pub waits: Vec<Wait>,
    /// A drag of the panel's top edge is going on.
    pub resizing: bool,
    /// The panel's height as last saved (after a drag).
    pub saved_height: Option<f32>,
    seq: u64,
}

impl ScriptHost {
    pub fn running(&self) -> Vec<&ScriptRun> {
        self.runs.iter().filter(|r| r.running).collect()
    }

    pub fn run_by_id(&self, run: u64) -> Option<&ScriptRun> {
        self.runs.iter().find(|r| r.run == run)
    }

    /// Adds `text` to the output, one line per line of text.
    pub fn print(&mut self, run: u64, stream: Stream, text: &str) {
        for line in text.split('\n') {
            self.seq += 1;
            self.output.push_back(OutputLine {
                seq: self.seq,
                run,
                stream,
                text: line.strip_suffix('\r').unwrap_or(line).to_string(),
            });
        }
        while self.output.len() > MAX_LINES {
            self.output.pop_front();
        }
    }

    /// Empties the output and forgets the runs that are over.
    pub fn clear_output(&mut self) {
        self.output.clear();
        self.runs.retain(|r| r.running);
    }

    /// A run started or finished.
    pub fn on_state(&mut self, s: &ScriptState, now: Instant) {
        let Some(i) = self.runs.iter().position(|r| r.run == s.run) else {
            self.runs.push(ScriptRun {
                run: s.run,
                name: s.name.clone(),
                path: s.path.clone(),
                running: s.running,
                outcome: s.outcome,
                message: s.message.clone(),
                status: None,
                result: None,
                started: now,
                ended: None,
            });
            self.print(s.run, Stream::Info, &format!("\u{25b6} {}  {}", s.name, s.path));
            return;
        };
        let r = &mut self.runs[i];
        r.name = s.name.clone();
        r.path = s.path.clone();
        r.running = s.running;
        r.outcome = s.outcome;
        r.message = s.message.clone();
        if s.running {
            return;
        }
        r.ended = Some(now);
        r.status = None;
        let took = crate::i18n::seconds(now.duration_since(r.started).as_secs_f64());
        self.dialogs.retain(|d| d.run != s.run);
        let name = s.name.as_str();
        match s.outcome {
            Some("done") => self.print(s.run, Stream::Info, &tf("script.finished", &[("name", name), ("took", &took)])),
            Some("stopped") => {
                self.print(s.run, Stream::Info, &tf("script.stopped", &[("name", name), ("took", &took)]))
            }
            _ => {
                let head = tf("script.failed", &[("name", name), ("took", &took)]);
                let text = format!("{head}\n{}", s.message.as_deref().unwrap_or("")).trim_end().to_string();
                self.print(s.run, Stream::Err, &text);
            }
        }
    }

    /// `ui.result()`.
    pub fn result(&mut self, run: u64, passed: bool, detail: &str) {
        if let Some(r) = self.runs.iter_mut().find(|r| r.run == run) {
            r.result = Some((passed, detail.to_string()));
        }
        let word = if passed { "PASS" } else { "FAIL" };
        let text = if detail.is_empty() { word.to_string() } else { format!("{word}  {detail}") };
        self.print(run, if passed { Stream::Pass } else { Stream::Fail }, &text);
    }

    /// `ui.status()`: `None` or empty clears it.
    pub fn set_status(&mut self, run: u64, text: Option<String>) {
        if let Some(r) = self.runs.iter_mut().find(|r| r.run == run) {
            r.status = text.filter(|s| !s.is_empty());
        }
    }

    pub fn push_dialog(&mut self, d: ScriptDialog) {
        self.dialogs.push_back(d);
    }

    /// The tip of the Script button: what runs.
    pub fn running_tip(&self) -> Option<String> {
        let running = self.running();
        if running.is_empty() {
            return None;
        }
        let names: Vec<&str> = running.iter().map(|r| r.name.as_str()).collect();
        Some(tf("script.tip_running", &[("names", &names.join(", "))]))
    }

    /// The text of the Script button: the first running script with its status and how many more.
    pub fn chip(&self) -> String {
        let running = self.running();
        let Some(first) = running.first() else {
            return format!("{{}} {}", t("script.btn_script"));
        };
        let mut s = format!("\u{25b6} {}", first.name);
        if let Some(status) = &first.status {
            s.push_str(&format!(" \u{b7} {status}"));
        }
        if running.len() > 1 {
            s.push_str(&format!(" +{}", running.len() - 1));
        }
        s
    }
}

/// "2.5", "60": seconds as JavaScript prints `Math.round(ms / 100) / 10`.
pub fn seconds_text(ms: u64) -> String {
    let tenths = (ms as f64 / 100.0).round() as u64;
    if tenths.is_multiple_of(10) {
        (tenths / 10).to_string()
    } else {
        format!("{}.{}", tenths / 10, tenths % 10)
    }
}

/// The last part of a path.
pub fn base_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

/// Long paths keep their end (the folder the script is in).
pub fn short_path(path: &str, max: usize) -> String {
    let chars: Vec<char> = path.chars().collect();
    if chars.len() <= max {
        path.to_string()
    } else {
        format!("\u{2026}{}", chars[chars.len() - (max - 1)..].iter().collect::<String>())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{self, Lang};

    fn state(run: u64, running: bool, outcome: Option<&'static str>, message: Option<&str>) -> ScriptState {
        ScriptState {
            run,
            name: "boot.js".into(),
            path: "/s/boot.js".into(),
            running,
            outcome,
            message: message.map(String::from),
        }
    }

    #[test]
    fn output_keeps_the_last_5000_lines_and_splits_lines() {
        let mut h = ScriptHost::default();
        h.print(1, Stream::Out, "a\r\nb\n\nc");
        let texts: Vec<_> = h.output.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["a", "b", "", "c"]);
        for i in 0..MAX_LINES + 10 {
            h.print(1, Stream::Out, &i.to_string());
        }
        assert_eq!(h.output.len(), MAX_LINES);
        assert_eq!(h.output.back().unwrap().text, (MAX_LINES + 9).to_string());
        assert!(h.output.front().unwrap().seq < h.output.back().unwrap().seq);
    }

    #[test]
    fn a_run_starts_runs_and_ends_with_a_line_in_the_language() {
        let _l = i18n::test_lang(Lang::En);
        let t0 = Instant::now();
        let mut h = ScriptHost::default();
        h.on_state(&state(1, true, None, None), t0);
        assert_eq!(h.output[0].text, "\u{25b6} boot.js  /s/boot.js");
        assert_eq!(h.output[0].stream, Stream::Info);
        h.set_status(1, Some("step 2".into()));
        assert_eq!(h.chip(), "\u{25b6} boot.js \u{b7} step 2");
        h.on_state(&state(1, false, Some("done"), None), t0 + Duration::from_millis(1500));
        assert_eq!(h.output.back().unwrap().text, "\u{2714} boot.js finished (1.5 s)");
        assert!(h.runs[0].status.is_none() && h.running().is_empty());
        assert_eq!(h.chip(), "{} Script");

        h.on_state(&state(2, true, None, None), t0);
        h.on_state(&state(2, false, Some("stopped"), None), t0 + Duration::from_secs(2));
        assert_eq!(h.output.back().unwrap().text, "\u{25a0} boot.js stopped after 2.0 s");

        h.on_state(&state(3, true, None, None), t0);
        h.on_state(&state(3, false, Some("failed"), Some("boot.js:4: boom")), t0 + Duration::from_secs(3));
        let last: Vec<_> = h.output.iter().rev().take(2).map(|l| (l.stream, l.text.as_str())).collect();
        assert_eq!(last, [(Stream::Err, "boot.js:4: boom"), (Stream::Err, "\u{2716} boot.js failed after 3.0 s")]);
    }

    #[test]
    fn the_end_line_is_korean_in_korean() {
        let _l = i18n::test_lang(Lang::Ko);
        let t0 = Instant::now();
        let mut h = ScriptHost::default();
        h.on_state(&state(1, true, None, None), t0);
        h.on_state(&state(1, false, Some("done"), None), t0 + Duration::from_millis(500));
        assert_eq!(
            h.output.back().unwrap().text,
            tf("script.finished", &[("name", "boot.js"), ("took", &i18n::seconds(0.5))])
        );
        assert_eq!(h.chip(), format!("{{}} {}", t("script.btn_script")));
        assert_ne!(t("script.btn_script"), "Script");
    }

    #[test]
    fn a_finished_run_takes_its_questions_with_it_and_clear_keeps_the_running() {
        let t0 = Instant::now();
        let mut h = ScriptHost::default();
        h.on_state(&state(1, true, None, None), t0);
        h.on_state(&state(2, true, None, None), t0);
        let (reply, _rx) = tw_core::events::Reply::new();
        for run in [1, 2] {
            h.push_dialog(ScriptDialog {
                run,
                id: 1,
                script: "x".into(),
                kind: DialogKind::Confirm,
                message: "m".into(),
                value: String::new(),
                options: vec![],
                focus: true,
                reply: reply.clone(),
            });
        }
        h.on_state(&state(1, false, Some("done"), None), t0);
        assert_eq!(h.dialogs.len(), 1);
        assert_eq!(h.dialogs[0].run, 2);
        h.clear_output();
        assert!(h.output.is_empty());
        assert_eq!(h.runs.len(), 1);
        assert_eq!(h.runs[0].run, 2);
    }

    #[test]
    fn result_status_and_chip() {
        let _l = i18n::test_lang(Lang::En);
        let t0 = Instant::now();
        let mut h = ScriptHost::default();
        h.on_state(&state(1, true, None, None), t0);
        h.on_state(&ScriptState { name: "b.js".into(), ..state(2, true, None, None) }, t0);
        h.result(1, true, "");
        h.result(1, false, "no prompt");
        let lines: Vec<_> = h.output.iter().rev().take(2).map(|l| (l.stream, l.text.clone())).collect();
        assert_eq!(lines, [(Stream::Fail, "FAIL  no prompt".to_string()), (Stream::Pass, "PASS".to_string())]);
        assert_eq!(h.run_by_id(1).unwrap().result, Some((false, "no prompt".to_string())));
        h.set_status(1, Some("waiting".into()));
        assert_eq!(h.chip(), "\u{25b6} boot.js \u{b7} waiting +1");
        assert_eq!(h.running_tip().as_deref(), Some("Running: boot.js, b.js"));
        h.set_status(1, Some(String::new()));
        assert!(h.run_by_id(1).unwrap().status.is_none());
    }

    #[test]
    fn small_text_helpers() {
        assert_eq!(seconds_text(60_000), "60");
        assert_eq!(seconds_text(2_500), "2.5");
        assert_eq!(seconds_text(2_540), "2.5");
        assert_eq!(base_name("C:\\s\\boot.js"), "boot.js");
        assert_eq!(base_name("/s/a/boot.js"), "boot.js");
        assert_eq!(short_path("/short.js", 40), "/short.js");
        let long = "/very/long/folder/name/that/goes/on/and/on/for/ever/boot.js";
        let s = short_path(long, 20);
        assert_eq!(s.chars().count(), 20);
        assert!(s.starts_with('\u{2026}') && s.ends_with("ever/boot.js"));
    }
}
