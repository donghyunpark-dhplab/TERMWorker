//! The status bar of the active tab: link state, kind and summary on the left (cut with "…" when
//! narrow); on the right DTR/RTS lamps and toggles and Break (serial), Options, Encoding, Log with REC,
//! and the size. When the window is narrow, items fold into a More menu in steps (see [`fold_tier`]).
//!
//! Later steps add their items (TFTP, HDLC, Transfer, Script, Simulator) as entries of [`Item`] with a
//! fold step, and the same planning decides what folds.

use eframe::egui::{self, Align, Layout, Rect, RichText, TextStyle, Ui};
use tw_core::logger::LogMode;
use tw_core::transport::LinkState;
use tw_model::profiles::{encoding_label, ConnectionKind, FlowControl, ENCODINGS};
use worker_ui::icons::{icon_text, ICON_SMALL};
use worker_ui::status_bar::status_line;
use worker_ui::toggle_button::{toggle_button, ToggleButton};
use worker_ui::widgets::{paint_dot, state_color, text_width, StateColor, DOT_SIDE};

use crate::i18n::{t, tf};
use crate::icons::Icon;
use crate::tab::{kind_name, Tab};
use crate::text;
use crate::ui::tab_bar::dot_state;
use crate::util::button_width;

/// The status line (left) is never narrower than this before something folds.
pub const MIN_LEFT: f32 = 220.0;

/// The items that can fold, in the order they fold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item {
    Options,
    Break,
}

/// What the user chose in the bar.
#[derive(Debug, Clone, PartialEq)]
pub enum StatusAction {
    ToggleSignal {
        dtr: bool,
    },
    ToggleTftp,
    Break,
    SetEncoding(String),
    LocalEcho(bool),
    ImplicitCr(bool),
    ClearScrollback,
    StartLog(LogMode),
    StopLog,
    /// A Transfer menu entry (`ui/transfer.rs`).
    Transfer(crate::ui::transfer::TransferCmd),
    /// Show or hide the HDLC panel.
    HdlcPanel,
    /// Show or hide the Simulator panel of the tab.
    ToggleSim,
    /// The Script menu (`ui/script_panel.rs`).
    Script(crate::ui::script_panel::ScriptAction),
    /// [Upload to board] (button or shortcut) and its [Stop].
    Upload,
    UploadStop,
}

/// The widths of the right-hand items, measured with the fonts in use.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Widths {
    pub fixed: f32,
    pub options: f32,
    pub brk: f32,
    pub more: f32,
    pub gap: f32,
}

/// How many steps the bar folds in `avail` points: 0 nothing, 1 Options into More, 2 Break too (serial only).
/// The first step that leaves the status line [`MIN_LEFT`] wide; the last when none does.
pub fn fold_tier(avail: f32, serial: bool, w: &Widths) -> u8 {
    let max = if serial { 2 } else { 1 };
    for tier in 0..=max {
        if avail - right_width(tier, serial, w) >= MIN_LEFT {
            return tier;
        }
    }
    max
}

/// Width of the right-hand group at a fold step.
pub fn right_width(tier: u8, serial: bool, w: &Widths) -> f32 {
    let mut items = vec![w.fixed];
    if tier < 1 {
        items.push(w.options);
    }
    if serial && tier < 2 {
        items.push(w.brk);
    }
    if tier >= 1 {
        items.push(w.more);
    }
    items.iter().sum::<f32>() + w.gap * items.len() as f32
}

/// What `show` drew and chose.
/// The TFTP panel's button: its state.
#[derive(Debug, Clone, Default)]
pub struct TftpState {
    pub open: bool,
    pub running: bool,
    /// Transfers going.
    pub active: usize,
    /// The port and folder in use while the server runs (the tooltip tells them, as in 0.3.2).
    pub port: u16,
    pub folder: String,
}

impl TftpState {
    /// The tooltip: where the server runs while it does, what it is otherwise.
    fn tip(&self) -> String {
        if self.running {
            tf("tftp.tip_on", &[("port", &self.port.to_string()), ("folder", &self.folder)])
        } else {
            t("tftp.tip_off").to_string()
        }
    }

    fn label(&self) -> String {
        if self.active > 0 {
            format!("{} · {}", text::TFTP, self.active)
        } else {
            text::TFTP.to_string()
        }
    }
}

/// The Simulator button's state: the panel is open, a simulator runs, and the rules' name.
#[derive(Debug, Clone, Default)]
pub struct SimState {
    pub open: bool,
    pub running: bool,
    pub name: String,
}

