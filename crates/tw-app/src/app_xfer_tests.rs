//! Screen and end-to-end tests of file transfer and HDLC in the whole window. No real serial port and no
//! real file dialog: the connections are raw TCP to a listener of the test on 127.0.0.1, which plays the
//! remote side (an XMODEM, YMODEM or ZMODEM sender or receiver of `tw_core::transfer`, or a device speaking
//! HDLC frames). What a file dialog would answer is given to the app as its answer event.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use eframe::egui::{vec2, Context, Event, FullOutput, Vec2};
use tw_core::hdlc::{self, Decoder, HdlcConfig, Item};
use tw_core::session_state::{Input, SessionState};
use tw_core::transfer::{self, Job, Link, Protocol};
use tw_core::transport::LinkState;
use tw_model::profiles::{new_id, parse_quick_connect, profile_from_connection};
use tw_model::settings::HdlcFormat;

use super::*;
use crate::i18n::{self, Lang};
use crate::testkit::{self, button, has_text};

const WINDOW: Vec2 = vec2(1200.0, 760.0);

static NEXT: AtomicU32 = AtomicU32::new(0);

fn tmp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "tw-app-xfer-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

struct H {
    ctx: Context,
    app: App,
    size: Vec2,
    out: FullOutput,
    dir: PathBuf,
}

impl H {
    fn new() -> H {
        let dir = tmp_dir("app");
        let ctx = testkit::ctx();
        let app = App::new(&ctx, dir.clone());
        let mut h = H { ctx, app, size: WINDOW, out: FullOutput::default(), dir };
        h.settle();
        h
    }

