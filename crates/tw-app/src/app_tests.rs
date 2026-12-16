//! Screen tests of the whole window (RULES: `run_frame` tests) and tests of the app state. No real serial
//! port and no network: the connections are TCP to a listener of the test on 127.0.0.1.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use eframe::egui::{self, vec2, Context, Event, FullOutput, Key, Modifiers, Vec2};
use tw_core::transport::LinkState;
use tw_model::profiles::{new_id, parse_quick_connect, profile_from_connection, Connection, ConnectionKind};

use super::*;
use crate::i18n::{self, Lang};
use crate::testkit::{self, button, has_text};

const DEFAULT_WINDOW: Vec2 = vec2(1200.0, 760.0);
const MIN_WINDOW: Vec2 = vec2(720.0, 420.0);

static NEXT: AtomicU32 = AtomicU32::new(0);

fn tmp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "tw-app-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// An app in a window of its own, with saved sessions `(name, quick-connect text)`.
struct H {
    ctx: Context,
    app: App,
    size: Vec2,
    out: FullOutput,
    dir: PathBuf,
}

impl H {
    fn new(size: Vec2, sessions: &[(&str, &str)]) -> H {
        let dir = tmp_dir("app");
        let mut file = tw_model::profiles::SessionsFile::default();
        for (name, text) in sessions {
            let c = parse_quick_connect(text).unwrap();
            file.sessions.push(profile_from_connection(new_id(), c, Some(name)));
        }
        tw_model::profiles::save_sessions(&dir, &file).unwrap();
        let ctx = testkit::ctx();
        let app = App::new(&ctx, dir.clone());
        let mut h = H { ctx, app, size, out: FullOutput::default(), dir };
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

    fn resize(&mut self, size: Vec2) {
        self.size = size;
        self.settle();
    }

    fn press(&mut self, key: Key, mods: Modifiers) {
        for events in testkit::key(key, mods) {
            self.run(events);
        }
        self.settle();
    }

    fn click(&mut self, name: &str) {
        let (at, disabled) = testkit::top_button(&self.out, name)
            .unwrap_or_else(|| panic!("no button {name}: {:?}", testkit::texts(&self.out)));
        assert!(!disabled, "{name} is disabled");
        for events in testkit::pointer_click(at) {
            self.run(events);
        }
        self.settle();
    }

    fn has(&self, text: &str) -> bool {
        has_text(&self.out, text)
    }

    /// Waits (pumping frames) until `cond` holds, at most 5 seconds.
    fn wait(&mut self, what: &str, cond: impl Fn(&App) -> bool) {
        let start = Instant::now();
        while !cond(&self.app) {
            assert!(start.elapsed() < Duration::from_secs(5), "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(20));
            self.run(Vec::new());
        }
    }

    fn open_raw(&mut self, port: u16, name: &str) {
        let c = parse_quick_connect(&format!("raw 127.0.0.1:{port}")).unwrap();
        self.app.open_profile(profile_from_connection(new_id(), c, Some(name)), None);
        self.settle();
    }
}

impl Drop for H {
    fn drop(&mut self) {
        self.app.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn ctrl_shift() -> Modifiers {
    Modifiers::CTRL | Modifiers::SHIFT
}

/// A port nothing listens on, for a tab that is refused at once.
fn closed_port() -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    l.local_addr().unwrap().port()
}

// ---------------------------------------------------------------- the main window and the welcome screen

#[test]
fn the_window_opens_with_the_welcome_screen_and_the_sidebar_in_both_languages() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let h = H::new(DEFAULT_WINDOW, &[("Lab router", "root@10.0.0.1"), ("Board", "COM3 9600")]);
        assert!(h.app.last.welcome, "{lang:?}");
        assert!(h.app.sidebar_open);
        for key in ["welcome.tagline", "welcome.saved", "sidebar.title", "status.no_session", "welcome.sc_new"] {
            assert!(h.has(i18n::t(key)), "{lang:?} {key}: {:?}", testkit::texts(&h.out));
        }
        // The four kinds and the saved sessions.
        for name in ["SSH", "Telnet", "Raw TCP", i18n::t("kind.serial_port")] {
            assert!(button(&h.out, name).is_some(), "{lang:?} {name}");
        }
        assert!(h.has("Lab router") && h.has("Board"));
        // No terminal, no tabs.
        assert!(h.app.last.terminal.is_none());
        assert_eq!(h.app.last.tab_bar.as_ref().map(Vec::len), Some(0));
    }
}

#[test]
fn a_window_narrower_than_900_starts_with_the_sidebar_closed_and_toggles_with_the_button_and_the_key() {
    let mut h = H::new(MIN_WINDOW, &[("Lab router", "root@10.0.0.1")]);
    assert!(!h.app.sidebar_open);
    assert!(!h.has(i18n::t("sidebar.title")));
    // The welcome screen shows the session list too, so nothing is lost.
    assert!(h.has("Lab router"));
    let tip = i18n::tf("common.shortcut_tip", &[("action", i18n::t("sidebar.show_tip")), ("key", "Ctrl+Shift+B")]);
    h.click(&tip);
    assert!(h.app.sidebar_open && h.has(i18n::t("sidebar.title")));
    h.press(Key::B, ctrl_shift());
    assert!(!h.app.sidebar_open);
    h.press(Key::B, ctrl_shift());
    assert!(h.app.sidebar_open);
}

#[test]
fn the_default_and_minimum_window_sizes_are_those_of_0_3_2() {
    assert_eq!(crate::WINDOW_SIZE, [1200.0, 760.0]);
    assert_eq!(crate::WINDOW_MIN_SIZE, [720.0, 420.0]);
}

#[test]
fn the_welcome_shortcuts_all_have_text() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        for (key, label) in crate::ui::welcome::shortcuts() {
            assert!(!key.is_empty());
            assert_ne!(i18n::t(label), label, "{lang:?} {label}");
        }
        // Right click has no menu any more (0.3.2): it copies the selection, or pastes.
        let right = crate::ui::welcome::shortcuts().into_iter().find(|(k, _)| *k == i18n::t("welcome.key_right_click"));
        let text = i18n::t(right.expect("the right click row").1);
        let en = "Copy selection, or paste";
        assert_eq!(text == en, lang == Lang::En, "{lang:?}: {text}");
        assert!(!text.to_lowercase().contains("menu"), "{lang:?}");
    }
}

