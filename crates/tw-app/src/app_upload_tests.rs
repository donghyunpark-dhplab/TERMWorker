//! Screen tests of "Upload to board" (RULES: `run_frame` tests, English and Korean): the settings group of the
//! session dialog and what it saves, the status bar button in each state, the shortcut, the question for a tab
//! that was never saved, and the result window fed with `UploadEvent`s (no real board and no real core run:
//! the runner of the core is a separate part).

use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::SystemTime;

use eframe::egui::{self, vec2, Context, Event, FullOutput, Key, Modifiers, Vec2};
use tw_core::session::SessionEvent;
use tw_core::upload::{Phase, Stream, UploadConfig, UploadEvent, UploadStep};
use tw_core::Msg;
use tw_model::profiles::{default_connection, new_id, profile_from_connection, Connection, SessionsFile};

use super::*;
use crate::i18n::{self, Lang};
use crate::testkit::{self, button, has_text};

const WINDOW: Vec2 = vec2(1200.0, 1100.0);

static NEXT: AtomicU32 = AtomicU32::new(0);

fn tmp_dir() -> PathBuf {
    let d =
        std::env::temp_dir().join(format!("tw-upload-{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn step(command: &str, continue_on_fail: bool) -> UploadStep {
    UploadStep { enabled: true, command: command.into(), continue_on_fail }
}

fn config() -> UploadConfig {
    UploadConfig {
        files: vec!["build/fw-*.bin".into(), "extra.txt".into()],
        remote_dir: "/var/tmp".into(),
        before: vec![step("sync", false), step("mount -o remount,rw /", true)],
        after: vec![step("chmod +x {file}", false)],
    }
}

struct H {
    ctx: Context,
    app: App,
    size: Vec2,
    out: FullOutput,
    dir: PathBuf,
    /// A listener per SSH tab: the connection stays open and silent, so the tab never fails on its own.
    _listeners: Vec<TcpListener>,
}

impl H {
    /// An app whose saved sessions are one SSH session "Board" (id `b1`) with `upload` and `legacy`.
    fn new(upload: UploadConfig, legacy: bool) -> H {
        let dir = tmp_dir();
        let Connection::Ssh(mut ssh) = default_connection(ConnectionKind::Ssh, "") else { unreachable!() };
        ssh.host = "127.0.0.1".into();
        ssh.username = "root".into();
        ssh.upload = upload;
        ssh.legacy_algorithms = legacy;
        let mut file = SessionsFile::default();
        file.sessions.push(profile_from_connection("b1".into(), Connection::Ssh(ssh), Some("Board")));
        tw_model::profiles::save_sessions(&dir, &file).unwrap();
        let ctx = testkit::ctx();
        let app = App::new(&ctx, dir.clone());
        let mut h = H { ctx, app, size: WINDOW, out: FullOutput::default(), dir, _listeners: Vec::new() };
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

    fn click_at(&mut self, at: egui::Pos2) {
        for events in testkit::pointer_click(at) {
            self.run(events);
        }
        self.settle();
    }

    fn click(&mut self, name: &str) {
        let (at, disabled) =
            button(&self.out, name).unwrap_or_else(|| panic!("no button {name}: {:?}", testkit::texts(&self.out)));
        assert!(!disabled, "{name} is disabled");
        self.click_at(at);
    }

    /// Clicks the header of a fold (not a button in the tree).
    fn click_fold(&mut self, name: &str) {
        let at = testkit::nodes(&self.out)
            .into_iter()
            .find(|(r, l, _, _)| *r == egui::accesskit::Role::DisclosureTriangle && l.as_deref() == Some(name))
            .unwrap_or_else(|| panic!("no fold {name}: {:?}", testkit::texts(&self.out)))
            .2
            .center();
        self.click_at(at);
    }

    fn has(&self, text: &str) -> bool {
        has_text(&self.out, text)
    }

    fn press(&mut self, key: Key, mods: Modifiers) {
        for events in testkit::key(key, mods) {
            self.run(events);
        }
        self.settle();
    }

    /// Opens the saved SSH session as a tab (a password is given) and, with `connected`, makes its link up.
    fn open_ssh(&mut self, connected: bool) -> u64 {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        self._listeners.push(l);
        let mut p = self.app.store.get("b1").cloned().unwrap();
        if let Connection::Ssh(s) = &mut p.connection {
            s.port = port;
        }
        p.id = new_id();
        // The tab is a copy of the saved session under its own id only when it is not the saved one.
        p.id = "b1".into();
        self.app.open_profile(p, Some("x".into()));
        self.settle();
        let uid = self.app.tabs.last().unwrap().uid;
        if connected {
            self.link_up(uid);
        }
        uid
    }

    fn link_up(&mut self, uid: u64) {
        let tab = self.app.tabs.iter_mut().find(|t| t.uid == uid).unwrap();
        let _ = tab.state.on_event(&SessionEvent::Status { state: LinkState::Connected, message: None });
        self.settle();
    }

    fn open_raw(&mut self) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        self._listeners.push(l);
        let c = tw_model::profiles::parse_quick_connect(&format!("raw 127.0.0.1:{port}")).unwrap();
        self.app.open_profile(profile_from_connection(new_id(), c, Some("Raw")), None);
        self.settle();
    }

    fn send(&mut self, uid: u64, run: u64, event: UploadEvent) {
        self.app.bus.send(AppEvent::Upload { uid, run, event });
        self.settle();
    }

    fn saved_upload(&self) -> (UploadConfig, bool) {
        let file = tw_model::profiles::load_sessions(&self.dir).unwrap();
        let Connection::Ssh(s) = &file.sessions[0].connection else { panic!("not ssh") };
        (s.upload.clone(), s.legacy_algorithms)
    }
}

impl Drop for H {
    fn drop(&mut self) {
        self.app.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

// ---------------------------------------------------------------- the settings group

#[test]
fn the_session_dialog_has_the_upload_group_for_ssh_only_and_the_old_device_box() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new(config(), false);
        h.app.open_edit_dialog("b1");
        h.settle();
        // Folded at first; the old-algorithms box is in the SSH section, off by default.
        assert!(h.has(i18n::t("upload.group")), "{lang:?}: {:?}", testkit::texts(&h.out));
        assert!(h.has(i18n::t("upload.legacy")), "{lang:?}");
        assert!(!h.has(i18n::t("upload.files")), "{lang:?}: the group starts folded");
        let boxes: Vec<_> = testkit::nodes(&h.out)
            .into_iter()
            .filter(|(r, l, _, _)| {
                *r == egui::accesskit::Role::CheckBox && l.as_deref() == Some(i18n::t("upload.legacy"))
            })
            .collect();
        assert_eq!(boxes.len(), 1, "{lang:?}");
        // Unfold it: files, folder, both tables, the help and the placeholders.
        h.click_fold(i18n::t("upload.group"));
        for key in [
            "upload.files",
            "upload.files_hint",
            "upload.remote_dir",
            "upload.before",
            "upload.after",
            "upload.btn_add_step",
            "upload.help",
            "upload.placeholders",
        ] {
            assert!(h.has(i18n::t(key)), "{lang:?} {key}: {:?}", testkit::texts(&h.out));
        }
        // Three steps in two tables: a "Continue on failure" box, up, down and delete in each row.
        let count = |role: egui::accesskit::Role, label: &str| {
            testkit::nodes(&h.out).iter().filter(|(r, l, _, _)| *r == role && l.as_deref() == Some(label)).count()
        };
        assert_eq!(count(egui::accesskit::Role::CheckBox, i18n::t("upload.continue")), 3, "{lang:?}");
        assert_eq!(count(egui::accesskit::Role::Button, i18n::t("upload.step_delete_tip")), 3, "{lang:?}");
        assert_eq!(count(egui::accesskit::Role::Button, i18n::t("upload.step_up_tip")), 3, "{lang:?}");
        assert!(h.has("{file}") && h.has("{files}"), "{lang:?}: the placeholders are named");
        // Nothing of a step row sticks out of the dialog: the delete buttons end inside its right edge.
        let right_of = |label: &str| {
            testkit::nodes(&h.out)
                .iter()
                .filter(|(r, l, _, _)| *r == egui::accesskit::Role::Button && l.as_deref() == Some(label))
                .map(|n| n.2.right())
                .fold(0.0_f32, f32::max)
        };
        let edge = WINDOW.x / 2.0 + crate::ui::session_dialog::WIDTH / 2.0;
        assert!(
            edge > 0.0 && right_of(i18n::t("upload.step_delete_tip")) <= edge + 1.0,
            "{lang:?}: edge {edge}, delete {}",
            right_of(i18n::t("upload.step_delete_tip"))
        );
        // The command fields are the text inputs that start where the lowest one starts (the last step of
        // "after"); both step tables give them the same width, so their right edges are equal.
        let nodes = testkit::nodes(&h.out);
        let inputs: Vec<_> = nodes.iter().filter(|(r, _, _, _)| *r == egui::accesskit::Role::TextInput).collect();
        let lowest = inputs.iter().max_by(|a, b| a.2.top().total_cmp(&b.2.top())).unwrap().2;
        let commands: Vec<_> = inputs.iter().filter(|c| (c.2.left() - lowest.left()).abs() < 0.5).collect();
        assert_eq!(commands.len(), 3, "{lang:?}: {commands:?}");
        assert!(commands.iter().all(|c| c.2.width() > 80.0), "{lang:?}: {commands:?}");
        let right = commands[0].2.right();
        assert!(commands.iter().all(|c| (c.2.right() - right).abs() < 0.5), "{lang:?}: {commands:?}");
        // The Browse button is there where there is a file dialog.
        assert_eq!(button(&h.out, i18n::t("upload.btn_browse")).is_some(), crate::files::SUPPORTED, "{lang:?}");
        // A serial session has no such group.
        h.click(i18n::t("common.btn_cancel"));
        h.app.open_new_dialog(ConnectionKind::Serial);
        h.settle();
        assert!(!h.has(i18n::t("upload.group")) && !h.has(i18n::t("upload.legacy")), "{lang:?}");
    }
}

#[test]
fn the_upload_settings_round_trip_through_the_dialog_into_sessions_json() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new(config(), true);
        assert_eq!(h.saved_upload(), (config(), true), "{lang:?}: what the file holds at first");
        h.app.open_edit_dialog("b1");
        h.settle();
        h.click_fold(i18n::t("upload.group"));
        // Move the second "before" step up, turn "continue" off on it, add a step to "after", add a file.
        let ups: Vec<_> = testkit::nodes(&h.out)
            .into_iter()
            .filter(|(r, l, _, d)| {
                *r == egui::accesskit::Role::Button && !d && l.as_deref() == Some(i18n::t("upload.step_up_tip"))
            })
            .map(|n| n.2.center())
            .collect();
        assert_eq!(ups.len(), 1, "{lang:?}: only the second before-step can go up");
        h.click_at(ups[0]);
        let conts: Vec<_> = testkit::nodes(&h.out)
            .into_iter()
            .filter(|(r, l, _, _)| {
                *r == egui::accesskit::Role::CheckBox && l.as_deref() == Some(i18n::t("upload.continue"))
            })
            .map(|n| n.2)
            .collect();
        let first = conts.iter().min_by(|a, b| a.top().total_cmp(&b.top())).unwrap().center();
        h.click_at(first);
        h.app.bus.send(AppEvent::UploadFiles(vec![PathBuf::from("more.bin")]));
        h.settle();
        h.click(i18n::t("session.btn_save"));
        assert!(h.app.dialog.is_none(), "{lang:?}: the dialog saved and closed");
        let (saved, legacy) = h.saved_upload();
        let mut want = config();
        want.before = vec![step("mount -o remount,rw /", false), step("sync", false)];
        want.files.push("more.bin".into());
        assert_eq!(saved, want, "{lang:?}");
        assert!(legacy, "{lang:?}: the old-device box was kept");
        // The legacy box is off by default and is not written then.
        let mut d = SessionDialog::new(ConnectionKind::Ssh, Vec::new());
        assert!(matches!(d.connection(), Connection::Ssh(s) if !s.legacy_algorithms));
        d.focus_upload();
    }
}

