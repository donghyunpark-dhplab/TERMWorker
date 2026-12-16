//! The TFTP panel above the status bar (0.3.2 `TftpPanel.tsx`): start and stop, the folder, the port,
//! uploads, this PC's addresses with "serverip → tab", the transfers and the files of the folder.

use eframe::egui::{self, Align, Layout, RichText, Ui};
use tw_core::tftp::{LocalAddress, TransferInfo, TransferState};
use worker_ui::icons::{Icon as WIcon, ICON_SMALL};
use worker_ui::widgets::{icon_only_button, notice_band, paint_dot, primary_button, NoticeKind, StateColor};

use crate::i18n::{t, tf};
use crate::netcfg::method_label;
use crate::text;
use crate::tftp::{clock, format_bytes, rate, Outward, TftpModel};

/// Below this panel width the lists go under the settings (0.3.2: 760).
pub const STACK_WIDTH: f32 = 760.0;
/// The settings column when the panel is wide (0.3.2: 430).
const SETTINGS_WIDTH: f32 = 430.0;

/// What the window tells the panel about the active tab.
pub struct PanelEnv {
    /// The tab's title and whether it is connected; `None` without a tab.
    pub tab: Option<(String, bool)>,
}

/// Draws the panel when it is open. Returns what it asks of the window.
pub fn show_panel(ui: &mut Ui, m: &mut TftpModel, env: &PanelEnv) -> Vec<Outward> {
    let mut out = Vec::new();
    if !m.open {
        return out;
    }
    egui::Panel::bottom("tftp_panel").resizable(true).default_size(270.0).size_range(140.0..=640.0).show(ui, |ui| {
        head(ui, m);
        ui.separator();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if ui.available_width() >= STACK_WIDTH {
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(egui::vec2(SETTINGS_WIDTH, 0.0), Layout::top_down(Align::Min), |ui| {
                        ui.set_width(SETTINGS_WIDTH);
                        settings(ui, m, env, &mut out);
                    });
                    ui.separator();
                    ui.vertical(|ui| lists(ui, m));
                });
            } else {
                settings(ui, m, env, &mut out);
                ui.separator();
                lists(ui, m);
            }
        });
    });
    out
}

fn head(ui: &mut Ui, m: &mut TftpModel) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(t("tftp.title")).strong());
        let (dot, state) = if m.running() {
            (StateColor::Green, tf("tftp.state_running", &[("port", &m.shown_port().to_string())]))
        } else if m.error.is_some() {
            (StateColor::Red, t("tftp.state_failed").to_string())
        } else {
            (StateColor::Gray, t("tftp.state_stopped").to_string())
        };
        paint_dot(ui, dot);
        ui.label(state);
        if m.running() {
            if worker_ui::widgets::button(ui, t("tftp.btn_stop")).clicked() {
                m.stop();
            }
        } else {
            let blocked = m.start_blocked().map(t);
            if primary_button(ui, blocked, t("tftp.btn_start")).clicked() {
                m.start();
            }
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if icon_only_button(ui, WIcon::X, ICON_SMALL, t("tftp.hide_tip")).clicked() {
                m.set_open(false);
            }
            let any_finished = m.transfers.iter().any(|x| x.state != TransferState::Running);
            let r = ui
                .add_enabled(any_finished, egui::Button::new(worker_ui::widgets::button_text(ui, t("tftp.btn_clear"))));
            let r = if any_finished { r } else { r.on_disabled_hover_text(t("tftp.clear_blocked")) };
            if r.clicked() {
                m.clear_finished();
            }
        });
    });
}

