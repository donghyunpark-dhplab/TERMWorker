//! The PC network adapters dialog (0.3.2 `NetConfigDialog.tsx`): the adapters, a static address form, DHCP
//! with "Board link: no internet route", restoring what was there before, and the confirmation windows.

use eframe::egui::{self, Align, Context, Layout, RichText, Ui};
use tw_model::netcfg::{Adapter, PREFIXES};
use worker_ui::dialog::{confirm_with_focus, Answer, ConfirmFocus, ConfirmTexts, Dialog};
use worker_ui::widgets::{primary_button, text_input, FormGrid};

use crate::i18n::{t, tf};
use crate::netcfg::{addresses_text, describe_saved, form_error, method_label, NetcfgDialog, Pending};

/// The content width of the dialog (0.3.2: 640).
pub const WIDTH: f32 = 640.0;

enum Act {
    Edit(String),
    CancelEdit,
    Apply(String),
    Dhcp(String),
    Restore(String),
}

/// Draws the dialog (and its confirmation window). It closes itself: `d.open` turns false.
pub fn show(ctx: &Context, d: &mut NetcfgDialog) {
    d.tick(ctx);
    let mut open = d.open;
    let mut acts: Vec<Act> = Vec::new();
    let list = d.adapters.clone();
    let applied = d.applied();
    let busy = d.busy.clone();
    let editing = d.editing.clone();
    let modal = d.confirm.is_some();
    Dialog::new("netcfg-dialog", t("netcfg.title"), WIDTH).show_plain(ctx, &mut open, t("common.btn_close"), |ui| {
        ui.add_enabled_ui(!modal, |ui| {
            let intro = if cfg!(windows) { t("netcfg.intro_windows") } else { t("netcfg.intro_linux") };
            ui.add(egui::Label::new(RichText::new(intro).weak()).wrap());
            ui.add_space(6.0);
            match &list {
                None => {
                    ui.label(RichText::new(t("netcfg.reading")).weak());
                }
                Some(l) if l.is_empty() => {
                    ui.label(RichText::new(t("netcfg.none")).weak());
                }
                Some(l) => {
                    for a in l {
                        let mine = applied.iter().find(|x| x.id == a.id);
                        egui::Frame::group(ui.style()).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            adapter_card(ui, d, a, mine, &busy, &editing, &mut acts);
                        });
                    }
                }
            }
            if let Some(done) = &d.done {
                ui.add_space(4.0);
                ui.label(done.as_str());
            }
            if let Some(e) = &d.error {
                ui.add_space(4.0);
                ui.colored_label(ui.visuals().error_fg_color, e.as_str());
            }
        });
    });
    // The dialog cannot be closed while a change waits for the system.
    d.open = open || d.busy.is_some();
    for a in acts {
        match a {
            Act::Edit(id) => d.start_edit(&id),
            Act::CancelEdit => d.editing = None,
            Act::Apply(id) => d.apply_form(&id),
            Act::Dhcp(id) => d.use_dhcp(&id),
            Act::Restore(id) => d.restore(&id),
        }
    }
    confirm_window(ctx, d);
}

fn adapter_card(
    ui: &mut Ui,
    d: &mut NetcfgDialog,
    a: &Adapter,
    mine: Option<&tw_model::netcfg::Applied>,
    busy: &Option<String>,
    editing: &Option<String>,
    acts: &mut Vec<Act>,
) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(&a.name).strong());
        if !a.description.is_empty() {
            ui.add(egui::Label::new(RichText::new(&a.description).weak()).truncate());
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.label(method_label(&a.method));
        });
    });
    ui.horizontal_wrapped(|ui| {
        if !a.connected {
            let why = if a.wireless { t("netcfg.not_connected") } else { t("netcfg.cable_unplugged") };
            ui.label(RichText::new(why).weak());
        }
        let ips = if a.addresses.is_empty() { t("netcfg.no_address").to_string() } else { addresses_text(a, "  ") };
        ui.label(RichText::new(ips).monospace());
        if !a.gateways.is_empty() {
            ui.label(RichText::new(tf("netcfg.gateway", &[("gateways", &a.gateways.join(", "))])).weak());
        }
    });
    if let Some(m) = mine {
        ui.label(RichText::new(tf("netcfg.mine", &[("before", &describe_saved(&m.before))])).small().weak());
    }
    let idle = busy.is_none();
    if busy.as_deref() == Some(a.id.as_str()) {
        let wait = if cfg!(windows) { t("netcfg.wait_windows") } else { t("netcfg.wait_linux") };
        ui.label(RichText::new(wait).weak());
    } else if editing.as_deref() == Some(a.id.as_str()) {
        static_form(ui, d, a, acts);
    } else {
        ui.horizontal(|ui| {
            if ui
                .add_enabled(idle, egui::Button::new(worker_ui::widgets::button_text(ui, t("netcfg.btn_static"))))
                .clicked()
            {
                acts.push(Act::Edit(a.id.clone()));
            }
            let mut on = d.board_link(&a.id);
            if worker_ui::widgets::checkbox(ui, &mut on, t("netcfg.board_link"))
                .on_hover_text(t("netcfg.board_link_tip"))
                .changed()
            {
                d.no_route.insert(a.id.clone(), on);
            }
            if ui
                .add_enabled(idle, egui::Button::new(worker_ui::widgets::button_text(ui, t("netcfg.btn_dhcp"))))
                .clicked()
            {
                acts.push(Act::Dhcp(a.id.clone()));
            }
            if let Some(m) = mine.filter(|m| m.before.method != "dhcp") {
                let what = if m.before.method == "manual" {
                    t("tftp.back_previous").to_string()
                } else {
                    method_label(&m.before.method)
                };
                if ui
                    .add_enabled(
                        idle,
                        egui::Button::new(worker_ui::widgets::button_text(
                            ui,
                            tf("netcfg.btn_restore", &[("what", &what)]),
                        )),
                    )
                    .clicked()
                {
                    acts.push(Act::Restore(a.id.clone()));
                }
            }
        });
    }
}

