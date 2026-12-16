//! File transfer on the screen: the Transfer menu of the status bar (Send file and Receive file per protocol)
//! and the progress panel docked over the bottom right of the terminal (0.3.2 `TransferPanel`): protocol,
//! file, what it waits for, files done, a bar (indeterminate when the size is unknown), bytes, rate, time
//! left and Cancel.

use std::time::Duration;

use eframe::egui::{
    self, text::LayoutJob, Align, Align2, Area, Context, Id, Layout, Order, Rect, RichText, Sense, TextFormat,
    TextStyle, Ui,
};
use tw_core::transfer::Protocol;
use worker_ui::icons::{icon_text, Icon as WIcon, ICON_SMALL};
use worker_ui::theme::palette_of;
use worker_ui::toggle_button::{toggle_button, ToggleButton};
use worker_ui::widgets::{state_color, text_width, StateColor};

use crate::i18n::t;
use crate::tab::Tab;
use crate::ui::status_bar::StatusAction;
use crate::xfer::{self, protocol_name, Progress, RECEIVE_PROTOCOLS, SEND_PROTOCOLS};

/// What the user chose in the Transfer menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferCmd {
    Send(Protocol),
    Receive(Protocol),
}

/// The width of the progress panel.
pub const PANEL_WIDTH: f32 = 380.0;
/// The bar's height.
pub const BAR_HEIGHT: f32 = 6.0;
/// The moving part of an indeterminate bar, as a share of the bar.
pub const SWEEP_SHARE: f32 = 0.3;
/// One sweep of an indeterminate bar.
pub const SWEEP_SECONDS: f64 = 1.2;

// ------------------------------------------------------------------ the status bar

/// The width of the Transfer menu and the HDLC button in the bar (they fold into More together with Options).
pub fn bar_width(ui: &Ui) -> f32 {
    let body = |s: &str| text_width(ui, s, TextStyle::Button);
    let pad = 2.0 * ui.spacing().button_padding.x;
    let gap = ui.spacing().item_spacing.x;
    // The menu button, then the toggle button with its own padding.
    (body(t("transfer.menu")) + pad + 12.0 + gap) + (body(xfer::HDLC) + pad + 12.0 + gap)
}

/// The HDLC button and the Transfer menu (right to left, as the bar is laid out: Transfer reads first): the menu is enabled while
/// connected and no transfer runs, and says why when it is not.
pub fn bar_items(ui: &mut Ui, tab: &Tab, actions: &mut Vec<StatusAction>) {
    hdlc_button(ui, tab, actions);
    transfer_menu(ui, tab, actions);
}

fn transfer_menu(ui: &mut Ui, tab: &Tab, actions: &mut Vec<StatusAction>) {
    let can = tab.can_transfer();
    let running = tab.transfer_active();
    let label = if running {
        worker_ui::widgets::button_text(ui, t("transfer.menu")).color(state_color(StateColor::Red))
    } else {
        worker_ui::widgets::button_text(ui, t("transfer.menu"))
    };
    let resp = ui.add_enabled_ui(can, |ui| ui.menu_button(label, |ui| entries(ui, true, "", actions))).inner.response;
    if can {
        resp.on_hover_text(t("transfer.menu_tip"));
    } else {
        resp.on_disabled_hover_text(why_not(running));
    }
}

fn why_not(running: bool) -> &'static str {
    if running {
        t("transfer.busy_tip")
    } else {
        t("status.not_connected")
    }
}

fn hdlc_button(ui: &mut Ui, tab: &Tab, actions: &mut Vec<StatusAction>) {
    let on = tab.state.hdlc().is_some();
    let tip = t(if tab.xfer.hdlc.open { "hdlc.hide_tip" } else { "hdlc.show_tip" });
    if toggle_button(ui, ToggleButton::new(on, xfer::HDLC, tip)).clicked() {
        actions.push(StatusAction::HdlcPanel);
    }
}