fn settings(ui: &mut Ui, m: &mut TftpModel, env: &PanelEnv, out: &mut Vec<Outward>) {
    if let Some(e) = &m.error {
        ui.colored_label(ui.visuals().error_fg_color, e.clone());
    }
    let running = m.running();
    // Folder.
    ui.horizontal(|ui| {
        ui.label(t("tftp.folder"));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if worker_ui::widgets::button(ui, t("tftp.btn_change")).clicked() {
                m.choose_folder();
            }
            let shown = m.status.config.as_ref().map_or(m.folder.as_str(), |c| c.folder.as_str());
            let text = if shown.is_empty() { t("tftp.folder_none").to_string() } else { shown.to_string() };
            ui.add(egui::Label::new(RichText::new(text).monospace()).truncate()).on_hover_text(shown);
        });
    });
    // Port.
    ui.horizontal(|ui| {
        ui.label(t("tftp.port"));
        let mut text = m.port_text.clone();
        let bad = m.port().is_none();
        let r = ui.add_enabled(
            !running,
            worker_ui::widgets::text_edit(
                ui,
                egui::TextEdit::singleline(&mut text).desired_width(64.0).char_limit(5),
                bad,
            ),
        );
        if r.changed() {
            m.set_port_text(text.chars().filter(char::is_ascii_digit).collect());
        }
        let hint = if bad {
            t("tftp.err_port").to_string()
        } else if m.port() == Some(tw_model::tftp::DEFAULT_PORT) {
            t("tftp.port_standard").to_string()
        } else {
            tf("tftp.port_uboot", &[("port", &m.port_text)])
        };
        ui.label(RichText::new(hint).small().weak());
    });
    let mut allow = m.allow_upload;
    if ui.add_enabled(!running, egui::Checkbox::new(&mut allow, t("tftp.allow_upload"))).changed() {
        m.set_allow_upload(allow);
    }
    ui.add_space(6.0);
    // Addresses.
    ui.horizontal(|ui| {
        ui.label(RichText::new(t("tftp.addresses")).strong());
        if worker_ui::widgets::button(ui, t("tftp.btn_adapters")).clicked() {
            out.push(Outward::Adapters(None));
        }
    });
    let lost = m.lost_addresses();
    if !lost.is_empty() {
        notice_band(ui, NoticeKind::Warning, &tf("tftp.lost", &[("addresses", &lost.join(", "))]), |ui| {
            if worker_ui::widgets::button(ui, t("tftp.btn_fixed")).clicked() {
                out.push(Outward::Adapters(None));
            }
        });
    }
    for x in m.applied() {
        let text = tf("tftp.applied", &[("name", &x.name), ("ip", &x.ip), ("prefix", &x.prefix.to_string())]);
        notice_band(ui, NoticeKind::Warning, &text, |ui| {
            let what = if x.before.method == "manual" {
                t("tftp.back_previous").to_string()
            } else {
                method_label(&x.before.method)
            };
            if worker_ui::widgets::button(ui, tf("tftp.btn_back", &[("what", &what)])).clicked() {
                out.push(Outward::Adapters(Some(x.ip.clone())));
            }
        });
    }
    if m.addresses.is_empty() {
        ui.label(RichText::new(t("tftp.no_address")).weak());
    }
    for a in m.addresses.clone() {
        address_row(ui, m, env, &a, out);
    }
    if running {
        let port = m.shown_port().to_string();
        let hint =
            if cfg!(windows) { t("tftp.hint_windows").to_string() } else { tf("tftp.hint_linux", &[("port", &port)]) };
        ui.add_space(4.0);
        ui.label(RichText::new(hint).small().weak());
    }
}

