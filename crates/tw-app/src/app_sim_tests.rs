//! Screen tests of the Simulator (RULES: `run_frame` tests, English and Korean) and of its app state: the
//! panel, the rules, the problems, the hit counts, the files with fake dialog answers, the questions before
//! unsaved rules are lost, and one real run against a TCP listener of the test on 127.0.0.1. No serial port.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use eframe::egui::{vec2, Event, FullOutput, Modifiers, Vec2, ViewportCommand};
use serde_json::json;
use tw_model::profiles::{new_id, parse_quick_connect, profile_from_connection};
use tw_model::sim::{new_action, new_rule, Action, ActionType, TriggerKind};

use super::*;
use crate::i18n::{self, Lang};
use crate::testkit::{self, button, has_text};

const WINDOW: Vec2 = vec2(1200.0, 760.0);

static NEXT: AtomicU32 = AtomicU32::new(0);

fn tmp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "tw-sim-{name}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

struct S {
    ctx: Context,
    app: App,
    size: Vec2,
    out: FullOutput,
    dir: PathBuf,
}

impl S {
    fn new() -> S {
        S::with_settings(|_| {})
    }

    /// `prepare` changes `settings.json` before the app reads it.
    fn with_settings(prepare: impl FnOnce(&mut tw_model::settings::Settings)) -> S {
        let dir = tmp_dir("app");
        let mut st = tw_model::settings::Settings::default();
        prepare(&mut st);
        tw_model::settings::save(&dir, &st).unwrap();
        let ctx = testkit::ctx();
        let app = App::new(&ctx, dir.clone());
        let mut s = S { ctx, app, size: WINDOW, out: FullOutput::default(), dir };
        s.settle();
        s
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

    /// The last button of that name (a confirmation window is drawn after what is under it).
    fn click_last(&mut self, name: &str) {
        // Everything behind a window is disabled: the enabled button is the window's.
        let at = testkit::nodes(&self.out)
            .into_iter()
            .rfind(|(role, label, _, disabled)| {
                *role == egui::accesskit::Role::Button
                    && !disabled
                    && label.as_deref().is_some_and(|l| l.trim() == name)
            })
            .unwrap_or_else(|| panic!("no button {name}: {:?}", testkit::texts(&self.out)))
            .2
            .center();
        self.click_at(at);
    }

    /// The enabled buttons called `name`, top to bottom, left to right (the tree is not in screen order).
    fn buttons(&self, name: &str) -> Vec<egui::Pos2> {
        let mut v: Vec<_> = testkit::nodes(&self.out)
            .into_iter()
            .filter(|(r, l, _, d)| {
                *r == egui::accesskit::Role::Button && !d && l.as_deref().is_some_and(|l| l.trim() == name)
            })
            .map(|n| n.2.center())
            .collect();
        v.sort_by(|a, b| (a.y.round(), a.x).partial_cmp(&(b.y.round(), b.x)).unwrap());
        v
    }

    /// Clicks the first (top left) enabled button called `name`.
    fn click_first(&mut self, name: &str) {
        let at = *self.buttons(name).first().unwrap_or_else(|| panic!("no button {name}: {:?}", self.texts()));
        self.click_at(at);
    }

    fn has(&self, text: &str) -> bool {
        has_text(&self.out, text)
    }

    fn wait(&mut self, what: &str, cond: impl Fn(&mut App) -> bool) {
        let start = Instant::now();
        while !cond(&mut self.app) {
            assert!(start.elapsed() < Duration::from_secs(8), "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(20));
            self.run(Vec::new());
        }
        self.settle();
    }

    /// Opens a raw TCP tab to `port` and returns its core id.
    fn open_raw(&mut self, port: u16) -> String {
        let c = parse_quick_connect(&format!("raw 127.0.0.1:{port}")).unwrap();
        self.app.open_profile(profile_from_connection(new_id(), c, Some("Device")), None);
        self.settle();
        self.app.tabs.last().unwrap().core_id.clone()
    }

    /// A tab that never connects (nothing listens), for tests of the rules alone.
    fn open_idle(&mut self) -> String {
        self.open_raw(9)
    }

    fn id(&self) -> String {
        self.app.tabs[self.app.active.unwrap()].core_id.clone()
    }

    fn uid(&self) -> u64 {
        self.app.tabs[self.app.active.unwrap()].uid
    }

    fn sim(&mut self) -> &mut tw_model::simstore::SimTab {
        let id = self.id();
        self.app.sim.store.get(&id)
    }

    /// The Simulator button of the status bar.
    fn open_panel(&mut self) {
        self.click(i18n::t("sim.status"));
        assert!(self.sim().panel_open);
    }

    /// A fake answer of a file dialog.
    fn answer(&mut self, purpose: FilePurpose, path: Option<PathBuf>) {
        self.app.bus.send(AppEvent::File { purpose, path });
        self.settle();
    }

    fn texts(&self) -> Vec<String> {
        testkit::texts(&self.out)
    }
}

impl Drop for S {
    fn drop(&mut self) {
        self.app.shutdown();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn rule(trigger: &str, actions: Vec<Action>) -> tw_model::sim::Rule {
    let mut r = new_rule();
    r.trigger.value = trigger.into();
    r.actions = actions;
    r
}

fn send(text: &str) -> Action {
    Action::SendText { text: text.into() }
}

fn repeat(count: f64, actions: Vec<Action>) -> Action {
    Action::Repeat { count: Some(count), actions }
}

// ---------------------------------------------------------------- the panel

#[test]
fn the_status_bar_button_opens_the_panel_in_both_languages_and_it_starts_empty() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut s = S::new();
        s.open_idle();
        assert!(!s.has(i18n::t("sim.btn_start")), "{lang:?}: closed at first");
        s.open_panel();
        for key in [
            "sim.btn_start",
            "sim.btn_new",
            "sim.btn_open",
            "sim.btn_save",
            "sim.btn_save_as",
            "sim.btn_export",
            "sim.btn_add_rule",
            "sim.state_stopped",
            "sim.untitled",
            "sim.col_when",
            "sim.col_do",
            "sim.col_if",
            "sim.col_hits",
            "sim.empty_none",
        ] {
            assert!(s.has(i18n::t(key)), "{lang:?} {key}: {:?}", s.texts());
        }
        // Nothing to start yet: the reason is on the disabled button.
        let (_, disabled) = button(&s.out, i18n::t("sim.btn_start")).unwrap();
        assert!(disabled, "{lang:?}");
        // The panel closes with its own button, and the toggle shows it again.
        s.click(i18n::t("sim.hide_tip"));
        assert!(!s.sim().panel_open && !s.has(i18n::t("sim.btn_start")));
        s.open_panel();
    }
}

#[test]
fn rules_are_added_edited_ordered_and_deleted_in_the_table() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut s = S::new();
        s.open_idle();
        s.open_panel();
        s.click(i18n::t("sim.btn_add_rule"));
        s.click(i18n::t("sim.btn_add_rule"));
        assert_eq!(s.sim().file.rules.len(), 2);
        assert_eq!(s.sim().selected, Some(1), "{lang:?}: the new rule is selected");
        assert!(s.has(i18n::t("sim.no_actions")) && s.has(i18n::t("sim.rules_hint")));
        {
            let t = s.sim();
            t.file.rules[0].trigger.value = "AT\\r".into();
            t.file.rules[0].actions = vec![send("OK\\r\\n")];
            t.file.rules[1].trigger.kind = TriggerKind::Hex;
            t.file.rules[1].trigger.value = "AA ?? 01".into();
            t.file.rules[1].actions = vec![Action::SendHex { hex: "06".into() }];
            t.file.rules[1].enabled = false;
            t.selected = Some(0);
        }
        s.settle();
        // The Do column is the summary of the actions; the editor shows the selected rule's actions.
        let do_cell = i18n::model_msg(&tw_model::sim::action_msg(&Action::SendText { text: "OK\\r\\n".into() }));
        assert!(s.has(&do_cell), "{lang:?}: {do_cell}: {:?}", s.texts());
        assert!(s.has(i18n::t("sim.act_send_text")) && s.has(i18n::t("sim.btn_add_action")));
        // Move the first rule down: the order changes and the selection follows it.
        s.click_first(i18n::t("sim.rule_down_tip"));
        assert_eq!(s.sim().file.rules[1].trigger.value, "AT\\r");
        assert_eq!(s.sim().selected, Some(1));
        // Delete the one without actions at once; a rule with actions asks first.
        let t = s.sim();
        t.file.rules[0].actions.clear();
        t.file.rules[0].enabled = true;
        s.settle();
        s.click_first(i18n::t("sim.rule_delete_tip"));
        assert_eq!(s.sim().file.rules.len(), 1, "{lang:?}");
        s.click_first(i18n::t("sim.rule_delete_tip"));
        assert!(s.app.sim.has_ask() && s.has(&i18n::tf("sim.delete_rule_text", &[("n", "1")])), "{lang:?}");
        assert_eq!(s.sim().file.rules.len(), 1);
        s.click_last(i18n::t("common.btn_cancel"));
        assert_eq!(s.sim().file.rules.len(), 1);
        s.click_first(i18n::t("sim.rule_delete_tip"));
        s.click_last(i18n::t("common.btn_delete"));
        assert!(s.sim().file.rules.is_empty() && s.sim().selected.is_none());
        assert!(s.has(i18n::t("sim.empty_none")));
    }
}

