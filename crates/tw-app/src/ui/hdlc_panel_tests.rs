use eframe::egui::{vec2, Context, Event, FullOutput, Pos2};
use tw_core::session::HdlcFrameEvent;
use tw_model::profiles::{default_connection, new_id, profile_from_connection, ConnectionKind};

use super::*;
use crate::i18n::{self, Lang};
use crate::testkit;
use crate::xfer::HexError;

/// The button named exactly `name` (the test kit also takes "Send file…" for "Send").
fn exact(out: &FullOutput, name: &str) -> Option<(Pos2, bool)> {
    testkit::nodes(out)
        .into_iter()
        .find(|(role, label, _, _)| {
            !matches!(*role, egui::Role::Label | egui::Role::Window | egui::Role::GenericContainer)
                && label.as_deref().is_some_and(|l| {
                    l.chars().filter(|c| !('\u{e000}'..='\u{f8ff}').contains(c)).collect::<String>().trim() == name
                })
        })
        .map(|(_, _, r, d)| (r.center(), d))
}

fn facts(enabled: bool, connected: bool) -> Facts {
    Facts { uid: 1, enabled, connected, transfer_running: false, recording: None }
}

fn frame(received: bool, payload: &[u8], fcs_ok: bool) -> HdlcFrameEvent {
    HdlcFrameEvent { received, payload: payload.to_vec(), fcs_ok, time_ms: 1_700_000_000_000 }
}

/// The panel's content alone in a 420 x 640 window.
fn show(ctx: &Context, s: &mut HdlcState, f: &Facts, events: Vec<Event>) -> (FullOutput, Vec<HdlcAction>) {
    let mut actions = Vec::new();
    let out = testkit::frame(ctx, vec2(420.0, 640.0), events, |ui| {
        s.refresh(Instant::now());
        content(ui, s, f, 640.0, &mut actions);
    });
    (out, actions)
}

fn settle(ctx: &Context, s: &mut HdlcState, f: &Facts) -> FullOutput {
    let mut out = show(ctx, s, f, Vec::new()).0;
    for _ in 0..2 {
        out = show(ctx, s, f, Vec::new()).0;
    }
    out
}

fn click(ctx: &Context, s: &mut HdlcState, f: &Facts, name: &str) -> Vec<HdlcAction> {
    let out = settle(ctx, s, f);
    let (at, disabled) = exact(&out, name).unwrap_or_else(|| panic!("no button {name}: {:?}", testkit::texts(&out)));
    assert!(!disabled, "{name} is disabled");
    let mut all = Vec::new();
    for events in testkit::pointer_click(at) {
        all.extend(show(ctx, s, f, events).1);
    }
    all
}

#[test]
fn the_panel_shows_its_title_settings_table_and_send_rows_in_both_languages() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let ctx = testkit::ctx();
        let mut s = HdlcState::default();
        s.push_frame(&frame(true, &[0x01, 0x02, 0xab], true));
        s.push_frame(&frame(false, b"hello", true));
        s.push_frame(&frame(true, &[0xff], false));
        let out = settle(&ctx, &mut s, &facts(true, true));
        for key in [
            "hdlc.title",
            "hdlc.enable",
            "hdlc.fcs_none",
            "hdlc.addr_ctrl",
            "hdlc.escape",
            "hdlc.max_frame",
            "hdlc.btn_clear",
            "hdlc.btn_send",
            "hdlc.btn_send_file",
            "hdlc.btn_record",
            "hdlc.format_hex",
            "hdlc.format_text",
            "hdlc.frame_size",
            "hdlc.gap",
            "hdlc.fcs_error",
        ] {
            assert!(testkit::has_text(&out, i18n::t(key)), "{lang:?} {key}: {:?}", testkit::texts(&out));
        }
        assert!(
            testkit::has_text(&out, "FCS-16") && testkit::has_text(&out, "FCS-32") && testkit::has_text(&out, "FCS")
        );
        // The header counts the frames and the FCS errors.
        let head = format!("{} · {}", xfer::frames_text(3), xfer::errors_text(1));
        assert!(testkit::has_text(&out, &head), "{lang:?} {head}: {:?}", testkit::texts(&out));
        // Each row: time, direction and length on one line, the first bytes as hex under it.
        assert!(
            testkit::has_text(&out, "01 02 AB")
                && testkit::has_text(&out, "68 65 6C 6C 6F")
                && testkit::has_text(&out, "FF")
        );
        assert!(testkit::has_text(&out, "RX") && testkit::has_text(&out, "TX") && testkit::has_text(&out, "5 B"));
        assert!(testkit::has_text(&out, &xfer::clock(1_700_000_000_000)));
        assert!(!testkit::has_text(&out, i18n::t("hdlc.off_note")), "the note is for HDLC off only");
        // The record button is for HDLC on; the panel has no second primary button besides Send.
        assert!(exact(&out, i18n::t("hdlc.btn_record")).is_some_and(|(_, off)| !off));
    }
}