/// The [Upload to board] button: SSH tabs only; off with a reason while the link is down; [Stop] while a run goes.
#[derive(Debug, Clone, Default)]
pub struct UploadBtn {
    pub visible: bool,
    pub running: bool,
    /// Why it cannot be pressed (the tooltip of the off button).
    pub blocked: Option<String>,
}

pub struct StatusOut {
    pub actions: Vec<StatusAction>,
    pub tier: u8,
    /// The status line's rectangle.
    pub left: Rect,
    /// Whether a More menu is there.
    pub has_more: bool,
    /// Which foldable items are drawn in the bar itself.
    pub shown: Vec<Item>,
}

fn state_dot(tab: &Tab) -> StateColor {
    dot_state(tab.state.link())
}

pub fn show(
    ui: &mut Ui,
    tab: Option<&Tab>,
    tftp: TftpState,
    sim: &SimState,
    script: &crate::ui::script_panel::MenuState,
    upload: &UploadBtn,
) -> StatusOut {
    let mut out = StatusOut { actions: Vec::new(), tier: 0, left: Rect::NOTHING, has_more: false, shown: Vec::new() };
    let Some(tab) = tab else {
        out.left = ui
            .horizontal(|ui| {
                let left = status_line(ui, None, &[t("status.no_session")]).rect;
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    sim_button(ui, sim, &mut out.actions);
                    crate::ui::script_panel::menu(ui, script, &mut out.actions);
                    tftp_button(ui, &tftp, &mut out.actions);
                });
                left
            })
            .inner;
        return out;
    };
    let serial = tab.kind() == ConnectionKind::Serial;
    let widths = measure(ui, tab, serial, &tftp, script, upload);
    let avail = ui.available_width();
    out.tier = fold_tier(avail, serial, &widths);
    out.has_more = out.tier >= 1;
    out.shown = [Item::Options, Item::Break]
        .into_iter()
        .filter(|i| match i {
            Item::Options => out.tier < 1,
            Item::Break => serial && out.tier < 2,
        })
        .collect();
    let right_w = right_width(out.tier, serial, &widths);
    let h = ui.spacing().interact_size.y;
    let live = tab.state.link() == LinkState::Connected;
    ui.horizontal(|ui| {
        let left_w = (avail - right_w - ui.spacing().item_spacing.x).max(0.0);
        let left = ui.allocate_ui_with_layout(egui::vec2(left_w, h), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_size(egui::vec2(left_w, h));
            let mut parts = vec![tab.state_label().to_string(), kind_name(tab.kind()).to_string(), tab.summary()];
            parts.extend(tab.flow_part());
            status_line(ui, Some(state_dot(tab)), &parts).rect
        });
        out.left = left.response.rect;
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(RichText::new(size_text(tab.view.size())).monospace()).on_hover_text(t("status.size_tip"));
            log_menu(ui, tab, live, &mut out.actions);
            encoding_menu(ui, tab, &mut out.actions);
            // Right to left, so the bar reads: Options, Transfer, HDLC, TFTP, Script, Simulator, Upload, encoding, log.
            if out.tier < 1 {
                upload_button(ui, upload, &mut out.actions);
                sim_button(ui, sim, &mut out.actions);
                crate::ui::script_panel::menu(ui, script, &mut out.actions);
                tftp_button(ui, &tftp, &mut out.actions);
                crate::ui::transfer::bar_items(ui, tab, &mut out.actions);
                options_menu(ui, tab, &mut out.actions);
            } else {
                more_menu(ui, tab, serial, live, out.tier, (tftp.clone(), sim, script, upload), &mut out.actions);
            }
            if serial && out.tier < 2 {
                break_button(ui, live, &mut out.actions);
            }
            if serial {
                signals(ui, tab, live, &mut out.actions);
            }
        });
    });
    out
}

fn size_text(size: (u16, u16)) -> String {
    format!("{}×{}", size.0, size.1)
}