/// What the More menu holds of this step: the HDLC panel and the Transfer entries (disabled whenever the
/// Transfer menu would be).
pub fn fold_entries(ui: &mut Ui, tab: &Tab, actions: &mut Vec<StatusAction>) {
    ui.separator();
    let mut open = tab.xfer.hdlc.open;
    let tip = t(if open { "hdlc.hide_tip" } else { "hdlc.show_tip" });
    if worker_ui::widgets::checkbox(ui, &mut open, t("hdlc.title")).on_hover_text(tip).changed() {
        actions.push(StatusAction::HdlcPanel);
    }
    ui.separator();
    let can = tab.can_transfer();
    entries(ui, can, why_not(tab.transfer_active()), actions);
}

/// The menu's entries: a heading and one line per protocol (a hint under the name), for Send and Receive.
fn entries(ui: &mut Ui, can: bool, why: &str, actions: &mut Vec<StatusAction>) {
    worker_ui::widgets::menu_items(ui);
    ui.set_min_width(300.0);
    for (sending, list) in [(true, &SEND_PROTOCOLS[..]), (false, &RECEIVE_PROTOCOLS[..])] {
        if !sending {
            ui.separator();
        }
        ui.label(RichText::new(t(if sending { "transfer.heading_send" } else { "transfer.heading_receive" })).strong());
        for &p in list {
            let cmd = if sending { TransferCmd::Send(p) } else { TransferCmd::Receive(p) };
            if item(ui, can, why, &format!("{}…", protocol_name(p)), t(xfer::hint_key(p, sending))) {
                actions.push(StatusAction::Transfer(cmd));
                ui.close();
            }
        }
    }
}

/// A menu line of two rows: the name, and its hint small and weak under it.
fn item(ui: &mut Ui, can: bool, why: &str, name: &str, hint: &str) -> bool {
    let style = ui.style().clone();
    let mut job = LayoutJob::default();
    job.wrap.max_width = 300.0;
    job.append(
        name,
        0.0,
        TextFormat {
            font_id: TextStyle::Button.resolve(&style),
            color: style.visuals.text_color(),
            ..Default::default()
        },
    );
    job.append(
        &format!("\n{hint}"),
        0.0,
        TextFormat {
            font_id: TextStyle::Small.resolve(&style),
            color: style.visuals.weak_text_color(),
            ..Default::default()
        },
    );
    let button = egui::Button::new(job).frame(false).min_size(egui::vec2(ui.available_width(), 0.0));
    let r = ui.add_enabled(can, button);
    let r = if can { r } else { r.on_disabled_hover_text(why) };
    r.clicked()
}

// ------------------------------------------------------------------ the progress panel

/// What the progress panel drew this frame.
#[derive(Debug, Clone, Copy)]
pub struct ProgressOut {
    pub cancel: bool,
    pub rect: Rect,
    pub bar: Rect,
    /// The filled (or moving) part of the bar.
    pub fill: Rect,
    pub indeterminate: bool,
}

/// The filled part of a bar `width` wide: from the left by `fraction`, or, when the size is not known, a
/// piece of [`SWEEP_SHARE`] that runs across once every [`SWEEP_SECONDS`].
pub fn fill_of(bar: Rect, fraction: Option<f32>, time: f64) -> Rect {
    match fraction {
        Some(f) => Rect::from_min_max(bar.min, egui::pos2(bar.left() + bar.width() * f.clamp(0.0, 1.0), bar.bottom())),
        None => {
            let w = bar.width();
            let phase = ((time / SWEEP_SECONDS).fract() as f32).clamp(0.0, 1.0);
            let piece = w * SWEEP_SHARE;
            let left = bar.left() - piece + phase * (w + piece);
            Rect::from_min_max(
                egui::pos2(left.max(bar.left()), bar.top()),
                egui::pos2((left + piece).min(bar.right()), bar.bottom()),
            )
        }
    }
}