// ---------------------------------------------------------------- sidebar

#[test]
fn the_sidebar_lists_sessions_in_natural_order() {
    let mut h = H::new(DEFAULT_WINDOW, &[("Lab 10", "COM10"), ("Lab 2", "COM2"), ("lab 1", "COM1")]);
    h.settle();
    // The sidebar is the column at the left: the rows go down in natural order.
    let ys: Vec<f32> = ["lab 1", "Lab 2", "Lab 10"]
        .iter()
        .map(|n| testkit::position_of(&h.out, &format!("Connect to {n}"), 270.0).unwrap_or_else(|| panic!("{n}")).y)
        .collect();
    assert!(ys[0] < ys[1] && ys[1] < ys[2], "{ys:?}");
}

#[test]
fn quick_connect_hints_and_enter_follow_the_parser() {
    let mut h = H::new(DEFAULT_WINDOW, &[("Router", "root@10.0.0.1")]);
    assert!(h.has(&i18n::tf("sidebar.examples", &[("serial", crate::text::SERIAL_EXAMPLE)])));
    h.app.sidebar.query = "rout".into();
    h.settle();
    assert!(h.has(&i18n::tf("sidebar.hint_open", &[("name", "Router")])));
    h.app.sidebar.query = "telnet 203.0.113.7:2323".into();
    h.settle();
    assert!(h.has(&i18n::tf("sidebar.hint_connect", &[("kind", "Telnet"), ("target", "203.0.113.7:2323")])));
    h.app.sidebar.query = "::".into();
    h.settle();
    assert!(h.has(i18n::t("sidebar.hint_unknown")));
    h.app.sidebar.query = "zzz-nothing".into();
    h.settle();
    assert!(
        h.has(i18n::t("sidebar.no_match")) || h.has(i18n::t("sidebar.hint_connect")),
        "{:?}",
        testkit::texts(&h.out)
    );
}

#[test]
fn ssh_quick_connect_without_a_user_opens_the_dialog_and_with_one_opens_a_tab() {
    let mut h = H::new(DEFAULT_WINDOW, &[]);
    h.app.quick_connect(parse_quick_connect("telnet").unwrap());
    h.settle();
    assert!(h.app.dialog.is_some(), "an SSH address without a user needs the dialog");
    assert!(h.app.tabs.is_empty());
    h.app.dialog = None;
    let port = closed_port();
    h.app.quick_connect(parse_quick_connect(&format!("raw 127.0.0.1:{port}")).unwrap());
    assert_eq!(h.app.tabs.len(), 1);
    assert_eq!(h.app.active, Some(0));
}

#[test]
fn delete_asks_first_and_cancel_is_the_focused_answer() {
    let mut h = H::new(DEFAULT_WINDOW, &[("Router", "root@10.0.0.1"), ("Board", "COM3")]);
    let id = h.app.store.filtered("Router")[0].id.clone();
    h.app.apply_sidebar(SidebarAction::Delete(id.clone()));
    h.settle();
    assert!(h.has(i18n::t("sidebar.delete_title")));
    assert!(h.has(&i18n::tf("sidebar.delete_text", &[("name", "Router")])));
    // Cancel keeps it.
    h.click(i18n::t("common.btn_cancel"));
    assert!(h.app.delete_ask.is_none() && h.app.store.get(&id).is_some());
    // Delete removes it, on disk too.
    h.app.apply_sidebar(SidebarAction::Delete(id.clone()));
    h.settle();
    h.click(i18n::t("common.btn_delete"));
    assert!(h.app.store.get(&id).is_none());
    assert_eq!(crate::store::Store::load(&h.dir).profiles().len(), 1);
}

#[test]
fn duplicate_adds_a_copy_with_its_own_id() {
    let mut h = H::new(DEFAULT_WINDOW, &[("Router", "root@10.0.0.1")]);
    let id = h.app.store.profiles()[0].id.clone();
    h.app.apply_sidebar(SidebarAction::Duplicate(id.clone()));
    let names: Vec<String> = h.app.store.profiles().iter().map(|p| p.name.clone()).collect();
    assert_eq!(names, ["Router", "Router (copy)"]);
    assert_ne!(h.app.store.profiles()[1].id, id);
}

// ---------------------------------------------------------------- the dialog opened from the window