fn measure(
    ui: &Ui,
    tab: &Tab,
    serial: bool,
    tftp: &TftpState,
    script: &crate::ui::script_panel::MenuState,
    upload: &UploadBtn,
) -> Widths {
    let body = |s: &str| text_width(ui, s, TextStyle::Button);
    let gap = ui.spacing().item_spacing.x;
    let pad = 2.0 * ui.spacing().button_padding.x;
    let size = text_width(ui, &size_text(tab.view.size()), TextStyle::Monospace);
    let log = body(t("log.btn_log")).max(body(text::REC)) + pad + 12.0;
    let encoding = body(&encoding_label(&tab.profile.options.encoding)) + pad;
    let tftp_w = body(&tftp.label()).max(body(&format!("{} · 99", text::TFTP))) + pad + DOT_SIDE + gap;
    let sim_w = body(t("sim.status")) + pad + DOT_SIDE + gap;
    let script_w = crate::ui::script_panel::button_width(ui, script) + gap;
    let upload_w =
        if upload.visible { body(t("upload.btn_upload")).max(body(t("tftp.btn_stop"))) + pad + gap } else { 0.0 };
    let mut fixed = size + log + encoding + 3.0 * gap;
    if serial {
        // Two lamps with their toggles.
        fixed += 2.0 * (DOT_SIDE + gap + body(text::DTR).max(body(text::RTS)) + pad + 14.0);
    }
    Widths {
        fixed,
        // Options, Transfer, HDLC, TFTP, Script and Simulator fold together into More.
        options: body(t("status.options"))
            + pad
            + crate::ui::transfer::bar_width(ui)
            + tftp_w
            + script_w
            + sim_w
            + upload_w,
        brk: button_width(ui, text::BREAK),
        more: ICON_SMALL + pad,
        gap,
    }
}

/// The button of the bar: [Upload to board], or [Stop] while a run goes.
fn upload_button(ui: &mut Ui, upload: &UploadBtn, actions: &mut Vec<StatusAction>) {
    if !upload.visible {
        return;
    }
    let (label, tip) = upload_texts(upload);
    let r = ui.add_enabled(
        upload.running || upload.blocked.is_none(),
        egui::Button::new(worker_ui::widgets::button_text(ui, label)),
    );
    let r = match (&upload.blocked, upload.running) {
        (Some(why), false) => r.on_disabled_hover_text(why),
        _ => r.on_hover_text(tip),
    };
    if r.clicked() {
        actions.push(upload_action(upload));
    }
}

/// The same as an entry of the More menu.
fn upload_entry(ui: &mut Ui, upload: &UploadBtn, actions: &mut Vec<StatusAction>) {
    let (label, tip) = upload_texts(upload);
    let r = ui.add_enabled(
        upload.running || upload.blocked.is_none(),
        egui::Button::new(worker_ui::widgets::button_text(ui, label)),
    );
    let r = match (&upload.blocked, upload.running) {
        (Some(why), false) => r.on_disabled_hover_text(why),
        _ => r.on_hover_text(tip),
    };
    if r.clicked() {
        actions.push(upload_action(upload));
        ui.close();
    }
}

fn upload_texts(upload: &UploadBtn) -> (&'static str, &'static str) {
    if upload.running {
        (t("tftp.btn_stop"), t("upload.tip_running"))
    } else {
        (t("upload.btn_upload"), t("upload.tip"))
    }
}

fn upload_action(upload: &UploadBtn) -> StatusAction {
    if upload.running {
        StatusAction::UploadStop
    } else {
        StatusAction::Upload
    }
}

/// The Simulator panel's toggle with a lamp that is lit while a simulator runs.
fn sim_button(ui: &mut Ui, sim: &SimState, actions: &mut Vec<StatusAction>) {
    let tip = sim_tip(sim);
    ui.horizontal(|ui| {
        if toggle_button(ui, ToggleButton::new(sim.open, t("sim.status"), &tip)).clicked() {
            actions.push(StatusAction::ToggleSim);
        }
        paint_dot(ui, if sim.running { StateColor::Green } else { StateColor::Gray });
    });
}

fn sim_tip(sim: &SimState) -> String {
    if sim.running {
        tf("sim.status_tip_running", &[("name", &sim.name)])
    } else if sim.open {
        t("sim.status_tip_on").to_string()
    } else {
        t("sim.status_tip_off").to_string()
    }
}

/// The TFTP panel's toggle with a lamp that is lit while the server runs.
fn tftp_button(ui: &mut Ui, tftp: &TftpState, actions: &mut Vec<StatusAction>) {
    let tip = tftp.tip();
    ui.horizontal(|ui| {
        // Right to left like the bar: the toggle first, so the lamp is at its left.
        if toggle_button(ui, ToggleButton::new(tftp.open, &tftp.label(), &tip)).clicked() {
            actions.push(StatusAction::ToggleTftp);
        }
        paint_dot(ui, if tftp.running { StateColor::Green } else { StateColor::Gray });
    });
}

