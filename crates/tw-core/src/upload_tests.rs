//! "Upload to board" end to end: a real Core session against the in-process russh board.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, SystemTime};

use super::*;
use crate::events::SessionSink;
use crate::session::SessionEvent;
use crate::transport::ssh_testserver::{self, Board};
use crate::transport::LinkState;
use crate::Core;

struct Env {
    core: Core,
    id: u32,
    board: Arc<Board>,
    /// Everything the shell channel delivered to the tab.
    shell: Arc<Mutex<String>>,
    dir: PathBuf,
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("tw-upload-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn setup(name: &str) -> Env {
    let dir = temp_dir(name);
    let (port, board) = crate::rt::handle().block_on(ssh_testserver::start_board(None));
    ssh_testserver::trust_host(&dir, port);
    let core = Core::new(dir.clone(), Arc::new(|_| {}));
    let shell = Arc::new(Mutex::new(String::new()));
    let (connected_tx, connected_rx) = mpsc::channel();
    let s = shell.clone();
    let sink = SessionSink::new(move |ev| {
        match ev {
            SessionEvent::Data { text } => s.lock().unwrap().push_str(&text),
            SessionEvent::Status { state: LinkState::Connected, .. } => {
                let _ = connected_tx.send(());
            }
            _ => {}
        }
        true
    });
    let id = core
        .session_open(
            "tab",
            ssh_testserver::ssh_connection(port),
            Default::default(),
            Some("pw".into()),
            (80, 24),
            sink,
        )
        .unwrap();
    connected_rx.recv_timeout(Duration::from_secs(10)).expect("not connected");
    Env { core, id, board, shell, dir }
}

fn file(env: &Env, name: &str, content: &[u8], age_secs: u64) -> String {
    let path = env.dir.join(name);
    std::fs::write(&path, content).unwrap();
    let f = std::fs::File::options().write(true).open(&path).unwrap();
    f.set_modified(SystemTime::now() - Duration::from_secs(age_secs)).unwrap();
    path.display().to_string()
}

fn step(command: &str) -> UploadStep {
    UploadStep { enabled: true, command: command.into(), continue_on_fail: false }
}

fn cfg(files: Vec<String>, remote_dir: &str, before: Vec<UploadStep>, after: Vec<UploadStep>) -> UploadConfig {
    UploadConfig { files, remote_dir: remote_dir.into(), before, after }
}

type Events = Arc<Mutex<Vec<UploadEvent>>>;

fn start(env: &Env, config: &UploadConfig) -> Result<(UploadHandle, Events, mpsc::Receiver<()>), Msg> {
    let events: Events = Arc::default();
    let (done_tx, done_rx) = mpsc::channel();
    let e = events.clone();
    let handle = env.core.upload_start(
        env.id,
        config,
        Arc::new(move |ev| {
            let end = matches!(ev, UploadEvent::Finished { .. });
            e.lock().unwrap().push(ev);
            if end {
                let _ = done_tx.send(());
            }
        }),
    )?;
    Ok((handle, events, done_rx))
}

fn run(env: &Env, config: &UploadConfig) -> Vec<UploadEvent> {
    let (_, events, done) = start(env, config).expect("start");
    done.recv_timeout(Duration::from_secs(20)).expect("the run did not finish");
    let out = events.lock().unwrap().clone();
    out
}

fn finished(events: &[UploadEvent]) -> (bool, bool, Option<String>) {
    match events.last() {
        Some(UploadEvent::Finished { ok, stopped, error }) => (*ok, *stopped, error.as_ref().map(Msg::english)),
        other => panic!("no Finished at the end: {other:?}"),
    }
}

fn stdout_of(events: &[UploadEvent], phase: Phase, index: usize) -> String {
    let mut out = Vec::new();
    for e in events {
        if let UploadEvent::Output { phase: p, index: i, stream: Stream::Stdout, bytes } = e {
            if *p == phase && *i == index {
                out.extend_from_slice(bytes);
            }
        }
    }
    String::from_utf8(out).unwrap()
}

#[test]
fn full_run_before_copy_after_and_the_shell_stays_clean() {
    let env = setup("full");
    // More than one SCP chunk.
    let content: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
    let fw = file(&env, "fw.bin", &content, 0);
    let config = cfg(vec![fw.clone()], "/tmp/up", vec![step("mkdir -p /tmp/up")], vec![step("chmod +x {file}")]);
    let events = run(&env, &config);

    assert_eq!(finished(&events), (true, false, None), "{events:?}");
    assert!(matches!(&events[0], UploadEvent::Picked { size: 100_000, .. }), "{:?}", events[0]);
    assert!(
        matches!(&events[1], UploadEvent::StepStarted { phase: Phase::Before, index: 0, command } if command == "mkdir -p /tmp/up")
    );
    assert_eq!(stdout_of(&events, Phase::Before, 0), "ran:mkdir -p /tmp/up\n");
    assert!(events.iter().any(
        |e| matches!(e, UploadEvent::Output { stream: Stream::Stderr, bytes, .. } if bytes == b"err:mkdir -p /tmp/up\n")
    ));
    assert!(events.iter().any(|e| matches!(
        e,
        UploadEvent::StepDone { phase: Phase::Before, code: Some(0), ok: true, skipped_failure: false, .. }
    )));
    let progress: Vec<u64> = events
        .iter()
        .filter_map(|e| if let UploadEvent::Copy { sent, total: 100_000, .. } = e { Some(*sent) } else { None })
        .collect();
    assert_eq!(progress.first(), Some(&0));
    assert_eq!(progress.last(), Some(&100_000));
    assert!(progress.windows(2).all(|w| w[0] <= w[1]));
    assert!(events.iter().any(|e| matches!(e, UploadEvent::Copied { remote_path } if remote_path == "/tmp/up/fw.bin")));
    assert!(events.iter().any(|e| matches!(e, UploadEvent::StepStarted { phase: Phase::After, index: 0, command } if command == "chmod +x '/tmp/up/fw.bin'")));

    let files = env.board.files.lock().unwrap().clone();
    assert_eq!(files, vec![("/tmp/up".to_string(), "fw.bin".to_string(), content)]);
    assert_eq!(env.board.commands(), vec!["mkdir -p /tmp/up", "scp -t '/tmp/up'", "chmod +x '/tmp/up/fw.bin'"]);

    // Nothing of it reached the shell tab.
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(*env.shell.lock().unwrap(), "WELCOME\r\n");
    // And the run is over: another one may start.
    let again = run(&env, &cfg(vec![fw], "/tmp/up", vec![], vec![]));
    assert_eq!(finished(&again), (true, false, None));
}

#[test]
fn a_wildcard_picks_the_newest_match() {
    let env = setup("wild");
    file(&env, "app-1.bin", b"old", 300);
    let newest = file(&env, "app-2.bin", b"new", 10);
    file(&env, "app-0.bin", b"older", 900);
    file(&env, "note.txt", b"x", 0);
    let pattern = env.dir.join("app-*.bin").display().to_string();
    let events = run(&env, &cfg(vec![pattern.clone()], "/tmp", vec![], vec![step("echo {files}")]));

    assert_eq!(finished(&events), (true, false, None), "{events:?}");
    match &events[0] {
        UploadEvent::Picked { pattern: p, path, size, .. } => {
            assert_eq!(p, &pattern);
            assert_eq!(path.display().to_string(), newest);
            assert_eq!(*size, 3);
        }
        other => panic!("{other:?}"),
    }
    let files = env.board.files.lock().unwrap().clone();
    assert_eq!(files, vec![("/tmp".to_string(), "app-2.bin".to_string(), b"new".to_vec())]);
}

#[test]
fn no_match_ends_before_anything_touches_the_board() {
    let env = setup("nomatch");
    let pattern = env.dir.join("none-*.bin").display().to_string();
    let events = run(&env, &cfg(vec![pattern], "/tmp", vec![step("reboot")], vec![]));
    let (ok, stopped, error) = finished(&events);
    assert!(!ok && !stopped);
    assert!(error.unwrap().contains("No PC file matches"), "{events:?}");
    assert_eq!(events.len(), 1);
    assert!(env.board.commands().is_empty());
}

#[test]
fn a_failing_step_stops_the_run() {
    let env = setup("fail");
    let fw = file(&env, "fw.bin", b"data", 0);
    let events = run(&env, &cfg(vec![fw], "/tmp", vec![step("fail3"), step("never")], vec![step("never-after")]));
    let (ok, stopped, error) = finished(&events);
    assert!(!ok && !stopped);
    let error = error.unwrap();
    assert!(error.contains("exit code 3") && error.contains("Before upload 1"), "{error}");
    assert!(events
        .iter()
        .any(|e| matches!(e, UploadEvent::StepDone { code: Some(3), ok: false, skipped_failure: false, .. })));
    assert!(events
        .iter()
        .any(|e| matches!(e, UploadEvent::Output { stream: Stream::Stderr, bytes, .. } if bytes == b"boom\n")));
    assert_eq!(env.board.commands(), vec!["fail3"]);
    assert!(env.board.files.lock().unwrap().is_empty());
}

#[test]
fn continue_on_fail_goes_on_and_disabled_steps_are_skipped() {
    let env = setup("cont");
    let fw = file(&env, "fw.bin", b"data", 0);
    let mut soft = step("fail2");
    soft.continue_on_fail = true;
    let mut off = step("disabled");
    off.enabled = false;
    let events = run(&env, &cfg(vec![fw], "/tmp", vec![off, soft], vec![step("last")]));
    assert_eq!(finished(&events), (true, false, None), "{events:?}");
    assert!(events.iter().any(|e| matches!(
        e,
        UploadEvent::StepDone { phase: Phase::Before, index: 1, code: Some(2), ok: false, skipped_failure: true }
    )));
    assert_eq!(env.board.commands(), vec!["fail2", "scp -t '/tmp'", "last"]);
}

#[test]
fn no_exit_status_is_a_failure() {
    let env = setup("nostatus");
    let events = run(&env, &cfg(vec![], "/tmp", vec![step("nostatus")], vec![]));
    let (ok, _, error) = finished(&events);
    assert!(!ok);
    assert!(error.unwrap().contains("without an exit status"), "{events:?}");
    assert!(events.iter().any(|e| matches!(e, UploadEvent::StepDone { code: None, ok: false, .. })));
    assert_eq!(stdout_of(&events, Phase::Before, 0), "partial\n");
}

#[test]
fn scp_without_exit_status_is_a_failure_too() {
    let env = setup("scpnostatus");
    env.board.scp_no_status.store(true, Ordering::SeqCst);
    let fw = file(&env, "fw.bin", b"data", 0);
    let events = run(&env, &cfg(vec![fw], "/tmp", vec![], vec![step("after")]));
    let (ok, _, error) = finished(&events);
    assert!(!ok);
    assert!(error.unwrap().contains("without an exit status"));
    assert_eq!(env.board.commands(), vec!["scp -t '/tmp'"]);
}

#[test]
fn a_board_without_scp_says_so() {
    let env = setup("noscp");
    env.board.scp_missing.store(true, Ordering::SeqCst);
    let fw = file(&env, "fw.bin", b"data", 0);
    let events = run(&env, &cfg(vec![fw], "/tmp", vec![], vec![]));
    let (ok, _, error) = finished(&events);
    assert!(!ok);
    assert!(error.unwrap().starts_with("The board has no scp."), "{events:?}");
}

#[test]
fn a_missing_folder_shows_the_boards_text_and_a_hint() {
    let env = setup("nodir");
    let fw = file(&env, "fw.bin", b"data", 0);
    let events = run(&env, &cfg(vec![fw], "/nonexistent", vec![], vec![]));
    let (ok, _, error) = finished(&events);
    assert!(!ok);
    let error = error.unwrap();
    assert!(
        error.contains("No such file or directory") && error.contains("/nonexistent") && error.contains("exists"),
        "{error}"
    );
}

#[test]
fn stop_closes_the_running_channel_and_one_run_at_a_time() {
    let env = setup("stop");
    let (handle, events, done) = start(&env, &cfg(vec![], "/tmp", vec![step("slow"), step("never")], vec![])).unwrap();
    // Wait until the step runs on the board.
    for _ in 0..200 {
        if events.lock().unwrap().iter().any(|e| matches!(e, UploadEvent::StepStarted { .. })) {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let second = start(&env, &cfg(vec![], "/tmp", vec![step("x")], vec![])).err().expect("second run must be refused");
    assert_eq!(second.id, "msg.upload_running");

    let closed_before = env.board.closed.load(Ordering::SeqCst);
    handle.stop();
    done.recv_timeout(Duration::from_secs(10)).expect("stop did not end the run");
    let events = events.lock().unwrap().clone();
    assert_eq!(finished(&events), (false, true, None));
    for _ in 0..100 {
        if env.board.closed.load(Ordering::SeqCst) > closed_before {
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    assert!(env.board.closed.load(Ordering::SeqCst) > closed_before, "the board never saw the channel close");
    // A command without a terminal does not end with the channel: the board was asked to end it with TERM first.
    assert_eq!(env.board.signals.lock().unwrap().clone(), vec!["TERM".to_string()]);
    assert_eq!(env.board.commands(), vec!["slow"]);
}

#[test]
fn placeholders_are_checked_before_anything_runs() {
    let env = setup("placeholders");
    let a = file(&env, "a.bin", b"a", 0);
    let b = file(&env, "b.bin", b"b", 0);

    let two = run(&env, &cfg(vec![a.clone(), b.clone()], "/tmp", vec![step("first")], vec![step("use {file}")]));
    let (ok, _, error) = finished(&two);
    assert!(!ok);
    assert!(error.unwrap().contains("exactly one PC file"), "{two:?}");

    // Other braces are shell syntax and go to the board as they are.
    let shell = run(
        &env,
        &cfg(
            vec![a.clone()],
            "/tmp",
            vec![],
            vec![step("awk '{print $1}' {file}"), step("find /tmp -name x -exec {} \\;")],
        ),
    );
    assert_eq!(finished(&shell), (true, false, None), "{shell:?}");
    let cmds = env.board.commands();
    assert_eq!(cmds[cmds.len() - 2], "awk '{print $1}' '/tmp/a.bin'");
    assert_eq!(cmds[cmds.len() - 1], "find /tmp -name x -exec {} \\;");

    let both = run(&env, &cfg(vec![a, b], "/tmp", vec![], vec![step("ls {files} {braces} ${HOME}")]));
    assert_eq!(finished(&both), (true, false, None), "{both:?}");
    assert_eq!(env.board.commands().last().unwrap(), "ls '/tmp/a.bin' '/tmp/b.bin' {braces} ${HOME}");
}

#[test]
fn expand_quotes_like_a_posix_shell() {
    let one = vec!["/tmp/it's here.bin".to_string()];
    assert_eq!(expand("cat {file}", &one).unwrap(), r"cat '/tmp/it'\''s here.bin'");
    assert_eq!(expand("awk '{print $1}'", &one).unwrap(), "awk '{print $1}'");
    assert_eq!(expand("find . -exec {} \\;", &one).unwrap(), "find . -exec {} \\;");
    assert_eq!(expand("echo ${HOME} {{x}} {unclosed", &one).unwrap(), "echo ${HOME} {{x}} {unclosed");
    assert!(expand("{file}", &[]).is_err());
    assert_eq!(expand("echo {files}", &[]).unwrap(), "echo ");
}

#[test]
fn wildcards_match_like_a_shell() {
    assert!(wildcard_match("*.bin", "fw.bin"));
    assert!(wildcard_match("fw-?.bin", "fw-1.bin"));
    assert!(wildcard_match("a*b*c", "aXXbYYc"));
    assert!(!wildcard_match("*.bin", "fw.bin.txt"));
    assert!(!wildcard_match("fw-?.bin", "fw-12.bin"));
    assert!(wildcard_match("*", ""));
}

#[test]
fn exec_returns_code_and_both_streams() {
    let env = setup("exec");
    let run = |cmd: &str| {
        let (_keep, mut stop) = tokio::sync::watch::channel(false);
        let session = env.core.session_for_tab("tab").unwrap();
        crate::rt::handle().block_on(exec(&session, cmd, &mut stop)).unwrap()
    };
    let ok = run("hello");
    assert_eq!((ok.code, ok.stdout, ok.stderr), (Some(0), b"ran:hello\n".to_vec(), b"err:hello\n".to_vec()));
    let bad = crate::rt::handle().block_on(env.core.session_exec(env.id, "fail5")).unwrap();
    assert_eq!((bad.code, bad.stderr), (Some(5), b"boom\n".to_vec()));
    let none = crate::rt::handle().block_on(env.core.session_exec(env.id, "nostatus")).unwrap();
    assert_eq!(none.code, None);
    assert_eq!(*env.shell.lock().unwrap(), "WELCOME\r\n");
}

#[test]
fn upload_is_refused_for_unknown_or_unconnected_sessions() {
    let env = setup("refused");
    let err = env.core.upload_start(999, &UploadConfig::default(), Arc::new(|_| {})).err().unwrap();
    assert_eq!(err.id, "msg.no_session");
}
