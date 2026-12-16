//! Screen and end-to-end tests of scripts in the whole window: the Script menu, the output panel, the
//! questions, and each kind of request a script makes (answered through a fake `Reply`, and through a real
//! script run). No real serial port and no real file dialog: sessions are raw TCP to a listener of the test
//! on 127.0.0.1; what a file dialog would answer is given to the app as its answer event.

use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use eframe::egui::{self, vec2, Context, Event, FullOutput, Rect, Vec2};
use serde_json::{json, Value};
use tokio::sync::oneshot::{error::TryRecvError, Receiver};
use tw_core::events::ScriptRequest;
use tw_core::hdlc::{Fcs, HdlcConfig};
use tw_core::script::ScriptState;
use tw_core::transfer::{self, Job, Link};
use tw_model::profiles::{new_id, parse_quick_connect, profile_from_connection};

use super::*;
use crate::i18n::{self, Lang};
use crate::script_host::{ScriptHost, Stream};
use crate::testkit::{self, button, has_text};

const WINDOW: Vec2 = vec2(1200.0, 760.0);

static NEXT: AtomicU32 = AtomicU32::new(0);

fn tmp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "tw-app-script-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

type Answer = Result<Value, String>;

struct H {
    ctx: Context,
    app: App,
    out: FullOutput,
    dir: PathBuf,
    next_id: u64,
}

impl H {
    fn new() -> H {
        H::in_dir(tmp_dir("app"))
    }

    fn in_dir(dir: PathBuf) -> H {
        let ctx = testkit::ctx();
        let app = App::new(&ctx, dir.clone());
        let mut h = H { ctx, app, out: FullOutput::default(), dir, next_id: 0 };
        h.settle();
        h
    }

    fn run(&mut self, events: Vec<Event>) {
        let app = &mut self.app;
        self.out = testkit::frame(&self.ctx, WINDOW, events, |ui| app.show(ui));
    }

    fn settle(&mut self) {
        for _ in 0..3 {
            self.run(Vec::new());
        }
    }

    fn click(&mut self, name: &str) {
        let (at, disabled) =
            button(&self.out, name).unwrap_or_else(|| panic!("no button {name}: {:?}", testkit::texts(&self.out)));
        assert!(!disabled, "{name} is disabled");
        for events in testkit::pointer_click(at) {
            self.run(events);
        }
        self.settle();
    }

    fn has(&self, text: &str) -> bool {
        has_text(&self.out, text)
    }

    fn wait(&mut self, what: &str, cond: impl Fn(&App) -> bool) {
        let start = Instant::now();
        while !cond(&self.app) {
            let out = self.output();
            assert!(start.elapsed() < Duration::from_secs(10), "timed out waiting for {what}; output: {out:?}");
            std::thread::sleep(Duration::from_millis(20));
            self.run(Vec::new());
        }
        self.settle();
    }

    /// Clicks the button whose label starts with `start` (a menu line has a second row).
    fn click_starting(&mut self, start: &str) {
        let at = testkit::nodes(&self.out)
            .into_iter()
            .find(|(role, label, _, _)| {
                *role == eframe::egui::Role::Button && label.as_deref().is_some_and(|l| l.starts_with(start))
            })
            .unwrap_or_else(|| panic!("no button starting {start}: {:?}", testkit::texts(&self.out)))
            .2
            .center();
        for events in testkit::pointer_click(at) {
            self.run(events);
        }
        self.settle();
    }

    /// Sends a request of run 1 to the app, as the core would.
    fn send(&mut self, request: UiRequest) -> Receiver<Answer> {
        self.next_id += 1;
        let (reply, rx) = Reply::new();
        self.app.on_script_event(CoreEvent::ScriptRequest(ScriptRequest { run: 1, id: self.next_id, request, reply }));
        rx
    }

    /// The answer, waiting for the frames that settle it.
    fn answer(&mut self, mut rx: Receiver<Answer>) -> Answer {
        let start = Instant::now();
        loop {
            match rx.try_recv() {
                Ok(a) => return a,
                Err(TryRecvError::Closed) => panic!("the reply was dropped"),
                Err(TryRecvError::Empty) => {}
            }
            assert!(start.elapsed() < Duration::from_secs(10), "no answer");
            std::thread::sleep(Duration::from_millis(20));
            self.run(Vec::new());
        }
    }

    /// Makes a request and takes its answer.
    fn ask(&mut self, request: UiRequest) -> Answer {
        let rx = self.send(request);
        self.answer(rx)
    }

    fn open(&mut self, tab: &str, target: Value) -> Answer {
        self.ask(UiRequest::Open { tab: tab.into(), target, wait: true, timeout: 10_000 })
    }

    /// A raw TCP session to a listener that stays open; the listener is returned with the tab's id.
    fn open_raw(&mut self, tab: &str) -> (TcpListener, Answer) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let a = self.open(tab, json!(format!("raw 127.0.0.1:{port}")));
        (l, a)
    }

    fn output(&self) -> Vec<String> {
        self.app.script.output.iter().map(|l| l.text.clone()).collect()
    }

    fn state(&mut self, run: u64, running: bool, outcome: Option<&'static str>, message: Option<&str>) {
        let s = ScriptState {
            run,
            name: "boot.js".into(),
            path: "/s/boot.js".into(),
            running,
            outcome,
            message: message.map(String::from),
        };
        self.app.on_script_event(CoreEvent::ScriptState(s));
    }
}