#[test]
fn the_new_session_dialog_opens_from_the_plus_the_key_and_the_cards() {
    let mut h = H::new(DEFAULT_WINDOW, &[]);
    h.press(Key::T, ctrl_shift());
    assert!(h.app.dialog.is_some());
    assert!(h.has(i18n::t("session.title_new")));
    h.click(i18n::t("common.btn_cancel"));
    assert!(h.app.dialog.is_none());
    h.click("SSH");
    assert_eq!(h.app.dialog.as_ref().unwrap().kind, ConnectionKind::Ssh);
    // While a dialog is open the tab shortcuts do nothing.
    h.press(Key::T, ctrl_shift());
    assert!(h.app.dialog.is_some());
}

#[test]
fn a_submitted_dialog_saves_and_connects_and_a_secret_is_never_written() {
    let mut h = H::new(DEFAULT_WINDOW, &[]);
    let port = closed_port();
    let c = parse_quick_connect(&format!("raw 127.0.0.1:{port}")).unwrap();
    let mut profile = profile_from_connection(new_id(), c, Some("Local"));
    profile.name = "Local".into();
    h.app.apply_outcome(Outcome::Submit {
        profile: profile.clone(),
        secret: Some("hunter2-secret".into()),
        save: true,
        connect: true,
    });
    assert_eq!(h.app.tabs.len(), 1);
    assert_eq!(h.app.tabs[0].state.secret(), Some("hunter2-secret"));
    let text = std::fs::read_to_string(h.dir.join("sessions.json")).unwrap();
    assert!(text.contains("Local") && !text.contains("hunter2-secret"), "{text}");
    // Not saved: only a tab.
    let other = profile_from_connection(new_id(), parse_quick_connect("COM4").unwrap(), Some("Temp"));
    h.app.apply_outcome(Outcome::Submit { profile: other, secret: None, save: false, connect: false });
    assert_eq!(h.app.store.profiles().len(), 1);
    assert_eq!(h.app.tabs.len(), 1);
}

// ---------------------------------------------------------------- tabs

#[test]
fn tabs_open_cycle_and_close_with_the_keys() {
    let mut h = H::new(DEFAULT_WINDOW, &[]);
    let port = closed_port();
    for name in ["One", "Two", "Three"] {
        h.open_raw(port, name);
    }
    assert_eq!(h.app.tabs.len(), 3);
    assert_eq!(h.app.active, Some(2));
    assert_eq!(h.app.last.tab_bar.as_ref().map(Vec::len), Some(3));
    h.press(Key::Tab, Modifiers::CTRL);
    assert_eq!(h.app.active, Some(0), "Ctrl+Tab wraps");
    h.press(Key::Tab, ctrl_shift());
    assert_eq!(h.app.active, Some(2), "Ctrl+Shift+Tab goes back and wraps");
    h.press(Key::PageUp, Modifiers::CTRL);
    assert_eq!(h.app.active, Some(1));
    h.press(Key::PageDown, Modifiers::CTRL);
    assert_eq!(h.app.active, Some(2));
    h.press(Key::W, ctrl_shift());
    assert_eq!(h.app.tabs.len(), 2);
    assert_eq!(h.app.active, Some(1));
    h.press(Key::W, ctrl_shift());
    h.press(Key::W, ctrl_shift());
    assert!(h.app.tabs.is_empty() && h.app.active.is_none());
    assert!(h.app.last.welcome);
}

#[test]
fn tab_titles_are_unique_and_the_tab_bar_fits_the_strip() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new(MIN_WINDOW, &[]);
        let port = closed_port();
        for _ in 0..3 {
            h.open_raw(port, "Board");
        }
        assert!(h.has("Board") && h.has("Board (2)") && h.has("Board (3)"), "{:?}", testkit::texts(&h.out));
        let tabs = h.app.last.tab_bar.clone().unwrap();
        assert_eq!(tabs.len(), 3);
        // The close button of a tab is named and the toggle and + buttons too.
        assert!(has_text(&h.out, i18n::t("tab.close_tip")));
    }
}

#[test]
fn the_state_dot_follows_the_link_and_a_prompt_marks_the_tab() {
    let mut h = H::new(DEFAULT_WINDOW, &[]);
    let ssh = parse_quick_connect("root@127.0.0.1").unwrap();
    h.app.open_profile(profile_from_connection(new_id(), ssh, None), None);
    h.settle();
    let tab = &h.app.tabs[0];
    // A password is needed first: the tab waits and asks.
    assert_eq!(tab.state.link(), LinkState::Connecting);
    assert!(tab.needs_attention());
    assert_eq!(tab.summary(), i18n::t("status.waiting_password"));
    assert!(h.has(i18n::t("prompt.password_title")));
    // Cancel: disconnected, and Enter would retry.
    h.click(i18n::t("common.btn_cancel"));
    let tab = &h.app.tabs[0];
    assert_eq!(tab.state.link(), LinkState::Disconnected);
    assert!(!tab.needs_attention());
}

// ---------------------------------------------------------------- a real connection to a listener of the test

