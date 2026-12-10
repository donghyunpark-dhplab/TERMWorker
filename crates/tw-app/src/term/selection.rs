//! Pointer handling: text selection (drag, double click word, triple click line, Alt block),
//! wheel scrolling and mouse reporting to the remote when it asked for it.

use alacritty_terminal::grid::Scroll;
use alacritty_terminal::index::{Column, Line, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::TermMode;
use eframe::egui::{Event, PointerButton, Pos2, Rect, Response, Ui};

use super::input::mouse_report;
use super::render::Metrics;
use super::screen::Screen;

#[derive(Default)]
pub struct PointerState {
    /// Button code of the press being reported to the remote.
    down: Option<u8>,
    last_cell: Option<(usize, usize)>,
    scroll_acc: f32,
}

/// (column, row, side of the cell) under `p`, clamped to the grid.
pub fn cell_at(p: Pos2, origin: Pos2, m: &Metrics, cols: usize, rows: usize) -> (usize, usize, Side) {
    let x = (p.x - origin.x).max(0.0);
    let y = (p.y - origin.y).max(0.0);
    let col = ((x / m.cw) as usize).min(cols.saturating_sub(1));
    let row = ((y / m.ch) as usize).min(rows.saturating_sub(1));
    let side = if (x / m.cw).fract() < 0.5 { Side::Left } else { Side::Right };
    (col, row, side)
}

/// Handles the pointer for one frame. Mouse reports for the remote go to `out`. Returns the
/// position of a right click that wants the app's context menu.
pub fn handle(
    ui: &Ui,
    resp: &Response,
    rect: Rect,
    m: &Metrics,
    screen: &mut Screen,
    ps: &mut PointerState,
    out: &mut Vec<u8>,
) -> Option<Pos2> {
    let (cols, rows) = {
        let (c, r) = screen.size();
        (c as usize, r as usize)
    };
    let mode = screen.mode();
    let (shift, mods) = ui.input(|i| (i.modifiers.shift, i.modifiers));
    let mouse_mode = mode.intersects(TermMode::MOUSE_MODE) && !shift;
    let origin = rect.min;
    let mut menu = None;

    // ---- wheel ----
    let scroll = ui.input(|i| i.smooth_scroll_delta.y);
    if resp.hovered() && scroll != 0.0 {
        ps.scroll_acc += scroll / m.ch;
        let lines = ps.scroll_acc.trunc() as i32;
        if lines != 0 {
            ps.scroll_acc -= lines as f32;
            if mouse_mode {
                let (c, r, _) = cell_at(resp.hover_pos().unwrap_or(origin), origin, m, cols, rows);
                for _ in 0..lines.abs() {
                    out.extend(mouse_report(mode, if lines > 0 { 64 } else { 65 }, mods, c, r, true));
                }
            } else if mode.contains(TermMode::ALT_SCREEN) && mode.contains(TermMode::ALTERNATE_SCROLL) {
                let k: &[u8] = if lines > 0 { b"\x1b[A" } else { b"\x1b[B" };
                for _ in 0..lines.abs() {
                    out.extend_from_slice(k);
                }
            } else {
                screen.scroll(Scroll::Delta(lines));
            }
        }
    }

    if mouse_mode {
        let events = ui.input(|i| i.events.clone());
        for ev in events {
            match ev {
                Event::PointerButton { pos, button, pressed, modifiers, .. } => {
                    let code = match button {
                        PointerButton::Primary => 0,
                        PointerButton::Middle => 1,
                        PointerButton::Secondary => 2,
                        _ => continue,
                    };
                    let (c, r, _) = cell_at(pos, origin, m, cols, rows);
                    if pressed && rect.contains(pos) && resp.hovered() {
                        ps.down = Some(code);
                        ps.last_cell = Some((c, r));
                        out.extend(mouse_report(mode, code, modifiers, c, r, true));
                    } else if !pressed && ps.down == Some(code) {
                        ps.down = None;
                        out.extend(mouse_report(mode, code, modifiers, c, r, false));
                    }
                }
                Event::PointerMoved(pos) if rect.contains(pos) => {
                    let (c, r, _) = cell_at(pos, origin, m, cols, rows);
                    if ps.last_cell == Some((c, r)) {
                        continue;
                    }
                    ps.last_cell = Some((c, r));
                    let any = mode.contains(TermMode::MOUSE_MOTION);
                    let drag = mode.contains(TermMode::MOUSE_DRAG);
                    if let Some(b) = ps.down {
                        if any || drag {
                            out.extend(mouse_report(mode, b + 32, mods, c, r, true));
                        }
                    } else if any {
                        out.extend(mouse_report(mode, 3 + 32, mods, c, r, true));
                    }
                }
                _ => {}
            }
        }
        return None;
    }
    ps.down = None;

    // ---- selection ----
    if let Some(p) = resp.interact_pointer_pos() {
        let (c, r, side) = cell_at(p, origin, m, cols, rows);
        let off = screen.display_offset() as i32;
        let pt = Point::new(Line(r as i32 - off), Column(c));
        if resp.double_clicked() {
            screen.term_mut().selection = Some(Selection::new(SelectionType::Semantic, pt, side));
        } else if resp.triple_clicked() {
            screen.term_mut().selection = Some(Selection::new(SelectionType::Lines, pt, side));
        } else if resp.drag_started_by(PointerButton::Primary) {
            let ty = if mods.alt { SelectionType::Block } else { SelectionType::Simple };
            screen.term_mut().selection = Some(Selection::new(ty, pt, side));
        } else if resp.dragged_by(PointerButton::Primary) {
            if let Some(sel) = screen.term_mut().selection.as_mut() {
                sel.update(pt, side);
            }
            // Auto-scroll while the pointer is above or below the view.
            if p.y < rect.top() {
                screen.scroll(Scroll::Delta(1));
                ui.ctx().request_repaint();
            } else if p.y > rect.bottom() {
                screen.scroll(Scroll::Delta(-1));
                ui.ctx().request_repaint();
            }
        } else if resp.clicked_by(PointerButton::Primary) {
            screen.clear_selection();
        }
    }
    if resp.secondary_clicked() {
        menu = resp.interact_pointer_pos().or(resp.hover_pos());
    }
    menu
}