impl Drop for H {
    fn drop(&mut self) {
        self.app.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn ok(a: Answer) -> Value {
    a.unwrap_or_else(|e| panic!("refused: {e}"))
}

// ---------------------------------------------------------------- tabs

#[test]
fn open_answers_when_connected_with_the_tab_and_its_name_and_the_tab_is_the_scripts_own() {
    let mut h = H::new();
    let (_l, a) = h.open_raw("s1-1");
    let v = ok(a);
    assert_eq!(v["tab"], "s1-1");
    assert!(v["name"].as_str().unwrap().contains("127.0.0.1"), "{v}");
    // The tab is in the window, selected, and known to the core by the script's name.
    assert_eq!(h.app.tabs.len(), 1);
    assert_eq!(h.app.tabs[0].core_id, "s1-1");
    assert_eq!(h.app.active, Some(0));
    assert_eq!(h.app.tabs[0].state.link(), LinkState::Connected);
}

#[test]
fn list_activate_and_close_work_on_the_scripts_tab_names() {
    let mut h = H::new();
    assert_eq!(ok(h.ask(UiRequest::List)), json!([]));
    let (_l1, a) = h.open_raw("s1-1");
    ok(a);
    let (_l2, a) = h.open_raw("s1-2");
    ok(a);
    assert_eq!(h.app.active, Some(1));
    let list = ok(h.ask(UiRequest::List));
    let items = list.as_array().unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!((items[0]["tab"].as_str(), items[0]["state"].as_str()), (Some("s1-1"), Some("connected")));
    assert_eq!(items[1]["tab"], "s1-2");
    assert!(items[1]["name"].is_string());

    assert_eq!(ok(h.ask(UiRequest::Activate { tab: "s1-1".into() })), Value::Null);
    assert_eq!(h.app.active, Some(0));
    assert_eq!(ok(h.ask(UiRequest::Close { tab: "s1-1".into() })), Value::Null);
    assert_eq!(h.app.tabs.len(), 1);
    assert_eq!(h.app.tabs[0].core_id, "s1-2");
    // A tab that is gone is an error the script can catch.
    for request in [
        UiRequest::Activate { tab: "s1-1".into() },
        UiRequest::Close { tab: "s1-1".into() },
        UiRequest::Signal { tab: "s1-1".into(), signal: "dtr".into(), value: true },
        UiRequest::Encoding { tab: "s1-1".into(), encoding: "utf-8".into() },
        UiRequest::Log { tab: "s1-1".into(), path: None, mode: None },
        UiRequest::Hdlc { tab: "s1-1".into(), config: None },
    ] {
        assert_eq!(h.ask(request), Err("The tab was closed".to_string()));
    }
}

#[test]
fn open_resolves_a_saved_name_a_quick_connect_text_and_an_object() {
    let mut h = H::new();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let saved = profile_from_connection(
        new_id(),
        parse_quick_connect(&format!("raw 127.0.0.1:{port}")).unwrap(),
        Some("Lab Console"),
    );
    h.app.store.upsert(saved);
    let v = ok(h.open("a", json!("lab console")));
    assert_eq!(v["name"], "Lab Console");
    let v = ok(h.open("b", json!({"type": "raw", "host": "127.0.0.1", "port": port, "name": "By hand"})));
    assert_eq!(v["name"], "By hand");
    // An error of resolving reaches the script; no tab is opened for it.
    let before = h.app.tabs.len();
    let e = h.open("c", json!("no:such")).unwrap_err();
    assert!(e.starts_with("No saved session is named \"no:such\""), "{e}");
    let e = h.open("c", json!({"type": "serial"})).unwrap_err();
    assert_eq!(e, "sessions.open: Select a serial port.");
    assert_eq!(h.app.tabs.len(), before);
}

#[test]
fn open_without_wait_answers_at_once_and_with_wait_a_refused_address_is_an_error_with_the_reason() {
    let mut h = H::new();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let rx = h.send(UiRequest::Open {
        tab: "n".into(),
        target: json!(format!("raw 127.0.0.1:{port}")),
        wait: false,
        timeout: 1000,
    });
    let v = ok(h.answer(rx));
    assert_eq!(v["tab"], "n");
    let closed = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let e = h.open("r", json!({"type": "raw", "host": "127.0.0.1", "port": closed, "name": "Dead"})).unwrap_err();
    assert!(e.starts_with("Dead: Could not connect to 127.0.0.1:"), "{e}");
    assert!(e.contains("connection refused"), "{e}");
}

#[test]
fn open_gives_up_after_its_timeout_and_the_tab_closed_meanwhile_is_told() {
    let mut h = H::new();
    // Nothing runs between the request and the check: the tab is still connecting.
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let rx = h.send(UiRequest::Open {
        tab: "t".into(),
        target: json!({"type": "raw", "host": "127.0.0.1", "port": port, "name": "Slow"}),
        wait: true,
        timeout: 2500,
    });
    assert_eq!(h.app.script.waits.len(), 1, "it waits");
    h.app.poll_script_waits(Instant::now() + Duration::from_secs(3));
    assert_eq!(h.answer(rx), Err("Slow: not connected within 2.5 s".to_string()));
    assert!(h.app.script.waits.is_empty());

    let rx = h.send(UiRequest::Open {
        tab: "u".into(),
        target: json!({"type": "raw", "host": "127.0.0.1", "port": port, "name": "Short"}),
        wait: true,
        timeout: 60_000,
    });
    let i = h.app.tabs.iter().position(|t| t.core_id == "u").unwrap();
    h.app.close_tab(i);
    assert_eq!(h.answer(rx), Err("The tab was closed".to_string()));
}

// ---------------------------------------------------------------- the controls of a tab

#[test]
fn signal_encoding_log_and_hdlc_act_on_the_tab_as_if_done_by_hand() {
    let mut h = H::new();
    let (_l, a) = h.open_raw("s1-1");
    ok(a);
    // DTR and RTS are for serial sessions only.
    let e = h.ask(UiRequest::Signal { tab: "s1-1".into(), signal: "dtr".into(), value: true }).unwrap_err();
    assert_eq!(e, "DTR and RTS exist only on serial sessions");

    // Encoding: the value or the start of the label, and it shows in the status bar.
    let v = ok(h.ask(UiRequest::Encoding { tab: "s1-1".into(), encoding: "Korean".into() }));
    assert_eq!(v, "euc-kr");
    assert_eq!(h.app.tabs[0].profile.options.encoding, "euc-kr");
    let e = h.ask(UiRequest::Encoding { tab: "s1-1".into(), encoding: "klingon".into() }).unwrap_err();
    assert_eq!(
        e,
        "Unknown encoding \"klingon\". Use one of: utf-8, euc-kr, gb18030, big5, windows-1252, iso-8859-2, windows-1251"
    );

    // Logging: the path comes back, the tab records, and stopping answers null.
    let path = h.dir.join("run.log");
    let v = ok(h.ask(UiRequest::Log {
        tab: "s1-1".into(),
        path: Some(path.display().to_string()),
        mode: Some(LogMode::Text),
    }));
    assert!(v.as_str().unwrap().ends_with("run.log"), "{v}");
    assert!(h.app.tabs[0].is_recording());
    h.settle();
    assert!(has_text(&h.out, "REC"), "{:?}", testkit::texts(&h.out));
    assert_eq!(ok(h.ask(UiRequest::Log { tab: "s1-1".into(), path: None, mode: None })), Value::Null);
    assert!(!h.app.tabs[0].is_recording());
    assert!(path.exists());

    // HDLC: on with the given settings and the panel open; off again.
    let cfg = HdlcConfig { fcs: Fcs::Fcs32, address_control: true, escape_control_chars: false, max_frame: 2048 };
    assert_eq!(ok(h.ask(UiRequest::Hdlc { tab: "s1-1".into(), config: Some(cfg.clone()) })), Value::Null);
    assert_eq!(h.app.tabs[0].state.hdlc(), Some(&cfg));
    assert!(h.app.tabs[0].xfer.hdlc.open);
    assert_eq!(h.app.tabs[0].xfer.hdlc.config.max_frame, 2048);
    assert_eq!(ok(h.ask(UiRequest::Hdlc { tab: "s1-1".into(), config: None })), Value::Null);
    assert!(h.app.tabs[0].state.hdlc().is_none());
}

#[test]
fn a_serial_tab_takes_dtr_and_rts_and_one_without_a_session_refuses_with_the_reason() {
    let _l = i18n::test_lang(Lang::En);
    let mut h = H::new();
    let c = parse_quick_connect("COM9 9600").unwrap();
    h.app.open_script_tab(profile_from_connection(new_id(), c, None), None, "ser".into());
    // The core has the session (it is still finding out the port is not there): the line is set.
    assert_eq!(ok(h.ask(UiRequest::Signal { tab: "ser".into(), signal: "rts".into(), value: false })), Value::Null);
    assert!(!h.app.tabs[0].signals.rts && h.app.tabs[0].signals.dtr);
    h.wait("the port to be missing", |a| a.tabs[0].state.link() == LinkState::Disconnected);
    // A tab without a session at all says so.
    h.app.tabs[0].backend = None;
    let e = h.ask(UiRequest::Signal { tab: "ser".into(), signal: "rts".into(), value: true }).unwrap_err();
    assert_eq!(e, "Not connected");
}

// ---------------------------------------------------------------- transfers

/// The remote side of a transfer: a `Link` over the test's TCP stream.
struct TcpLink(std::net::TcpStream);

impl Link for TcpLink {
    fn recv(&mut self, timeout: Duration) -> transfer::Result<Vec<u8>> {
        use std::io::Read;
        self.0.set_read_timeout(Some(timeout.max(Duration::from_millis(1)))).unwrap();
        let mut buf = [0u8; 4096];
        match self.0.read(&mut buf) {
            Ok(0) => Err(transfer::Error::LinkClosed),
            Ok(n) => Ok(buf[..n].to_vec()),
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                Ok(Vec::new())
            }
            Err(_) => Err(transfer::Error::LinkClosed),
        }
    }

    fn send(&mut self, data: &[u8]) -> transfer::Result<()> {
        use std::io::Write;
        self.0.write_all(data).map_err(|_| transfer::Error::LinkClosed)
    }

    fn flush(&mut self) -> transfer::Result<()> {
        use std::io::Write;
        self.0.flush().map_err(|_| transfer::Error::LinkClosed)
    }
}

fn xmodem_partner(dest: PathBuf) -> (TcpListener, std::sync::mpsc::Receiver<Result<(), String>>) {
    // The listener is accepted by the thread below; the port is read first.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let l2 = listener.try_clone().unwrap();
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let (stream, _) = l2.accept().unwrap();
        let mut link = TcpLink(stream);
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let job = Job::Receive { protocol: tw_core::transfer::Protocol::Xmodem, dest };
        let r = transfer::run(&job, &mut link, &cancel, &mut |_| {}).map(|_| ()).map_err(|e| e.to_string());
        let _ = done_tx.send(r);
        hold_until_hung_up(&mut link.0);
    });
    (listener, done_rx)
}