#[test]
fn a_tab_connects_receives_reconnects_on_enter_and_closes() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        // First connection: send a line, then hang up. Second: wait for the user's bytes.
        let (mut a, _) = listener.accept().unwrap();
        a.write_all(b"hello\r\n").unwrap();
        drop(a);
        let (mut b, _) = listener.accept().unwrap();
        let mut buf = [0u8; 16];
        b.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let n = b.read(&mut buf).unwrap();
        tx.send(buf[..n].to_vec()).unwrap();
        // The tab closes: the read ends.
        let n = b.read(&mut buf).unwrap_or(0);
        tx.send(vec![n as u8]).unwrap();
    });
    let mut h = H::new(DEFAULT_WINDOW, &[]);
    h.open_raw(port, "Server");
    h.wait("the connection and its hang-up", |app| {
        app.tabs[0].state.link() == LinkState::Disconnected && app.tabs[0].backend.is_some()
    });
    // Enter reconnects (the 0.3.2 rule), typed text before it is dropped.
    let (core, bus) = (h.app.core.clone(), h.app.bus.clone());
    h.app.tabs[0].input(b"x", &core, &bus);
    assert_eq!(h.app.tabs[0].state.link(), LinkState::Disconnected);
    h.app.tabs[0].input(b"\r", &core, &bus);
    assert_ne!(h.app.tabs[0].state.link(), LinkState::Disconnected);
    h.wait("the second connection", |app| app.tabs[0].state.link() == LinkState::Connected);
    // The Enter key sends CR by default.
    let (core, bus) = (h.app.core.clone(), h.app.bus.clone());
    h.app.tabs[0].input(b"ls\r", &core, &bus);
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), b"ls\r");
    h.app.close_tab(0);
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), vec![0]);
    server.join().unwrap();
    h.settle();
}

#[test]
fn local_echo_and_the_encoding_switch_apply_to_the_running_tab() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, rx) = std::sync::mpsc::channel();
    let server = std::thread::spawn(move || {
        let (mut s, _) = listener.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let mut buf = [0u8; 16];
        let n = s.read(&mut buf).unwrap();
        tx.send(buf[..n].to_vec()).unwrap();
    });
    let mut h = H::new(DEFAULT_WINDOW, &[]);
    h.open_raw(port, "Server");
    h.wait("the connection", |app| app.tabs[0].state.link() == LinkState::Connected);
    h.app.apply_status(StatusAction::LocalEcho(true));
    h.app.apply_status(StatusAction::SetEncoding("euc-kr".into()));
    assert!(h.app.tabs[0].profile.options.local_echo);
    assert_eq!(h.app.tabs[0].profile.options.encoding, "euc-kr");
    let (core, bus) = (h.app.core.clone(), h.app.bus.clone());
    // A Korean letter goes out in the new encoding (EUC-KR: two bytes).
    h.app.tabs[0].input("\u{ac00}".as_bytes(), &core, &bus);
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), vec![0xb0, 0xa1]);
    server.join().unwrap();
}

// ---------------------------------------------------------------- find bar

#[test]
fn the_find_bar_opens_searches_tints_and_closes() {
    let mut h = H::new(DEFAULT_WINDOW, &[]);
    h.open_raw(closed_port(), "One");
    h.open_raw(closed_port(), "Two");
    h.press(Key::F, ctrl_shift());
    let bar = h.app.tabs[1].find.clone().expect("opened");
    assert!(bar.query.is_empty());
    assert!(h.has(i18n::t("find.hint")) || h.has(i18n::t("find.close_tip")), "{:?}", testkit::texts(&h.out));
    // A search nothing answers tints the field.
    h.app.tabs[1].find.as_mut().unwrap().query = "nothing".into();
    h.app.run_find(false);
    assert!(h.app.tabs[1].find.as_ref().unwrap().not_found);
    h.settle();
    // An empty query clears the tint.
    h.app.tabs[1].find.as_mut().unwrap().query.clear();
    h.app.run_find(false);
    assert!(!h.app.tabs[1].find.as_ref().unwrap().not_found);
    // The close button.
    h.click(i18n::t("find.close_tip"));
    assert!(h.app.tabs[1].find.is_none());
    // It closes by itself when the tab changes.
    h.press(Key::F, ctrl_shift());
    assert!(h.app.tabs[1].find.is_some());
    h.app.select(0);
    assert!(h.app.tabs[1].find.is_none());
}

// ---------------------------------------------------------------- right click

#[test]
fn right_click_with_a_selection_copies_and_clears_it_and_shows_no_menu() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new(DEFAULT_WINDOW, &[]);
        h.open_raw(closed_port(), "One");
        h.app.tabs[0].view.feed("hello world");
        h.settle();
        h.app.tabs[0].view.select_all();
        assert!(h.app.tabs[0].view.selection_text().is_some());
        let at = h.app.terminal_rect.center();
        let click = |pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        h.run(vec![Event::PointerMoved(at), click(true)]);
        h.run(vec![click(false)]);
        let copied = h
            .out
            .platform_output
            .commands
            .iter()
            .any(|c| matches!(c, egui::OutputCommand::CopyText(t) if t.contains("hello world")));
        h.settle();
        assert!(copied, "{lang:?}: the selection is copied");
        assert!(h.app.tabs[0].view.selection_text().is_none(), "{lang:?}: and cleared");
        // No context menu any more.
        for key in ["Copy", "Paste", "Select all"] {
            assert!(button(&h.out, key).is_none(), "{lang:?} {key}");
        }
    }
}

// ---------------------------------------------------------------- status bar