    fn run(&mut self, events: Vec<Event>) {
        let app = &mut self.app;
        self.out = testkit::frame(&self.ctx, self.size, events, |ui| app.show(ui));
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

    /// Pumps frames until `cond` holds, at most `secs` seconds.
    fn wait_for(&mut self, secs: u64, what: &str, cond: impl Fn(&App) -> bool) {
        let start = Instant::now();
        while !cond(&self.app) {
            assert!(start.elapsed() < Duration::from_secs(secs), "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(20));
            self.run(Vec::new());
        }
        self.settle();
    }

    /// Pumps frames until the terminal shows `text`.
    fn wait_screen(&mut self, text: &str) {
        let start = Instant::now();
        while !self.screen().contains(text) {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "timed out waiting for {text:?} on the screen: {}",
                self.screen()
            );
            std::thread::sleep(Duration::from_millis(20));
            self.run(Vec::new());
        }
    }

    fn wait(&mut self, what: &str, cond: impl Fn(&App) -> bool) {
        self.wait_for(10, what, cond);
    }

    /// Opens a raw TCP tab to `port` and waits until it is connected.
    fn open_raw(&mut self, port: u16) {
        let c = parse_quick_connect(&format!("raw 127.0.0.1:{port}")).unwrap();
        self.app.open_profile(profile_from_connection(new_id(), c, Some("Remote")), None);
        self.wait("the connection", |a| a.tabs[0].state.link() == LinkState::Connected);
    }

    fn tab(&mut self) -> &mut Tab {
        &mut self.app.tabs[0]
    }

    /// Everything the terminal shows, as text.
    fn screen(&mut self) -> String {
        let tab = &mut self.app.tabs[0];
        tab.view.select_all();
        tab.view.selection_text().unwrap_or_default()
    }

    fn core(&self) -> tw_core::Core {
        self.app.core.clone()
    }
}

impl Drop for H {
    fn drop(&mut self) {
        self.app.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The remote side of a transfer: a `Link` over the test's TCP stream.
struct TcpLink(TcpStream);

impl Link for TcpLink {
    fn recv(&mut self, timeout: Duration) -> transfer::Result<Vec<u8>> {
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
        self.0.write_all(data).map_err(|_| transfer::Error::LinkClosed)
    }

    fn flush(&mut self) -> transfer::Result<()> {
        self.0.flush().map_err(|_| transfer::Error::LinkClosed)
    }
}

/// A listener that plays a transfer partner for the first connection: waits for `go`, then runs `job`.
/// The result of the partner's run comes back through the receiver.
fn partner(job: Job, wait_for_go: bool) -> (u16, Sender<()>, Receiver<Result<(), String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (go_tx, go_rx) = channel();
    let (done_tx, done_rx) = channel();
    std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        if wait_for_go {
            let _ = go_rx.recv();
        }
        let mut link = TcpLink(stream);
        let cancel = AtomicBool::new(false);
        let result = transfer::run(&job, &mut link, &cancel, &mut |_| {}).map(|_| ()).map_err(|e| e.to_string());
        let _ = done_tx.send(result);
        hold_until_hung_up(&mut link.0);
    });
    (port, go_tx, done_rx)
}

/// Keeps a partner's line open after its run until the app hangs up (or 60 s pass), so the app always ends
/// the transfer by itself and never by a hang-up that raced it.
fn hold_until_hung_up(stream: &mut TcpStream) {
    let _ = stream.set_read_timeout(Some(Duration::from_millis(200)));
    let end = Instant::now() + Duration::from_secs(60);
    let mut buf = [0u8; 4096];
    while Instant::now() < end {
        match stream.read(&mut buf) {
            Ok(0) => return,
            Ok(_) => {}
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => return,
        }
    }
}

fn bytes(n: usize, seed: u8) -> Vec<u8> {
    (0..n).map(|i| (i as u8).wrapping_mul(7).wrapping_add(seed)).collect()
}

fn write(dir: &Path, name: &str, data: &[u8]) -> PathBuf {
    let p = dir.join(name);
    std::fs::write(&p, data).unwrap();
    p
}

fn done(app: &App) -> bool {
    !app.tabs[0].transfer_active()
}

// ---------------------------------------------------------------- sending

#[test]
fn xmodem_ymodem_and_zmodem_send_to_a_partner_and_the_terminal_says_so() {
    let _l = i18n::test_lang(Lang::En);
    for (protocol, label) in [
        (Protocol::Xmodem, "XMODEM"),
        (Protocol::Xmodem1k, "XMODEM-1K"),
        (Protocol::Ymodem, "YMODEM"),
        (Protocol::Zmodem, "ZMODEM"),
    ] {
        let mut h = H::new();
        let src = tmp_dir("src");
        let dst = tmp_dir("dst");
        let file = bytes(2048, 3);
        let one = write(&src, "fw.bin", &file);
        let dest =
            if matches!(protocol, Protocol::Xmodem | Protocol::Xmodem1k) { dst.join("got.bin") } else { dst.clone() };
        let (port, go, result) = partner(Job::Receive { protocol, dest: dest.clone() }, true);
        h.open_raw(port);
        let uid = h.app.tabs[0].uid;
        h.app.begin_transfer(uid, protocol, Direction::Send, vec![one], None, false);
        h.settle();
        // While it runs: the panel is up with the protocol and Cancel, and the keyboard is held.
        assert!(h.tab().transfer_active(), "{label}");
        assert!(h.has(label) && h.has("Sending"), "{label}: {:?}", testkit::texts(&h.out));
        assert!(button(&h.out, "Cancel").is_some(), "{label}");
        // Until the core reports the start the tab holds the keys by its pending request; after it, the
        // session state does. Wait for the report so the state is the one asked here.
        h.wait("the start of the transfer", |app: &App| app.tabs[0].state.transfer_running());
        assert_eq!(h.tab().state.on_input("x", false), Input::Ignore, "{label}: keys are held during a transfer");
        assert!(!h.tab().can_transfer());
        go.send(()).unwrap();
        h.wait("the end of the transfer", done);
        assert_eq!(result.recv_timeout(Duration::from_secs(10)).unwrap(), Ok(()), "{label}");
        let got = if dest.is_dir() { dst.join("fw.bin") } else { dest };
        assert_eq!(std::fs::read(&got).unwrap(), file, "{label}");
        // The summary line is in the terminal, and the panel is gone.
        let screen = h.screen();
        assert!(screen.contains("Sent fw.bin") && screen.contains(label), "{label}: {screen}");
        assert!(!h.has("Sending"), "{label}");
        let _ = std::fs::remove_dir_all(src);
        let _ = std::fs::remove_dir_all(dst);
    }
}

#[test]
fn a_batch_of_files_is_sent_with_ymodem_and_zmodem_and_counted_in_the_summary() {
    let _l = i18n::test_lang(Lang::En);
    for protocol in [Protocol::Ymodem, Protocol::Zmodem] {
        let mut h = H::new();
        let src = tmp_dir("src");
        let dst = tmp_dir("dst");
        let (a, b) = (bytes(1500, 1), bytes(700, 2));
        let files = vec![write(&src, "a.bin", &a), write(&src, "b.bin", &b)];
        let (port, go, result) = partner(Job::Receive { protocol, dest: dst.clone() }, true);
        h.open_raw(port);
        let uid = h.app.tabs[0].uid;
        h.app.begin_transfer(uid, protocol, Direction::Send, files, None, false);
        go.send(()).unwrap();
        h.wait("the end of the transfer", done);
        assert_eq!(result.recv_timeout(Duration::from_secs(10)).unwrap(), Ok(()));
        assert_eq!(std::fs::read(dst.join("a.bin")).unwrap(), a);
        assert_eq!(std::fs::read(dst.join("b.bin")).unwrap(), b);
        assert!(h.screen().contains("Sent 2 files"), "{}", h.screen());
        let _ = std::fs::remove_dir_all(src);
        let _ = std::fs::remove_dir_all(dst);
    }
}

#[test]
fn xmodem_is_one_file_at_a_time_and_a_refusal_is_a_toast() {
    let _l = i18n::test_lang(Lang::En);
    let mut h = H::new();
    let src = tmp_dir("src");
    let files = vec![write(&src, "a.bin", b"a"), write(&src, "b.bin", b"b")];
    let (port, _go, _result) = partner(Job::Receive { protocol: Protocol::Xmodem, dest: src.join("x") }, true);
    h.open_raw(port);
    let uid = h.app.tabs[0].uid;
    h.app.begin_transfer(uid, Protocol::Xmodem, Direction::Send, files, None, false);
    h.settle();
    assert!(!h.tab().transfer_active(), "the core refused: nothing waits");
    assert!(!h.app.toasts.is_empty());
    assert!(h.has("Could not start the file transfer"), "{:?}", testkit::texts(&h.out));
    assert!(h.has("XMODEM sends one file at a time"));
    let _ = std::fs::remove_dir_all(src);
}

// ---------------------------------------------------------------- receiving, waiting, cancelling

#[test]
fn a_receive_waits_for_the_sender_shows_its_panel_and_cancel_ends_it_with_a_summary() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new();
        // The partner connects and says nothing: the receive waits.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (release, released) = channel::<()>();
        let keep = std::thread::spawn(move || {
            let (s, _) = listener.accept().unwrap();
            let _ = released.recv(); // the line stays open until the test has seen the cancel
            drop(s);
        });
        h.open_raw(port);
        let uid = h.app.tabs[0].uid;
        let dest = h.dir.clone();
        h.app.begin_transfer(uid, Protocol::Ymodem, Direction::Receive, Vec::new(), Some(dest), false);
        h.settle();
        assert!(h.tab().transfer_active());
        assert!(h.has(i18n::t("transfer.waiting_sender")), "{lang:?}: {:?}", testkit::texts(&h.out));
        assert!(h.has(i18n::t("transfer.receiving")), "{lang:?}");
        let cancel = i18n::t("common.btn_cancel");
        h.click(cancel);
        h.wait("the cancel", done);
        let screen = h.screen();
        let want = i18n::msg(&tw_core::Msg::new("msg.transfer_cancelled_after").with("size", "0 B"));
        assert!(screen.contains(&want), "{lang:?}: {screen}");
        assert!(!h.has(i18n::t("transfer.waiting_sender")));
        release.send(()).unwrap();
        keep.join().unwrap();
    }
}