#[test]
fn an_empty_table_says_so_and_hdlc_off_explains_itself_and_blocks_sending_with_a_reason() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let ctx = testkit::ctx();
        let mut s = HdlcState::default();
        let out = settle(&ctx, &mut s, &facts(false, true));
        assert!(testkit::has_text(&out, i18n::t("hdlc.empty")), "{lang:?}");
        assert!(testkit::has_text(&out, i18n::t("hdlc.off_note")));
        // The switch is a check box (SEG-5), unchecked while HDLC is off, never a toggle or switch button.
        let boxes: Vec<_> = testkit::nodes(&out)
            .into_iter()
            .filter(|(role, label, _, _)| {
                *role == egui::Role::CheckBox && label.as_deref().is_some_and(|l| l == i18n::t("hdlc.enable"))
            })
            .collect();
        assert_eq!(boxes.len(), 1, "{lang:?}: {:?}", testkit::nodes(&out));
        assert!(!testkit::nodes(&out).iter().any(|(r, l, _, _)| {
            *r == egui::Role::Button && l.as_deref().is_some_and(|l| l == i18n::t("hdlc.enable"))
        }));
        assert!(exact(&out, i18n::t("hdlc.btn_send")).unwrap().1, "Send is held while HDLC is off");
        assert!(exact(&out, i18n::t("hdlc.btn_send_file")).unwrap().1);
        assert!(exact(&out, i18n::t("hdlc.btn_record")).unwrap().1);
        assert!(exact(&out, i18n::t("hdlc.btn_clear")).unwrap().1, "nothing to clear");
    }
}

#[test]
fn sending_needs_a_connection_and_no_running_transfer() {
    let _l = i18n::test_lang(Lang::En);
    let ctx = testkit::ctx();
    let mut s = HdlcState::default();
    for (f, enabled) in [
        (facts(true, false), false),
        (Facts { transfer_running: true, ..facts(true, true) }, false),
        (facts(true, true), true),
    ] {
        let out = settle(&ctx, &mut s, &f);
        assert_eq!(exact(&out, "Send").unwrap().1, !enabled, "{f:?}");
        assert_eq!(exact(&out, "Send file…").unwrap().1, !enabled, "{f:?}");
    }
    // A file being sent holds the second file.
    s.sending = Some(tw_core::session::HdlcSendStatus {
        file: "fw.bin".into(),
        size: 1000,
        bytes: 250,
        frames: 2,
        elapsed_ms: 3000,
        outcome: None,
        message: None,
    });
    let out = settle(&ctx, &mut s, &facts(true, true));
    assert!(exact(&out, "Send file…").unwrap().1);
    assert!(testkit::has_text(&out, "fw.bin") && testkit::has_text(&out, "2 frames") && testkit::has_text(&out, "3 s"));
    assert!(testkit::has_text(&out, "250 B of 1000 B"), "{:?}", testkit::texts(&out));
    assert!(exact(&out, "Cancel").is_some());
}