#[test]
fn nested_actions_are_edited_in_place_to_three_levels() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut s = S::new();
        s.open_idle();
        s.open_panel();
        let deep = repeat(2.0, vec![repeat(3.0, vec![repeat(4.0, vec![send("x{i}{j}{k}")])])]);
        let until = Action::RepeatUntil {
            until: tw_model::sim::Until::Received,
            pattern: tw_model::sim::Pattern { kind: tw_model::sim::PatternKind::Text, value: "GO".into() },
            max: Some(5.0),
            actions: vec![Action::Sleep { ms: Some(10.0) }],
        };
        let wait = Action::WaitFor {
            pattern: tw_model::sim::Pattern { kind: tw_model::sim::PatternKind::Byte, value: "06".into() },
            timeout_ms: Some(500.0),
        };
        {
            let t = s.sim();
            t.file
                .rules
                .push(rule("GO", vec![deep, until, wait, Action::Log { text: "got {rx}".into() }, Action::Stop]));
            t.selected = Some(0);
        }
        s.settle();
        for key in [
            "sim.act_repeat",
            "sim.act_repeat_until",
            "sim.act_wait_for",
            "sim.act_send_text",
            "sim.act_sleep",
            "sim.act_log",
            "sim.hint_stop",
            "sim.btn_add_inside",
            "sim.unit_times",
            "sim.unit_at_most",
            "sim.unit_timeout",
        ] {
            assert!(s.has(i18n::t(key)), "{lang:?} {key}: {:?}", s.texts());
        }
        // Three levels are fine: no problem is reported.
        assert!(s.sim().problems().is_empty(), "{:?}", s.sim().problems());
        // A fourth level is a problem the badge reports.
        s.sim().file.rules[0].actions =
            vec![repeat(2.0, vec![repeat(2.0, vec![repeat(2.0, vec![repeat(2.0, vec![send("x")])])])])];
        s.settle();
        assert!(!s.sim().problems().is_empty());
        assert!(
            s.texts().iter().any(|t| t.contains(": #1 ")),
            "{lang:?}: the badge names the problem: {:?}",
            s.texts()
        );
    }
}

#[test]
fn the_action_buttons_add_move_indent_and_delete() {
    let _l = i18n::test_lang(Lang::En);
    let mut s = S::with_settings(|st| st.set_panel_height("sim", Some(600.0)));
    s.size = vec2(1200.0, 1000.0);
    s.settle();
    s.open_idle();
    s.open_panel();
    s.sim().file.rules.push(rule("A", vec![repeat(2.0, vec![]), send("b"), send("c")]));
    s.sim().selected = Some(0);
    s.settle();
    // The second action moves into the repeat above it ("Move into the repeat above" is on the rows that can).
    let into: Vec<_> = testkit::nodes(&s.out)
        .into_iter()
        .filter(|(r, l, _, d)| *r == egui::accesskit::Role::Button && l.as_deref() == Some(i18n::t("sim.in_tip")) && !d)
        .collect();
    assert_eq!(into.len(), 1, "only the action under the repeat can go in: {into:?}");
    s.click_at(into[0].2.center());
    match &s.sim().file.rules[0].actions[0] {
        Action::Repeat { actions, .. } => assert_eq!(actions.as_slice(), [send("b")]),
        a => panic!("{a:?}"),
    }
    assert_eq!(s.sim().file.rules[0].actions.len(), 2);
    // Out of the repeat again, then delete the last action.
    let out_btn: Vec<_> = testkit::nodes(&s.out)
        .into_iter()
        .filter(|(r, l, _, d)| {
            *r == egui::accesskit::Role::Button && l.as_deref() == Some(i18n::t("sim.out_tip")) && !d
        })
        .collect();
    assert_eq!(out_btn.len(), 1);
    s.click_at(out_btn[0].2.center());
    assert_eq!(s.sim().file.rules[0].actions.len(), 3);
    let dels = s.buttons(i18n::t("sim.delete_tip"));
    assert_eq!(dels.len(), 3, "the repeat, b and c each have one");
    s.click_at(dels[2]);
    assert_eq!(s.sim().file.rules[0].actions.len(), 2);
    // The add menu of the editor adds a Send text action at the end.
    s.click(i18n::t("sim.btn_add_action"));
    s.click(i18n::t("sim.act_send_hex"));
    assert!(
        matches!(s.sim().file.rules[0].actions.last(), Some(Action::SendHex { .. })),
        "{:?}",
        s.sim().file.rules[0].actions
    );
    // Add inside the repeat.
    s.click(i18n::t("sim.btn_add_inside"));
    s.click(i18n::t("sim.act_stop"));
    assert!(matches!(&s.sim().file.rules[0].actions[0], Action::Repeat { actions, .. } if actions == &[Action::Stop]));
    let _ = (new_action(ActionType::Stop), send("z"));
}