#[test]
fn the_old_device_box_is_saved_when_ticked_and_the_group_opens_when_asked_to() {
    let _l = i18n::test_lang(Lang::En);
    let mut h = H::new(UploadConfig::default(), false);
    h.app.open_edit_dialog("b1");
    if let Some(d) = &mut h.app.dialog {
        d.focus_upload();
    }
    h.settle();
    assert!(h.has(i18n::t("upload.files")), "unfolded by the request: {:?}", testkit::texts(&h.out));
    // Tick the old-device box and save.
    let at = testkit::nodes(&h.out)
        .into_iter()
        .find(|(r, l, _, _)| *r == egui::accesskit::Role::CheckBox && l.as_deref() == Some(i18n::t("upload.legacy")))
        .map(|n| n.2.center())
        .expect("the box is on screen after the scroll to the group");
    h.click_at(at);
    h.click(i18n::t("session.btn_save"));
    assert_eq!(h.saved_upload(), (UploadConfig::default(), true));
}

// ---------------------------------------------------------------- the status bar button

#[test]
fn the_button_is_on_ssh_tabs_only_off_with_a_reason_while_down_and_stop_while_running() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let name = i18n::t("upload.btn_upload");
        let mut h = H::new(config(), false);
        // No tab, and a raw TCP tab: no button.
        assert!(button(&h.out, name).is_none(), "{lang:?}");
        h.open_raw();
        assert!(button(&h.out, name).is_none(), "{lang:?}: not on a raw tab");
        // An SSH tab that is not connected: there, but off, and it says why.
        let uid = h.open_ssh(false);
        assert_ne!(h.app.tabs.last().unwrap().state.link(), LinkState::Connected);
        let (_, disabled) = button(&h.out, name).unwrap_or_else(|| panic!("{lang:?}: {:?}", testkit::texts(&h.out)));
        assert!(disabled, "{lang:?}");
        let btn = h.app.upload_button();
        assert!(btn.visible && !btn.running && btn.blocked.as_deref() == Some(i18n::t("status.not_connected")));
        // Connected: on.
        h.link_up(uid);
        let (_, disabled) = button(&h.out, name).unwrap();
        assert!(!disabled, "{lang:?}");
        assert!(h.app.upload_button().blocked.is_none());
        // A run is going: the button is [Stop] and the Upload button is gone.
        let run = h.app.register_run(uid, config(), "Board".into(), None);
        h.settle();
        assert!(button(&h.out, name).is_none(), "{lang:?}");
        let (_, disabled) = button(&h.out, i18n::t("tftp.btn_stop")).unwrap_or_else(|| panic!("{lang:?}: no Stop"));
        assert!(!disabled);
        assert!(h.app.upload_button().running);
        // The run ends: the button is back.
        h.send(uid, run, UploadEvent::Finished { ok: true, stopped: false, error: None });
        assert!(button(&h.out, name).is_some(), "{lang:?}");
        // Another tab does not show this tab's run: the raw tab has no button at all.
        h.app.select(0);
        h.settle();
        assert!(button(&h.out, name).is_none(), "{lang:?}");
    }
}