#[test]
fn the_transfer_menu_is_held_until_connected_and_while_a_transfer_runs() {
    let _l = i18n::test_lang(Lang::En);
    let mut h = H::new();
    // A tab that cannot connect: the menu is there and disabled.
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let c = parse_quick_connect(&format!("raw 127.0.0.1:{closed}")).unwrap();
    h.app.open_profile(profile_from_connection(new_id(), c, None), None);
    h.settle();
    h.wait("a refused connection", |a| a.tabs[0].state.link() == LinkState::Disconnected);
    assert!(button(&h.out, "Transfer").is_some_and(|(_, off)| off), "{:?}", testkit::texts(&h.out));
    assert!(!h.tab().can_transfer());
    // Connected: it is enabled; a running transfer holds it again.
    h.app.close_tab(0);
    let (port, _go, _r) = partner(Job::Receive { protocol: Protocol::Zmodem, dest: h.dir.clone() }, true);
    h.open_raw(port);
    assert!(button(&h.out, "Transfer").is_some_and(|(_, off)| !off));
    assert!(h.tab().can_transfer());
    let uid = h.app.tabs[0].uid;
    let src = write(&h.dir, "f.bin", &bytes(4096, 9));
    h.app.begin_transfer(uid, Protocol::Zmodem, Direction::Send, vec![src], None, false);
    h.settle();
    assert!(button(&h.out, "Transfer").is_some_and(|(_, off)| off), "held while a transfer runs");
    assert!(!h.tab().can_transfer());
    let cancel = "Cancel";
    h.click(cancel);
    h.wait("the cancel", done);
}