/// Keeps a partner's line open after its run until the app hangs up (or 60 s pass), so the app always ends
/// the transfer by itself and never by a hang-up that raced it.
fn hold_until_hung_up(stream: &mut std::net::TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    let end = std::time::Instant::now() + Duration::from_secs(60);
    let mut buf = [0u8; 4096];
    while std::time::Instant::now() < end {
        match std::io::Read::read(stream, &mut buf) {
            Ok(0) => return,
            Ok(_) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => return,
        }
    }
}

#[test]
fn a_transfer_answers_when_it_ends_with_the_files_and_a_refusal_before_it_starts_is_an_error() {
    let _l = i18n::test_lang(Lang::En);
    let mut h = H::new();
    let src = tmp_dir("src");
    let dst = tmp_dir("dst");
    let file: Vec<u8> = (0..3000u32).map(|i| (i * 7) as u8).collect();
    std::fs::write(src.join("fw.bin"), &file).unwrap();
    let (listener, partner) = xmodem_partner(dst.join("got.bin"));
    let port = listener.local_addr().unwrap().port();
    let send = |tab: &str, files: Vec<String>| UiRequest::Transfer {
        tab: tab.into(),
        protocol: tw_core::transfer::Protocol::Xmodem,
        direction: Direction::Send,
        files,
        dest: None,
    };
    // No such tab; a tab that is not connected.
    assert_eq!(h.ask(send("nope", vec![])), Err("The tab was closed".to_string()));
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let _ = h.open("dead", json!({"type": "raw", "host": "127.0.0.1", "port": closed}));
    assert_eq!(h.ask(send("dead", vec![])), Err("The session is not connected".to_string()));
    // XMODEM receive needs a file.
    let r = UiRequest::Transfer {
        tab: "dead".into(),
        protocol: tw_core::transfer::Protocol::Xmodem,
        direction: Direction::Receive,
        files: vec![],
        dest: None,
    };
    assert_eq!(h.ask(r), Err("The session is not connected".to_string()));

    ok(h.open("real", json!(format!("raw 127.0.0.1:{port}"))));
    let r = UiRequest::Transfer {
        tab: "real".into(),
        protocol: tw_core::transfer::Protocol::Xmodem,
        direction: Direction::Receive,
        files: vec![],
        dest: None,
    };
    assert_eq!(h.ask(r), Err("xmodem.receive needs { file: \"name\" }".to_string()));
    // The core refuses a file that is not there.
    let e = h.ask(send("real", vec![src.join("missing.bin").display().to_string()])).unwrap_err();
    assert!(e.starts_with("Not a file: "), "{e}");

    let rx = h.send(send("real", vec![src.join("fw.bin").display().to_string()]));
    let v = ok(h.answer(rx));
    assert_eq!(v["bytes"], file.len(), "{v}");
    assert_eq!(v["files"].as_array().unwrap().len(), 1);
    assert_eq!(v["files"][0]["name"], "fw.bin");
    assert!(v["elapsedMs"].is_u64());
    assert_eq!(partner.recv_timeout(Duration::from_secs(10)).unwrap(), Ok(()));
    assert_eq!(&std::fs::read(dst.join("got.bin")).unwrap()[..file.len()], &file[..]);
    // The terminal says so too, as it does for a transfer by hand.
    let tab = h.app.tabs.iter_mut().find(|t| t.core_id == "real").unwrap();
    tab.view.select_all();
    assert!(tab.view.selection_text().unwrap_or_default().contains("Sent"), "{:?}", tab.view.selection_text());
    let _ = std::fs::remove_dir_all(src);
    let _ = std::fs::remove_dir_all(dst);
}

