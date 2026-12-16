//! The HDLC panel (0.3.2 `HdlcPanel`, RFC 1662): HDLC mode with its FCS, address/control and escape settings,
//! the frames table, hex or text frames to send, a file sent as frames, and recording of the received
//! payloads. It sits beside the terminal while the terminal keeps 60 columns, else below it; it can be
//! dragged to another size, and the height below the terminal is remembered (`settings.json`,
//! `panelHeight.hdlc`).
//!
//! `dock` draws the panel in the area the terminal is about to fill; `app_xfer.rs` carries out the actions.

use std::time::Instant;

use eframe::egui::{self, Align, Context, FontId, Layout, Rect, RichText, Sense, TextStyle, Ui, UiBuilder};
use tw_core::session_state::{format_bytes, HdlcRecording};
use tw_model::settings::{Fcs, HdlcFormat};
use worker_ui::icons::{Icon as WIcon, ICON_SMALL};
use worker_ui::theme::palette_of;
use worker_ui::widgets::{icon_only_button, primary_button, segmented, text_input, Choice};

use crate::i18n::{t, tf};
use crate::tab::Tab;
use crate::xfer::{self, HdlcState, Placement, BELOW_MIN_HEIGHT, BELOW_SHARE, LIST_BYTES};

/// The side panel's width at first.
pub const SIDE_DEFAULT_WIDTH: f32 = 400.0;
/// The frames table is never lower than this (a short panel scrolls instead).
pub const LIST_MIN_HEIGHT: f32 = 96.0;
/// The height of the controls under the table before one frame has measured them.
const CONTROLS_GUESS: f32 = 150.0;
/// The frames table's heading line (a 30 high button), its frame margins and the gaps around it.
const TABLE_CHROME: f32 = 60.0;

/// What the user asked for in the panel this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HdlcAction {
    /// The On/Off switch.
    Enable(bool),
    /// A framing setting changed: remember it, and give it to the core when HDLC is on.
    Apply,
    /// The Hex/Text choice changed.
    Format,
    Close,
    Send,
    SendFile,
    /// Start recording the received payloads (a file is asked for), or stop.
    ToggleRecord,
    CancelSend,
}

/// What the panel needs to know of the session besides its own state.
#[derive(Debug, Clone)]
pub struct Facts {
    pub uid: u64,
    /// HDLC mode is on.
    pub enabled: bool,
    pub connected: bool,
    pub transfer_running: bool,
    pub recording: Option<HdlcRecording>,
}

impl Facts {
    pub fn of(tab: &Tab) -> Facts {
        Facts {
            uid: tab.uid,
            enabled: tab.state.hdlc().is_some(),
            connected: tab.state.link() == tw_core::transport::LinkState::Connected,
            transfer_running: tab.transfer_active(),
            recording: tab.state.hdlc_recording().cloned(),
        }
    }
}

/// What `dock` drew.
#[derive(Debug, Clone)]
pub struct DockOut {
    pub actions: Vec<HdlcAction>,
    pub placement: Option<Placement>,
    pub rect: Rect,
    /// The height below the terminal to remember (the user let go of the edge).
    pub save_height: Option<f32>,
}

/// The width of one terminal cell at `font_size`, the way the terminal measures it.
pub fn cell_width(ctx: &Context, font_size: f32) -> f32 {
    ctx.fonts_mut(|f| f.glyph_width(&FontId::monospace(font_size), 'M')).max(1.0)
}