#[test]
fn xmodem_receives_from_a_partner_into_the_file_that_was_chosen() {
    let _l = i18n::test_lang(Lang::En);
    let mut h = H::new();
    let src = tmp_dir("src");
    let file = bytes(1024, 5);
    let one = write(&src, "boot.bin", &file);
    let (port, _go, result) =
        partner(Job::Send { protocol: Protocol::Xmodem, files: vec![one], remote_ready: false }, false);
    h.open_raw(port);
    let uid = h.app.tabs[0].uid;
    let dest = h.dir.join("in.bin");
    h.app.begin_transfer(uid, Protocol::Xmodem, Direction::Receive, Vec::new(), Some(dest.clone()), false);
    h.wait("the end of the transfer", done);
    assert_eq!(result.recv_timeout(Duration::from_secs(10)).unwrap(), Ok(()));
    assert_eq!(std::fs::read(&dest).unwrap(), file);
    let screen = h.screen();
    assert!(
        screen.contains("Received") && screen.contains("XMODEM") && screen.contains(&dest.display().to_string()),
        "{screen}"
    );
    let _ = std::fs::remove_dir_all(src);
}

#[test]
fn the_receive_folder_is_remembered_in_settings_json() {
    let mut h = H::new();
    let (port, _go, _r) = partner(Job::Receive { protocol: Protocol::Zmodem, dest: h.dir.clone() }, true);
    h.open_raw(port);
    let uid = h.app.tabs[0].uid;
    let dir = tmp_dir("rx");
    // The answer of the folder dialog of Receive > ZMODEM.
    h.app.on_xfer_pick(Pick::ReceiveDir { uid, protocol: Protocol::Zmodem }, vec![dir.clone()]);
    h.settle();
    assert_eq!(xfer::download_dir(&h.core()), dir.display().to_string());
    assert!(h.tab().transfer_active() || h.tab().state.transfer().is_some() || h.tab().xfer.pending.is_some());
    h.click("Cancel");
    h.wait("the cancel", done);
    // A cancelled dialog changes nothing and starts nothing.
    let other = tmp_dir("rx2");
    h.app.on_xfer_pick(Pick::ReceiveDir { uid, protocol: Protocol::Zmodem }, Vec::new());
    h.settle();
    assert!(!h.tab().transfer_active());
    assert_eq!(xfer::download_dir(&h.core()), dir.display().to_string());
    let _ = std::fs::remove_dir_all(other);
}

// ---------------------------------------------------------------- ZMODEM auto-start

/// The remote side runs `sz`: it greets with ZRQINIT (and `rz` typed first, as `Job::Send` does).
fn sz_partner(file: &Path) -> (u16, Receiver<Result<(), String>>) {
    let (port, _go, result) =
        partner(Job::Send { protocol: Protocol::Zmodem, files: vec![file.to_path_buf()], remote_ready: false }, false);
    (port, result)
}