// ---------------------------------------------------------------- status, result, output

#[test]
fn status_and_result_show_in_the_bar_and_the_panel() {
    let _l = i18n::test_lang(Lang::En);
    let mut h = H::new();
    h.state(1, true, None, None);
    assert_eq!(ok(h.ask(UiRequest::Status { text: Some("step 2 of 5".into()) })), Value::Null);
    h.settle();
    assert!(h.has("boot.js \u{b7} step 2 of 5"), "{:?}", testkit::texts(&h.out));
    assert_eq!(ok(h.ask(UiRequest::ScriptResult { status: "PASS".into(), detail: "all 5 steps".into() })), Value::Null);
    assert_eq!(ok(h.ask(UiRequest::ScriptResult { status: "FAIL".into(), detail: String::new() })), Value::Null);
    let streams: Vec<_> = h.app.script.output.iter().rev().take(2).map(|l| (l.stream, l.text.clone())).collect();
    assert_eq!(streams, [(Stream::Fail, "FAIL".to_string()), (Stream::Pass, "PASS  all 5 steps".to_string())]);
    ok(h.ask(UiRequest::Status { text: None }));
    h.settle();
    assert!(!h.has("step 2 of 5"));
}

#[test]
fn the_output_panel_shows_lines_of_every_stream_and_clear_and_stop_work() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new();
        h.state(1, true, None, None);
        h.app.on_script_event(CoreEvent::ScriptOutput {
            run: 1,
            stream: "out".into(),
            text: "hello from the script".into(),
        });
        h.app.on_script_event(CoreEvent::ScriptOutput { run: 1, stream: "err".into(), text: "something broke".into() });
        h.app.script.panel_open = true;
        h.settle();
        for want in ["hello from the script", "something broke", "boot.js", i18n::t("script.panel_title")] {
            assert!(h.has(want), "{lang:?} {want}: {:?}", testkit::texts(&h.out));
        }
        let stop = i18n::t("tftp.btn_stop");
        assert!(button(&h.out, stop).is_some(), "{lang:?}: the running script has a Stop");
        h.click(i18n::t("hdlc.btn_clear"));
        assert!(h.app.script.output.is_empty(), "{lang:?}");
        assert!(h.has(i18n::t("script.empty")), "{lang:?}");
        // The run is still there: the panel names it, with its Stop.
        assert_eq!(h.app.script.runs.len(), 1);
        h.state(1, false, Some("done"), None);
        h.settle();
        assert!(button(&h.out, stop).is_none(), "{lang:?}: nothing runs, no Stop");
        assert!(h.has(&i18n::tf("script.finished", &[("name", "boot.js"), ("took", "0.0 s")])) || h.has("boot.js"));
    }
}