/// Draws the panel of `tab` in `ui` (what is left of the terminal area), if it is open: beside the terminal
/// or under it. Call `tab.view.show` afterwards: it fills the rest.
pub fn dock(ui: &mut Ui, tab: &mut Tab) -> DockOut {
    let mut out = DockOut { actions: Vec::new(), placement: None, rect: Rect::NOTHING, save_height: None };
    if !tab.xfer.hdlc.open {
        return out;
    }
    let facts = Facts::of(tab);
    let saved_height = tab.xfer.hdlc.saved_height;
    if let Some(wait) = tab.xfer.hdlc.refresh(Instant::now()) {
        ui.ctx().request_repaint_after(wait);
    }
    let cell = cell_width(ui.ctx(), tab.view.options().font_size);
    let (width, height) = (ui.available_width(), ui.available_height());
    let placement = xfer::placement(width, cell);
    out.placement = Some(placement);
    let id = ("hdlc-panel", facts.uid);
    let hdlc = &mut tab.xfer.hdlc;
    match placement {
        Placement::Side => {
            let max = (width - xfer::side_terminal_min(cell)).max(xfer::SIDE_PANEL_MIN);
            let shown = egui::Panel::right(id)
                .resizable(true)
                .size_range(xfer::SIDE_PANEL_MIN..=max)
                .default_size(SIDE_DEFAULT_WIDTH.min(max))
                .show(ui, |ui| {
                    let room = ui.available_height();
                    content(ui, hdlc, &facts, room, &mut out.actions)
                });
            out.rect = shown.response.rect;
        }
        Placement::Below => {
            let max = (height - xfer::TERMINAL_MIN_HEIGHT).max(BELOW_MIN_HEIGHT);
            let default = saved_height.unwrap_or(height * BELOW_SHARE).clamp(BELOW_MIN_HEIGHT, max);
            let shown = egui::Panel::bottom(id)
                .resizable(true)
                .size_range(BELOW_MIN_HEIGHT..=max)
                .default_size(default)
                .show(ui, |ui| {
                    let room = ui.available_height();
                    content(ui, hdlc, &facts, room, &mut out.actions)
                });
            out.rect = shown.response.rect;
            out.save_height = height_to_save(ui, out.rect, hdlc);
        }
    }
    out
}

/// A drag that began on the panel's top edge ends: the new height is to be remembered.
fn height_to_save(ui: &Ui, rect: Rect, hdlc: &mut HdlcState) -> Option<f32> {
    let (pressed, released, origin) =
        ui.input(|i| (i.pointer.any_pressed(), i.pointer.any_released(), i.pointer.press_origin()));
    if pressed && origin.is_some_and(|p| (p.y - rect.top()).abs() <= 8.0 && rect.x_range().contains(p.x)) {
        hdlc.resizing = true;
    }
    if released && std::mem::take(&mut hdlc.resizing) {
        let h = rect.height().round();
        if hdlc.saved_height != Some(h) {
            hdlc.saved_height = Some(h);
            return Some(h);
        }
    }
    None
}

/// The panel's content. `room`: the height it may use before it scrolls.
pub fn content(ui: &mut Ui, s: &mut HdlcState, facts: &Facts, room: f32, actions: &mut Vec<HdlcAction>) {
    egui::ScrollArea::vertical().id_salt(("hdlc-scroll", facts.uid)).auto_shrink([false, false]).show(ui, |ui| {
        let content_top = ui.cursor().top();
        header(ui, s, facts, actions);
        settings_rows(ui, s, facts, actions);
        if !facts.enabled {
            ui.add(egui::Label::new(RichText::new(t("hdlc.off_note")).small().weak()).wrap());
        }
        // What is above the table is measured; the table's own heading line, its frame and the gaps are TABLE_CHROME.
        let head = ui.cursor().top() - content_top;
        let list_h = (room - head - s.controls_height.max(CONTROLS_GUESS) - TABLE_CHROME).max(LIST_MIN_HEIGHT);
        frames_table(ui, s, facts, list_h);
        let top = ui.cursor().top();
        controls(ui, s, facts, actions);
        s.controls_height = ui.cursor().top() - top;
    });
}