#[test]
fn a_zmodem_send_from_the_remote_side_asks_and_receive_takes_the_files() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new();
        let src = tmp_dir("src");
        let dst = tmp_dir("dst");
        let file = bytes(3000, 8);
        let one = write(&src, "log.txt", &file);
        let (port, result) = sz_partner(&one);
        h.open_raw(port);
        h.wait("the ZMODEM request", |a| a.tabs[0].state.zmodem_request().is_some());
        assert_eq!(h.tab().state.zmodem_request(), Some(true));
        // The question: title, text, the folder (the default one at first), Decline and Receive.
        for key in ["zmodem.title_receive", "zmodem.text_receive", "zmodem.save_to", "zmodem.hint_keep"] {
            assert!(h.has(i18n::t(key)), "{lang:?} {key}: {:?}", testkit::texts(&h.out));
        }
        assert!(
            button(&h.out, i18n::t("zmodem.btn_decline")).is_some()
                && button(&h.out, i18n::t("zmodem.btn_receive")).is_some()
        );
        assert!(h.app.tabs[0].needs_attention(), "the tab is marked while it asks");
        // The folder button's answer is shown, and remembered at once.
        let uid = h.app.tabs[0].uid;
        h.app.on_xfer_pick(Pick::ZmodemFolder { uid }, vec![dst.clone()]);
        h.settle();
        assert!(h.has(&dst.display().to_string()), "{lang:?}: {:?}", testkit::texts(&h.out));
        h.click(i18n::t("zmodem.btn_receive"));
        h.wait("the end of the transfer", done);
        assert_eq!(result.recv_timeout(Duration::from_secs(10)).unwrap(), Ok(()));
        assert_eq!(std::fs::read(dst.join("log.txt")).unwrap(), file, "{lang:?}");
        assert!(h.tab().state.zmodem_request().is_none() && !h.has(i18n::t("zmodem.title_receive")));
        let want = i18n::msg(
            &tw_core::Msg::new("msg.transfer_received")
                .with("what", tw_core::Msg::text("log.txt"))
                .with("size", "2.9 KB")
                .with("time", "0 s")
                .with("protocol", "ZMODEM"),
        );
        let screen = h.screen();
        // The time is the run's own: compare the parts around it.
        assert!(
            screen.contains("log.txt") && screen.contains("ZMODEM") && screen.contains("2.9 KB"),
            "{lang:?}: {want} / {screen}"
        );
        assert_eq!(xfer::download_dir(&h.core()), dst.display().to_string());
        let _ = std::fs::remove_dir_all(src);
        let _ = std::fs::remove_dir_all(dst);
    }
}

#[test]
fn declining_a_zmodem_request_cancels_the_remote_side_and_keeps_the_chosen_folder() {
    let _l = i18n::test_lang(Lang::En);
    let mut h = H::new();
    let src = tmp_dir("src");
    let dst = tmp_dir("dst");
    let one = write(&src, "log.txt", &bytes(500, 1));
    let (port, result) = sz_partner(&one);
    h.open_raw(port);
    h.wait("the ZMODEM request", |a| a.tabs[0].state.zmodem_request().is_some());
    let uid = h.app.tabs[0].uid;
    h.app.on_xfer_pick(Pick::ZmodemFolder { uid }, vec![dst.clone()]);
    h.settle();
    h.click("Decline");
    assert!(h.tab().state.zmodem_request().is_none());
    assert!(!h.has("Receive files"), "the dialog is gone");
    assert!(!h.tab().transfer_active(), "declining starts nothing");
    // The remote `sz` heard the cancel sequence and stopped.
    let r = result.recv_timeout(Duration::from_secs(10)).unwrap();
    assert!(r.is_err(), "{r:?}");
    // The folder chosen in the dialog is remembered although the request was declined.
    assert_eq!(xfer::download_dir(&h.core()), dst.display().to_string());
    let _ = std::fs::remove_dir_all(src);
    let _ = std::fs::remove_dir_all(dst);
}

#[test]
fn a_zmodem_receive_request_asks_for_files_and_sends_them_without_typing_rz() {
    let _l = i18n::test_lang(Lang::En);
    let mut h = H::new();
    let src = tmp_dir("src");
    let dst = tmp_dir("dst");
    let file = bytes(2500, 4);
    let one = write(&src, "up.bin", &file);
    // The remote side runs `rz`: it greets with ZRINIT.
    let (port, _go, result) = partner(Job::Receive { protocol: Protocol::Zmodem, dest: dst.clone() }, false);
    h.open_raw(port);
    h.wait("the ZMODEM request", |a| a.tabs[0].state.zmodem_request().is_some());
    assert_eq!(h.tab().state.zmodem_request(), Some(false));
    assert!(h.has("Send files") && h.has("Choose files…"), "{:?}", testkit::texts(&h.out));
    assert!(!h.has("Save to"), "no folder to choose when sending");
    // What the file dialog answers: the files; the transfer starts with the remote side ready.
    let uid = h.app.tabs[0].uid;
    h.app.on_xfer_pick(Pick::ZmodemFiles { uid }, vec![one]);
    h.wait("the end of the transfer", done);
    assert_eq!(result.recv_timeout(Duration::from_secs(10)).unwrap(), Ok(()));
    assert_eq!(std::fs::read(dst.join("up.bin")).unwrap(), file);
    assert!(h.screen().contains("Sent up.bin"));
    let _ = std::fs::remove_dir_all(src);
    let _ = std::fs::remove_dir_all(dst);
}