#[test]
fn a_problem_marks_the_badge_blocks_start_and_export_and_goes_away_when_fixed() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut s = S::new();
        let _l2 = &lang;
        s.open_idle();
        s.open_panel();
        {
            let t = s.sim();
            let mut bad = rule("ZZ", vec![send("ok")]);
            bad.trigger.kind = TriggerKind::Hex;
            t.file.rules.push(bad);
            t.selected = Some(0);
        }
        s.settle();
        let probs = s.sim().problems();
        assert_eq!(probs.len(), 1, "{probs:?}");
        let badge = format!("{}: #1 {}", i18n::t("sim.problem_one"), i18n::model_msg(&probs[0].message));
        assert!(s.texts().iter().any(|t| t.contains(&badge)), "{lang:?} {badge}: {:?}", s.texts());
        if lang == Lang::Ko {
            // The problem as the badge and the table show it: no English word but what the user typed.
            let line = s.texts().into_iter().find(|t| t.contains(&badge)).unwrap();
            let words: Vec<String> = line
                .split(|c: char| !c.is_ascii_alphanumeric())
                .filter(|w| w.chars().any(|c| c.is_ascii_alphabetic()) && *w != "ZZ")
                .map(str::to_string)
                .collect();
            assert!(words.is_empty(), "{line}");
        }
        let (_, start_off) = button(&s.out, i18n::t("sim.btn_start")).unwrap();
        let (_, export_off) = button(&s.out, i18n::t("sim.btn_export")).unwrap();
        assert!(start_off && export_off, "{lang:?}");
        // Why Start is off: the 0.3.2 sentence.
        assert_eq!(
            crate::ui::sim_panel::cannot_start(s.sim(), true),
            Some(i18n::model_msg(&tw_model::msg::Msg::new("model.cannot_problem")))
        );
        // A second problem: the count says so.
        let mut bad2 = rule("YY", vec![]);
        bad2.trigger.kind = TriggerKind::Byte;
        s.sim().file.rules.push(bad2);
        s.settle();
        let two = format!("{}: #1", i18n::tf("sim.problems_n", &[("n", "2")]));
        assert!(s.texts().iter().any(|t| t.contains(&two)), "{lang:?} {two}: {:?}", s.texts());
        let why = crate::ui::sim_panel::cannot_start(s.sim(), true).unwrap();
        assert_eq!(
            why,
            i18n::model_msg(&tw_model::msg::Msg::new("model.cannot_problems").with_str("n", 2)),
            "{lang:?}"
        );
        if lang == Lang::En {
            assert_eq!(why, "2 problems: fix the fields marked in red");
        }
        // Fixed: no badge, Export works again.
        s.sim().file.rules[0].trigger.value = "AA ?? 01".into();
        s.sim().file.rules[1].trigger.value = "05".into();
        s.settle();
        assert!(s.sim().problems().is_empty());
        assert!(!s.texts().iter().any(|t| t.contains(i18n::t("sim.problem_one"))));
        let (_, export_off) = button(&s.out, i18n::t("sim.btn_export")).unwrap();
        assert!(!export_off);
        // A disabled rule's problem does not block.
        s.sim().file.rules[1].trigger.value = "nothex".into();
        s.sim().file.rules[1].enabled = false;
        s.settle();
        assert_eq!(s.sim().problems().len(), 1);
        let (_, export_off) = button(&s.out, i18n::t("sim.btn_export")).unwrap();
        assert!(!export_off, "{lang:?}: only enabled rules block");
    }
}

#[test]
fn hit_counts_follow_the_runs_notifications_and_only_enabled_rules_show_them() {
    let _l = i18n::test_lang(Lang::En);
    let mut s = S::new();
    s.open_idle();
    s.open_panel();
    {
        let t = s.sim();
        t.file.rules.push(rule("A", vec![]));
        t.file.rules.push(rule("B", vec![]));
        t.file.rules.push(rule("C", vec![]));
        t.file.rules[1].enabled = false;
    }
    s.settle();
    // No run yet: no counts, only the empty mark.
    // The empty marks, one per row (a text is both a label and a value node, and a row cut at the panel's
    // bottom may show only one of the two).
    let marks = |s: &S| {
        let mut tops: Vec<i32> = testkit::text_rects(&s.out)
            .into_iter()
            .filter(|(t, _)| t == "–")
            .map(|(_, r)| r.top().round() as i32)
            .collect();
        tops.sort_unstable();
        tops.dedup();
        tops.len()
    };
    let before = marks(&s);
    assert_eq!(before, 3, "one mark for each rule");
    s.sim().run = Some(7);
    s.sim().running = true;
    assert!(s
        .app
        .sim
        .on_notify(7, &json!({"running": true, "hits": [{"rule": 1, "hits": 4}, {"rule": 2, "hits": 9}]})));
    s.settle();
    assert_eq!(marks(&s), 1, "only the disabled rule keeps the mark");
    let texts = s.texts();
    assert!(texts.iter().any(|t| t == "4"), "{texts:?}");
    // Rule 2 is disabled: its count is not shown; rule 3 has none yet: 0.
    assert!(!texts.iter().any(|t| t == "9"), "{texts:?}");
    assert!(texts.iter().any(|t| t == "0"));
    assert!(s.has(i18n::t("sim.state_running")));
    // A notification of another run, or without hits, is not ours.
    assert!(!s.app.sim.on_notify(8, &json!({"hits": [{"rule": 1, "hits": 5}]})));
    assert!(!s.app.sim.on_notify(7, &json!({"running": false})));
    // Other rules: the old counts would sit on the wrong rows.
    s.app.sim.store.new_file(&s.id());
    s.settle();
    assert!(s.sim().hits.is_empty());
}

#[test]
fn the_dirty_marker_and_the_title_follow_the_rules_and_the_file() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut s = S::new();
        s.open_idle();
        s.open_panel();
        assert!(!s.has("●"), "clean at first");
        s.click(i18n::t("sim.btn_add_rule"));
        assert!(s.has("●"), "{lang:?}");
        assert!(s.has(i18n::t("sim.untitled")));
    }
}

#[test]
fn the_simulator_toggle_folds_into_more_in_a_narrow_window_and_lights_while_running() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut s = S::new();
        s.open_idle();
        let name = i18n::t("sim.status");
        assert!(button(&s.out, name).is_some(), "{lang:?}: {:?}", s.texts());
        s.size = vec2(340.0, 700.0);
        s.settle();
        assert!(button(&s.out, name).is_none(), "{lang:?}: folded");
        let (tier, more, _, _) = s.app.last.status.clone().unwrap();
        assert!(tier >= 1 && more);
        // The More menu has it as a check box that toggles the panel.
        let more_btn: Vec<_> = testkit::nodes(&s.out)
            .into_iter()
            .filter(|(_, l, _, _)| l.as_deref() == Some("\u{e0b6}"))
            .map(|n| n.2.center())
            .collect();
        assert_eq!(more_btn.len(), 1, "{lang:?}: {more_btn:?}");
        s.click_at(more_btn[0]);
        let boxes = |s: &S| {
            testkit::nodes(&s.out)
                .into_iter()
                .filter(|(r, l, _, _)| *r == egui::accesskit::Role::CheckBox && l.as_deref() == Some(name))
                .map(|n| n.2.center())
                .collect::<Vec<_>>()
        };
        let at = boxes(&s);
        assert_eq!(at.len(), 1, "{lang:?}: {:?}", s.texts());
        s.click_at(at[0]);
        assert!(s.sim().panel_open, "{lang:?}");
        assert!(s.has(i18n::t("sim.btn_start")));
    }
}