fn signals(ui: &mut Ui, tab: &Tab, live: bool, actions: &mut Vec<StatusAction>) {
    let hardware = matches!(&tab.profile.connection, tw_model::profiles::Connection::Serial(s) if s.flow_control == FlowControl::Hardware);
    // Right to left: RTS first, then DTR, so DTR reads first.
    for (dtr, name, on) in [(false, text::RTS, tab.signals.rts), (true, text::DTR, tab.signals.dtr)] {
        let blocked = if !live {
            Some(t("status.not_connected"))
        } else if !dtr && hardware {
            Some(t("session.rts_hw_tip"))
        } else {
            None
        };
        let tip = tf(if on { "status.signal_on_tip" } else { "status.signal_off_tip" }, &[("signal", name)]);
        ui.horizontal(|ui| {
            // The row runs right to left like its parent: the toggle first, so the lamp is at its left.
            if toggle_button(ui, ToggleButton::new(on, name, &tip).blocked(blocked)).clicked() {
                actions.push(StatusAction::ToggleSignal { dtr });
            }
            paint_dot(ui, if on && live { StateColor::Green } else { StateColor::Gray });
        });
    }
}

fn break_button(ui: &mut Ui, live: bool, actions: &mut Vec<StatusAction>) {
    let r = ui.add_enabled(live, egui::Button::new(worker_ui::widgets::button_text(ui, text::BREAK)));
    let r =
        if live { r.on_hover_text(t("status.break_tip")) } else { r.on_disabled_hover_text(t("status.not_connected")) };
    if r.clicked() {
        actions.push(StatusAction::Break);
    }
}

fn encoding_menu(ui: &mut Ui, tab: &Tab, actions: &mut Vec<StatusAction>) {
    let current = tab.profile.options.encoding.as_str();
    ui.menu_button(worker_ui::widgets::button_text(ui, encoding_label(current)), |ui| {
        worker_ui::widgets::menu_items(ui);
        for (value, label) in ENCODINGS {
            if ui.add(egui::Button::selectable(current == value, label)).clicked() {
                actions.push(StatusAction::SetEncoding(value.to_string()));
                ui.close();
            }
        }
    })
    .response
    .on_hover_text(t("status.encoding_tip"));
}

fn option_entries(ui: &mut Ui, tab: &Tab, actions: &mut Vec<StatusAction>) {
    worker_ui::widgets::menu_items(ui);
    let mut echo = tab.profile.options.local_echo;
    if worker_ui::widgets::checkbox(ui, &mut echo, t("session.local_echo")).changed() {
        actions.push(StatusAction::LocalEcho(echo));
    }
    let mut cr = tab.profile.options.implicit_cr;
    if worker_ui::widgets::checkbox(ui, &mut cr, t("session.implicit_cr")).changed() {
        actions.push(StatusAction::ImplicitCr(cr));
    }
    if worker_ui::widgets::button(ui, t("menu.clear_scrollback")).clicked() {
        actions.push(StatusAction::ClearScrollback);
        ui.close();
    }
}

fn options_menu(ui: &mut Ui, tab: &Tab, actions: &mut Vec<StatusAction>) {
    ui.menu_button(worker_ui::widgets::button_text(ui, t("status.options")), |ui| option_entries(ui, tab, actions))
        .response
        .on_hover_text(t("status.options_tip"));
}

fn more_menu(
    ui: &mut Ui,
    tab: &Tab,
    serial: bool,
    live: bool,
    tier: u8,
    (tftp, sim, script, upload): (TftpState, &SimState, &crate::ui::script_panel::MenuState, &UploadBtn),
    actions: &mut Vec<StatusAction>,
) {
    let mut names = vec![
        t("status.options"),
        t("transfer.menu"),
        crate::xfer::HDLC,
        text::TFTP,
        t("script.btn_script"),
        t("sim.status"),
    ];
    if upload.visible {
        names.push(t("upload.btn_upload"));
    }
    if serial && tier >= 2 {
        names.push(text::BREAK);
    }
    let tip = tf("status.more_tip", &[("items", &names.join(", "))]);
    ui.menu_button(icon_text(Icon::Ellipsis, ICON_SMALL), |ui| {
        worker_ui::widgets::menu_items(ui);
        if serial && tier >= 2 {
            let r =
                ui.add_enabled(live, egui::Button::new(worker_ui::widgets::button_text(ui, t("status.break_menu"))));
            let r = if live {
                r.on_hover_text(t("status.break_tip"))
            } else {
                r.on_disabled_hover_text(t("status.not_connected"))
            };
            if r.clicked() {
                actions.push(StatusAction::Break);
                ui.close();
            }
            ui.separator();
        }
        option_entries(ui, tab, actions);
        crate::ui::transfer::fold_entries(ui, tab, actions);
        ui.separator();
        let mut open = tftp.open;
        if worker_ui::widgets::checkbox(ui, &mut open, tftp.label()).on_hover_text(tftp.tip()).changed() {
            actions.push(StatusAction::ToggleTftp);
        }
        ui.menu_button(worker_ui::widgets::button_text(ui, t("script.btn_script")), |ui| {
            crate::ui::script_panel::menu_body(ui, script, actions)
        })
        .response
        .on_hover_text(&script.tip);
        let mut sim_open = sim.open;
        if worker_ui::widgets::checkbox(ui, &mut sim_open, t("sim.status")).on_hover_text(sim_tip(sim)).changed() {
            actions.push(StatusAction::ToggleSim);
        }
        if upload.visible {
            upload_entry(ui, upload, actions);
        }
    })
    .response
    .on_hover_text(tip);
}

