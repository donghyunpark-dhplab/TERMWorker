//! Terminal widget: an alacritty_terminal grid drawn with the egui painter.
//!
//! API CONTRACT (T2): the app (everything outside `src/term/`) uses only the items below.
//! Signatures change only with the main session's OK; bodies are free to change.
//!
//! Modules: `screen` (grid, parser, notices, paste), `render` (cells, glyph baseline, cursor,
//! preedit), `boxdraw` (box and block characters as shapes), `input` (keys, IME, mouse reports),
//! `selection` (pointer), `search` (find), `colors` (theme).
//!
//! The view does no repaint scheduling of its own for incoming text: the app calls
//! `ctx.request_repaint()` after `feed`/`notice`. While the view has focus it asks for a repaint
//! only to blink the cursor, and stops blinking 30 s after the last activity.

// Skeleton: the app does not call every item yet.
#![allow(dead_code)]

mod boxdraw;
mod colors;
mod input;
mod render;
mod screen;
mod search;
mod selection;

use std::time::{Duration, Instant};

use eframe::egui::{self, Rect, Sense};
use tw_core::session_state::Span;

use self::colors::Theme;

/// Space above the first row (points), so glyph ink that reaches above the row is not clipped.
const TOP_INSET: f32 = 2.0;
use self::input::InputState;
use self::search::Find;
use self::selection::PointerState;

const BLINK: Duration = Duration::from_millis(530);
const BLINK_FOR: Duration = Duration::from_secs(30);

/// Display options of one terminal view.
#[derive(Clone, Debug, PartialEq)]
pub struct TermOptions {
    /// Font size in points.
    pub font_size: f32,
    /// Scrollback lines kept (0.3.2: 20,000).
    pub scrollback: usize,
    /// Treat a bare LF as CR+LF when displaying (0.3.2 "Treat LF as CR+LF").
    pub convert_eol: bool,
}

impl Default for TermOptions {
    fn default() -> Self {
        Self { font_size: 14.0, scrollback: 20_000, convert_eol: false }
    }
}

/// What one frame of [`TermView::show`] produced.
pub struct TermOutput {
    pub response: eframe::egui::Response,
    /// Bytes typed, pasted or IME-committed by the user, to send to the session.
    pub send: Vec<u8>,
    /// New grid size (cols, rows) when the view was resized; the app resizes the session.
    pub resized: Option<(u16, u16)>,
    /// Right click at this screen position: the app copies the selection or pastes.
    pub context_menu: Option<eframe::egui::Pos2>,
}

/// One terminal screen with scrollback, selection and search.
pub struct TermView {
    opts: TermOptions,
    screen: screen::Screen,
    theme: Theme,
    input: InputState,
    pointer: PointerState,
    find: Option<Find>,
    reported_size: Option<(u16, u16)>,
    last_activity: Instant,
}

impl TermView {
    pub fn new(opts: TermOptions) -> Self {
        Self {
            screen: screen::Screen::new(opts.scrollback, opts.convert_eol),
            opts,
            theme: Theme::dark(),
            input: InputState::default(),
            pointer: PointerState::default(),
            find: None,
            reported_size: None,
            last_activity: Instant::now(),
        }
    }

    /// Decoded text from the session (ANSI sequences inline).
    pub fn feed(&mut self, text: &str) {
        self.screen.feed(text);
    }

    /// A local notice line (Connected, Reconnecting..., transfer summary) written into the screen;
    /// tones become colours.
    pub fn notice(&mut self, spans: &[Span]) {
        self.screen.notice(spans);
    }

    pub fn options(&self) -> &TermOptions {
        &self.opts
    }

    pub fn set_options(&mut self, opts: TermOptions) {
        if opts.scrollback != self.opts.scrollback {
            self.screen.set_scrollback(opts.scrollback);
        }
        self.screen.set_convert_eol(opts.convert_eol);
        self.opts = opts;
    }

    pub fn clear_scrollback(&mut self) {
        self.screen.clear_scrollback();
        if let Some(f) = self.find.as_mut() {
            f.current = None;
        }
    }

    /// Current grid size (cols, rows).
    pub fn size(&self) -> (u16, u16) {
        self.screen.size()
    }

    /// Window title set by the remote side (OSC 0/2), if any.
    pub fn title(&self) -> Option<&str> {
        self.screen.title()
    }

    /// Selected text, if any.
    pub fn selection_text(&self) -> Option<String> {
        self.screen.selection_text()
    }

    pub fn clear_selection(&mut self) {
        self.screen.clear_selection();
    }

    pub fn select_all(&mut self) {
        self.screen.select_all();
    }