fn address_row(ui: &mut Ui, m: &mut TftpModel, env: &PanelEnv, a: &LocalAddress, out: &mut Vec<Outward>) {
    ui.horizontal(|ui| {
        ui.label(crate::theme::data(ui, &a.ip).monospace());
        let name = if a.link_local { format!("{} · {}", a.name, t("tftp.no_dhcp")) } else { a.name.clone() };
        ui.add(egui::Label::new(RichText::new(name).weak()).truncate()).on_hover_text(&a.name);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let cmd = m.uboot_command(a);
            let (label, tip, enabled) = match &env.tab {
                Some((title, true)) => (type_label(a), tf("tftp.type_tip", &[("command", &cmd), ("tab", title)]), true),
                Some((_, false)) => (type_label(a), t("status.not_connected").to_string(), false),
                None => (type_label(a), t("tftp.type_no_tab").to_string(), false),
            };
            let r = ui.add_enabled(enabled, egui::Button::new(worker_ui::widgets::button_text(ui, label)));
            let r = if enabled { r.on_hover_text(tip) } else { r.on_disabled_hover_text(tip) };
            if r.clicked() {
                out.push(Outward::Type(cmd));
            }
            let copied = m.is_copied(&a.ip);
            let label = if copied { t("tftp.copied") } else { t("tftp.btn_copy") };
            if worker_ui::widgets::button(ui, label).on_hover_text(tf("tftp.copy_tip", &[("text", &a.ip)])).clicked() {
                let ctx = ui.ctx().clone();
                m.copy(&ctx, &a.ip);
            }
        });
    });
}

fn type_label(a: &LocalAddress) -> &'static str {
    if a.link_local {
        t("tftp.btn_uboot")
    } else {
        t("tftp.btn_serverip")
    }
}

fn lists(ui: &mut Ui, m: &mut TftpModel) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(t("tftp.transfers")).strong());
        ui.label(RichText::new(format!("({})", t("tftp.newest_first"))).weak());
    });
    if m.transfers.is_empty() {
        let text = if m.running() { t("tftp.waiting_running") } else { t("tftp.waiting_stopped") };
        ui.label(RichText::new(text).weak());
    }
    for x in m.transfers.iter().rev() {
        transfer_row(ui, x);
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(t("tftp.files")).strong());
        if worker_ui::widgets::button(ui, t("tftp.btn_refresh")).clicked() {
            m.load_files();
        }
    });
    if m.files.is_empty() {
        ui.label(RichText::new(t("tftp.files_empty")).weak());
    }
    for f in m.files.clone() {
        ui.horizontal(|ui| {
            let copied = m.is_copied(&f.name);
            let text = if copied { t("tftp.copied").to_string() } else { f.name.clone() };
            let r = ui
                .add(egui::Button::new(crate::theme::data(ui, text).monospace()).frame(false))
                .on_hover_text(t("tftp.file_tip"));
            if r.clicked() {
                let ctx = ui.ctx().clone();
                m.copy(&ctx, &f.name);
            }
            ui.label(RichText::new(format_bytes(f.size)).weak());
        });
    }
}

fn transfer_row(ui: &mut Ui, x: &TransferInfo) {
    let r = ui.horizontal(|ui| {
        ui.label(RichText::new(clock(x.started)).monospace().weak());
        ui.label(crate::theme::data(ui, &x.peer).monospace());
        ui.label(crate::theme::data(ui, if x.upload { text::TO_PC } else { t("tftp.to_board") }));
        ui.label(crate::theme::data(ui, &x.file).monospace());
        if x.state == TransferState::Running {
            if let Some(size) = x.size.filter(|s| *s > 0) {
                ui.add(
                    egui::ProgressBar::new((x.bytes as f32 / size as f32).clamp(0.0, 1.0))
                        .desired_width(70.0)
                        .desired_height(8.0),
                );
            }
        }
        let mut amount = format_bytes(x.bytes);
        if let (Some(size), TransferState::Running) = (x.size, x.state) {
            amount = format!("{amount} / {}", format_bytes(size));
        }
        ui.label(crate::theme::data(ui, amount).monospace());
        ui.label(RichText::new(rate(x)).monospace().weak());
        let (dot, text) = match x.state {
            TransferState::Done => (StateColor::Gray, t("tftp.result_finished").to_string()),
            TransferState::Failed => (
                StateColor::Red,
                x.error.as_ref().map_or_else(|| t("tftp.result_failed").to_string(), crate::i18n::msg),
            ),
            TransferState::Running => (StateColor::Green, "…".to_string()),
        };
        paint_dot(ui, dot);
        ui.label(crate::theme::data(ui, text));
    });
    if let Some(e) = &x.error {
        r.response.on_hover_text(crate::i18n::msg(e));
    }
}