fn header(ui: &mut Ui, s: &mut HdlcState, facts: &Facts, actions: &mut Vec<HdlcAction>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(t("hdlc.title")).strong());
        // A form option is a check box (RULES SEG-5), not a toggle or a switch.
        let tip = if facts.enabled { t("hdlc.on_tip") } else { t("hdlc.off_tip") };
        let mut on = facts.enabled;
        if worker_ui::widgets::checkbox(ui, &mut on, t("hdlc.enable")).on_hover_text(tip).changed() {
            actions.push(HdlcAction::Enable(on));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_only_button(ui, WIcon::X, ICON_SMALL, t("hdlc.close_tip")).clicked() {
                actions.push(HdlcAction::Close);
            }
        });
    });
    let _ = s;
}

fn settings_rows(ui: &mut Ui, s: &mut HdlcState, facts: &Facts, actions: &mut Vec<HdlcAction>) {
    ui.horizontal_wrapped(|ui| {
        ui.label("FCS");
        let none = t("hdlc.fcs_none");
        let choices =
            [Choice::new(Fcs::Fcs16, "FCS-16"), Choice::new(Fcs::Fcs32, "FCS-32"), Choice::new(Fcs::None, none)];
        if segmented(ui, ("hdlc-fcs", facts.uid), &mut s.config.fcs, &choices).response.changed() {
            actions.push(HdlcAction::Apply);
        }
    });
    ui.horizontal_wrapped(|ui| {
        if worker_ui::widgets::checkbox(ui, &mut s.config.address_control, t("hdlc.addr_ctrl"))
            .on_hover_text(t("hdlc.addr_ctrl_tip"))
            .changed()
        {
            actions.push(HdlcAction::Apply);
        }
        if worker_ui::widgets::checkbox(ui, &mut s.config.escape_control_chars, t("hdlc.escape"))
            .on_hover_text(t("hdlc.escape_tip"))
            .changed()
        {
            actions.push(HdlcAction::Apply);
        }
    });
    ui.horizontal(|ui| {
        ui.label(t("hdlc.max_frame")).on_hover_text(t("hdlc.max_frame_tip"));
        let r = ui.add(egui::DragValue::new(&mut s.config.max_frame).range(16..=65536).speed(16));
        if r.changed() {
            actions.push(HdlcAction::Apply);
        }
        ui.label(t("hdlc.unit_bytes"));
    });
}

fn frames_table(ui: &mut Ui, s: &mut HdlcState, facts: &Facts, list_h: f32) {
    let (total, bad) = (s.total(), s.bad());
    ui.horizontal(|ui| {
        let mut head = xfer::frames_text(total);
        if bad > 0 {
            head = format!("{head} · {}", xfer::errors_text(bad));
        }
        ui.label(head);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if ui
                .add_enabled(total > 0, egui::Button::new(worker_ui::widgets::button_text(ui, t("hdlc.btn_clear"))))
                .clicked()
            {
                s.clear();
            }
        });
    });
    let rows: Vec<&xfer::HdlcRow> = s.drawn().collect();
    let body = ui.text_style_height(&TextStyle::Body);
    let mono = ui.text_style_height(&TextStyle::Monospace);
    let row_h = body + 2.0 * mono + 10.0;
    let pal = palette_of(ui);
    let frame_bg = ui.visuals().extreme_bg_color;
    egui::Frame::new().fill(frame_bg).corner_radius(4.0).inner_margin(4.0).show(ui, |ui| {
        ui.set_min_height(list_h - 8.0);
        egui::ScrollArea::vertical()
            .id_salt(("hdlc-frames", facts.uid))
            .max_height(list_h - 8.0)
            .min_scrolled_height(list_h - 8.0)
            .auto_shrink([false, false])
            .stick_to_bottom(true)
            .show_rows(ui, row_h, rows.len(), |ui, range| {
                if range.start == 0 {
                    if rows.is_empty() {
                        ui.label(RichText::new(t("hdlc.empty")).weak());
                    } else if s.not_drawn() > 0 {
                        ui.label(RichText::new(tf("hdlc.older", &[("n", &s.not_drawn().to_string())])).weak());
                    }
                }
                for row in rows[range].iter().copied() {
                    frame_row(ui, row, row_h, body, pal.error_text);
                }
            });
    });
}

