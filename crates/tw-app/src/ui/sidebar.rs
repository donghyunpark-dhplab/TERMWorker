//! The sidebar: quick connect with its live hint, and the saved sessions (search, natural order,
//! edit, duplicate, delete). Drawn inside a panel by `app.rs`.

use eframe::egui::{self, Align, Align2, FontId, Key, Layout, RichText, ScrollArea, Sense, Ui, UiBuilder};
use tw_model::profiles::{describe_connection, Connection, Profile};
use worker_ui::fonts::ICON_FAMILY;
use worker_ui::icons::{icon_text, Icon as WIcon, ICON_MEDIUM, ICON_SMALL};
use worker_ui::theme::CORNER_RADIUS;
use worker_ui::widgets::{icon_only_button, text_input};

use crate::i18n::{t, tf};
use crate::icons::{kind_icon, Icon};
use crate::store::{quick_hint, QuickHint, Store};
use crate::tab::kind_name;

pub const ROW_HEIGHT: f32 = 44.0;

#[derive(Default)]
pub struct SidebarState {
    pub query: String,
    /// Give the search field the focus (Ctrl+K).
    pub focus_query: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum SidebarAction {
    /// Open a tab for the saved session.
    Open(String),
    /// Open a tab for an address typed in the box.
    Quick(Connection),
    New,
    /// The name and icon at the top: the About window.
    About,
    Edit(String),
    Duplicate(String),
    /// The user asked to delete; the app confirms first.
    Delete(String),
}

pub fn show(ui: &mut Ui, store: &Store, state: &mut SidebarState) -> Vec<SidebarAction> {
    let mut actions = Vec::new();
    ui.add_space(6.0);
    if brand(ui) {
        actions.push(SidebarAction::About);
    }
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(icon_text(Icon::Zap, ICON_MEDIUM).weak());
        let resp = text_input(ui, &mut state.query, t("sidebar.search_hint"), false);
        if std::mem::take(&mut state.focus_query) {
            resp.request_focus();
        }
        let (enter, esc) = ui.input(|i| (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
        if resp.has_focus() && esc {
            state.query.clear();
        }
        if resp.lost_focus() && enter {
            match quick_hint(store, &state.query) {
                QuickHint::Open { id, .. } => actions.push(SidebarAction::Open(id)),
                QuickHint::Connect { connection, .. } => actions.push(SidebarAction::Quick(connection)),
                QuickHint::Examples | QuickHint::Unknown => {}
            }
            if !actions.is_empty() {
                state.query.clear();
            }
        }
    });
    hint_line(ui, store, &state.query);
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label(RichText::new(t("sidebar.title")).strong());
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let tip = crate::i18n::tf(
                "common.shortcut_tip",
                &[("action", t("common.btn_new_session")), ("key", "Ctrl+Shift+T")],
            );
            if icon_only_button(ui, Icon::Plus, ICON_SMALL, &tip).clicked() {
                actions.push(SidebarAction::New);
            }
        });
    });
    ui.add_space(2.0);
    let list = store.filtered(&state.query);
    ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for p in &list {
            if let Some(a) = session_row(ui, p) {
                actions.push(a);
            }
        }
        if store.profiles().is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new(t("sidebar.empty")).weak());
            if worker_ui::widgets::button(ui, t("common.btn_new_session")).clicked() {
                actions.push(SidebarAction::New);
            }
        } else if list.is_empty() {
            ui.add_space(8.0);
            ui.label(RichText::new(t("sidebar.no_match")).weak());
        }
    });
    actions
}

/// The app icon and name at the top; a click opens the About window (as in 0.3.2). True when clicked.
fn brand(ui: &mut Ui) -> bool {
    let mut clicked = false;
    ui.horizontal(|ui| {
        if let Some(tex) = crate::about::brand_texture(ui.ctx()) {
            ui.add(egui::Image::new((tex.id(), egui::vec2(22.0, 22.0))));
        }
        let label = RichText::new(crate::text::PRODUCT).strong();
        clicked = ui.add(egui::Button::new(label).frame(false)).on_hover_text(t("about.open_tip")).clicked();
    });
    clicked
}