fn log_menu(ui: &mut Ui, tab: &Tab, live: bool, actions: &mut Vec<StatusAction>) {
    if let Some(path) = tab.state.log_path() {
        let label = worker_ui::widgets::button_text(ui, text::REC).color(state_color(StateColor::Red));
        ui.menu_button(label, |ui| {
            worker_ui::widgets::menu_items(ui);
            if worker_ui::widgets::button(ui, t("log.stop")).clicked() {
                actions.push(StatusAction::StopLog);
                ui.close();
            }
        })
        .response
        .on_hover_text(tf("log.rec_tip", &[("path", path)]));
        return;
    }
    if !live {
        ui.add_enabled(false, egui::Button::new(worker_ui::widgets::button_text(ui, t("log.btn_log"))))
            .on_disabled_hover_text(t("status.not_connected"));
        return;
    }
    ui.menu_button(worker_ui::widgets::button_text(ui, t("log.btn_log")), |ui| {
        worker_ui::widgets::menu_items(ui);
        for (mode, label, tip) in [
            (LogMode::Raw, t("log.mode_raw"), t("log.mode_raw_tip")),
            (LogMode::Text, t("log.mode_text"), t("log.mode_text_tip")),
            (LogMode::Timestamped, t("log.mode_timestamped"), t("log.mode_timestamped_tip")),
        ] {
            if worker_ui::widgets::button(ui, label).on_hover_text(tip).clicked() {
                actions.push(StatusAction::StartLog(mode));
                ui.close();
            }
        }
    })
    .response
    .on_hover_text(t("log.tip"));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn widths() -> Widths {
        Widths { fixed: 300.0, options: 60.0, brk: 50.0, more: 26.0, gap: 8.0 }
    }

    #[test]
    fn the_bar_folds_in_steps_as_it_narrows() {
        let w = widths();
        // Plenty of room: nothing folds.
        assert_eq!(fold_tier(1200.0, true, &w), 0);
        // Not enough for the line plus everything: Options goes into More.
        let full = right_width(0, true, &w);
        assert_eq!(fold_tier(full + MIN_LEFT - 1.0, true, &w), 1);
        // Narrower still: Break follows.
        let one = right_width(1, true, &w);
        assert_eq!(fold_tier(one + MIN_LEFT - 1.0, true, &w), 2);
        // A tab without Break stops at one step, and never folds more than it has.
        assert_eq!(fold_tier(10.0, false, &w), 1);
        assert_eq!(fold_tier(10.0, true, &w), 2);
    }

    #[test]
    fn folding_only_ever_narrows_the_group() {
        let w = widths();
        assert!(right_width(1, true, &w) < right_width(0, true, &w));
        assert!(right_width(2, true, &w) < right_width(1, true, &w));
        // Without Break the second step changes nothing.
        assert_eq!(right_width(1, false, &w), right_width(2, false, &w));
    }

    #[test]
    fn the_tftp_tooltip_tells_the_port_and_folder_while_the_server_runs() {
        use crate::i18n::{self, Lang};
        for lang in [Lang::En, Lang::Ko] {
            let _l = i18n::test_lang(lang);
            let off = TftpState::default();
            assert_eq!(off.tip(), t("tftp.tip_off"));
            let on = TftpState { running: true, port: 6969, folder: "C:\tftp".into(), ..Default::default() };
            let tip = on.tip();
            assert!(tip.contains("6969") && tip.contains("C:\tftp"), "{lang:?}: {tip}");
            assert_ne!(tip, off.tip());
        }
    }
}