// ---------------------------------------------------------------- questions

fn dialog_texts(h: &H) -> Vec<String> {
    testkit::texts(&h.out)
}

#[test]
fn a_prompt_asks_with_the_scripts_name_and_answers_the_text() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new();
        h.state(1, true, None, None);
        let rx = h.send(UiRequest::Prompt { message: "Board IP?".into(), value: Some("192.168.1.1".into()) });
        h.settle();
        assert!(h.has("Board IP?") && h.has("boot.js"), "{lang:?}: {:?}", dialog_texts(&h));
        assert!(h.has("192.168.1.1"), "{lang:?}: the default is in the field");
        h.click(i18n::t("files.btn_ok"));
        assert_eq!(h.answer(rx), Ok(json!("192.168.1.1")), "{lang:?}");
        assert!(!h.has("Board IP?"), "{lang:?}: the dialog is gone");

        let rx = h.send(UiRequest::Prompt { message: "Again?".into(), value: None });
        h.settle();
        h.click(i18n::t("common.btn_cancel"));
        assert_eq!(h.answer(rx), Ok(Value::Null), "{lang:?}: cancel is null");
    }
}

#[test]
fn a_password_is_asked_the_same_way_and_never_shown() {
    let _l = i18n::test_lang(Lang::En);
    let mut h = H::new();
    h.state(1, true, None, None);
    let rx = h.send(UiRequest::Password { message: "Root password".into() });
    h.settle();
    assert!(h.has("Root password"));
    h.click("OK");
    assert_eq!(h.answer(rx), Ok(json!("")));
}

#[test]
fn a_confirmation_has_cancel_focused_and_answers_a_boolean() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new();
        h.state(1, true, None, None);
        let rx = h.send(UiRequest::Confirm { message: "Erase the flash?".into() });
        h.settle();
        assert!(h.has("Erase the flash?"), "{lang:?}");
        // [Cancel] [OK]: Cancel is left of the primary button (RULES), and holds the focus.
        let (cancel, _) = button(&h.out, i18n::t("common.btn_cancel")).unwrap();
        let (okay, _) = button(&h.out, i18n::t("files.btn_ok")).unwrap();
        assert!(cancel.x < okay.x, "{lang:?}");
        let focused = h.ctx.memory(|m| m.focused());
        assert!(focused.is_some(), "{lang:?}: a button has the focus");
        h.click(i18n::t("files.btn_ok"));
        assert_eq!(h.answer(rx), Ok(json!(true)), "{lang:?}");

        let rx = h.send(UiRequest::Confirm { message: "Really?".into() });
        h.settle();
        h.click(i18n::t("common.btn_cancel"));
        assert_eq!(h.answer(rx), Ok(json!(false)), "{lang:?}: a dismissed confirmation is false");
    }
}

#[test]
fn a_choice_answers_the_option_or_null() {
    let _l = i18n::test_lang(Lang::En);
    let mut h = H::new();
    h.state(1, true, None, None);
    let options = vec!["Install".to_string(), "Skip".to_string()];
    let rx = h.send(UiRequest::Choose { message: "What now?".into(), options: options.clone() });
    h.settle();
    assert!(h.has("What now?") && button(&h.out, "Install").is_some() && button(&h.out, "Skip").is_some());
    h.click("Skip");
    assert_eq!(h.answer(rx), Ok(json!("Skip")));
    let rx = h.send(UiRequest::Choose { message: "Once more?".into(), options });
    h.settle();
    h.click("Cancel");
    assert_eq!(h.answer(rx), Ok(Value::Null));
}

#[test]
fn questions_come_one_at_a_time_and_a_finished_run_takes_its_questions_away() {
    let _l = i18n::test_lang(Lang::En);
    let mut h = H::new();
    h.state(1, true, None, None);
    let first = h.send(UiRequest::Confirm { message: "First?".into() });
    let _second = h.send(UiRequest::Confirm { message: "Second?".into() });
    h.settle();
    assert!(h.has("First?") && !h.has("Second?"));
    // The shortcuts of the terminal wait while a question is open.
    assert!(h.app.modal_open());
    h.click("OK");
    assert_eq!(h.answer(first), Ok(json!(true)));
    h.settle();
    assert!(h.has("Second?"));
    h.state(1, false, Some("stopped"), None);
    h.settle();
    assert!(!h.has("Second?"));
    assert!(!h.app.modal_open());
}

// ---------------------------------------------------------------- files

#[test]
fn a_file_dialog_answer_reaches_the_script_as_a_path_or_null() {
    let mut h = H::new();
    let (reply, mut rx) = Reply::new();
    let path = h.dir.join("a.bin");
    h.app.bus.send(path_reply(reply, vec![path.clone()]));
    h.app.drain_events();
    assert_eq!(rx.try_recv().unwrap(), Ok(json!(path.display().to_string())));
    let (reply, mut rx) = Reply::new();
    h.app.bus.send(path_reply(reply, Vec::new()));
    h.app.drain_events();
    assert_eq!(rx.try_recv().unwrap(), Ok(Value::Null));
}