#[test]
fn the_button_folds_into_more_with_the_other_tools() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let name = i18n::t("upload.btn_upload");
        let mut h = H::new(config(), false);
        let uid = h.open_ssh(true);
        let _ = uid;
        assert!(button(&h.out, name).is_some(), "{lang:?}: in the bar when there is room");
        h.size = vec2(340.0, 900.0);
        h.settle();
        assert!(button(&h.out, name).is_none(), "{lang:?}: folded");
        let more: Vec<_> = testkit::nodes(&h.out)
            .into_iter()
            .filter(|(_, l, _, _)| l.as_deref() == Some("\u{e0b6}"))
            .map(|n| n.2.center())
            .collect();
        assert_eq!(more.len(), 1, "{lang:?}");
        h.click_at(more[0]);
        assert!(button(&h.out, name).is_some(), "{lang:?}: an entry of the More menu: {:?}", testkit::texts(&h.out));
    }
}

#[test]
fn without_settings_the_button_opens_the_session_dialog_at_the_upload_group() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new(UploadConfig::default(), false);
        h.open_ssh(true);
        h.click(i18n::t("upload.btn_upload"));
        assert!(h.app.dialog.is_some(), "{lang:?}");
        assert!(
            h.has(i18n::t("upload.files")) && h.has(i18n::t("upload.remote_dir")),
            "{lang:?}: {:?}",
            testkit::texts(&h.out)
        );
        assert!(h.app.upload.runs.is_empty());
    }
}