#[test]
fn closing_the_file_dialog_of_a_zmodem_send_request_declines_it() {
    let _l = i18n::test_lang(Lang::En);
    let mut h = H::new();
    let dst = tmp_dir("dst");
    let (port, _go, result) = partner(Job::Receive { protocol: Protocol::Zmodem, dest: dst.clone() }, false);
    h.open_raw(port);
    h.wait("the ZMODEM request", |a| a.tabs[0].state.zmodem_request().is_some());
    let uid = h.app.tabs[0].uid;
    h.app.on_xfer_pick(Pick::ZmodemFiles { uid }, Vec::new());
    h.settle();
    assert!(h.tab().state.zmodem_request().is_none() && !h.tab().transfer_active());
    assert!(result.recv_timeout(Duration::from_secs(10)).unwrap().is_err(), "the receiver was told to stop");
    let _ = std::fs::remove_dir_all(dst);
}

// ---------------------------------------------------------------- HDLC

/// A device speaking HDLC frames (FCS-16, the panel's default): it writes `frames` and reads what the app sends.
struct Device {
    port: u16,
    to_app: Sender<Vec<u8>>,
    from_app: Receiver<hdlc::Frame>,
}

fn device() -> Device {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (to_app, write_rx) = channel::<Vec<u8>>();
    let (frame_tx, from_app) = channel();
    std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let mut reader = s.try_clone().unwrap();
        std::thread::spawn(move || {
            let mut dec = Decoder::new(HdlcConfig::default());
            let mut buf = [0u8; 4096];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                for item in dec.feed(&buf[..n]) {
                    if let Item::Frame(f) = item {
                        let _ = frame_tx.send(f);
                    }
                }
            }
        });
        while let Ok(data) = write_rx.recv() {
            if s.write_all(&data).is_err() {
                break;
            }
        }
    });
    Device { port, to_app, from_app }
}

fn encoded(payload: &[u8]) -> Vec<u8> {
    hdlc::encode(&HdlcConfig::default(), payload)
}

#[test]
fn hdlc_frames_arrive_in_the_table_and_a_typed_frame_goes_out_in_both_languages() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new();
        let dev = device();
        h.open_raw(dev.port);
        // The status bar's HDLC button opens the panel; the panel's switch turns HDLC on (the app's action).
        h.click("HDLC");
        assert!(h.tab().xfer.hdlc.open && h.has(i18n::t("hdlc.title")), "{lang:?}: {:?}", testkit::texts(&h.out));
        assert!(h.has(i18n::t("hdlc.off_note")));
        h.app.apply_hdlc(vec![crate::ui::hdlc_panel::HdlcAction::Enable(true)], None);
        h.settle();
        assert!(h.tab().state.hdlc().is_some());
        assert!(!h.has(i18n::t("hdlc.off_note")), "{lang:?}");
        // A good frame, text between frames, and a frame with a wrong FCS.
        let mut bad = encoded(&[0xF0, 0xF1, 0xF2]);
        let at = bad.len() - 2;
        bad[at] ^= 0x55;
        let mut wire = encoded(&[0x01, 0x02, 0x03]);
        wire.extend_from_slice(b"login: ");
        wire.extend_from_slice(&bad);
        dev.to_app.send(wire).unwrap();
        h.wait("two frames", |a| a.tabs[0].xfer.hdlc.total() >= 2);
        let head = format!("{} · {}", xfer::frames_text(2), xfer::errors_text(1));
        assert!(h.has(&head), "{lang:?} {head}: {:?}", testkit::texts(&h.out));
        assert!(h.has("01 02 03") && h.has("F0 F1 F2") && h.has("RX") && h.has(i18n::t("hdlc.fcs_error")), "{lang:?}");
        assert!(h.screen().contains("login:"), "text between frames still goes to the terminal");
        // A typed hex frame: the device decodes it; the table shows it as TX.
        h.tab().xfer.hdlc.input = "aa 0xBB".into();
        h.app.apply_hdlc(vec![crate::ui::hdlc_panel::HdlcAction::Send], None);
        let got = dev.from_app.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!((got.payload, got.fcs_ok), (vec![0xAA, 0xBB], true));
        h.wait("the TX frame", |a| a.tabs[0].xfer.hdlc.total() >= 3);
        assert!(h.has("TX") && h.has("AA BB"), "{lang:?}");
        // A wrong input says why and sends nothing.
        h.tab().xfer.hdlc.input = "zz".into();
        h.app.apply_hdlc(vec![crate::ui::hdlc_panel::HdlcAction::Send], None);
        h.settle();
        assert!(h.has(&i18n::tf("hdlc.err_hex_bad", &[("value", "zz")])), "{lang:?}");
        assert!(dev.from_app.recv_timeout(Duration::from_millis(200)).is_err());
        // Text frames: \r and \n typed as escapes.
        h.tab().xfer.hdlc.format = HdlcFormat::Text;
        h.tab().xfer.hdlc.input = "AT\\r".into();
        h.app.apply_hdlc(vec![crate::ui::hdlc_panel::HdlcAction::Send], None);
        assert_eq!(dev.from_app.recv_timeout(Duration::from_secs(5)).unwrap().payload, b"AT\r");
        // Closing the panel leaves HDLC on (0.3.2); the settings are remembered.
        h.click(i18n::t("hdlc.close_tip"));
        assert!(!h.tab().xfer.hdlc.open && h.tab().state.hdlc().is_some());
        assert!(!h.has(i18n::t("hdlc.title")));
        assert_eq!(xfer::load_settings(&h.core()).hdlc.config.fcs, tw_model::settings::Fcs::Fcs16);
    }
}