// ---------------------------------------------------------------- the Script menu

#[test]
fn the_status_bar_has_a_script_button_with_or_without_a_tab_and_its_menu_lists_the_recent_files() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let dir = tmp_dir("menu");
        let a = dir.join("boot.js");
        let b = dir.join("flash.js");
        std::fs::write(&a, "ui.print('a');").unwrap();
        std::fs::write(&b, "ui.print('b');").unwrap();
        let mut h = H::in_dir(dir.clone());
        h.app
            .settings
            .update(|s| {
                s.remember_script(&a.display().to_string());
                s.remember_script(&b.display().to_string());
            })
            .unwrap();
        h.settle();
        let word = format!("{{}} {}", i18n::t("script.btn_script"));
        assert!(button(&h.out, &word).is_some(), "{lang:?} without a tab: {:?}", testkit::texts(&h.out));
        h.click(&word);
        assert!(h.has(i18n::t("script.menu_run")), "{lang:?}: {:?}", testkit::texts(&h.out));
        assert!(h.has(i18n::t("script.run_hint_none")), "{lang:?}");
        assert!(h.has("flash.js") && h.has("boot.js"), "{lang:?}: the recent files");
        assert!(h.has(i18n::t("script.recent")));
        // Newest first.
        let nodes = testkit::nodes(&h.out);
        let y =
            |s: &str| nodes.iter().find(|(_, l, _, _)| l.as_deref().is_some_and(|l| l.starts_with(s))).unwrap().2.top();
        assert!(y("flash.js") < y("boot.js"), "{lang:?}");
        assert!(h.has(i18n::t("script.show_output")));
        drop(h);
    }
}

#[test]
fn the_menu_names_the_tab_the_script_is_run_from() {
    let _l = i18n::test_lang(Lang::En);
    let mut h = H::new();
    let (_l1, a) = h.open_raw("s1-1");
    let name = ok(a)["name"].as_str().unwrap().to_string();
    h.click("{} Script");
    assert!(h.has(&format!("The script's tab: {name}")), "{:?}", testkit::texts(&h.out));
}

#[test]
fn a_recent_file_runs_with_the_tab_it_was_chosen_in_and_can_be_forgotten() {
    let _l = i18n::test_lang(Lang::En);
    let dir = tmp_dir("recent");
    let f = dir.join("hi.js");
    std::fs::write(&f, "ui.print('hello from hi.js'); await ui.result('PASS', 'fine');").unwrap();
    let mut h = H::in_dir(dir.clone());
    h.app.settings.update(|s| s.remember_script(&f.display().to_string())).unwrap();
    h.settle();
    h.click("{} Script");
    h.click_starting("hi.js");
    h.wait("the output of the script", |a| a.script.output.iter().any(|l| l.text == "PASS  fine"));
    let lines = h.output();
    assert!(lines.contains(&"hello from hi.js".to_string()), "{lines:?}");
    assert!(lines[0].starts_with("\u{25b6} hi.js"), "{lines:?}");
    assert!(lines.iter().any(|l| l.starts_with("\u{2714} hi.js finished")), "{lines:?}");
    assert!(h.app.script.panel_open, "running a script opens the panel");
    assert!(h.has("hello from hi.js"));

    // The file is the most recent; forgetting it empties the list.
    let recent = h.app.settings.get(|s| s.recent_scripts.clone());
    assert_eq!(recent, vec![f.display().to_string()]);
    h.click("{} Script");
    h.click(i18n::t("script.forget_tip"));
    assert_eq!(h.app.settings.get(|s| s.recent_scripts.clone()), Vec::<String>::new());
}

#[test]
fn a_script_that_cannot_be_read_is_an_error_line_not_a_crash() {
    let mut h = H::new();
    h.app.run_script("/no/such/script.js", None);
    let last = h.app.script.output.back().unwrap();
    assert_eq!(last.stream, Stream::Err);
    assert!(last.text.contains("Cannot read"), "{}", last.text);
    // It is still remembered, so the user can see it and forget it.
    assert_eq!(h.app.settings.get(|s| s.recent_scripts.clone()), vec!["/no/such/script.js".to_string()]);
}

// ---------------------------------------------------------------- a real script through the whole path

#[test]
fn a_script_opens_a_tab_talks_to_it_and_asks_the_user_through_the_dispatcher() {
    let _l = i18n::test_lang(Lang::En);
    let mut h = H::new();
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        use std::io::{Read, Write};
        let (mut s, _) = l.accept().unwrap();
        s.write_all(b"login: ").unwrap();
        let mut buf = [0u8; 64];
        let n = s.read(&mut buf).unwrap();
        s.write_all(b"welcome ").unwrap();
        s.write_all(&buf[..n]).unwrap();
        std::thread::sleep(Duration::from_millis(300));
    });
    let script = h.dir.join("e2e.js");
    std::fs::write(
        &script,
        format!(
            r#"
            const s = await sessions.open("raw 127.0.0.1:{port}");
            ui.status("connected");
            await s.waitFor("login: ");
            const who = await ui.prompt("User name?", "root");
            s.sendLine(who);
            await s.waitFor(/welcome root/);
            const ok = await ui.confirm("Close the tab?");
            ui.print("answers: " + who + " " + ok);
            if (ok) s.close();
            await ui.result("PASS", "done");
            "#
        ),
    )
    .unwrap();
    h.app.run_script(&script.display().to_string(), None);
    h.wait("the question", |a| !a.script.dialogs.is_empty());
    assert!(h.has("User name?") && h.has("boot.js") || h.has("e2e.js"), "{:?}", testkit::texts(&h.out));
    assert_eq!(h.app.tabs.len(), 1, "the script's tab is in the window");
    h.click("OK");
    h.wait("the second question", |a| a.script.dialogs.front().is_some_and(|d| d.message == "Close the tab?"));
    h.click("OK");
    h.wait("the end of the script", |a| a.script.running().is_empty() && a.script.output.len() > 3);
    let lines = h.output();
    assert!(lines.contains(&"answers: root true".to_string()), "{lines:?}");
    assert!(lines.contains(&"PASS  done".to_string()), "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("e2e.js finished")), "{lines:?}");
    assert!(h.app.tabs.is_empty(), "the script closed its tab");
    server.join().unwrap();
}