#[test]
fn the_shortcut_is_ctrl_shift_enter_on_ssh_tabs_and_stays_the_terminals_elsewhere() {
    let _l = i18n::test_lang(Lang::En);
    let mut h = H::new(UploadConfig::default(), false);
    // A raw tab: the chord is not taken (the terminal sends CR as for any Enter).
    h.open_raw();
    h.press(Key::Enter, Modifiers::CTRL | Modifiers::SHIFT);
    assert!(h.app.dialog.is_none());
    // An SSH tab, connected, no settings: the same as the button.
    h.open_ssh(true);
    h.press(Key::Enter, Modifiers::CTRL | Modifiers::SHIFT);
    assert!(h.app.dialog.is_some(), "the shortcut opened the settings");
    // The plain chords of other keys are not taken: Ctrl+Enter alone does nothing here.
    h.click(i18n::t("common.btn_cancel"));
    h.press(Key::Enter, Modifiers::CTRL);
    assert!(h.app.dialog.is_none());
}

#[test]
fn a_tab_that_was_never_saved_says_to_save_it_first_and_offers_the_dialog() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new(UploadConfig::default(), false);
        // A quick-connect tab: its own id, not in the saved sessions.
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let c = tw_model::profiles::parse_quick_connect(&format!("root@127.0.0.1:{port}")).unwrap();
        assert!(matches!(c, Connection::Ssh(_)));
        h.app.open_profile(profile_from_connection(new_id(), c, None), Some("x".into()));
        h.settle();
        let uid = h.app.tabs.last().unwrap().uid;
        h.link_up(uid);
        h.click(i18n::t("upload.btn_upload"));
        assert!(h.has(i18n::t("upload.save_first")), "{lang:?}: {:?}", testkit::texts(&h.out));
        assert!(h.app.dialog.is_none());
        // The keyboard belongs to the question: the terminal's shortcuts are off.
        assert!(h.app.modal_open());
        h.click(i18n::t("upload.btn_save_session"));
        assert!(h.app.dialog.is_some() && h.has(i18n::t("upload.files")), "{lang:?}");
        assert!(!h.has(i18n::t("upload.save_first")));
        drop(l);
    }
}