// ---------------------------------------------------------------- files

fn write_twsim(dir: &Path, name: &str, trigger: &str, reply: &str) -> PathBuf {
    let mut f = tw_model::sim::new_file();
    f.rules.push(rule(trigger, vec![send(reply)]));
    let p = dir.join(name);
    std::fs::write(&p, tw_model::sim::serialize_sim_file(&f)).unwrap();
    p
}

#[test]
fn save_as_save_open_and_recent_work_with_fake_dialog_answers_in_both_languages() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut s = S::new();
        s.open_idle();
        s.open_panel();
        s.sim().file.rules.push(rule("AT\\r", vec![send("OK\\r\\n")]));
        s.settle();
        assert!(s.has("●"));
        // Save as: asks for a path (suggestion simulator.twsim); the answer without an extension gets one.
        s.click(i18n::t("sim.btn_save_as"));
        assert_eq!(s.app.sim.asked.len(), 1);
        assert_eq!(s.app.sim.asked[0].0, "save");
        assert_eq!(s.app.sim.asked[0].1, i18n::t("sim.save_title"));
        assert_eq!(s.app.sim.asked[0].2, Some(PathBuf::from("simulator.twsim")));
        let uid = s.uid();
        s.answer(FilePurpose::SimSave { uid }, Some(s.dir.join("modem")));
        let saved = s.dir.join("modem.twsim");
        assert!(saved.is_file(), "{lang:?}");
        assert_eq!(s.sim().path.as_deref(), Some(saved.display().to_string().as_str()));
        assert!(!s.has("●") && s.has("modem.twsim"), "{lang:?}: {:?}", s.texts());
        assert!(s.has(i18n::t("sim.saved")));
        // The recent list is kept in settings.json.
        let kept = tw_model::settings::load(&s.dir).settings;
        assert_eq!(kept.recent_sims, vec![saved.display().to_string()]);
        // Save again: no question, the file changes.
        s.sim().file.rules[0].actions = vec![send("NO\\r\\n")];
        s.settle();
        assert!(s.has("●"));
        s.click(i18n::t("sim.btn_save"));
        assert_eq!(s.app.sim.asked.len(), 1, "a file with a path is written at once");
        assert!(std::fs::read_to_string(&saved).unwrap().contains("NO\\\\r\\\\n"));
        assert!(!s.has("●"));
        // A cancelled dialog changes nothing.
        s.click(i18n::t("sim.btn_save_as"));
        assert_eq!(s.app.sim.asked.len(), 2);
        assert_eq!(s.app.sim.asked[1].2.as_deref(), Some(saved.as_path()));
        s.answer(FilePurpose::SimSave { uid }, None);
        assert_eq!(s.sim().path.as_deref(), Some(saved.display().to_string().as_str()));
        // Open another file: clean rules open at once.
        let other = write_twsim(&s.dir, "other.twsim", "HI", "HELLO");
        s.click(i18n::t("sim.btn_open"));
        assert_eq!(s.app.sim.asked.len(), 3);
        assert_eq!(s.app.sim.asked[2].0, "open");
        s.answer(FilePurpose::SimOpen { uid }, Some(other.clone()));
        assert_eq!(s.sim().file.rules[0].trigger.value, "HI");
        assert!(s.has("other.twsim") && !s.has("●"));
        let kept = tw_model::settings::load(&s.dir).settings;
        assert_eq!(kept.recent_sims, vec![other.display().to_string(), saved.display().to_string()]);
        // The recent files come back in order, by their menu entries.
        s.app.apply_sim(&s.id(), SimAction::OpenRecent(saved.display().to_string()));
        s.settle();
        assert_eq!(s.sim().file.rules[0].trigger.value, "AT\\r");
    }
}

#[test]
fn opening_asks_first_when_rules_are_unsaved_and_cancel_is_the_focused_answer() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut s = S::new();
        s.open_idle();
        s.open_panel();
        s.sim().file.rules.push(rule("AT", vec![]));
        s.settle();
        let uid = s.uid();
        s.click(i18n::t("sim.btn_open"));
        let q = i18n::tf("sim.discard_open", &[("name", i18n::t("sim.untitled"))]);
        assert!(s.has(&q) && s.has(i18n::t("sim.discard_title")), "{lang:?}: {:?}", s.texts());
        assert!(s.app.sim.asked.is_empty(), "the dialog waits for the answer");
        // Cancel and Discard, Cancel on the right-hand side first: [Cancel][Discard]. Enter takes the
        // focused button: Cancel.
        let (cancel, _) = button(&s.out, i18n::t("common.btn_cancel")).unwrap();
        let (discard, _) = button(&s.out, i18n::t("sim.btn_discard")).unwrap();
        assert!(cancel.x < discard.x, "{lang:?}");
        assert!(s.ctx.memory(|m| m.focused()).is_some(), "{lang:?}: a button has the focus");
        s.click_last(i18n::t("common.btn_cancel"));
        assert!(!s.app.sim.has_ask() && s.app.sim.asked.is_empty() && s.sim().dirty());
        // Discard: the file dialog opens.
        s.click(i18n::t("sim.btn_open"));
        s.click_last(i18n::t("sim.btn_discard"));
        assert_eq!(s.app.sim.asked.len(), 1);
        // A file that is not a simulator file: an error toast, the rules stay.
        let bad = s.dir.join("notes.txt");
        std::fs::write(&bad, "x").unwrap();
        s.answer(FilePurpose::SimOpen { uid }, Some(bad.clone()));
        assert!(s.sim().dirty() && s.sim().file.rules.len() == 1);
        assert!(
            s.texts().iter().any(|t| t.contains("notes.txt")),
            "{lang:?}: the error toast names the file: {:?}",
            s.texts()
        );
        // New: also asks, and a yes starts over.
        s.click(i18n::t("sim.btn_new"));
        assert!(s.has(&i18n::tf("sim.discard_new", &[("name", i18n::t("sim.untitled"))])));
        s.click_last(i18n::t("sim.btn_discard"));
        assert!(s.sim().file.rules.is_empty() && !s.sim().dirty());
    }
}

