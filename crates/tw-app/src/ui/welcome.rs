//! The welcome screen when no tab is open: the four kinds, the first saved sessions, the shortcuts.

use eframe::egui::{self, Align, Layout, RichText, Ui};
use tw_model::profiles::{describe_connection, ConnectionKind, Profile};
use worker_ui::icons::{icon_label, ICON_LARGE, ICON_SMALL};
use worker_ui::widgets::FactsGrid;

use crate::i18n::t;
use crate::icons::kind_icon;
use crate::tab::kind_name;
use crate::text;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WelcomeAction {
    New(ConnectionKind),
    Open(String),
    About,
}

/// At most this many saved sessions are listed.
pub const RECENT: usize = 6;

/// The shortcuts of the screen: (key text, dictionary key of the action).
pub(crate) fn shortcuts() -> Vec<(String, &'static str)> {
    vec![
        ("Ctrl+Shift+T".into(), "welcome.sc_new"),
        ("Ctrl+Shift+W".into(), "welcome.sc_close"),
        ("Ctrl+Tab".into(), "welcome.sc_next"),
        ("Ctrl+Shift+F".into(), "welcome.sc_find"),
        ("Ctrl+Shift+C / V".into(), "welcome.sc_copy"),
        (t("welcome.key_right_click").to_string(), "welcome.sc_menu"),
        ("Ctrl+K".into(), "welcome.sc_quick"),
    ]
}

pub fn show(ui: &mut Ui, sessions: &[&Profile]) -> Option<WelcomeAction> {
    let mut action = None;
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.vertical_centered(|ui| {
            ui.add_space(32.0);
            ui.label(RichText::new(text::PRODUCT).heading());
            ui.label(RichText::new(t("welcome.tagline")).weak());
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                let kinds = [ConnectionKind::Serial, ConnectionKind::Ssh, ConnectionKind::Telnet, ConnectionKind::Raw];
                let card_w = 120.0;
                let total = kinds.len() as f32 * card_w + (kinds.len() - 1) as f32 * ui.spacing().item_spacing.x;
                ui.add_space(((ui.available_width() - total) / 2.0).max(0.0));
                for kind in kinds {
                    let name = if kind == ConnectionKind::Serial { t("kind.serial_port") } else { kind_name(kind) };
                    let label = icon_label(ui, kind_icon(kind), ICON_LARGE, name);
                    if ui.add(egui::Button::new(label).min_size(egui::vec2(card_w, 52.0))).clicked() {
                        action = Some(WelcomeAction::New(kind));
                    }
                }
            });
            ui.add_space(16.0);
            let width = 420.0;
            if !sessions.is_empty() {
                ui.allocate_ui(egui::vec2(width, 0.0), |ui| {
                    ui.with_layout(Layout::top_down(Align::Min), |ui| {
                        ui.label(RichText::new(t("welcome.saved")).strong());
                        for p in sessions.iter().take(RECENT) {
                            ui.horizontal(|ui| {
                                let label = icon_label(ui, kind_icon(p.connection.kind()), ICON_SMALL, &p.name);
                                if ui.add(egui::Button::new(label).frame(false)).clicked() {
                                    action = Some(WelcomeAction::Open(p.id.clone()));
                                }
                                ui.label(RichText::new(describe_connection(&p.connection)).small().weak());
                            });
                        }
                    });
                });
                ui.add_space(16.0);
            }
            let keys = shortcuts();
            let key_names: Vec<&str> = keys.iter().map(|(k, _)| k.as_str()).collect();
            let name_w = FactsGrid::name_width_for(ui, &key_names);
            let grid = FactsGrid::new(name_w, width - name_w - ui.spacing().item_spacing.x);
            ui.allocate_ui(egui::vec2(width, 0.0), |ui| {
                for (key, label) in &keys {
                    grid.text_row(ui, key, t(label));
                }
            });
            ui.add_space(12.0);
            if ui.link(t("about.btn_open")).clicked() {
                action = Some(WelcomeAction::About);
            }
        });
    });
    action
}