// ---------------------------------------------------------------- the result window

fn picked(name: &str, size: u64) -> UploadEvent {
    UploadEvent::Picked {
        pattern: "build/*.bin".into(),
        path: PathBuf::from(format!("build/{name}")),
        modified: SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_700_000_000),
        size,
    }
}

fn started(phase: Phase, index: usize, command: &str) -> UploadEvent {
    UploadEvent::StepStarted { phase, index, command: command.into() }
}

fn done(phase: Phase, index: usize, code: Option<u32>, ok: bool, skipped: bool) -> UploadEvent {
    UploadEvent::StepDone { phase, index, code, ok, skipped_failure: skipped }
}

fn out(phase: Phase, index: usize, stream: Stream, text: &str) -> UploadEvent {
    UploadEvent::Output { phase, index, stream, bytes: text.as_bytes().to_vec() }
}

/// A connected SSH tab with a run in progress.
fn with_run(lang: Lang) -> (H, u64, u64, i18n::TestLang) {
    let guard = i18n::test_lang(lang);
    let mut h = H::new(config(), false);
    let uid = h.open_ssh(true);
    let run = h.app.register_run(uid, config(), "Board".into(), None);
    h.settle();
    (h, uid, run, guard)
}

#[test]
fn a_successful_run_shows_the_file_every_step_the_exit_codes_and_each_stream_apart() {
    for lang in [Lang::En, Lang::Ko] {
        let (mut h, uid, run, _l) = with_run(lang);
        let title = i18n::tf("upload.title", &[("tab", &h.app.tabs.last().unwrap().title())]);
        assert!(h.has(&title), "{lang:?}: {:?}", testkit::texts(&h.out));
        assert!(h.has(i18n::t("upload.file_waiting")) && h.has(i18n::t("upload.result_running")), "{lang:?}");
        // The terminal stays usable: the window is not modal.
        assert!(!h.app.modal_open() && h.app.last.terminal.is_some());
        h.send(uid, run, picked("fw-2.bin", 1536));
        h.send(uid, run, started(Phase::Before, 0, "sync"));
        h.send(uid, run, out(Phase::Before, 0, Stream::Stdout, "synced all\n"));
        h.send(uid, run, out(Phase::Before, 0, Stream::Stderr, "a warning\n"));
        h.send(uid, run, done(Phase::Before, 0, Some(0), true, false));
        h.send(uid, run, started(Phase::Before, 1, "mount -o remount,rw /"));
        h.send(uid, run, done(Phase::Before, 1, Some(1), false, true));
        h.send(uid, run, UploadEvent::Copy { file: "fw-2.bin".into(), sent: 1536, total: 1536 });
        h.send(uid, run, UploadEvent::Copied { remote_path: "/var/tmp/fw-2.bin".into() });
        h.send(uid, run, started(Phase::After, 0, "chmod +x /var/tmp/fw-2.bin"));
        h.send(uid, run, done(Phase::After, 0, Some(0), true, false));
        // Mid-run: still running, Stop is there, Close and Run again are off.
        assert!(button(&h.out, i18n::t("tftp.btn_stop")).is_some(), "{lang:?}");
        assert!(button(&h.out, i18n::t("common.btn_close")).unwrap().1, "{lang:?}: Close waits for the end");
        assert!(button(&h.out, i18n::t("upload.btn_run_again")).unwrap().1, "{lang:?}: Run again waits for the end");
        h.send(uid, run, UploadEvent::Finished { ok: true, stopped: false, error: None });
        for text in [
            "fw-2.bin",
            "1.5 KB",
            "2023-11-1",
            "sync",
            "synced all",
            "a warning",
            "chmod +x /var/tmp/fw-2.bin",
            i18n::t("upload.stdout"),
            i18n::t("upload.stderr"),
            "/var/tmp/fw-2.bin",
        ] {
            assert!(h.has(text), "{lang:?} {text}: {:?}", testkit::texts(&h.out));
        }
        for text in [
            i18n::tf("upload.exit_code", &[("code", "0")]),
            i18n::tf("upload.exit_code", &[("code", "1")]),
            i18n::tf("upload.before_n", &[("n", "2")]),
            i18n::tf("upload.after_n", &[("n", "1")]),
            i18n::t("upload.step_ok").to_string(),
            i18n::t("upload.step_continued").to_string(),
            i18n::t("upload.result_ok").to_string(),
            i18n::tf("upload.copy_heading", &[("dir", "/var/tmp")]),
        ] {
            assert!(h.has(&text), "{lang:?} {text}: {:?}", testkit::texts(&h.out));
        }
        assert!(!h.has(i18n::t("upload.result_running")), "{lang:?}");
        // After the end: Run again and Close work. Nothing was written into the shell tab.
        assert!(!button(&h.out, i18n::t("upload.btn_run_again")).unwrap().1, "{lang:?}");
        h.click(i18n::t("upload.btn_run_again"));
        assert_eq!(h.app.upload.presses, vec![uid], "{lang:?}: Run again does what the button does");
        // The window's own [Close] is the lowest button of that name (the tab strip has a close button of the
        // same name in Korean).
        let close = testkit::nodes(&h.out)
            .into_iter()
            .filter(|(r, l, _, d)| {
                *r == egui::accesskit::Role::Button && !d && l.as_deref() == Some(i18n::t("common.btn_close"))
            })
            .map(|n| n.2.center())
            .max_by(|a, b| a.y.total_cmp(&b.y))
            .expect("Close");
        h.click_at(close);
        assert!(h.app.upload.runs.is_empty(), "{lang:?}");
        assert!(!h.has(&title), "{lang:?}: the window is gone");
    }
}