#[test]
fn only_the_eight_newest_recent_files_are_kept() {
    let _l = i18n::test_lang(Lang::En);
    let mut s = S::new();
    s.open_idle();
    let id = s.id();
    let uid = s.uid();
    for i in 0..10 {
        let p = write_twsim(&s.dir, &format!("r{i}.twsim"), "A", "B");
        s.answer(FilePurpose::SimOpen { uid }, Some(p));
    }
    let kept = tw_model::settings::load(&s.dir).settings.recent_sims;
    assert_eq!(kept.len(), 8, "{kept:?}");
    assert!(kept[0].ends_with("r9.twsim") && kept[7].ends_with("r2.twsim"));
    assert_eq!(s.app.sim.store.recent, kept);
    let _ = id;
    // The list is read at the next start.
    s.app.sim = sim_app::SimUi::new(&s.app.settings);
    assert_eq!(s.app.sim.store.recent, kept);
}

#[test]
fn export_as_script_asks_for_a_path_adds_js_and_is_blocked_by_problems() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut s = S::new();
        s.open_idle();
        s.open_panel();
        s.sim().file.rules.push(rule("PING", vec![send("PONG")]));
        s.settle();
        let uid = s.uid();
        s.click(i18n::t("sim.btn_export"));
        assert_eq!(s.app.sim.asked.len(), 1);
        assert_eq!(s.app.sim.asked[0].1, i18n::t("sim.export_title"));
        // Untitled rules suggest "Untitled.js" like 0.3.2; the answer without an extension gets .js.
        assert_eq!(s.app.sim.asked[0].2, Some(PathBuf::from("Untitled.js")));
        s.answer(FilePurpose::SimExport { uid }, Some(s.dir.join("pingpong")));
        let js = std::fs::read_to_string(s.dir.join("pingpong.js")).unwrap();
        assert!(js.contains("PING") && js.contains("tab.simulator"), "{js}");
        assert!(s.has(i18n::t("sim.exported")), "{lang:?}: {:?}", s.texts());
        // The generated code is what Start runs.
        let plan = s.app.sim.store.export_plan(&s.id()).unwrap();
        assert_eq!(plan.code, js);
        // A cancelled dialog writes nothing; a second export after it still works.
        s.click(i18n::t("sim.btn_export"));
        s.answer(FilePurpose::SimExport { uid }, None);
        assert!(!s.dir.join("Untitled.js").exists());
    }
}

// ---------------------------------------------------------------- closing

/// One frame with the window's close request set, as the OS close button makes it.
fn close_request(s: &mut S) -> Vec<ViewportCommand> {
    let mut input =
        egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, s.size)), ..Default::default() };
    input.viewports.insert(
        egui::ViewportId::ROOT,
        egui::ViewportInfo { events: vec![egui::ViewportEvent::Close], ..Default::default() },
    );
    let app = &mut s.app;
    let mut out = s.ctx.run_ui(input, |ui| app.show(ui));
    out.textures_delta.clear();
    let commands = out.viewport_output.values().flat_map(|v| v.commands.clone()).collect();
    s.out = out;
    commands
}

#[test]
fn closing_a_tab_with_unsaved_rules_asks_and_a_clean_tab_closes_at_once() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut s = S::new();
        s.open_idle();
        s.open_idle();
        assert_eq!(s.app.tabs.len(), 2);
        // The second tab is clean: its close button closes it.
        s.app.request_close_tab(1);
        assert_eq!(s.app.tabs.len(), 1);
        // Unsaved rules in the first: the close button asks, the shortcut too.
        s.sim().file.rules.push(rule("A", vec![]));
        s.app.request_close_tab(0);
        s.settle();
        assert_eq!(s.app.tabs.len(), 1);
        assert!(
            s.has(&i18n::tf("sim.discard_close_tab", &[("name", i18n::t("sim.untitled"))])),
            "{lang:?}: {:?}",
            s.texts()
        );
        assert!(s.app.modal_open(), "the shortcuts wait while it is asked");
        // [Cancel] has the focus: Enter would keep the tab.
        assert!(s.ctx.memory(|m| m.focused()).is_some(), "{lang:?}: a button has the focus");
        s.click_last(i18n::t("common.btn_cancel"));
        assert_eq!(s.app.tabs.len(), 1);
        assert!(!s.app.sim.has_ask());
        // Through the tab bar: the close button of the tab, then Discard.
        let close = button(&s.out, i18n::t("tab.close_tip")).expect("tab close button").0;
        s.click_at(close);
        assert!(s.app.sim.has_ask() && s.app.tabs.len() == 1, "{lang:?}");
        s.click_last(i18n::t("common.btn_cancel"));
        assert_eq!(s.app.tabs.len(), 1);
        s.app.request_close_tab(0);
        s.settle();
        s.click_last(i18n::t("sim.btn_discard"));
        assert!(s.app.tabs.is_empty(), "{lang:?}");
        assert!(s.app.sim.store.peek("tab1").is_none(), "the rules go with the tab");
    }
}

#[test]
fn closing_the_window_cancels_the_close_and_asks_tab_by_tab() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut s = S::new();
        s.open_idle();
        let first = s.id();
        s.open_idle();
        // Clean: the close request goes through.
        let cmds = close_request(&mut s);
        assert!(!cmds.iter().any(|c| matches!(c, ViewportCommand::CancelClose)), "{lang:?}");
        assert!(!s.app.sim.has_ask());
        // Two tabs with unsaved rules.
        s.app.sim.store.get(&first).file.rules.push(rule("A", vec![]));
        s.sim().file.rules.push(rule("B", vec![]));
        let cmds = close_request(&mut s);
        assert!(cmds.iter().any(|c| matches!(c, ViewportCommand::CancelClose)), "{lang:?}: {cmds:?}");
        s.settle();
        let q = i18n::tf("sim.discard_close_window", &[("name", i18n::t("sim.untitled"))]);
        assert!(s.has(&q), "{lang:?}: {:?}", s.texts());
        // A second close request while asking does not pile up questions.
        close_request(&mut s);
        assert_eq!(s.app.sim.ask.len(), 2);
        // The first "no" ends it: nothing closes, nothing else is asked.
        s.click_last(i18n::t("common.btn_cancel"));
        assert!(!s.app.sim.has_ask());
        let cmds = close_request(&mut s);
        assert!(cmds.iter().any(|c| matches!(c, ViewportCommand::CancelClose)));
        s.settle();
        // Yes to both: the window is closed for good.
        s.click_last(i18n::t("sim.btn_discard"));
        assert!(s.app.sim.has_ask(), "the second tab is asked too");
        let mut closed = Vec::new();
        let app = &mut s.app;
        let (at, _) = button(&s.out, i18n::t("sim.btn_discard")).unwrap();
        let _ = app;
        for events in testkit::pointer_click(at) {
            let app = &mut s.app;
            let out = testkit::frame(&s.ctx, s.size, events, |ui| app.show(ui));
            closed.extend(out.viewport_output.values().flat_map(|v| v.commands.clone()));
        }
        assert!(closed.iter().any(|c| matches!(c, ViewportCommand::Close)), "{lang:?}: {closed:?}");
        // The close request that follows is let through.
        let cmds = close_request(&mut s);
        assert!(!cmds.iter().any(|c| matches!(c, ViewportCommand::CancelClose)), "{lang:?}");
    }
}