#[test]
fn the_status_bar_folds_into_more_as_the_window_narrows() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new(DEFAULT_WINDOW, &[]);
        let port = closed_port();
        // A serial tab (Break, DTR, RTS) that does not open: the bar is the same.
        let mut serial = parse_quick_connect("COM9 115200").unwrap();
        if let Connection::Serial(s) = &mut serial {
            s.auto_reconnect = false;
        }
        h.app.open_profile(profile_from_connection(new_id(), serial, None), None);
        let _ = port;
        h.settle();
        let tier_at = |h: &mut H, w: f32| {
            h.resize(vec2(w, 420.0));
            h.app.last.status.clone().unwrap()
        };
        let (wide, has_more, shown, _) = tier_at(&mut h, 1400.0);
        assert_eq!(wide, 0, "{lang:?}");
        assert!(!has_more && shown.contains(&status_bar::Item::Options) && shown.contains(&status_bar::Item::Break));
        assert!(has_text(&h.out, i18n::t("status.options")) && has_text(&h.out, crate::text::DTR));
        let mut last = 0;
        let mut seen_more = false;
        for w in [1000.0, 800.0, 720.0, 600.0, 520.0, 460.0, 400.0, 340.0] {
            let (tier, more, shown, left) = tier_at(&mut h, w);
            assert!(tier >= last, "the tier never drops as the window narrows: {w} {tier} < {last}");
            last = tier;
            seen_more |= more;
            assert_eq!(more, tier >= 1);
            assert_eq!(shown.contains(&status_bar::Item::Options), tier < 1, "{w}");
            assert_eq!(shown.contains(&status_bar::Item::Break), tier < 2, "{w}");
            // Transfer, HDLC and TFTP fold together with Options.
            for name in [i18n::t("transfer.menu"), crate::xfer::HDLC, crate::text::TFTP] {
                assert_eq!(has_text(&h.out, name), tier < 1, "{w} {name}");
            }
            // The state dot and the line are never squeezed to nothing before the last step.
            if tier < 2 {
                assert!(left.width() >= status_bar::MIN_LEFT - 1.0, "{w}: {left:?}");
            }
            // DTR, RTS, Log, the encoding and the size always stay.
            assert!(has_text(&h.out, crate::text::DTR) && has_text(&h.out, crate::text::RTS), "{w}");
            assert!(
                has_text(&h.out, i18n::t("log.btn_log")) || has_text(&h.out, i18n::t("status.not_connected")),
                "{w}"
            );
        }
        assert!(seen_more && last == 2, "{lang:?}: a narrow window folds Options and Break (tier {last})");
        // A network tab has no Break: its bar folds in one step only.
        h.app.close_tab(0);
        h.open_raw(closed_port(), "Net");
        let (tier, _, shown, _) = tier_at(&mut h, 340.0);
        assert_eq!(tier, 1);
        assert!(!shown.contains(&status_bar::Item::Break));
    }
}

#[test]
fn the_status_line_names_state_kind_and_summary_with_the_series_separator() {
    let mut h = H::new(DEFAULT_WINDOW, &[]);
    h.open_raw(closed_port(), "Net");
    h.wait("the refusal", |app| app.tabs[0].state.link() == LinkState::Disconnected);
    h.settle();
    let line =
        testkit::texts(&h.out).into_iter().find(|t| t.starts_with(i18n::t("state.disconnected"))).expect("status line");
    assert!(line.contains(" \u{b7} Raw TCP \u{b7} "), "{line}");
    assert!(!line.contains(':') || line.contains("127.0.0.1:"), "{line}");
}

// ---------------------------------------------------------------- logging

#[test]
fn logging_continues_into_the_same_file_after_a_manual_reconnect() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (go_tx, go_rx) = std::sync::mpsc::channel::<()>();
    let server = std::thread::spawn(move || {
        // The data waits for the test: it sends it once the log is on.
        let (mut a, _) = listener.accept().unwrap();
        go_rx.recv().unwrap();
        a.write_all(b"first\r\n").unwrap();
        std::thread::sleep(Duration::from_millis(300));
        drop(a);
        let (mut b, _) = listener.accept().unwrap();
        go_rx.recv().unwrap();
        b.write_all(b"second\r\n").unwrap();
        std::thread::sleep(Duration::from_millis(800));
    });
    let mut h = H::new(DEFAULT_WINDOW, &[]);
    h.open_raw(port, "Server");
    h.wait("the connection", |app| app.tabs[0].state.link() == LinkState::Connected);
    let path = h.dir.join("logs").join("test.log");
    h.app.start_log(h.app.tabs[0].uid, &path, LogMode::Text);
    assert!(h.app.tabs[0].is_recording());
    go_tx.send(()).unwrap();
    h.wait("the hang-up", |app| app.tabs[0].state.link() == LinkState::Disconnected);
    assert!(h.app.tabs[0].is_recording(), "REC stays through the disconnect");
    let (core, bus) = (h.app.core.clone(), h.app.bus.clone());
    h.app.tabs[0].input(b"\r", &core, &bus);
    h.wait("the reconnection", |app| app.tabs[0].state.link() == LinkState::Connected);
    assert!(h.app.tabs[0].is_recording(), "the log went on with the new session");
    go_tx.send(()).unwrap();
    server.join().unwrap();
    h.app.tabs[0].stop_log(&core);
    assert!(!h.app.tabs[0].is_recording());
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("first") && text.contains("second"), "{text}");
    // The same file continues; each connection adds its own start line (0.3.2 did the same).
    assert_eq!(text.matches("TermWorker log started").count(), 2, "{text}");
}

// ---------------------------------------------------------------- the host-key question