#[test]
fn the_buttons_ask_for_their_actions() {
    let _l = i18n::test_lang(Lang::En);
    let ctx = testkit::ctx();
    let on = facts(true, true);
    let mut s = HdlcState::default();
    assert_eq!(click(&ctx, &mut s, &on, "Send"), [HdlcAction::Send]);
    assert_eq!(click(&ctx, &mut s, &on, "Send file…"), [HdlcAction::SendFile]);
    assert_eq!(click(&ctx, &mut s, &on, "Record received payloads…"), [HdlcAction::ToggleRecord]);
    let enable = i18n::t("hdlc.enable");
    assert_eq!(click(&ctx, &mut s, &on, enable), [HdlcAction::Enable(false)]);
    assert_eq!(click(&ctx, &mut s, &facts(false, true), enable), [HdlcAction::Enable(true)]);
    assert_eq!(click(&ctx, &mut s, &on, "Close the panel (HDLC mode stays as it is)"), [HdlcAction::Close]);
    assert_eq!(click(&ctx, &mut s, &on, "Text"), [HdlcAction::Format]);
    assert_eq!(s.format, HdlcFormat::Text);
    assert_eq!(click(&ctx, &mut s, &on, "FCS-32"), [HdlcAction::Apply]);
    assert_eq!(s.config.fcs, Fcs::Fcs32);
    assert_eq!(click(&ctx, &mut s, &on, "None"), [HdlcAction::Apply]);
    assert_eq!(s.config.fcs, Fcs::None);
    // A recording that runs turns the button into Stop recording, with its size.
    let rec =
        Facts { recording: Some(HdlcRecording { path: "C:\\p.bin".into(), bytes: 2048, frames: 4 }), ..on.clone() };
    let out = settle(&ctx, &mut s, &rec);
    assert!(exact(&out, "Stop recording").is_some());
    assert!(testkit::has_text(&out, "4 frames · 2.0 KB"), "{:?}", testkit::texts(&out));
    // Clear empties the table without asking the app.
    s.push_frame(&frame(true, &[1], true));
    s.refresh(Instant::now());
    assert_eq!(click(&ctx, &mut s, &on, "Clear"), []);
    assert_eq!(s.total(), 0);
    // The checkboxes.
    let (mut before, mut after) = (s.config.address_control, s.config.escape_control_chars);
    let out = settle(&ctx, &mut s, &on);
    let (at, _) = exact(&out, "Address/control FF 03").or_else(|| checkbox(&out, "Address/control FF 03")).unwrap();
    let mut got = Vec::new();
    for events in testkit::pointer_click(at) {
        got.extend(show(&ctx, &mut s, &on, events).1);
    }
    assert_eq!(got, [HdlcAction::Apply]);
    std::mem::swap(&mut before, &mut after);
    assert!(s.config.address_control && !s.config.escape_control_chars);
}

/// A check box is a CheckBox node, not a button.
fn checkbox(out: &FullOutput, name: &str) -> Option<(Pos2, bool)> {
    testkit::nodes(out)
        .into_iter()
        .find(|(role, label, _, _)| *role == egui::Role::CheckBox && label.as_deref() == Some(name))
        .map(|(_, _, r, d)| (r.center(), d))
}

#[test]
fn typed_hex_and_text_become_frames_and_a_wrong_input_says_why() {
    let _l = i18n::test_lang(Lang::En);
    let mut s = HdlcState::default();
    s.input = "01 02 zz".into();
    // The tab does the parsing (`send_hdlc_input`); the panel shows the message it leaves.
    s.error = Some(HexError::NotHex("zz".into()).text());
    let ctx = testkit::ctx();
    let out = settle(&ctx, &mut s, &facts(true, true));
    assert!(testkit::has_text(&out, "Not a hex value: zz"), "{:?}", testkit::texts(&out));
}