// ---------------------------------------------------------------- the height

#[test]
fn the_panel_opens_at_the_remembered_height_and_remembers_a_new_one() {
    let _l = i18n::test_lang(Lang::En);
    let mut s = S::with_settings(|st| st.set_panel_height("sim", Some(220.0)));
    s.open_idle();
    s.open_panel();
    let h = s.app.sim.rect.height();
    assert!((h - 220.0).abs() < 3.0, "{h}");
    // Drag the top edge up by 60 points and let go: the new height is written to settings.json.
    let top = s.app.sim.rect.top();
    let x = s.app.sim.rect.center().x;
    let events = |pos: egui::Pos2, pressed: bool| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    s.run(vec![Event::PointerMoved(egui::pos2(x, top + 1.0))]);
    s.run(vec![events(egui::pos2(x, top + 1.0), true)]);
    for dy in [20.0, 40.0, 60.0] {
        s.run(vec![Event::PointerMoved(egui::pos2(x, top + 1.0 - dy))]);
    }
    s.run(vec![events(egui::pos2(x, top - 59.0), false)]);
    s.settle();
    let now = s.app.sim.rect.height();
    assert!(now > 260.0, "{now}");
    let saved = tw_model::settings::load(&s.dir).settings.panel_height("sim", 0.0);
    assert!((saved - now.round() as f64).abs() < 2.0, "{saved} {now}");
}

// ---------------------------------------------------------------- a real run

/// The device side of a raw TCP tab: the test is the host that sends requests.
struct Host {
    sock: TcpStream,
}

impl Host {
    fn read_for(&mut self, ms: u64, want: usize) -> Vec<u8> {
        let until = Instant::now() + Duration::from_millis(ms);
        let mut out = Vec::new();
        let mut buf = [0u8; 256];
        while out.len() < want && Instant::now() < until {
            self.sock.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
            match self.sock.read(&mut buf) {
                Ok(0) => break,
                Ok(n) => out.extend_from_slice(&buf[..n]),
                Err(_) => {}
            }
        }
        out
    }
}

/// Opens a raw TCP tab whose other end is returned, and waits until the tab is connected.
fn connected_tab(s: &mut S) -> Host {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let accept = std::thread::spawn(move || listener.accept().unwrap().0);
    s.open_raw(port);
    let sock = accept.join().unwrap();
    s.wait("the tab to connect", |a| a.tabs.last().is_some_and(|t| t.state.link() == LinkState::Connected));
    Host { sock }
}

#[test]
fn a_simulator_answers_a_trigger_on_a_raw_tcp_tab_counts_hits_and_stops() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut s = S::new();
        let mut host = connected_tab(&mut s);
        s.open_panel();
        {
            let t = s.sim();
            t.file.rules.push(rule("PING", vec![send("PONG\\r\\n")]));
            t.file.rules.push(rule("", vec![send("READY\\r\\n")]));
            t.file.rules[1].trigger.kind = TriggerKind::Start;
        }
        s.settle();
        assert!(!button(&s.out, i18n::t("sim.btn_start")).unwrap().1, "{lang:?}: can start");
        s.click(i18n::t("sim.btn_start"));
        assert!(s.sim().running && s.sim().run.is_some(), "{lang:?}");
        s.wait("the simulator to run", |a| a.sim.store.peek("tab1").is_some_and(|t| t.running));
        assert!(s.has(i18n::t("sim.state_running")) && button(&s.out, i18n::t("sim.btn_stop")).is_some());
        // On start: READY. Then the trigger: PONG.
        let got = host.read_for(3000, 7);
        assert_eq!(got, b"READY\r\n", "{lang:?}");
        host.sock.write_all(b"xxPING").unwrap();
        let mut reply = Vec::new();
        let start = Instant::now();
        while reply.len() < 6 && start.elapsed() < Duration::from_secs(5) {
            s.run(Vec::new());
            reply.extend(host.read_for(100, 6 - reply.len()));
        }
        assert_eq!(reply, b"PONG\r\n", "{lang:?}");
        // The hit counts come back through the run's notifications.
        s.wait("hit counts", |a| a.sim.store.peek("tab1").is_some_and(|t| t.hits.get(&1) == Some(&1)));
        assert!(matches!(s.sim().hits.get(&2), None | Some(&1)), "{:?}", s.sim().hits);
        assert!(s.texts().iter().any(|t| t == "1"), "{lang:?}: {:?}", s.texts());
        // The panel can be hidden: the simulator keeps answering.
        s.click(i18n::t("sim.hide_tip"));
        assert!(!s.has(i18n::t("sim.btn_stop")));
        assert!(s.sim().running);
        host.sock.write_all(b"PING").unwrap();
        let again = host.read_for(3000, 6);
        assert_eq!(again, b"PONG\r\n", "{lang:?}: hidden but running");
        // Changing the rules while it runs asks for a restart; Restart runs the new ones.
        s.open_panel();
        let first_run = s.sim().run;
        s.sim().file.rules[0].actions = vec![send("PANG\\r\\n")];
        s.settle();
        assert!(s.has(i18n::t("sim.btn_restart_apply")), "{lang:?}: {:?}", s.texts());
        s.click(i18n::t("sim.btn_restart_apply"));
        s.wait("the restart", |a| a.sim.store.peek("tab1").is_some_and(|t| t.running && t.run != first_run));
        assert!(!s.has(i18n::t("sim.btn_restart_apply")));
        let ready = host.read_for(3000, 7);
        assert_eq!(ready, b"READY\r\n", "the new run starts again");
        host.sock.write_all(b"PING").unwrap();
        assert_eq!(host.read_for(3000, 6), b"PANG\r\n", "{lang:?}");
        // Stop.
        s.click(i18n::t("sim.btn_stop"));
        s.wait("the stop", |a| a.sim.store.peek("tab1").is_some_and(|t| !t.running));
        assert!(s.has(i18n::t("sim.state_stopped")) && button(&s.out, i18n::t("sim.btn_start")).is_some());
        host.sock.write_all(b"PING").unwrap();
        assert!(host.read_for(400, 6).is_empty(), "a stopped simulator is silent");
        // Closing the tab while it runs stops the run.
        s.click(i18n::t("sim.btn_start"));
        s.wait("the second start", |a| a.sim.store.peek("tab1").is_some_and(|t| t.running));
        let run = s.sim().run.unwrap();
        let _ = run;
        s.app.close_tab(0);
        assert!(s.app.sim.store.peek("tab1").is_none());
    }
}

#[test]
fn start_needs_a_connected_tab_and_says_why_otherwise() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut s = S::new();
        s.open_idle();
        s.open_panel();
        s.sim().file.rules.push(rule("A", vec![]));
        s.settle();
        let (_, off) = button(&s.out, i18n::t("sim.btn_start")).unwrap();
        assert!(off);
        assert_eq!(
            crate::ui::sim_panel::cannot_start(s.sim(), false),
            Some(i18n::model_msg(&tw_model::msg::Msg::new("model.cannot_not_connected")))
        );
        s.sim().file.rules.clear();
        assert_eq!(
            crate::ui::sim_panel::cannot_start(s.sim(), true),
            Some(i18n::model_msg(&tw_model::msg::Msg::new("model.cannot_no_rule")))
        );
        let _ = new_id();
    }
}