#[test]
fn an_unknown_host_key_asks_with_its_fingerprint_and_the_answers_map_to_decisions() {
    use tw_core::session::SessionEvent;
    use tw_core::transport::{HostKeyDecision, HostKeyPrompt};
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        for (button_name, decision) in [
            (i18n::t("prompt.btn_trust"), HostKeyDecision::AcceptAndSave),
            (i18n::t("prompt.btn_once"), HostKeyDecision::AcceptOnce),
            (i18n::t("common.btn_cancel"), HostKeyDecision::Reject),
        ] {
            let mut h = H::new(DEFAULT_WINDOW, &[]);
            h.open_raw(closed_port(), "Net");
            let generation = 1;
            let prompt = HostKeyPrompt {
                host: "10.0.0.9".into(),
                port: 22,
                algorithm: "ssh-ed25519".into(),
                fingerprint: "SHA256:abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG".into(),
            };
            h.app.tabs[0].on_event(generation, SessionEvent::HostKey(prompt));
            h.settle();
            assert!(h.app.tabs[0].needs_attention());
            assert!(h.has(i18n::t("prompt.hostkey_title")), "{lang:?}");
            assert!(
                h.has("SHA256:abcdefghijklmnopqrstuvwxyz0123456789ABCDEFG") || h.has("SHA256:abcdefghijklmnop"),
                "{:?}",
                testkit::texts(&h.out)
            );
            h.click(button_name);
            assert!(!h.app.tabs[0].needs_attention(), "{lang:?} {decision:?}");
        }
    }
}

// ---------------------------------------------------------------- in-app path entry (no file dialog)

/// A portal that failed (e.g. AccessDenied) asks for the path in the app too: "could not open" instead of
/// "this system has none", and the portal's error as one line.
#[test]
fn a_failed_file_dialog_asks_in_the_app_with_the_error_as_a_note() {
    use crate::files::{finish, Outcome, Pick};
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new(DEFAULT_WINDOW, &[]);
        let why = "desktop portal request failed: org.freedesktop.portal.Error.AccessDenied";
        finish(
            &h.app.bus,
            Pick::Open { multiple: false },
            "Upload".into(),
            None,
            crate::files::one(FilePurpose::TftpFolder),
            Outcome::Failed(why.into()),
        );
        h.settle();
        assert!(h.app.modal_open(), "{lang:?}");
        assert!(h.has(i18n::t("files.ask_text_failed")), "{lang:?}: {:?}", testkit::texts(&h.out));
        assert!(!h.has(i18n::t("files.ask_text")), "{lang:?}");
        assert!(h.has(&i18n::tf("files.ask_note", &[("reason", why)])), "{lang:?}: {:?}", testkit::texts(&h.out));
        h.click(i18n::t("common.btn_cancel"));
        assert!(!h.app.modal_open());
    }
}

#[test]
fn a_file_dialog_without_a_portal_asks_for_the_path_in_the_app_in_both_languages() {
    use crate::files::{Ask, Pick};
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new(DEFAULT_WINDOW, &[]);
        let file = h.dir.join("fw.bin");
        std::fs::write(&file, b"x").unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let dir = h.dir.clone();
        let ask = |kind: Pick, title: &str, tx: std::sync::mpsc::Sender<Vec<PathBuf>>| {
            AppEvent::FileAsk(Box::new(Ask {
                kind,
                title: title.to_string(),
                start: Some(dir.clone()),
                note: None,
                reply: Box::new(move |paths| {
                    tx.send(paths).unwrap();
                    AppEvent::File { purpose: FilePurpose::TftpFolder, path: None }
                }),
            }))
        };
        // Open: a field, a hint, [Cancel][OK]; OK is blocked until the path names a file.
        h.app.bus.send(ask(Pick::Open { multiple: false }, "Pick a file", tx.clone()));
        h.settle();
        assert!(h.app.modal_open());
        for key in ["files.ask_text", "files.ask_hint_file"] {
            assert!(h.has(i18n::t(key)), "{lang:?} {key}: {:?}", testkit::texts(&h.out));
        }
        assert!(h.has("Pick a file") && button(&h.out, i18n::t("common.btn_cancel")).is_some());
        let (_, blocked) = button(&h.out, i18n::t("files.btn_ok")).unwrap();
        assert!(blocked, "{lang:?}: the folder is not a file");
        // Nothing is typed yet: no complaint.
        assert!(!h.has(i18n::t("files.ask_not_file")), "{lang:?}: shown before typing");
        h.app.path_asks[0].text.push_str("none.bin");
        h.settle();
        assert!(h.has(i18n::t("files.ask_not_file")), "{lang:?}: {:?}", testkit::texts(&h.out));
        h.app.path_asks[0].text = file.display().to_string();
        h.settle();
        h.click(i18n::t("files.btn_ok"));
        assert_eq!(rx.try_recv().unwrap(), vec![file.clone()], "{lang:?}");
        assert!(!h.app.modal_open());
        // Cancel answers with nothing.
        h.app.bus.send(ask(Pick::Folder, "Pick a folder", tx.clone()));
        h.settle();
        assert!(h.has(i18n::t("files.ask_hint_folder")));
        h.click(i18n::t("common.btn_cancel"));
        assert!(rx.try_recv().unwrap().is_empty(), "{lang:?}");
        assert!(!h.app.modal_open());
        // Save: the folder must exist, the path must not be one.
        h.app.bus.send(ask(Pick::Save, "Save as", tx));
        h.settle();
        assert!(h.has(i18n::t("files.ask_hint_save")));
        h.app.path_asks[0].text = h.dir.join("out.txt").display().to_string();
        h.settle();
        h.click(i18n::t("files.btn_ok"));
        assert_eq!(rx.try_recv().unwrap(), vec![h.dir.join("out.txt")]);
    }
}

// ---------------------------------------------------------------- the terminal's first row (T5-B fix 3)