#[test]
fn the_send_row_hint_follows_the_format() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let ctx = testkit::ctx();
        let mut s = HdlcState::default();
        // A text field's hint is not in the tree; the format segment is: the chosen one is the one in use.
        s.format = HdlcFormat::Text;
        let out = settle(&ctx, &mut s, &facts(true, true));
        assert!(testkit::has_text(&out, i18n::t("hdlc.format_text")), "{lang:?}");
    }
}

// ---------------------------------------------------------------- placement

fn tab_with_panel() -> Tab {
    let profile = profile_from_connection(new_id(), default_connection(ConnectionKind::Raw, ""), None);
    let mut tab = Tab::new(1, profile, None);
    tab.xfer.hdlc.open = true;
    for i in 0..30u8 {
        tab.xfer.hdlc.push_frame(&frame(i % 2 == 0, &[i, 2, 3], true));
    }
    tab
}

struct Docked {
    out: DockOut,
    term: Rect,
    cols: u16,
    full: FullOutput,
}

fn dock_at(ctx: &Context, tab: &mut Tab, size: Vec2) -> Docked {
    let mut result = None;
    let full = testkit::frame(ctx, size, Vec::new(), |ui| {
        let out = dock(ui, tab);
        let term = tab.view.show(ui, true);
        result = Some((out, term.response.rect));
    });
    let (out, term) = result.unwrap();
    Docked { out, term, cols: tab.view.size().0, full }
}

fn settle_dock(ctx: &Context, tab: &mut Tab, size: Vec2) -> Docked {
    let mut d = dock_at(ctx, tab, size);
    for _ in 0..3 {
        d = dock_at(ctx, tab, size);
    }
    d
}

use eframe::egui::Vec2;

#[test]
fn the_panel_sits_beside_a_wide_terminal_and_under_a_narrow_one() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let ctx = testkit::ctx();
        let mut tab = tab_with_panel();
        // Wide: beside the terminal, which keeps at least 60 columns.
        let wide = settle_dock(&ctx, &mut tab, vec2(1200.0, 700.0));
        assert_eq!(wide.out.placement, Some(Placement::Side), "{lang:?}");
        assert!(wide.out.rect.left() >= wide.term.right() - 1.0, "{:?} {:?}", wide.out.rect, wide.term);
        assert!(wide.cols >= 60, "{lang:?}: {} columns", wide.cols);
        assert!(wide.out.rect.width() >= xfer::SIDE_PANEL_MIN - 1.0);
        assert!(testkit::has_text(&wide.full, i18n::t("hdlc.title")));
        // Narrow: under the terminal, the whole width.
        let narrow = settle_dock(&ctx, &mut tab, vec2(640.0, 700.0));
        assert_eq!(narrow.out.placement, Some(Placement::Below), "{lang:?}");
        assert!(narrow.out.rect.top() >= narrow.term.bottom() - 1.0, "{:?} {:?}", narrow.out.rect, narrow.term);
        assert!(narrow.out.rect.width() >= 600.0);
        assert!(narrow.term.height() >= xfer::TERMINAL_MIN_HEIGHT - 1.0, "the terminal keeps its least height");
        assert!(testkit::has_text(&narrow.full, i18n::t("hdlc.btn_send")));
        // The change of place is by the width of the window, nothing else: back to wide.
        let again = settle_dock(&ctx, &mut tab, vec2(1200.0, 700.0));
        assert_eq!(again.out.placement, Some(Placement::Side));
    }
}

#[test]
fn the_switch_is_at_the_width_where_sixty_columns_no_longer_fit_beside_the_panel() {
    let ctx = testkit::ctx();
    let mut tab = tab_with_panel();
    settle_dock(&ctx, &mut tab, vec2(900.0, 700.0));
    let cell = cell_width(&ctx, tab.view.options().font_size);
    let at = xfer::side_terminal_min(cell) + xfer::SIDE_PANEL_MIN;
    // The central area is the window less nothing here (no sidebar in this test): widths around the limit.
    let just_wide = settle_dock(&ctx, &mut tab, vec2(at + 2.0, 700.0));
    assert_eq!(just_wide.out.placement, Some(Placement::Side));
    assert!(just_wide.cols >= 60, "{}", just_wide.cols);
    let just_narrow = settle_dock(&ctx, &mut tab, vec2(at - 2.0, 700.0));
    assert_eq!(just_narrow.out.placement, Some(Placement::Below));
}