#[test]
fn a_restart_waits_for_the_old_run_to_end_and_the_notification_is_ignored_for_other_runs() {
    let _l = i18n::test_lang(Lang::En);
    let mut s = S::new();
    s.open_idle();
    let id = s.id();
    s.app.sim.store.get(&id).run = Some(3);
    s.app.sim.store.get(&id).running = true;
    s.app.sim.restart.push(id.clone());
    // A run that is not ours ending changes nothing.
    s.app.sim_run_state(9, false);
    assert!(s.app.sim.restart.contains(&id));
    // Ours ends: the restart is taken (it cannot start on the idle tab, which only says so).
    s.app.sim_run_state(3, false);
    assert!(s.app.sim.restart.is_empty() && !s.sim().running);
}

#[test]
fn every_simulator_key_the_screens_use_has_both_languages() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        for (key, args) in [
            ("sim.status_tip_running", vec![("name", "m")]),
            ("sim.start_tip", vec![("tab", "t")]),
            ("sim.problems_n", vec![("n", "3")]),
            ("sim.problems_more", vec![("n", "3")]),
            ("sim.problem_where_action", vec![("path", "1.2")]),
            ("sim.editor_title", vec![("n", "1"), ("what", "\"A\"")]),
            ("sim.editor_title_start", vec![("n", "1")]),
            ("sim.delete_rule_text", vec![("n", "1")]),
            ("sim.discard_new", vec![("name", "m")]),
            ("sim.err_open", vec![("reason", "r")]),
        ] {
            let text = i18n::tf(key, &args);
            assert!(!text.contains('{') && text != key, "{lang:?} {key}: {text}");
        }
    }
}

// ---------------------------------------------------------------- the rule table (T5-B fix 1)

#[test]
fn the_rule_table_header_cells_line_up_with_the_row_cells_and_nothing_scrolls_sideways_at_1200() {
    use eframe::egui::accesskit::Role;
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let mut s = S::new();
        s.size = vec2(1200.0, 760.0);
        s.open_idle();
        s.open_panel();
        s.click(i18n::t("sim.btn_add_rule"));
        s.click(i18n::t("sim.btn_add_rule"));
        {
            let t = s.sim();
            t.file.rules[0].trigger.value = "AT\r".into();
            t.file.rules[0].actions = vec![send(&"long text ".repeat(30)), Action::Sleep { ms: Some(5.0) }];
            t.file.rules[1].trigger.kind = TriggerKind::Hex;
            t.file.rules[1].trigger.value = "AA 55".into();
            t.file.rules[1].actions = vec![send("OK")];
        }
        s.settle();
        let nodes = testkit::nodes(&s.out);
        let left_of = |role: Role, label: Option<&str>| -> Vec<f32> {
            let mut v: Vec<f32> = nodes
                .iter()
                .filter(|(r, l, _, _)| *r == role && label.is_none_or(|x| l.as_deref() == Some(x)))
                .map(|n| n.2.left())
                .collect();
            v.sort_by(f32::total_cmp);
            v
        };
        let header = |key: &str| {
            testkit::text_rects(&s.out)
                .into_iter()
                .find(|(t, _)| t == i18n::t(key))
                .map(|n| n.1)
                .unwrap_or_else(|| panic!("{lang:?}: no header {key}"))
        };
        let (on, when, do_, if_, hits) = (
            header("sim.col_on"),
            header("sim.col_when"),
            header("sim.col_do"),
            header("sim.col_if"),
            header("sim.col_hits"),
        );
        let rows = |role: Role| -> Vec<eframe::egui::Rect> {
            nodes
                .iter()
                .filter(|(r, l, b, _)| *r == role && l.is_none() && b.top() > on.bottom())
                .map(|n| n.2)
                .collect()
        };
        // Cells of a row start at the header's x: the check box, the trigger kind, the "If running" box.
        let boxes = left_of(Role::CheckBox, Some(&format!("{} 1", i18n::t("sim.col_on"))));
        assert!((boxes[0] - on.left()).abs() < 1.5, "{lang:?}: On {boxes:?} {on:?}");
        let combos: Vec<_> = rows(Role::ComboBox);
        assert!(combos.iter().any(|r| (r.left() - when.left()).abs() < 1.5), "{lang:?}: When {when:?} {combos:?}");
        let ifs: Vec<f32> = nodes
            .iter()
            .filter(|(r, l, _, _)| *r == Role::ComboBox && l.as_deref() == Some(i18n::t("sim.if_tip")))
            .map(|n| n.2.left())
            .collect();
        assert!(ifs.len() == 2 && ifs.iter().all(|x| (x - if_.left()).abs() < 1.5), "{lang:?}: If {if_:?} {ifs:?}");
        // The Do cell and the hits cell are in their header's column as well.
        let labels: Vec<_> =
            nodes.iter().filter(|(r, _, b, _)| *r == Role::Label && b.top() > on.bottom() && b.top() < 520.0).collect();
        assert!(labels.iter().any(|(_, _, b, _)| (b.left() - do_.left()).abs() < 1.5), "{lang:?}: Do {do_:?}");
        assert!(labels.iter().any(|(_, _, b, _)| (b.left() - hits.left()).abs() < 1.5), "{lang:?}: Hits {hits:?}");
        // No horizontal scroll bar, and nothing of a row leaves the window's panel.
        assert!(
            !nodes.iter().any(|(r, _, b, _)| *r == Role::ScrollBar && b.width() > b.height()),
            "{lang:?}: scroll bar"
        );
        let delete_right = nodes
            .iter()
            .filter(|(r, l, _, _)| *r == Role::Button && l.as_deref() == Some(i18n::t("sim.rule_delete_tip")))
            .map(|n| n.2.right())
            .fold(0.0, f32::max);
        assert!(delete_right > 0.0 && delete_right <= 1200.0 - 8.0, "{lang:?}: delete button at {delete_right}");
    }
}

// ---------------------------------------------------------------- file dialog filters (T5-B fix 4)

#[test]
fn file_dialog_filters_name_the_kind_and_keep_all_files_in_both_languages() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let all = files::Filter::all();
        assert!(all.exts.is_empty() && all.name == i18n::t("files.filter_all"), "{lang:?}");
        let scripts = files::Filter::scripts();
        assert_eq!((scripts[0].exts.clone(), scripts[1].clone()), (vec!["js".to_string()], all.clone()));
        assert!(scripts[0].name.contains("*.js"), "{lang:?}: {}", scripts[0].name);
        // Rules open and save as .twsim; an export is a script.
        for purpose in [FilePurpose::SimOpen { uid: 1 }, FilePurpose::SimSave { uid: 1 }] {
            let f = sim_filters(purpose);
            assert_eq!(f[0].exts, vec!["twsim".to_string()], "{lang:?}");
            assert!(f[0].name.contains("*.twsim") && f[1] == all);
        }
        assert_eq!(sim_filters(FilePurpose::SimExport { uid: 1 }), scripts, "{lang:?}");
    }
}