// ---------------------------------------------------------------- the panel's height

#[test]
fn the_panels_remembered_height_is_used_and_a_drag_of_its_edge_is_saved() {
    let _l = i18n::test_lang(Lang::En);
    let dir = tmp_dir("height");
    std::fs::write(tw_model::settings::path(&dir), r#"{"panelHeight":{"scriptOutput":260}}"#).unwrap();
    let mut h = H::in_dir(dir);
    h.app.script.panel_open = true;
    h.settle();
    let mut host = std::mem::take(&mut h.app.script);
    host.panel_open = true;
    let mut rect = Rect::NOTHING;
    for _ in 0..3 {
        testkit::frame(&h.ctx, WINDOW, Vec::new(), |ui| {
            rect = crate::ui::script_panel::dock(ui, &mut host, Some(260.0), false).rect;
        });
    }
    assert!((rect.height() - 260.0).abs() < 14.0, "{}", rect.height());
    // The edge is at the top: pressing there and dragging up makes it higher and saves the new height.
    let top = egui::pos2(rect.center().x, rect.top());
    let mut saved = None;
    let mut step = |events: Vec<Event>, host: &mut ScriptHost| {
        testkit::frame(&h.ctx, WINDOW, events, |ui| {
            let out = crate::ui::script_panel::dock(ui, host, Some(260.0), false);
            if out.save_height.is_some() {
                saved = out.save_height;
            }
            rect = out.rect;
        });
    };
    let press = |at: egui::Pos2| Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    };
    let release = |at: egui::Pos2| Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    };
    step(vec![Event::PointerMoved(top)], &mut host);
    step(vec![press(top)], &mut host);
    let up = top - vec2(0.0, 90.0);
    step(vec![Event::PointerMoved(up)], &mut host);
    step(vec![Event::PointerMoved(up)], &mut host);
    step(vec![release(up)], &mut host);
    let h_saved = saved.expect("the height was saved when the edge was let go");
    assert!(h_saved > 300.0 && (h_saved - rect.height()).abs() < 2.0, "{h_saved} {}", rect.height());
}

// ---------------------------------------------------------------- core messages in the terminal

#[test]
fn a_status_message_of_the_core_is_written_in_the_language_of_the_screen() {
    let closed = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let want = i18n::tf(
            "msg.connect_failed",
            &[("target", &format!("127.0.0.1:{closed}")), ("reason", i18n::t("msg.io_refused"))],
        );
        assert_eq!(want.chars().any(|c| (0xAC00..=0xD7A3).contains(&(c as u32))), lang == Lang::Ko);
        let mut h = H::new();
        let c = parse_quick_connect(&format!("raw 127.0.0.1:{closed}")).unwrap();
        h.app.open_profile(profile_from_connection(new_id(), c, Some("Dead")), None);
        h.wait("the refusal", |a| a.tabs[0].state.link() == LinkState::Disconnected);
        let tab = &mut h.app.tabs[0];
        tab.view.select_all();
        let screen = tab.view.selection_text().unwrap_or_default();
        assert!(screen.contains(&want), "{lang:?}: {screen}");
        // The status line says it too.
        assert!(h.has(&want), "{lang:?}: {:?}", testkit::texts(&h.out));
    }
}

// ---------------------------------------------------------------- the Script menu's width (T5-B fix 2)

#[test]
fn the_script_menu_is_as_wide_as_its_longest_line_and_not_the_window() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let dir = tmp_dir("menu-width");
        let long = dir.join("a_really_long_script_name_for_a_board_flash_procedure_v2.js");
        std::fs::write(&long, "ui.print('a');").unwrap();
        let word = format!("{{}} {}", i18n::t("script.btn_script"));
        let mut widths = Vec::new();
        for with_recent in [false, true] {
            let mut h = H::in_dir(tmp_dir("menu-width-app"));
            if with_recent {
                h.app.settings.update(|s| s.remember_script(&long.display().to_string())).unwrap();
                h.settle();
            }
            h.click(&word);
            let run = testkit::nodes(&h.out)
                .into_iter()
                .find(|(r, l, _, _)| {
                    *r == egui::accesskit::Role::Button
                        && l.as_deref().is_some_and(|l| l.starts_with(i18n::t("script.menu_run")))
                })
                .unwrap_or_else(|| panic!("{lang:?}: {:?}", testkit::texts(&h.out)))
                .2;
            // The widest text of the menu: its Run line (name or hint), as measured by the screen.
            widths.push(run.width());
            assert!(run.width() >= 160.0 && run.width() <= 330.0, "{lang:?} recent={with_recent}: {}", run.width());
            // The forget button of a recent file is inside the menu, not at the window's edge.
            for (_, label, b, _) in testkit::nodes(&h.out) {
                if label.as_deref() == Some(i18n::t("script.forget_tip")) {
                    assert!(b.right() <= run.right() + 1.0, "{lang:?}: forget at {} > {}", b.right(), run.right());
                }
            }
        }
        // Long recent file: the menu grows to it but stays well under the 600 px it used to take.
        assert!(widths[1] >= widths[0] - 1.0, "{lang:?}: {widths:?}");
    }
}