#[test]
fn a_failed_step_stops_the_run_and_the_later_steps_say_not_run() {
    for lang in [Lang::En, Lang::Ko] {
        let (mut h, uid, run, _l) = with_run(lang);
        h.send(uid, run, picked("fw.bin", 10));
        h.send(uid, run, started(Phase::Before, 0, "sync"));
        h.send(uid, run, out(Phase::Before, 0, Stream::Stderr, "sync: disk full\n"));
        h.send(uid, run, done(Phase::Before, 0, Some(2), false, false));
        h.send(uid, run, UploadEvent::Finished { ok: false, stopped: false, error: Some(Msg::text("Step failed")) });
        for text in [
            i18n::t("upload.step_failed").to_string(),
            i18n::tf("upload.exit_code", &[("code", "2")]),
            "sync: disk full".to_string(),
            i18n::tf("upload.result_failed_why", &[("reason", "Step failed")]),
        ] {
            assert!(h.has(&text), "{lang:?} {text}: {:?}", testkit::texts(&h.out));
        }
        // The two steps after it never ran.
        let not_run = testkit::texts(&h.out).iter().filter(|t| t.as_str() == i18n::t("upload.step_not_run")).count();
        assert!(not_run >= 2, "{lang:?}: {not_run}: {:?}", testkit::texts(&h.out));
        assert!(!button(&h.out, i18n::t("common.btn_close")).unwrap().1, "{lang:?}");
        assert!(button(&h.out, i18n::t("tftp.btn_stop")).is_none(), "{lang:?}: no Stop after the end");
    }
}

#[test]
fn a_missing_exit_code_is_shown_as_a_failure() {
    for lang in [Lang::En, Lang::Ko] {
        let (mut h, uid, run, _l) = with_run(lang);
        h.send(uid, run, started(Phase::Before, 0, "sync"));
        // The board sent no exit status; the core may even say ok: the screen does not.
        h.send(uid, run, done(Phase::Before, 0, None, true, false));
        h.send(uid, run, UploadEvent::Finished { ok: false, stopped: false, error: None });
        assert!(h.has(i18n::t("upload.no_exit_code")), "{lang:?}: {:?}", testkit::texts(&h.out));
        assert!(h.has(i18n::t("upload.step_failed")), "{lang:?}");
        assert!(!h.has(i18n::t("upload.step_ok")), "{lang:?}");
        assert!(h.has(i18n::t("upload.result_failed")), "{lang:?}");
    }
}