/// Draws the panel at the bottom right of `area` (the terminal's rectangle).
pub fn progress_panel(ctx: &Context, area: Rect, p: &Progress) -> ProgressOut {
    let mut out = ProgressOut {
        cancel: false,
        rect: Rect::NOTHING,
        bar: Rect::NOTHING,
        fill: Rect::NOTHING,
        indeterminate: false,
    };
    let time = ctx.input(|i| i.time);
    let shown = Area::new(Id::unique("transfer-progress"))
        .order(Order::Foreground)
        .pivot(Align2::RIGHT_BOTTOM)
        .fixed_pos(area.right_bottom() + egui::vec2(-22.0, -14.0))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                let width = PANEL_WIDTH.min((area.width() - 44.0).max(240.0));
                ui.set_width(width);
                ui.horizontal(|ui| {
                    ui.label(icon_text(if p.sending { WIcon::ArrowUp } else { WIcon::ArrowDown }, ICON_SMALL));
                    let what = t(if p.sending { "transfer.sending" } else { "transfer.receiving" });
                    ui.label(RichText::new(format!("{what} · {}", protocol_name(p.protocol))).strong());
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if worker_ui::widgets::button(ui, t("common.btn_cancel")).clicked() {
                            out.cancel = true;
                        }
                    });
                });
                file_line(ui, p);
                let (bar, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), BAR_HEIGHT), Sense::hover());
                let fraction = p.fraction();
                let fill = fill_of(bar, fraction, time);
                let pal = palette_of(ui);
                ui.painter().rect_filled(bar, 3.0, ui.visuals().extreme_bg_color);
                ui.painter().rect_filled(fill, 3.0, pal.accent_text);
                out.bar = bar;
                out.fill = fill;
                out.indeterminate = fraction.is_none();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(p.bytes_text()).monospace());
                    if let Some(rate) = p.rate_text() {
                        ui.label(RichText::new(rate).monospace());
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(p.time_text()).monospace());
                    });
                });
            });
        });
    out.rect = shown.response.rect;
    // The clock runs while the other side is silent; an unknown size sweeps.
    ctx.request_repaint_after(Duration::from_millis(if out.indeterminate { 33 } else { 500 }));
    out
}