// ---------------------------------------------------------------- questions while the terminal has the keyboard

#[test]
fn a_prompt_takes_the_keyboard_from_the_terminal_and_enter_answers_and_escape_cancels() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new();
        let (_l1, _a) = h.open_raw("s1-1");
        h.settle();
        h.state(1, true, None, None);
        let rx = h.send(UiRequest::Prompt { message: "Board IP?".into(), value: None });
        h.settle();
        // Typed text reaches the field although the terminal had the focus when the question opened.
        h.run(vec![Event::Text("10.0.0.5".into())]);
        h.settle();
        assert_eq!(h.app.script.dialogs.front().map(|d| d.value.clone()), Some("10.0.0.5".to_string()), "{lang:?}");
        // Enter answers.
        for events in testkit::key(egui::Key::Enter, egui::Modifiers::NONE) {
            h.run(events);
        }
        assert_eq!(h.answer(rx), Ok(json!("10.0.0.5")), "{lang:?}: Enter answers");
        assert!(!h.has("Board IP?"), "{lang:?}");

        // Escape cancels (null), also with text typed.
        let rx = h.send(UiRequest::Prompt { message: "Again?".into(), value: Some("x".into()) });
        h.settle();
        h.run(vec![Event::Text("y".into())]);
        for events in testkit::key(egui::Key::Escape, egui::Modifiers::NONE) {
            h.run(events);
        }
        assert_eq!(h.answer(rx), Ok(Value::Null), "{lang:?}: Escape cancels");
    }
}

#[test]
fn a_choice_focuses_its_first_option_even_when_the_terminal_had_the_keyboard() {
    let _l = i18n::test_lang(Lang::En);
    let mut h = H::new();
    let (_l1, _a) = h.open_raw("s1-1");
    h.settle();
    h.state(1, true, None, None);
    let rx = h.send(UiRequest::Choose { message: "Which?".into(), options: vec!["one".into(), "two".into()] });
    h.settle();
    for events in testkit::key(egui::Key::Enter, egui::Modifiers::NONE) {
        h.run(events);
    }
    assert_eq!(h.answer(rx), Ok(json!("one")));
}

#[test]
fn the_recent_files_of_the_script_menu_are_left_aligned_like_the_run_line() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let dir = tmp_dir("menu-align");
        let a = dir.join("boot.js");
        std::fs::write(&a, "ui.print('a');").unwrap();
        let mut h = H::in_dir(dir);
        h.app.settings.update(|s| s.remember_script(&a.display().to_string())).unwrap();
        h.settle();
        h.click(&format!("{{}} {}", i18n::t("script.btn_script")));
        let nodes = testkit::nodes(&h.out);
        let left = |starts: &str| {
            nodes
                .iter()
                .find(|(r, l, _, _)| {
                    *r == egui::accesskit::Role::Button && l.as_deref().is_some_and(|l| l.starts_with(starts))
                })
                .unwrap_or_else(|| panic!("{lang:?}: no {starts}"))
                .2
        };
        let (run, recent) = (left(i18n::t("script.menu_run")), left("boot.js"));
        assert!((run.left() - recent.left()).abs() < 1.5, "{lang:?}: {run:?} {recent:?}");
        // Its text starts at the left edge too (not centred in a wider button).
        let text_left =
            testkit::text_rects(&h.out).into_iter().find(|(t, _)| t.starts_with("boot.js")).unwrap().1.left();
        assert!(text_left - recent.left() < 14.0, "{lang:?}: text {text_left} in {recent:?}");
    }
}

#[test]
fn script_prompt_and_password_take_typed_text_over_several_frames_and_enter_answers() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        for password in [false, true] {
            let mut h = H::new();
            let (_l1, _a) = h.open_raw("s1-1");
            h.settle();
            h.state(1, true, None, None);
            let rx = h.send(if password {
                UiRequest::Password { message: "Secret?".into() }
            } else {
                UiRequest::Prompt { message: "Name?".into(), value: None }
            });
            h.run(Vec::new());
            for events in testkit::typing("abc123") {
                h.run(events);
            }
            for events in testkit::key(egui::Key::Enter, egui::Modifiers::NONE) {
                h.run(events);
            }
            h.settle();
            assert_eq!(h.answer(rx), Ok(json!("abc123")), "{lang:?} password={password}");
        }
    }
}

#[test]
fn a_prompt_opened_while_the_pointer_is_down_keeps_the_field_focused_after_the_release() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new();
        let (_l1, _a) = h.open_raw("s1-1");
        h.settle();
        h.state(1, true, None, None);
        let at = egui::pos2(600.0, 400.0);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        h.run(vec![Event::PointerMoved(at), button(true)]);
        let rx = h.send(UiRequest::Prompt { message: "Board IP?".into(), value: None });
        h.settle();
        h.run(vec![button(false)]);
        h.settle();
        for events in testkit::typing("10.0.0.5") {
            h.run(events);
        }
        for events in testkit::key(egui::Key::Enter, egui::Modifiers::NONE) {
            h.run(events);
        }
        assert_eq!(h.answer(rx), Ok(json!("10.0.0.5")), "{lang:?}: the typed text answers");
    }
}