/// 0.3.2 parity: a click anywhere on a rule's row selects that rule (not only on its number or Do text),
/// and a choice in a drop-down list that lies over another row does not select that other row.
#[test]
fn a_click_anywhere_on_a_rule_row_selects_it() {
    let _l = i18n::test_lang(Lang::En);
    let mut s = S::new();
    s.open_idle();
    s.open_panel();
    s.sim().file.rules.push(rule("A", vec![]));
    s.sim().file.rules.push(rule("B", vec![]));
    s.sim().selected = Some(1);
    s.settle();
    let sorted = |s: &S, role: Option<egui::accesskit::Role>, label: Option<&str>| {
        let mut v: Vec<egui::Rect> = testkit::nodes(&s.out)
            .into_iter()
            .filter(|(r, l, _, _)| {
                role.is_none_or(|want| *r == want) && label.is_none_or(|want| l.as_deref() == Some(want))
            })
            .map(|n| n.2)
            .collect();
        v.sort_by(|a, b| (a.top().round(), a.left()).partial_cmp(&(b.top().round(), b.left())).unwrap());
        v
    };
    // Row 1, just left of its Move up button: the Hits cell and the gap after it (no widget that clicks).
    let up = sorted(&s, None, Some(i18n::t("sim.rule_up_tip")));
    assert_eq!(up.len(), 2, "{:?}", s.texts());
    s.click_at(egui::pos2(up[0].left() - 4.0, up[0].center().y));
    assert_eq!(s.sim().selected, Some(0), "the Hits side of row 1");
    let hits = up;
    // The value field of the second row.
    let fields = sorted(&s, Some(egui::accesskit::Role::TextInput), None);
    let b = fields.iter().find(|r| r.top() > hits[0].bottom()).copied().expect("the second row's field");
    s.click_at(b.center());
    assert_eq!(s.sim().selected, Some(1), "the value field of row 2");
    assert_eq!(s.sim().file.rules[1].trigger.value, "B", "a click does not change the field");
    // The first row's trigger kind list, opened; its "Hex" item lies over the rows below.
    // The When lists are the left column of lists; the first of them is row 1's.
    let combos = sorted(&s, Some(egui::accesskit::Role::ComboBox), None);
    let left = combos.iter().map(|r| r.left()).fold(f32::MAX, f32::min);
    let mut kinds: Vec<egui::Rect> = combos.into_iter().filter(|r| r.left() < left + 1.0).collect();
    kinds.sort_by(|a, b| a.top().partial_cmp(&b.top()).unwrap());
    s.click_at(kinds[0].center());
    assert!(s.has(i18n::t("sim.kind_byte")), "the list is open: {kinds:?} {:?}", s.texts());
    assert_eq!(s.sim().selected, Some(0), "opening row 1's list selects row 1");
    let hex = testkit::nodes(&s.out)
        .into_iter()
        .filter(|(_, l, _, _)| l.as_deref() == Some(i18n::t("sim.kind_hex")))
        .map(|n| n.2)
        .max_by(|a, b| a.top().partial_cmp(&b.top()).unwrap())
        .expect("the Hex item");
    assert!(hex.center().y >= kinds[1].top(), "the item lies over row 2: {hex:?} {:?}", kinds[1]);
    s.click_at(hex.center());
    assert_eq!(s.sim().file.rules[0].trigger.kind, TriggerKind::Hex);
    assert_eq!(s.sim().selected, Some(0), "the list item over row 2 does not select row 2");
}

/// 0.3.2 parity: a Char value field offers the control character names (the 0.3.2 `<datalist>`), filtered
/// by what is typed; a click on a name puts it in the field, and the list over the next row does not
/// select that row.
#[test]
fn a_char_field_offers_the_control_character_names() {
    use crate::ui::sim_rule_editor::control_name_matches;
    assert_eq!(control_name_matches("").len(), tw_model::sim::CONTROL_CHARS.len());
    assert_eq!(control_name_matches("xo"), vec!["XON", "XOFF"]);
    assert_eq!(control_name_matches("x"), vec!["STX", "ETX", "XON", "XOFF"], "any part of the name");
    assert_eq!(control_name_matches(" es"), vec!["ESC"]);
    assert!(control_name_matches("ESC").is_empty(), "a whole name: nothing more to offer");

    let _l = i18n::test_lang(Lang::En);
    let mut s = S::new();
    s.open_idle();
    s.open_panel();
    let mut a = rule("", vec![]);
    a.trigger.kind = TriggerKind::Char;
    s.sim().file.rules.push(a);
    s.sim().file.rules.push(rule("B", vec![]));
    s.sim().selected = Some(0);
    s.settle();
    let item = |s: &S, name: &str| s.texts().iter().any(|t| t == name);
    assert!(!item(&s, "ESC"), "no list before the field has the keyboard");
    // Row 1's value field: the text field right of the first When list.
    let when = testkit::nodes(&s.out)
        .into_iter()
        .filter(|(r, _, _, _)| *r == egui::accesskit::Role::ComboBox)
        .map(|n| n.2)
        .min_by(|a, b| (a.left(), a.top()).partial_cmp(&(b.left(), b.top())).unwrap())
        .unwrap();
    let field = testkit::nodes(&s.out)
        .into_iter()
        .filter(|(r, _, b, _)| *r == egui::accesskit::Role::TextInput && b.left() > when.right())
        .map(|n| n.2)
        .min_by(|a, b| a.top().partial_cmp(&b.top()).unwrap())
        .unwrap();
    s.click_at(field.center());
    assert!(item(&s, "NUL") && item(&s, "ESC"), "{:?}", s.texts());
    s.run(vec![egui::Event::Text("e".into())]);
    s.settle();
    assert_eq!(s.sim().file.rules[0].trigger.value, "e");
    assert!(item(&s, "ESC") && item(&s, "ENQ") && !item(&s, "NUL"), "{:?}", s.texts());
    // The rows are 30 high now, so the list shows fewer names at once: narrow it to the one clicked below.
    s.run(vec![egui::Event::Text("s".into())]);
    s.settle();
    assert_eq!(s.sim().file.rules[0].trigger.value, "es");
    assert!(item(&s, "ESC") && !item(&s, "ENQ"), "{:?}", s.texts());
    let esc = testkit::nodes(&s.out).into_iter().find(|(_, l, _, _)| l.as_deref() == Some("ESC")).map(|n| n.2).unwrap();
    s.click_at(esc.center());
    assert_eq!(s.sim().file.rules[0].trigger.value, "ESC");
    assert!(!item(&s, "ENQ"), "the list is gone");
    assert_eq!(s.sim().selected, Some(0), "a click on the list is not a click on the row under it");
    assert!(s.sim().problems().is_empty(), "{:?}", s.sim().problems());
}