fn frame_row(ui: &mut Ui, row: &xfer::HdlcRow, row_h: f32, body_h: f32, error: egui::Color32) {
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row_h), Sense::hover());
    let line1 = Rect::from_min_size(rect.min, egui::vec2(rect.width(), body_h));
    let mono_h = (row_h - body_h - 10.0) / 2.0;
    let line2 =
        Rect::from_min_size(egui::pos2(rect.left(), rect.top() + body_h + 2.0), egui::vec2(rect.width(), mono_h));
    let line3 = Rect::from_min_max(egui::pos2(rect.left(), line2.bottom() + 2.0), rect.right_bottom());
    ui.scope_builder(UiBuilder::new().max_rect(line1), |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            ui.label(crate::theme::data(ui, xfer::clock(row.time_ms)).monospace());
            ui.label(RichText::new(if row.received { "RX" } else { "TX" }).strong());
            ui.label(crate::theme::data(ui, format!("{} B", row.len)));
            if !row.fcs_ok {
                ui.label(RichText::new(t("hdlc.fcs_error")).color(error));
            }
        });
    });
    ui.scope_builder(UiBuilder::new().max_rect(line2), |ui| {
        ui.add(egui::Label::new(crate::theme::data(ui, xfer::hex(&row.payload, LIST_BYTES)).monospace()).truncate());
    });
    ui.scope_builder(UiBuilder::new().max_rect(line3), |ui| {
        ui.add(egui::Label::new(RichText::new(xfer::ascii(&row.payload, LIST_BYTES)).monospace().weak()).truncate());
    });
    // A long frame: all of it (up to what is kept) as hex in the tooltip, as in 0.3.2.
    if row.payload.len() > LIST_BYTES {
        resp.on_hover_ui(|ui| {
            ui.set_max_width(480.0);
            ui.add(egui::Label::new(RichText::new(xfer::hex(&row.payload, xfer::KEEP_BYTES)).monospace()).wrap());
        });
    }
}

fn controls(ui: &mut Ui, s: &mut HdlcState, facts: &Facts, actions: &mut Vec<HdlcAction>) {
    send_row(ui, s, facts, actions);
    file_rows(ui, s, facts, actions);
}

/// Why sending is not possible now, as a tooltip (BTN-4).
fn blocked_reason(facts: &Facts) -> Option<&'static str> {
    if !facts.enabled {
        Some(t("hdlc.blocked_off"))
    } else if !facts.connected {
        Some(t("status.not_connected"))
    } else if facts.transfer_running {
        Some(t("transfer.busy_tip"))
    } else {
        None
    }
}

fn send_row(ui: &mut Ui, s: &mut HdlcState, facts: &Facts, actions: &mut Vec<HdlcAction>) {
    let blocked = blocked_reason(facts);
    ui.horizontal(|ui| {
        let choices =
            [Choice::new(HdlcFormat::Hex, t("hdlc.format_hex")), Choice::new(HdlcFormat::Text, t("hdlc.format_text"))];
        if segmented(ui, ("hdlc-format", facts.uid), &mut s.format, &choices).response.changed() {
            actions.push(HdlcAction::Format);
        }
        let send_w = worker_ui::widgets::text_width(ui, t("hdlc.btn_send"), TextStyle::Button)
            + 2.0 * ui.spacing().button_padding.x
            + ui.spacing().item_spacing.x
            + 8.0;
        let input_w = (ui.available_width() - send_w).max(80.0);
        let hint = match s.format {
            HdlcFormat::Hex => "01 02 0A FF",
            HdlcFormat::Text => t("hdlc.hint_text"),
        };
        let input_id = ("hdlc-input", facts.uid);
        let resp = ui
            .allocate_ui(egui::vec2(input_w, worker_ui::theme::FIELD_HEIGHT), |ui| {
                ui.push_id(input_id, |ui| text_input(ui, &mut s.input, hint, s.error.is_some())).inner
            })
            .inner;
        let enter = resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let clicked = primary_button(ui, blocked, t("hdlc.btn_send")).clicked();
        if (clicked || enter) && blocked.is_none() {
            actions.push(HdlcAction::Send);
            if enter {
                resp.request_focus();
            }
        }
    });
    if let Some(e) = &s.error {
        ui.add(egui::Label::new(RichText::new(e).color(palette_of(ui).error_text)).wrap());
    }
}