#[test]
fn stopping_ends_the_run_as_stopped_and_the_running_step_with_it() {
    for lang in [Lang::En, Lang::Ko] {
        let (mut h, uid, run, _l) = with_run(lang);
        h.send(uid, run, started(Phase::Before, 0, "sleep 100"));
        // [Stop] in the window and in the bar are the same run; without a handle (no core here) nothing is sent.
        h.click(i18n::t("tftp.btn_stop"));
        h.send(uid, run, UploadEvent::Finished { ok: false, stopped: true, error: None });
        assert!(h.has(i18n::t("upload.result_stopped")), "{lang:?}: {:?}", testkit::texts(&h.out));
        assert!(h.has(i18n::t("upload.stopped_note")), "{lang:?}: the note about a command that keeps running");
        assert!(h.has(i18n::t("upload.step_stopped")), "{lang:?}");
        assert!(!h.has(i18n::t("upload.step_running")), "{lang:?}");
        assert!(!button(&h.out, i18n::t("common.btn_close")).unwrap().1, "{lang:?}");
    }
}

#[test]
fn scp_progress_shows_the_sent_and_total_bytes_and_a_bar_that_follows() {
    for lang in [Lang::En, Lang::Ko] {
        let (mut h, uid, run, _l) = with_run(lang);
        h.send(uid, run, UploadEvent::Copy { file: "fw.bin".into(), sent: 512 * 1024, total: 2 * 1024 * 1024 });
        assert!(h.has("fw.bin · 512.0 KB / 2.0 MB"), "{lang:?}: {:?}", testkit::texts(&h.out));
        let bar = |h: &H| {
            testkit::nodes(&h.out)
                .into_iter()
                .find(|(r, ..)| *r == egui::accesskit::Role::ProgressIndicator)
                .map(|n| n.2)
                .unwrap_or_else(|| panic!("{lang:?}: no progress bar"))
        };
        let quarter = bar(&h);
        assert!(quarter.width() > 100.0);
        h.send(uid, run, UploadEvent::Copy { file: "fw.bin".into(), sent: 2 * 1024 * 1024, total: 2 * 1024 * 1024 });
        assert!(h.has("fw.bin · 2.0 MB / 2.0 MB"), "{lang:?}");
        // The run of another tab, or an older run of this one, changes nothing.
        h.send(uid, run + 5, UploadEvent::Copy { file: "fw.bin".into(), sent: 1, total: 2 });
        assert!(h.has("fw.bin · 2.0 MB / 2.0 MB"), "{lang:?}: an event of another run is dropped");
    }
}

#[test]
fn output_is_kept_to_the_last_64_kb_per_stream_and_says_so() {
    let (mut h, uid, run, _l) = with_run(Lang::En);
    h.send(uid, run, started(Phase::Before, 0, "cat big"));
    for _ in 0..3 {
        h.send(
            uid,
            run,
            UploadEvent::Output { phase: Phase::Before, index: 0, stream: Stream::Stdout, bytes: vec![b'x'; 30_000] },
        );
    }
    let kept = h.app.upload.runs[&uid].steps[0].stdout.len();
    assert_eq!(kept, crate::upload_run::KEEP);
    assert!(h.has(i18n::t("upload.output_cut")));
}

#[test]
fn run_again_is_off_while_the_link_is_down() {
    for lang in [Lang::En, Lang::Ko] {
        let (mut h, uid, run, _l) = with_run(lang);
        h.send(uid, run, UploadEvent::Finished { ok: true, stopped: false, error: None });
        assert!(!button(&h.out, i18n::t("upload.btn_run_again")).unwrap().1, "{lang:?}");
        let tab = h.app.tabs.iter_mut().find(|t| t.uid == uid).unwrap();
        let _ = tab.state.on_event(&SessionEvent::Status { state: LinkState::Disconnected, message: None });
        h.settle();
        assert!(button(&h.out, i18n::t("upload.btn_run_again")).unwrap().1, "{lang:?}: disconnected");
    }
}

#[test]
fn closing_the_tab_removes_its_run() {
    let (mut h, uid, _run, _l) = with_run(Lang::En);
    assert!(h.app.upload.runs.contains_key(&uid));
    let i = h.app.tabs.iter().position(|t| t.uid == uid).unwrap();
    h.app.close_tab(i);
    assert!(h.app.upload.runs.is_empty());
}

#[test]
fn every_upload_key_the_screens_use_has_both_languages() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        for key in [
            "upload.btn_upload",
            "upload.tip",
            "upload.tip_running",
            "upload.save_first",
            "upload.btn_save_session",
            "upload.group",
            "upload.legacy",
            "upload.files",
            "upload.remote_dir",
            "upload.btn_run_again",
            "upload.result_ok",
        ] {
            let text = i18n::t(key);
            assert!(text != key && !text.is_empty(), "{lang:?} {key}");
        }
    }
}