/// The line under the box: what Enter will do.
fn hint_line(ui: &mut Ui, store: &Store, query: &str) {
    let hint = quick_hint(store, query);
    let warn = ui.visuals().warn_fg_color;
    let text = match &hint {
        QuickHint::Examples => RichText::new(tf("sidebar.examples", &[("serial", crate::text::SERIAL_EXAMPLE)])),
        QuickHint::Open { name, .. } => RichText::new(tf("sidebar.hint_open", &[("name", name)])),
        QuickHint::Connect { kind, target, .. } => {
            RichText::new(tf("sidebar.hint_connect", &[("kind", kind_name(*kind)), ("target", target)]))
        }
        QuickHint::Unknown => RichText::new(t("sidebar.hint_unknown")).color(warn),
    };
    let text = if matches!(hint, QuickHint::Unknown) { text } else { text.weak() };
    ui.add(egui::Label::new(text.small()).wrap());
}

fn session_row(ui: &mut Ui, p: &Profile) -> Option<SidebarAction> {
    let mut action = None;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), ROW_HEIGHT), Sense::click());
    let hot = ui.rect_contains_pointer(rect) || resp.has_focus();
    if hot {
        ui.painter().rect_filled(rect, CORNER_RADIUS, ui.visuals().widgets.hovered.weak_bg_fill);
    }
    let icon_pos = egui::pos2(rect.left() + 12.0, rect.center().y);
    ui.painter().text(
        icon_pos,
        Align2::CENTER_CENTER,
        kind_icon(p.connection.kind()).char().to_string(),
        FontId::new(ICON_MEDIUM, egui::FontFamily::Name(ICON_FAMILY.into())),
        ui.visuals().text_color(),
    );
    let buttons_w = if hot { 3.0 * (crate::util::icon_button_side(ui, ICON_SMALL) + 2.0) } else { 0.0 };
    let text_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 28.0, rect.top() + 3.0),
        egui::pos2(rect.right() - buttons_w - 4.0, rect.bottom() - 3.0),
    );
    let mut text_ui = ui.new_child(UiBuilder::new().max_rect(text_rect).layout(Layout::top_down(Align::Min)));
    text_ui.add(egui::Label::new(RichText::new(&p.name).strong()).truncate().selectable(false));
    text_ui.add(
        egui::Label::new(RichText::new(describe_connection(&p.connection)).small().weak()).truncate().selectable(false),
    );
    // A click opens it, as in 0.3.2; the second click of a double click is not another click on it.
    if resp.clicked() && !resp.double_clicked() {
        action = Some(SidebarAction::Open(p.id.clone()));
    }
    resp.on_hover_text(tf("sidebar.connect_tip", &[("name", &p.name)]));
    {
        // The buttons always exist as widgets (drawn clear while the row is not hot): a press that lands on one
        // before a frame showed it must not fall through to the row and open a tab.
        let full_w = 3.0 * (crate::util::icon_button_side(ui, ICON_SMALL) + 2.0);
        let btn_rect = egui::Rect::from_min_max(
            egui::pos2(rect.right() - full_w, rect.top()),
            egui::pos2(rect.right() - 2.0, rect.bottom()),
        );
        let mut btn_ui = ui.new_child(UiBuilder::new().max_rect(btn_rect).layout(Layout::right_to_left(Align::Center)));
        if !hot {
            let v = btn_ui.visuals_mut();
            for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active] {
                w.fg_stroke.color = egui::Color32::TRANSPARENT;
                w.weak_bg_fill = egui::Color32::TRANSPARENT;
                w.bg_fill = egui::Color32::TRANSPARENT;
                w.bg_stroke.color = egui::Color32::TRANSPARENT;
            }
        }
        // Right to left: delete, duplicate, edit.
        if icon_only_button(&mut btn_ui, Icon::Trash, ICON_SMALL, t("sidebar.delete_tip")).clicked() {
            action = Some(SidebarAction::Delete(p.id.clone()));
        }
        if icon_only_button(&mut btn_ui, WIcon::Copy, ICON_SMALL, t("sidebar.duplicate_tip")).clicked() {
            action = Some(SidebarAction::Duplicate(p.id.clone()));
        }
        if icon_only_button(&mut btn_ui, Icon::Pencil, ICON_SMALL, t("sidebar.edit_tip")).clicked() {
            action = Some(SidebarAction::Edit(p.id.clone()));
        }
    }
    action
}