fn file_rows(ui: &mut Ui, s: &mut HdlcState, facts: &Facts, actions: &mut Vec<HdlcAction>) {
    let sending = s.sending.clone();
    let blocked = blocked_reason(facts).or_else(|| sending.is_some().then(|| t("hdlc.blocked_sending")));
    ui.horizontal_wrapped(|ui| {
        ui.label(t("hdlc.frame_size")).on_hover_text(t("hdlc.frame_size_tip"));
        ui.add(egui::DragValue::new(&mut s.chunk).range(1..=65536).speed(8));
        ui.label(t("hdlc.unit_bytes"));
        ui.label(t("hdlc.gap")).on_hover_text(t("hdlc.gap_tip"));
        ui.add(egui::DragValue::new(&mut s.gap_ms).range(0..=10_000).speed(1));
        ui.label("ms");
        let r = ui.add_enabled(
            blocked.is_none(),
            egui::Button::new(worker_ui::widgets::button_text(ui, t("hdlc.btn_send_file"))),
        );
        let r = match blocked {
            Some(why) => r.on_disabled_hover_text(why),
            None => r,
        };
        if r.clicked() {
            actions.push(HdlcAction::SendFile);
        }
    });
    if let Some(st) = &sending {
        ui.add(egui::Label::new(RichText::new(&st.file).monospace()).truncate());
        let (bar, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), crate::ui::transfer::BAR_HEIGHT), Sense::hover());
        let share = if st.size == 0 { 0.0 } else { (st.bytes as f64 / st.size as f64).clamp(0.0, 1.0) as f32 };
        ui.painter().rect_filled(bar, 3.0, ui.visuals().extreme_bg_color);
        ui.painter().rect_filled(crate::ui::transfer::fill_of(bar, Some(share), 0.0), 3.0, palette_of(ui).accent_text);
        ui.horizontal(|ui| {
            let of = tf("transfer.of", &[("bytes", &format_bytes(st.bytes)), ("size", &format_bytes(st.size))]);
            ui.label(RichText::new(of).monospace());
            ui.label(RichText::new(xfer::frames_text(st.frames as usize)).monospace());
            ui.label(RichText::new(crate::i18n::duration(st.elapsed_ms)).monospace());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if worker_ui::widgets::button(ui, t("common.btn_cancel")).clicked() {
                    actions.push(HdlcAction::CancelSend);
                }
            });
        });
    }
    ui.horizontal_wrapped(|ui| {
        let recording = facts.recording.is_some();
        let label = t(if recording { "hdlc.btn_stop_record" } else { "hdlc.btn_record" });
        let r = ui.add_enabled(facts.enabled, egui::Button::new(worker_ui::widgets::button_text(ui, label)));
        let r = if facts.enabled { r } else { r.on_disabled_hover_text(t("hdlc.blocked_off")) };
        if r.clicked() {
            actions.push(HdlcAction::ToggleRecord);
        }
        if let Some(rec) = &facts.recording {
            let line = format!("{} · {}", xfer::frames_text(rec.frames as usize), format_bytes(rec.bytes));
            ui.label(line).on_hover_text(tf("hdlc.record_tip", &[("path", &rec.path)]));
        }
    });
}

#[cfg(test)]
#[path = "hdlc_panel_tests.rs"]
mod tests;