#[test]
fn a_file_is_sent_as_frames_with_a_progress_line_and_cancel_and_the_payloads_can_be_recorded() {
    let _l = i18n::test_lang(Lang::En);
    let mut h = H::new();
    let dev = device();
    h.open_raw(dev.port);
    let core = h.core();
    h.tab().set_hdlc_panel(&core, true);
    h.app.apply_hdlc(vec![crate::ui::hdlc_panel::HdlcAction::Enable(true)], None);
    h.settle();
    let data: Vec<u8> = (0..10u8).collect();
    let file = write(&h.dir, "hdlc.bin", &data);
    // Frame size 4 B: three frames (4, 4, 2).
    h.tab().xfer.hdlc.chunk = 4;
    h.tab().xfer.hdlc.gap_ms = 0;
    h.app.on_xfer_pick(Pick::HdlcFile { uid: 1 }, vec![file.clone()]);
    let mut got = Vec::new();
    for _ in 0..3 {
        got.extend(dev.from_app.recv_timeout(Duration::from_secs(5)).unwrap().payload);
    }
    assert_eq!(got, data);
    h.wait_screen("Sent hdlc.bin as 3 HDLC frames");
    assert!(h.tab().xfer.hdlc.sending.is_none());
    let saved = xfer::load_settings(&h.core()).hdlc;
    assert_eq!((saved.chunk, saved.gap_ms), (4, 0), "the frame size is remembered");

    // A slow send can be cancelled.
    h.tab().xfer.hdlc.chunk = 1;
    h.tab().xfer.hdlc.gap_ms = 200;
    h.app.on_xfer_pick(Pick::HdlcFile { uid: 1 }, vec![file]);
    h.wait("the progress line", |a| a.tabs[0].xfer.hdlc.sending.is_some());
    assert!(
        h.has("hdlc.bin") && h.has("Send file…") && button(&h.out, "Send file…").unwrap().1,
        "the second file waits"
    );
    h.click("Cancel");
    h.wait_screen("HDLC send cancelled after");
    assert!(h.tab().xfer.hdlc.sending.is_none());

    // Recording the received payloads into a file.
    let rec = h.dir.join("payloads.bin");
    h.app.on_xfer_pick(Pick::HdlcRecord { uid: 1 }, vec![rec.clone()]);
    h.wait("the recording", |a| a.tabs[0].state.hdlc_recording().is_some());
    assert!(h.has("Stop recording"), "{:?}", testkit::texts(&h.out));
    dev.to_app.send([encoded(&[9, 9]), encoded(&[7])].concat()).unwrap();
    h.wait("the frames", |a| a.tabs[0].xfer.hdlc.drawn().any(|r| r.payload == [7]));
    h.click("Stop recording");
    h.wait("the end of the recording", |a| a.tabs[0].state.hdlc_recording().is_none());
    assert_eq!(std::fs::read(&rec).unwrap(), [9, 9, 7]);
    assert!(h.screen().contains("Recorded 2 HDLC frame payloads"), "{}", h.screen());
    // Turning HDLC off stops the sending and the recording and leaves the table as it was.
    h.app.apply_hdlc(vec![crate::ui::hdlc_panel::HdlcAction::Enable(false)], None);
    h.settle();
    assert!(h.tab().state.hdlc().is_none());
    assert!(h.has(i18n::t("hdlc.off_note")), "HDLC is off again: the note says so");
}