fn static_form(ui: &mut Ui, d: &mut NetcfgDialog, a: &Adapter, acts: &mut Vec<Act>) {
    ui.add_space(4.0);
    let labels = [t("netcfg.board_ip"), t("netcfg.pc_address"), t("netcfg.gateway_label")];
    let label_w = FormGrid::label_width_for(ui, &labels);
    let grid = FormGrid::new(label_w, (ui.available_width() - label_w - ui.spacing().item_spacing.x - 16.0).max(120.0));
    let id = (a.id.clone(), "form");
    ui.push_id(id, |ui| {
        let f = &mut d.form;
        let r = grid.row(ui, t("netcfg.board_ip"), None, None, |ui| {
            text_input(ui, &mut f.board, t("netcfg.board_hint"), false)
        });
        if r.inner.changed() {
            f.board_changed();
        }
        let hint = match f.suggestion() {
            Some(ip) => tf("netcfg.suggest", &[("ip", &ip)]),
            None => t("netcfg.suggest_none").to_string(),
        };
        grid.hint(ui, &hint);
        let error = form_error(f);
        let ip_error = f.ip.trim().is_empty().then_some(()).is_none()
            && error.is_some_and(|k| k != "netcfg.err_gateway" && k != "netcfg.err_gateway_subnet");
        grid.row(ui, t("netcfg.pc_address"), None, None, |ui| {
            ui.horizontal(|ui| {
                let w = ui.available_width() - 150.0;
                ui.allocate_ui(egui::vec2(w.max(100.0), ui.spacing().interact_size.y), |ui| {
                    text_input(ui, &mut f.ip, "192.168.1.100", ip_error)
                });
                let current = PREFIXES
                    .iter()
                    .find(|p| p.0 == f.prefix)
                    .map_or_else(|| format!("/{}", f.prefix), |p| p.1.to_string());
                egui::ComboBox::from_id_salt("prefix").selected_text(current).show_ui(ui, |ui| {
                    worker_ui::widgets::menu_items(ui);
                    for (p, label) in PREFIXES {
                        ui.selectable_value(&mut f.prefix, p, label);
                    }
                });
            });
        });
        if ip_error {
            if let Some(k) = error {
                grid.error(ui, t(k));
            }
        }
        let gw_error = error.is_some_and(|k| k == "netcfg.err_gateway" || k == "netcfg.err_gateway_subnet");
        grid.row(ui, t("netcfg.gateway_label"), None, None, |ui| {
            text_input(ui, &mut f.gateway, t("netcfg.gateway_hint"), gw_error)
        });
        if gw_error {
            if let Some(k) = error {
                grid.error(ui, t(k));
            }
        } else {
            grid.hint(ui, t("netcfg.gateway_note"));
        }
        ui.add_space(4.0);
        // A right-to-left layout straight in a vertical one would take all the height left.
        let row = egui::vec2(ui.available_width(), ui.spacing().interact_size.y);
        ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
            let blocked = error.map(t);
            if primary_button(ui, blocked, t("netcfg.btn_apply")).clicked() {
                acts.push(Act::Apply(a.id.clone()));
            }
            if worker_ui::widgets::button(ui, t("common.btn_cancel")).clicked() {
                acts.push(Act::CancelEdit);
            }
        });
    });
}

fn confirm_window(ctx: &Context, d: &mut NetcfgDialog) {
    let Some(p) = d.confirm.clone() else { return };
    let name_of = |id: &str| d.adapters.iter().flatten().find(|a| a.id == id);
    let text = match &p {
        Pending::Static { id, .. } => {
            let a = name_of(id);
            tf(
                "netcfg.confirm_gateway",
                &[
                    ("name", a.map_or(id.as_str(), |a| a.name.as_str())),
                    ("gateways", &a.map(|a| a.gateways.join(", ")).unwrap_or_default()),
                ],
            )
        }
        Pending::Dhcp { id, .. } => {
            tf("netcfg.confirm_uplink", &[("name", name_of(id).map_or(id.as_str(), |a| a.name.as_str()))])
        }
    };
    let texts = ConfirmTexts {
        title: t("netcfg.confirm_title"),
        text: &text,
        primary: t("netcfg.btn_continue"),
        cancel: t("common.btn_cancel"),
    };
    match confirm_with_focus(ctx, "netcfg-confirm", &texts, ConfirmFocus::Cancel).answer {
        Some(Answer::Primary) => d.answer_confirm(true),
        Some(Answer::Cancel) => d.answer_confirm(false),
        None => {}
    }
}