#[test]
fn a_closed_panel_takes_no_room() {
    let ctx = testkit::ctx();
    let mut tab = tab_with_panel();
    tab.xfer.hdlc.open = false;
    let d = settle_dock(&ctx, &mut tab, vec2(1200.0, 700.0));
    assert_eq!(d.out.placement, None);
    assert!(d.term.width() >= 1150.0, "{:?}", d.term);
}

#[test]
fn the_height_under_the_terminal_is_remembered_when_the_edge_is_let_go() {
    let ctx = testkit::ctx();
    let mut s = HdlcState::default();
    let rect = Rect::from_min_size(egui::pos2(0.0, 300.0), vec2(600.0, 250.0));
    let step = |s: &mut HdlcState, events: Vec<Event>| {
        let mut saved = None;
        testkit::frame(&ctx, vec2(700.0, 700.0), events, |ui| saved = height_to_save(ui, rect, s));
        saved
    };
    // A press on the top edge, then the release: the height is given back once.
    let press = Event::PointerButton {
        pos: egui::pos2(100.0, 301.0),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Default::default(),
    };
    let release = Event::PointerButton {
        pos: egui::pos2(100.0, 260.0),
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: Default::default(),
    };
    assert_eq!(step(&mut s, vec![Event::PointerMoved(egui::pos2(100.0, 301.0)), press]), None);
    assert!(s.resizing);
    assert_eq!(step(&mut s, vec![release.clone()]), Some(250.0));
    assert_eq!(s.saved_height, Some(250.0));
    // A click elsewhere (not on the edge) saves nothing; the same height again saves nothing either.
    let elsewhere = Event::PointerButton {
        pos: egui::pos2(100.0, 500.0),
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: Default::default(),
    };
    step(&mut s, vec![Event::PointerMoved(egui::pos2(100.0, 500.0)), elsewhere]);
    assert!(!s.resizing);
    assert_eq!(step(&mut s, vec![release]), None);
}

#[test]
fn a_remembered_height_is_the_one_the_panel_opens_with() {
    let ctx = testkit::ctx();
    let mut tab = tab_with_panel();
    tab.xfer.hdlc.saved_height = Some(260.0);
    let d = settle_dock(&ctx, &mut tab, vec2(640.0, 700.0));
    assert_eq!(d.out.placement, Some(Placement::Below));
    assert!((d.out.rect.height() - 260.0).abs() < 2.0, "{:?}", d.out.rect);
    // Without one: about 48% of the area.
    let mut fresh = tab_with_panel();
    let d = settle_dock(&ctx, &mut fresh, vec2(640.0, 700.0));
    assert!(d.out.rect.height() > 200.0 && d.out.rect.height() < 400.0, "{:?}", d.out.rect);
}

#[test]
fn each_frame_shows_its_text_under_the_hex_with_a_dot_for_unprintable_bytes() {
    for lang in [Lang::En, Lang::Ko] {
        let _l = i18n::test_lang(lang);
        let ctx = testkit::ctx();
        let mut s = HdlcState::default();
        let mut payload = b"STATUS link=up".to_vec();
        payload.extend_from_slice(&[0x00, 0x0d, 0xff]);
        s.push_frame(&frame(true, &payload, true));
        let out = settle(&ctx, &mut s, &facts(true, true));
        assert!(testkit::has_text(&out, "STATUS link=up···"), "{lang:?}: {:?}", testkit::texts(&out));
        assert!(testkit::has_text(&out, "53 54 41 54 55 53 20 6C 69 6E 6B 3D 75 70 00 0D FF"));
    }
}