#[test]
fn the_table_keeps_2000_frames_and_draws_500_when_a_device_floods_it() {
    let mut h = H::new();
    let dev = device();
    h.open_raw(dev.port);
    let core = h.core();
    h.tab().set_hdlc_panel(&core, true);
    h.app.apply_hdlc(vec![crate::ui::hdlc_panel::HdlcAction::Enable(true)], None);
    let mut wire = Vec::new();
    for i in 0..2300u16 {
        wire.extend(encoded(&i.to_be_bytes()));
    }
    dev.to_app.send(wire).unwrap();
    h.wait_for(20, "the flood", |a| a.tabs[0].xfer.hdlc.total() >= 2000);
    let hd = &h.app.tabs[0].xfer.hdlc;
    assert_eq!(hd.total(), 2000);
    assert_eq!(hd.drawn().len(), 500);
    assert_eq!(hd.drawn().last().unwrap().payload, 2299u16.to_be_bytes());
}

// ---------------------------------------------------------------- the window

#[test]
fn the_status_bar_has_transfer_and_hdlc_and_folds_them_into_more_in_a_narrow_window() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new();
        let dev = device();
        h.open_raw(dev.port);
        assert!(h.has(i18n::t("transfer.menu")) && h.has("HDLC"), "{lang:?}: {:?}", testkit::texts(&h.out));
        let (tier, _, shown, left) = h.app.last.status.clone().unwrap();
        assert_eq!(tier, 0);
        assert!(left.width() >= status_bar::MIN_LEFT - 1.0);
        assert!(shown.contains(&status_bar::Item::Options));
        // Narrow: Transfer and HDLC leave the bar with Options and live in the More menu.
        h.size = vec2(340.0, 420.0);
        h.settle();
        let (tier, more, _, _) = h.app.last.status.clone().unwrap();
        assert!(tier >= 1 && more);
        assert!(!has_text(&h.out, i18n::t("transfer.menu")), "{lang:?}: {:?}", testkit::texts(&h.out));
        // The minimum window of 0.3.2 still fits the line of the status bar beside all of it.
        h.size = vec2(720.0, 420.0);
        h.settle();
        let (tier, _, _, left) = h.app.last.status.clone().unwrap();
        if tier == 0 {
            assert!(left.width() >= status_bar::MIN_LEFT - 1.0, "{lang:?}: {left:?}");
        }
    }
}

#[test]
fn a_keyboard_press_in_the_terminal_is_not_sent_while_a_file_moves() {
    let _l = i18n::test_lang(Lang::En);
    let mut h = H::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (seen_tx, seen_rx) = channel();
    std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        let mut buf = [0u8; 256];
        s.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        while let Ok(n) = s.read(&mut buf) {
            if n == 0 {
                break;
            }
            let _ = seen_tx.send(buf[..n].to_vec());
        }
    });
    h.open_raw(port);
    let uid = h.app.tabs[0].uid;
    h.app.begin_transfer(uid, Protocol::Xmodem, Direction::Receive, Vec::new(), Some(h.dir.join("k.bin")), false);
    h.settle();
    let (core, bus) = (h.app.core.clone(), h.app.bus.clone());
    h.app.tabs[0].input(b"typed", &core, &bus);
    let mut all = Vec::new();
    while let Ok(chunk) = seen_rx.recv_timeout(Duration::from_millis(600)) {
        all.extend(chunk);
    }
    // Only the receiver's own start bytes (the C of XMODEM-CRC) reach the line, not the typed text.
    assert!(!String::from_utf8_lossy(&all).contains("typed"), "{all:?}");
    let _: &SessionState = &h.app.tabs[0].state;
    h.click("Cancel");
    h.wait("the cancel", done);
}