/// The top of the ink of every glyph of the text shapes that were drawn inside `area`, and the clip
/// rectangle they were drawn with.
fn glyph_tops(out: &FullOutput, area: egui::Rect) -> Vec<(char, f32, egui::Rect)> {
    fn walk(shape: &egui::epaint::Shape, clip: egui::Rect, area: egui::Rect, v: &mut Vec<(char, f32, egui::Rect)>) {
        match shape {
            egui::epaint::Shape::Vec(list) => list.iter().for_each(|s| walk(s, clip, area, v)),
            egui::epaint::Shape::Text(t) => {
                for row in &t.galley.rows {
                    for g in &row.glyphs {
                        let top = t.pos.y + row.pos.y + g.pos.y + g.uv_rect.offset.y;
                        if area.contains(egui::pos2(t.pos.x + row.pos.x + g.pos.x + 1.0, top + 1.0)) {
                            v.push((g.chr, top, clip));
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let mut v = Vec::new();
    for s in &out.shapes {
        walk(&s.shape, s.clip_rect, area, &mut v);
    }
    v
}

#[test]
fn the_first_terminal_row_is_not_cut_at_the_top() {
    let _l = i18n::test_lang(Lang::En);
    let mut h = H::new(DEFAULT_WINDOW, &[]);
    h.open_raw(9, "Board");
    h.app.tabs[0].view.feed("\u{1b}[H\u{1b}[2JHg|\u{c5}\u{c9}\u{d55c}\u{ae00}\u{ac00}\u{d7a3}\r\nsecond row");
    h.settle();
    let term = h.app.last.terminal.expect("a terminal is shown");
    // Look at the first row only: from the terminal's top down to the first row's height.
    let first_row = egui::Rect::from_min_max(term.min, egui::pos2(term.max.x, term.min.y + 14.0));
    let glyphs = glyph_tops(&h.out, first_row);
    let cut: Vec<_> = glyphs
        .iter()
        .filter(|(_, top, clip)| *top < clip.top().max(term.top()) - 0.01)
        .map(|(c, top, _)| (*c, *top))
        .collect();
    assert!(cut.is_empty(), "ink above the view top {}: {cut:?}", term.top());
    assert!(glyphs.iter().any(|(c, ..)| *c == '\u{d55c}'), "the first row was drawn: {glyphs:?}");
}

// ---------------------------------------------------------------- the password question with the terminal focused

#[test]
fn the_ssh_password_question_takes_typed_text_while_the_terminal_had_the_keyboard_and_enter_connects() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new(DEFAULT_WINDOW, &[]);
        // A tab whose terminal has the keyboard, then a connection that asks for the password.
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        h.open_raw(l.local_addr().unwrap().port(), "raw");
        h.settle();
        let ssh = parse_quick_connect("root@127.0.0.1").unwrap();
        h.app.open_profile(profile_from_connection(new_id(), ssh, None), None);
        h.settle();
        assert!(h.has(i18n::t("prompt.password_title")), "{lang:?}");
        for events in testkit::typing("hunter2") {
            h.run(events);
        }
        assert_eq!(h.app.tabs[1].secret_input, "hunter2", "{lang:?}: the text reached the field");
        for events in testkit::key(Key::Enter, Modifiers::NONE) {
            h.run(events);
        }
        h.settle();
        assert_eq!(h.app.tabs[1].state.secret(), Some("hunter2"), "{lang:?}: Enter answers");
        assert!(!h.has(i18n::t("prompt.password_title")), "{lang:?}");
    }
}

#[test]
fn a_click_on_a_saved_session_opens_one_tab_and_a_double_click_does_not_open_two() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let text = format!("raw 127.0.0.1:{}", l.local_addr().unwrap().port());
        let at = |h: &H| {
            testkit::position_of(&h.out, &i18n::tf("sidebar.connect_tip", &[("name", "Lab")]), 270.0).expect("the row")
                + vec2(20.0, 10.0)
        };
        // One click: one tab (0.3.2 opens on a single click).
        let mut h = H::new(DEFAULT_WINDOW, &[("Lab", &text)]);
        let p = at(&h);
        for events in testkit::pointer_click(p) {
            h.run(events);
        }
        h.settle();
        assert_eq!(h.app.tabs.len(), 1, "{lang:?}: a click opens the session");
        // A double click on a row: still one new tab.
        let mut h = H::new(DEFAULT_WINDOW, &[("Lab", &text)]);
        let p = at(&h);
        for _ in 0..2 {
            for events in testkit::pointer_click(p) {
                h.run(events);
            }
        }
        h.settle();
        assert_eq!(h.app.tabs.len(), 1, "{lang:?}: a double click opens one tab");
    }
}

#[test]
fn the_row_buttons_edit_duplicate_and_delete_do_not_open_a_tab() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let text = format!("raw 127.0.0.1:{}", l.local_addr().unwrap().port());
        for which in ["edit", "duplicate", "delete"] {
            let mut h = H::new(DEFAULT_WINDOW, &[("Lab", &text)]);
            // Hover the row so its buttons show, then click the button.
            let row = testkit::position_of(&h.out, &i18n::tf("sidebar.connect_tip", &[("name", "Lab")]), 270.0)
                .expect("the row")
                + vec2(20.0, 10.0);
            h.run(vec![Event::PointerMoved(row)]);
            h.settle();
            let (at, _) = button(&h.out, i18n::t(&format!("sidebar.{which}_tip"))).expect("the button");
            // The pointer can jump onto a button and press before a frame showed the buttons (they appear
            // while the row is hovered): move away so they are gone, then click with no hover frame between.
            h.run(vec![Event::PointerMoved(vec2(900.0, 400.0).to_pos2())]);
            h.settle();
            for events in testkit::pointer_click(at) {
                h.run(events);
            }
            h.settle();
            assert_eq!(h.app.tabs.len(), 0, "{lang:?}: {which} opens no tab");
            match which {
                "edit" => assert!(h.app.dialog.is_some(), "{lang:?}: edit opens the dialog"),
                "duplicate" => assert_eq!(h.app.store.profiles().len(), 2, "{lang:?}: a copy"),
                _ => assert!(h.has(i18n::t("sidebar.delete_title")), "{lang:?}: delete asks"),
            }
        }
    }
}

