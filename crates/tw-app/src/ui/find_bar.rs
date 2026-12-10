//! The find bar over the top right of the terminal (0.3.2 `FindBar`): incremental search, a case
//! toggle, Enter / Shift+Enter, a tint when nothing matches, Escape closes.

use eframe::egui::{self, Align2, Area, Context, Id, Key, Order, Rect, TextEdit};
use worker_ui::icons::{Icon as WIcon, ICON_SMALL};
use worker_ui::toggle_button::{toggle_button, ToggleButton};
use worker_ui::widgets::{icon_only_button, text_input};

use crate::i18n::t;
use crate::icons::Icon;
use crate::tab::FindBar;
use crate::text;

/// Width of the search field.
pub const FIELD_WIDTH: f32 = 220.0;

/// What the user did in the bar this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FindActions {
    /// The text or the case toggle changed: search again from the current match.
    pub changed: bool,
    pub next: bool,
    pub prev: bool,
    pub close: bool,
}

/// Draws the bar at the top right of `area` (the terminal's rectangle).
pub fn show(ctx: &Context, area: Rect, bar: &mut FindBar) -> FindActions {
    let mut out = FindActions::default();
    Area::new(Id::unique("find-bar"))
        .order(Order::Foreground)
        .pivot(Align2::RIGHT_TOP)
        .fixed_pos(area.right_top() + egui::vec2(-14.0, 8.0))
        .show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(worker_ui::icons::icon_text(Icon::Search, ICON_SMALL));
                    let field_id = Id::unique("find-field");
                    let resp = ui
                        .allocate_ui(egui::vec2(FIELD_WIDTH, ui.spacing().interact_size.y), |ui| {
                            ui.push_id(field_id, |ui| text_input(ui, &mut bar.query, t("find.hint"), bar.not_found))
                                .inner
                        })
                        .inner;
                    if bar.not_found {
                        resp.clone().on_hover_text(t("find.not_found"));
                    }
                    if bar.focus {
                        bar.focus = false;
                        resp.request_focus();
                        select_all(ui.ctx(), resp.id, &bar.query);
                    }
                    if resp.changed() {
                        out.changed = true;
                    }
                    let (enter, shift, esc) =
                        ui.input(|i| (i.key_pressed(Key::Enter), i.modifiers.shift, i.key_pressed(Key::Escape)));
                    if resp.lost_focus() && enter {
                        if shift {
                            out.prev = true;
                        } else {
                            out.next = true;
                        }
                        resp.request_focus();
                    }
                    // egui takes the focus away on Escape before this runs: a field that just lost it counts too.
                    if (resp.has_focus() || resp.lost_focus()) && esc {
                        out.close = true;
                    }
                    if toggle_button(ui, ToggleButton::new(bar.case_sensitive, text::MATCH_CASE, t("find.case_tip")))
                        .clicked()
                    {
                        bar.case_sensitive = !bar.case_sensitive;
                        out.changed = true;
                    }
                    if icon_only_button(ui, Icon::ChevronUp, ICON_SMALL, t("find.prev_tip")).clicked() {
                        out.prev = true;
                    }
                    if icon_only_button(ui, WIcon::ChevronDown, ICON_SMALL, t("find.next_tip")).clicked() {
                        out.next = true;
                    }
                    if icon_only_button(ui, WIcon::X, ICON_SMALL, t("find.close_tip")).clicked() {
                        out.close = true;
                    }
                });
            });
        });
    out
}

/// Selects the whole text of the field (the bar opens with the selection pre-filled, ready to be replaced).
fn select_all(ctx: &Context, id: Id, text: &str) {
    let mut state = TextEdit::load_state(ctx, id).unwrap_or_default();
    let end = text.chars().count();
    state.cursor.set_char_range(Some(egui::text::CCursorRange::two(
        egui::text::CCursor::new(0),
        egui::text::CCursor::new(end),
    )));
    state.store(ctx, id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escape_in_the_field_closes_the_bar() {
        let ctx = crate::testkit::ctx();
        let mut bar = FindBar { query: "abc".into(), focus: true, ..FindBar::default() };
        let area = Rect::from_min_size(egui::pos2(300.0, 40.0), egui::vec2(800.0, 500.0));
        let size = egui::vec2(1200.0, 760.0);
        let frame = |events: Vec<egui::Event>, bar: &mut FindBar| {
            let mut close = false;
            crate::testkit::frame(&ctx, size, events, |_ui| {
                close = show(&ctx, area, bar).close;
            });
            close
        };
        for _ in 0..3 {
            assert!(!frame(Vec::new(), &mut bar));
        }
        let mut closed = false;
        for events in crate::testkit::key(Key::Escape, egui::Modifiers::NONE) {
            closed |= frame(events, &mut bar);
        }
        assert!(closed, "Escape closes the find bar");
    }

    #[test]
    fn nothing_happens_without_input() {
        let ctx = Context::default();
        crate::icons::install_fonts(&ctx);
        crate::theme::apply(&ctx);
        let mut bar = FindBar { query: "abc".into(), ..FindBar::default() };
        let mut out = FindActions::default();
        let area = Rect::from_min_size(egui::pos2(300.0, 40.0), egui::vec2(800.0, 500.0));
        worker_ui::test_support::run_frame(&ctx, |_ui| {
            out = show(&ctx, area, &mut bar);
        });
        assert_eq!(out, FindActions::default());
    }
}