fn file_line(ui: &mut Ui, p: &Progress) {
    let mut line = match &p.file {
        Some(name) => name.clone(),
        None => t(if p.sending { "transfer.waiting_receiver" } else { "transfer.waiting_sender" }).to_string(),
    };
    if p.files_done > 0 {
        line.push_str(&crate::i18n::tf("transfer.file_n", &[("n", &(p.files_done + 1).to_string())]));
    }
    let text = if p.waiting() { RichText::new(line) } else { RichText::new(line).monospace() };
    let r = ui.add(egui::Label::new(text).truncate());
    if let Some(path) = &p.path {
        r.on_hover_text(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{self, Lang};
    use crate::testkit;
    use tw_core::session::TransferStatus;

    fn status(size: Option<u64>, bytes: u64, file: Option<&str>) -> TransferStatus {
        TransferStatus {
            file: file.map(String::from),
            path: file.map(|f| format!("C:\\in\\{f}")),
            size,
            bytes,
            total_bytes: bytes,
            elapsed_ms: 4000,
            ..xfer::placeholder(Protocol::Zmodem, true)
        }
    }

    fn frame(ctx: &Context, p: &Progress) -> (ProgressOut, egui::FullOutput) {
        let area = Rect::from_min_size(egui::pos2(300.0, 40.0), egui::vec2(900.0, 560.0));
        let mut out = None;
        let mut full = egui::FullOutput::default();
        // An area is laid out in the frame it first appears and shown from the next.
        for _ in 0..3 {
            full = testkit::frame(ctx, egui::vec2(1200.0, 700.0), Vec::new(), |ui| {
                out = Some(progress_panel(ui.ctx(), area, p));
            });
        }
        (out.unwrap(), full)
    }

    #[test]
    fn the_bar_fills_from_the_left_and_the_unknown_size_sweeps_inside_it() {
        let bar = Rect::from_min_size(egui::pos2(10.0, 5.0), egui::vec2(200.0, 6.0));
        assert_eq!(fill_of(bar, Some(0.0), 0.0).width(), 0.0);
        assert_eq!(fill_of(bar, Some(0.25), 0.0).width(), 50.0);
        assert_eq!(fill_of(bar, Some(7.0), 0.0).width(), 200.0, "never beyond the bar");
        // Indeterminate: the moving piece stays in the bar, enters from the left and leaves at the right.
        let mut centres = Vec::new();
        for i in 0..24 {
            let f = fill_of(bar, None, f64::from(i) * SWEEP_SECONDS / 24.0);
            assert!(f.left() >= bar.left() - 0.01 && f.right() <= bar.right() + 0.01, "{f:?}");
            assert!(f.width() <= bar.width() * SWEEP_SHARE + 0.01);
            centres.push(f.center().x);
        }
        assert!(centres.windows(2).filter(|w| w[1] > w[0]).count() >= 18, "it moves to the right: {centres:?}");
        assert!(fill_of(bar, None, 0.3).center().x != fill_of(bar, None, 0.6).center().x);
    }

    #[test]
    fn a_known_size_shows_the_share_the_bytes_and_the_time_left() {
        for lang in [Lang::En, Lang::Ko] {
            let _l = i18n::test_lang(lang);
            let ctx = testkit::ctx();
            let p = Progress::of(&status(Some(400_000), 100_000, Some("fw.bin")), 4000);
            let (out, full) = frame(&ctx, &p);
            assert!(!out.indeterminate, "{lang:?}");
            let share = out.fill.width() / out.bar.width();
            assert!((share - 0.25).abs() < 0.01, "{lang:?}: {share}");
            assert!(testkit::has_text(&full, "fw.bin"), "{:?}", testkit::texts(&full));
            let of = i18n::tf("transfer.of", &[("bytes", "98 KB"), ("size", "391 KB")]);
            assert!(testkit::has_text(&full, &of), "{lang:?} {of}: {:?}", testkit::texts(&full));
            assert!(testkit::has_text(&full, "KB/s"), "{lang:?}");
            // 100,000 of 400,000 bytes in 4 s: 12 s left.
            let twelve = i18n::duration(12_000);
            assert!(testkit::has_text(&full, &i18n::tf("transfer.left", &[("time", &twelve)])), "{lang:?}");
            assert!(testkit::button(&full, i18n::t("common.btn_cancel")).is_some(), "{lang:?}");
            assert!(testkit::has_text(&full, "ZMODEM"));
        }
    }

    #[test]
    fn an_unknown_size_is_an_indeterminate_bar_and_the_clock_not_a_time_left() {
        let _l = i18n::test_lang(Lang::En);
        let ctx = testkit::ctx();
        let p = Progress::of(&status(None, 5000, Some("log.txt")), 4000);
        let (out, full) = frame(&ctx, &p);
        assert!(out.indeterminate);
        assert!(out.fill.width() <= out.bar.width() * SWEEP_SHARE + 0.01 && out.fill.width() > 0.0, "{:?}", out.fill);
        assert!(testkit::has_text(&full, "4.9 KB"), "{:?}", testkit::texts(&full));
        assert!(!testkit::has_text(&full, " of "), "no total when the size is unknown");
        assert!(!testkit::has_text(&full, "left"));
        assert!(testkit::has_text(&full, "4 s"));
    }

    #[test]
    fn before_the_other_side_answers_the_panel_says_what_it_waits_for() {
        for (sending, key) in [(true, "transfer.waiting_receiver"), (false, "transfer.waiting_sender")] {
            for lang in [Lang::En, Lang::Ko] {
                let _l = i18n::test_lang(lang);
                let ctx = testkit::ctx();
                let p = Progress::of(&xfer::placeholder(Protocol::Xmodem, sending), 0);
                let (out, full) = frame(&ctx, &p);
                assert!(out.indeterminate && p.waiting());
                assert!(testkit::has_text(&full, i18n::t(key)), "{lang:?} {key}");
            }
        }
    }

    #[test]
    fn a_second_file_is_numbered_and_the_panel_stays_inside_the_terminal() {
        let _l = i18n::test_lang(Lang::En);
        let ctx = testkit::ctx();
        let mut st = status(Some(1000), 10, Some("b.bin"));
        st.files_done = 1;
        let (out, full) = frame(&ctx, &Progress::of(&st, 0));
        assert!(testkit::has_text(&full, "file 2"), "{:?}", testkit::texts(&full));
        let area = Rect::from_min_size(egui::pos2(300.0, 40.0), egui::vec2(900.0, 560.0));
        assert!(area.contains_rect(out.rect), "{:?} not in {area:?}", out.rect);
        assert!(
            (area.right() - out.rect.right() - 22.0).abs() < 1.5
                && (area.bottom() - out.rect.bottom() - 14.0).abs() < 1.5
        );
    }

    #[test]
    fn cancel_is_reported_once_when_clicked() {
        let _l = i18n::test_lang(Lang::En);
        let ctx = testkit::ctx();
        let p = Progress::of(&status(Some(1000), 10, Some("b.bin")), 0);
        let (_, full) = frame(&ctx, &p);
        let (at, disabled) = testkit::button(&full, "Cancel").unwrap();
        assert!(!disabled);
        let area = Rect::from_min_size(egui::pos2(300.0, 40.0), egui::vec2(900.0, 560.0));
        let mut cancelled = false;
        for events in testkit::pointer_click(at) {
            testkit::frame(&ctx, egui::vec2(1200.0, 700.0), events, |ui| {
                cancelled |= progress_panel(ui.ctx(), area, &p).cancel;
            });
        }
        assert!(cancelled);
    }

    // ---------------------------------------------------------------- the menu

    use crate::ui::status_bar;
    use tw_core::session::SessionEvent;
    use tw_core::transport::LinkState;
    use tw_model::profiles::{default_connection, new_id, profile_from_connection, ConnectionKind};

    fn tab(connected: bool) -> Tab {
        let profile = profile_from_connection(new_id(), default_connection(ConnectionKind::Raw, ""), None);
        let mut tab = Tab::new(1, profile, None);
        if connected {
            tab.backend = Some(1);
            let _ = tab.state.on_event(&SessionEvent::Status { state: LinkState::Connected, message: None });
        }
        tab
    }

    fn bar(ctx: &Context, tab: &Tab, events: Vec<egui::Event>, actions: &mut Vec<StatusAction>) -> egui::FullOutput {
        testkit::frame(ctx, egui::vec2(1200.0, 400.0), events, |ui| {
            actions.extend(
                status_bar::show(
                    ui,
                    Some(tab),
                    Default::default(),
                    &Default::default(),
                    &Default::default(),
                    &Default::default(),
                )
                .actions,
            );
        })
    }

    /// The centres of the buttons whose label starts with `name`, top one first (the tree has no layout order).
    fn entry_nodes(full: &egui::FullOutput, name: &str) -> Vec<egui::Pos2> {
        let mut found: Vec<egui::Pos2> = testkit::nodes(full)
            .into_iter()
            .filter(|(role, label, _, _)| {
                *role == egui::Role::Button && label.as_deref().is_some_and(|l| l.starts_with(name))
            })
            .map(|(_, _, r, _)| r.center())
            .collect();
        found.sort_by(|a, b| a.y.total_cmp(&b.y));
        found
    }

    fn open_menu(ctx: &Context, tab: &Tab) -> egui::FullOutput {
        let mut sink = Vec::new();
        let mut full = bar(ctx, tab, Vec::new(), &mut sink);
        let (at, off) = testkit::button(&full, i18n::t("transfer.menu")).expect("the Transfer button");
        assert!(!off);
        for events in testkit::pointer_click(at) {
            full = bar(ctx, tab, events, &mut sink);
        }
        for _ in 0..2 {
            full = bar(ctx, tab, Vec::new(), &mut sink);
        }
        full
    }

    #[test]
    fn the_transfer_menu_lists_send_and_receive_per_protocol_and_each_entry_asks_for_its_command() {
        for lang in [Lang::En, Lang::Ko] {
            let _l = i18n::test_lang(lang);
            let ctx = testkit::ctx();
            let tab = tab(true);
            let full = open_menu(&testkit::ctx(), &tab);
            for key in ["transfer.heading_send", "transfer.heading_receive"] {
                assert!(testkit::has_text(&full, i18n::t(key)), "{lang:?} {key}: {:?}", testkit::texts(&full));
            }
            // Four Send entries and three Receive entries, each with its hint under the name.
            let names = ["ZMODEM\u{2026}", "YMODEM\u{2026}", "XMODEM\u{2026}", "XMODEM-1K\u{2026}"];
            let counts: Vec<usize> = names.iter().map(|n| entry_nodes(&full, n).len()).collect();
            assert_eq!(counts, [2, 2, 2, 1], "{lang:?}");
            for p in SEND_PROTOCOLS {
                assert!(testkit::has_text(&full, i18n::t(xfer::hint_key(p, true))), "{lang:?} {p:?}");
            }
            for p in RECEIVE_PROTOCOLS {
                assert!(testkit::has_text(&full, i18n::t(xfer::hint_key(p, false))), "{lang:?} {p:?}");
            }
            // The first ZMODEM entry sends, the second receives; the second XMODEM entry receives.
            for (name, index, want) in [
                ("ZMODEM\u{2026}", 0, TransferCmd::Send(Protocol::Zmodem)),
                ("ZMODEM\u{2026}", 1, TransferCmd::Receive(Protocol::Zmodem)),
                ("XMODEM-1K\u{2026}", 0, TransferCmd::Send(Protocol::Xmodem1k)),
                ("XMODEM\u{2026}", 1, TransferCmd::Receive(Protocol::Xmodem)),
                ("YMODEM\u{2026}", 0, TransferCmd::Send(Protocol::Ymodem)),
            ] {
                let full = open_menu(&ctx, &tab);
                let at = entry_nodes(&full, name)[index];
                let mut actions = Vec::new();
                for events in testkit::pointer_click(at) {
                    bar(&ctx, &tab, events, &mut actions);
                }
                assert_eq!(actions, [StatusAction::Transfer(want)], "{lang:?} {name} {index}");
                let after = bar(&ctx, &tab, Vec::new(), &mut Vec::new());
                assert!(entry_nodes(&after, "ZMODEM\u{2026}").is_empty(), "the menu closes after a choice");
            }
        }
    }

    #[test]
    fn the_menu_is_disabled_when_not_connected_and_while_a_transfer_runs() {
        let _l = i18n::test_lang(Lang::En);
        let ctx = testkit::ctx();
        let mut sink = Vec::new();
        let idle = tab(false);
        let full = bar(&ctx, &idle, Vec::new(), &mut sink);
        assert!(testkit::button(&full, "Transfer").is_some_and(|(_, off)| off), "{:?}", testkit::texts(&full));
        let mut running = tab(true);
        running.xfer.pending = Some(xfer::placeholder(Protocol::Zmodem, true));
        let full = bar(&ctx, &running, Vec::new(), &mut sink);
        assert!(testkit::button(&full, "Transfer").is_some_and(|(_, off)| off), "no second transfer while one runs");
        assert!(running.transfer_active() && !running.can_transfer());
    }

    #[test]
    fn the_hdlc_button_asks_for_the_panel() {
        let _l = i18n::test_lang(Lang::En);
        let ctx = testkit::ctx();
        let tab = tab(true);
        let mut sink = Vec::new();
        let full = bar(&ctx, &tab, Vec::new(), &mut sink);
        let (at, off) = testkit::button(&full, "HDLC").unwrap();
        assert!(!off);
        let mut actions = Vec::new();
        for events in testkit::pointer_click(at) {
            bar(&ctx, &tab, events, &mut actions);
        }
        assert_eq!(actions, [StatusAction::HdlcPanel]);
    }
}