#[test]
fn the_result_window_keeps_its_buttons_inside_the_app_window_with_a_long_output() {
    for lang in [Lang::En, Lang::Ko] {
        for size in [vec2(1200.0, 760.0), vec2(720.0, 420.0)] {
            let (mut h, uid, run, _l) = with_run(lang);
            h.size = size;
            h.settle();
            let long: String = (0..400).map(|i| format!("line {i} of a very long output from the board\n")).collect();
            for n in 0..3 {
                h.send(uid, run, picked(&format!("fw-{n}.bin"), 1536));
            }
            for (phase, index, cmd) in
                [(Phase::Before, 0, "sync"), (Phase::Before, 1, "mount"), (Phase::After, 0, "run")]
            {
                h.send(uid, run, started(phase, index, cmd));
                h.send(uid, run, out(phase, index, Stream::Stdout, &long));
                h.send(uid, run, out(phase, index, Stream::Stderr, &long));
                h.send(uid, run, done(phase, index, Some(0), true, false));
            }
            h.settle();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
            let inside = |h: &H, name: &str| {
                let rect = testkit::nodes(&h.out)
                    .into_iter()
                    .find(|(r, l, _, _)| *r == egui::Role::Button && l.as_deref() == Some(name))
                    .unwrap_or_else(|| panic!("{lang:?} {size:?}: no {name}"))
                    .2;
                assert!(screen.contains_rect(rect), "{lang:?} {size:?}: {name} at {rect:?} is outside {screen:?}");
            };
            inside(&h, i18n::t("tftp.btn_stop"));
            h.send(uid, run, UploadEvent::Finished { ok: true, stopped: false, error: None });
            h.settle();
            inside(&h, i18n::t("common.btn_close"));
            inside(&h, i18n::t("upload.btn_run_again"));
        }
    }
}

#[test]
fn a_result_window_is_drawn_only_while_its_tab_is_active_and_comes_back_with_it() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new(config(), false);
        let a = h.open_ssh(true);
        let b = h.open_ssh(true);
        let c = h.open_ssh(true);
        h.app.register_run(a, config(), "Alpha".into(), None);
        h.app.register_run(b, config(), "Beta".into(), None);
        let shows = |h: &H, name: &str| h.has(&i18n::tf("upload.title", &[("tab", name)]));
        let go = |h: &mut H, uid: u64| {
            h.app.active = h.app.tabs.iter().position(|t| t.uid == uid);
            h.settle();
        };
        go(&mut h, a);
        assert!(shows(&h, "Alpha") && !shows(&h, "Beta"), "{lang:?}: only the active tab's window");
        go(&mut h, b);
        assert!(shows(&h, "Beta") && !shows(&h, "Alpha"), "{lang:?}: switched");
        // Close B's window; A's must not turn up on C or on B.
        h.send(b, 2, UploadEvent::Finished { ok: true, stopped: false, error: None });
        h.click(i18n::t("common.btn_close"));
        assert!(!h.app.upload.runs.contains_key(&b));
        go(&mut h, c);
        assert!(!shows(&h, "Alpha") && !shows(&h, "Beta"), "{lang:?}: nothing on the third tab");
        go(&mut h, b);
        assert!(!shows(&h, "Alpha"), "{lang:?}: not on B either");
        // A's window was hidden, not lost.
        go(&mut h, a);
        assert!(shows(&h, "Alpha"), "{lang:?}: back with its tab");
    }
}

/// The progress window floats: no scrim, nothing behind it is blocked, and the terminal keeps the keyboard while it
/// is open (a run goes on while the user looks at the shell).
#[test]
fn the_progress_window_leaves_the_terminal_the_keyboard_and_blocks_nothing() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut h = H::new(config(), false);
        let uid = h.open_ssh(true);
        h.app.register_run(uid, config(), "Alpha".into(), None);
        h.settle();
        assert!(h.has(&i18n::tf("upload.title", &[("tab", "Alpha")])), "{lang:?}: the window is open");
        assert!(!h.app.modal_open(), "{lang:?}: the window is not a modal");
        assert!(!worker_ui::card::is_open(&h.ctx), "{lang:?}: no card, so no scrim");
        let focused = h.ctx.memory(|m| m.focused());
        assert!(focused.is_some(), "{lang:?}: the terminal has the keyboard");
        // The button behind the window still works, and the focus stays where it was.
        let (_, disabled) = button(&h.out, crate::text::TFTP).expect("the TFTP button");
        assert!(!disabled, "{lang:?}");
        for _ in 0..5 {
            h.run(Vec::new());
        }
        assert_eq!(h.ctx.memory(|m| m.focused()), focused, "{lang:?}: the window did not take the focus");
    }
}