    /// Bytes to send for a paste (bracketed when the remote enabled bracketed paste mode).
    pub fn paste_bytes(&self, text: &str) -> Vec<u8> {
        self.screen.paste_bytes(text)
    }

    /// Find the next (or previous) match from the current one and scroll to it.
    /// Returns false when there is no match.
    pub fn find(&mut self, query: &str, case_sensitive: bool, backwards: bool) -> bool {
        if query.is_empty() {
            self.find = None;
            return false;
        }
        let generation = self.screen.generation;
        let find = self.find.get_or_insert_with(Find::default);
        search::step(self.screen.term_mut(), find, generation, query, case_sensitive, backwards)
    }

    pub fn clear_find(&mut self) {
        self.find = None;
    }

    /// Draw the view filling `ui`'s available rect and handle its input.
    /// `input_enabled` false: keys are not turned into bytes (e.g. during a file transfer).
    pub fn show(&mut self, ui: &mut eframe::egui::Ui, input_enabled: bool) -> TermOutput {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        // The grid starts a little below the top edge: Hangul and accented capitals reach about 1 px
        // above the row, which the clip would cut on row 0. The strip is painted in the terminal colour.
        let outer = rect;
        let rect = egui::Rect::from_min_max(rect.min + egui::vec2(0.0, TOP_INSET), rect.max);
        let id = response.id;
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                id,
                egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true },
            )
        });
        // Not while a dialog is open (input off): a field that is about to take the keyboard must keep it.
        if response.clicked() || response.drag_started() || (input_enabled && ui.memory(|m| m.focused().is_none())) {
            response.request_focus();
        }
        let focused = response.has_focus();
        if response.hovered() && !self.screen.mode().intersects(alacritty_terminal::term::TermMode::MOUSE_MODE) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }

        // Opaque even in a disabled `Ui` (a dialog is open): the terminal's own dark background is a surface
        // like a panel fill, and faded it would let the light surface show through under the scrim.
        let mut painter = ui.painter_at(outer);
        painter.set_opacity(1.0);
        painter.rect_filled(outer, 0.0, self.theme.bg);
        let metrics = render::Metrics::new(&painter, self.opts.font_size);
        self.screen.set_cell_px(metrics.cw.round() as u16, metrics.ch.round() as u16);
        let grid = metrics.grid_for(rect.size());
        if grid != self.screen.size() {
            self.screen.resize(grid.0, grid.1);
        }
        let resized = if self.reported_size != Some(grid) {
            self.reported_size = Some(grid);
            Some(grid)
        } else {
            None
        };

        let mut send = Vec::new();
        let mut context_menu = None;
        if focused {
            let events = ui.input(|i| i.events.clone());
            let act = input::process(&events, &mut self.input, &mut self.screen, input_enabled, &mut send);
            if act.typed {
                self.screen.scroll(alacritty_terminal::grid::Scroll::Bottom);
                self.last_activity = Instant::now();
            }
        } else {
            self.input.preedit.clear();
        }
        context_menu = selection::handle(ui, &response, rect, &metrics, &mut self.screen, &mut self.pointer, &mut send)
            .or(context_menu);
        send.extend(self.screen.take_replies());

        // Cursor blink: only while there was recent activity, so an idle view never repaints.
        let since = self.last_activity.elapsed();
        let blinking = focused && since < BLINK_FOR;
        let cursor_visible = !blinking || (since.as_millis() / BLINK.as_millis()).is_multiple_of(2);
        if blinking {
            let next = BLINK - Duration::from_millis((since.as_millis() % BLINK.as_millis()) as u64);
            ui.ctx().request_repaint_after(next);
        }
        if !send.is_empty() {
            self.last_activity = Instant::now();
        }

        let matches = match &self.find {
            Some(f) => search::visible_matches(self.screen.term(), f),
            None => Vec::new(),
        };
        let info = render::draw(
            &painter,
            &self.screen,
            &render::DrawParams {
                rect,
                metrics,
                theme: &self.theme,
                focused,
                cursor_visible,
                find: self.find.as_ref(),
                matches: &matches,
                preedit: &self.input.preedit,
            },
        );
        if focused {
            let p = info.ime_pos.unwrap_or(rect.min);
            ui.ctx().output_mut(|o| {
                o.ime = Some(egui::output::IMEOutput {
                    purpose: egui::IMEPurpose::Normal,
                    rect,
                    cursor_rect: Rect::from_min_size(p, egui::vec2(1.0, metrics.ch)),
                    should_interrupt_composition: false,
                });
            });
        }
        TermOutput { response, send, resized, context_menu }
    }
}

#[cfg(test)]
mod tests;