#[test]
fn a_double_click_on_a_saved_ssh_session_leaves_the_password_field_focused() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new(DEFAULT_WINDOW, &[("Lab", "root@127.0.0.1")]);
        let row = testkit::position_of(&h.out, &i18n::tf("sidebar.connect_tip", &[("name", "Lab")]), 270.0)
            .expect("the row")
            + vec2(20.0, 10.0);
        // Two clicks in a row, the second one lands on the sidebar behind the new dialog.
        for _ in 0..2 {
            for events in testkit::pointer_click(row) {
                h.run(events);
            }
        }
        assert!(h.has(i18n::t("prompt.password_title")), "{lang:?}");
        // Type over the next frames without clicking, then Enter.
        for events in testkit::typing("hunter2") {
            h.run(events);
        }
        for events in testkit::key(Key::Enter, Modifiers::NONE) {
            h.run(events);
        }
        h.settle();
        assert_eq!(h.app.tabs.len(), 1, "{lang:?}: one tab");
        assert_eq!(h.app.tabs[0].state.secret(), Some("hunter2"), "{lang:?}: the answer is the typed text");
    }
}

/// SRF-2: while a dialog is open nothing behind it reacts, the status bar included (the bar and the script panel
/// were drawn before the old root `disable`, so they stayed live).
#[test]
fn a_dialog_blocks_the_status_bar_behind_it() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new(DEFAULT_WINDOW, &[]);
        h.open_raw(closed_port(), "Net");
        let (_, disabled) = button(&h.out, crate::text::TFTP).expect("the TFTP button");
        assert!(!disabled, "{lang:?}: live without a dialog");
        h.app.open_new_dialog(ConnectionKind::Serial);
        h.settle();
        assert!(h.app.dialog.is_some());
        for name in [crate::text::TFTP, i18n::t("sim.status"), i18n::t("log.btn_log")] {
            let (at, disabled) = testkit::nodes(&h.out)
                .into_iter()
                .filter(|(_, l, _, _)| l.as_deref().is_some_and(|l| l == name || l.starts_with(&format!("{name} "))))
                .map(|(_, _, r, d)| (r.center(), d))
                .next()
                .unwrap_or_else(|| panic!("{lang:?}: no {name}: {:?}", testkit::texts(&h.out)));
            assert!(disabled, "{lang:?}: {name} is disabled behind a dialog");
            for events in testkit::pointer_click(at) {
                h.run(events);
            }
        }
        h.settle();
        assert!(!h.app.tftp.open && !h.app.sim.has_ask(), "{lang:?}: a click behind the dialog did nothing");
        // Back to normal when the dialog is gone: the same button works.
        h.click(i18n::t("common.btn_cancel"));
        assert!(h.app.dialog.is_none());
        h.click(crate::text::TFTP);
        assert!(h.app.tftp.open, "{lang:?}: live again");
    }
}

/// SRF-2: behind an open card the scrim is the only shade, once. The panels keep opaque fills while their content is
/// disabled; a root `Ui` disabled before them drew the fills half transparent, and the window far darker.
#[test]
fn the_scrim_is_the_only_shade_behind_an_open_dialog() {
    for (theme, tab) in
        [(egui::Theme::Light, false), (egui::Theme::Dark, false), (egui::Theme::Light, true), (egui::Theme::Dark, true)]
    {
        let mut h = H::new(vec2(1600.0, 900.0), &[]);
        h.ctx.set_theme(theme);
        // With a tab the terminal paints its own dark background: it stays opaque under the scrim too, so
        // the light surface does not show through it.
        if tab {
            h.open_raw(closed_port(), "t");
        }
        h.app.open_new_dialog(ConnectionKind::Serial);
        // Enough passes for the scrim's fade-in to end.
        for _ in 0..60 {
            h.run(Vec::new());
        }
        fn walk(s: &egui::Shape, found: &mut Vec<egui::Color32>) {
            match s {
                egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, found)),
                egui::Shape::Rect(r) if r.rect.width() >= 1000.0 && r.rect.height() >= 30.0 && r.fill.a() > 0 => {
                    found.push(r.fill)
                }
                _ => {}
            }
        }
        let mut large = Vec::new();
        for c in &h.out.shapes {
            walk(&c.shape, &mut large);
        }
        let scrim = worker_ui::card::scrim_color(&h.ctx);
        assert_eq!(large.iter().filter(|c| **c == scrim).count(), 1, "{theme:?}: one scrim: {large:?}");
        let panels: Vec<_> = large.iter().filter(|c| **c != scrim).collect();
        assert!(panels.len() >= 2, "{theme:?}: the status bar and the central panel: {large:?}");
        assert!(panels.iter().all(|c| c.a() == 255), "{theme:?} tab {tab}: opaque fills: {large:?}");
    }
}
