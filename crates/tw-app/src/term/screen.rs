//! The grid side of a terminal view: an alacritty `Term` plus the VT parser, and everything that
//! reads or changes it without a UI (feed, notices, title, selection text, paste, scrollback).

use std::sync::Arc;

use alacritty_terminal::event::{Event, EventListener, WindowSize};
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Point, Side};
use alacritty_terminal::selection::{Selection, SelectionType};
use alacritty_terminal::term::{Config, Osc52, Term, TermMode};
use alacritty_terminal::vte::ansi::Processor;
use parking_lot::Mutex;
use tw_core::session_state::{Span, Tone};

use super::colors::{to_rgb, Theme};

/// What the emulator asked for while parsing; drained by [`Screen`] after each write.
#[derive(Default)]
struct Pending {
    /// Replies for the remote (cursor position report, device attributes, ...).
    replies: Vec<u8>,
    title: Option<Option<String>>,
    bell: bool,
}

#[derive(Clone)]
pub struct Listener {
    pending: Arc<Mutex<Pending>>,
    /// (cols, rows, cell w, cell h) for the text area size reports.
    size: Arc<Mutex<(u16, u16, u16, u16)>>,
    theme: Arc<Mutex<Theme>>,
}

impl Listener {
    fn reply(&self, s: &str) {
        self.pending.lock().replies.extend_from_slice(s.as_bytes());
    }
}

impl EventListener for Listener {
    fn send_event(&self, event: Event) {
        match event {
            Event::PtyWrite(s) => self.reply(&s),
            Event::Title(t) => self.pending.lock().title = Some(Some(t)),
            Event::ResetTitle => self.pending.lock().title = Some(None),
            Event::Bell => self.pending.lock().bell = true,
            Event::TextAreaSizeRequest(f) => {
                let (c, r, w, h) = *self.size.lock();
                self.reply(&f(WindowSize { num_lines: r, num_cols: c, cell_width: w, cell_height: h }));
            }
            Event::ColorRequest(i, f) => {
                let t = self.theme.lock();
                let c = match i {
                    256 => t.fg,
                    257 => t.bg,
                    258 => t.cursor,
                    i if i < 256 => t.indexed(i as u8),
                    _ => t.fg,
                };
                self.reply(&f(to_rgb(c)));
            }
            // OSC 52 clipboard access from the remote side is off (config), nothing else needs us.
            _ => {}
        }
    }
}

struct Dims {
    cols: usize,
    rows: usize,
}

impl Dimensions for Dims {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

fn config(scrollback: usize) -> Config {
    Config { scrolling_history: scrollback, osc52: Osc52::Disabled, ..Config::default() }
}

/// SGR prefix of a notice span (the 0.3.2 colours).
fn tone_sgr(t: Tone) -> &'static str {
    match t {
        Tone::Plain => "\x1b[0m",
        Tone::Dim => "\x1b[0;38;5;244m",
        Tone::Ok => "\x1b[0;32m",
        Tone::Warn => "\x1b[0;33m",
        Tone::Error => "\x1b[0;31m",
    }
}

pub struct Screen {
    term: Term<Listener>,
    parser: Processor,
    pending: Arc<Mutex<Pending>>,
    size_info: Arc<Mutex<(u16, u16, u16, u16)>>,
    theme_shared: Arc<Mutex<Theme>>,
    convert_eol: bool,
    /// The last char written was CR (for LF -> CR LF across chunk borders).
    last_cr: bool,
    title: Option<String>,
    /// Replies for the remote, taken by the view into `TermOutput.send`.
    replies: Vec<u8>,
    /// Bumped by every write, so caches can tell the grid changed.
    pub generation: u64,
}

impl Screen {
    pub fn new(scrollback: usize, convert_eol: bool) -> Self {
        let pending = Arc::new(Mutex::new(Pending::default()));
        let size_info = Arc::new(Mutex::new((80, 24, 8, 16)));
        let theme_shared = Arc::new(Mutex::new(Theme::dark()));
        let listener = Listener { pending: pending.clone(), size: size_info.clone(), theme: theme_shared.clone() };
        let term = Term::new(config(scrollback), &Dims { cols: 80, rows: 24 }, listener);
        Self {
            term,
            parser: Processor::new(),
            pending,
            size_info,
            theme_shared,
            convert_eol,
            last_cr: false,
            title: None,
            replies: Vec::new(),
            generation: 0,
        }
    }

    pub fn term(&self) -> &Term<Listener> {
        &self.term
    }

    pub fn term_mut(&mut self) -> &mut Term<Listener> {
        &mut self.term
    }

    pub fn set_scrollback(&mut self, n: usize) {
        self.term.set_options(config(n));
    }

    pub fn set_convert_eol(&mut self, on: bool) {
        self.convert_eol = on;
    }

    pub fn set_cell_px(&mut self, w: u16, h: u16) {
        let mut s = self.size_info.lock();
        s.2 = w;
        s.3 = h;
    }

    pub fn size(&self) -> (u16, u16) {
        (self.term.columns() as u16, self.term.screen_lines() as u16)
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        let (cols, rows) = (cols.max(2), rows.max(1));
        self.term.resize(Dims { cols: cols as usize, rows: rows as usize });
        let mut s = self.size_info.lock();
        s.0 = cols;
        s.1 = rows;
        drop(s);
        self.generation += 1;
    }

    pub fn mode(&self) -> TermMode {
        *self.term.mode()
    }

    pub fn title(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// Decoded text from the session.
    pub fn feed(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        if self.convert_eol {
            let mut out = String::with_capacity(text.len() + 16);
            for ch in text.chars() {
                if ch == '\n' && !self.last_cr {
                    out.push('\r');
                }
                self.last_cr = ch == '\r';
                out.push(ch);
            }
            self.write(out.as_bytes());
        } else {
            self.last_cr = text.ends_with('\r');
            self.write(text.as_bytes());
        }
    }

    fn write(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
        self.generation += 1;
        self.drain_events();
    }

    fn drain_events(&mut self) {
        let mut p = self.pending.lock();
        if !p.replies.is_empty() {
            self.replies.append(&mut p.replies);
        }
        if let Some(t) = p.title.take() {
            self.title = t.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
        }
        p.bell = false;
    }

    /// Replies the emulator wants sent to the remote since the last call.
    pub fn take_replies(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.replies)
    }

    /// A local notice line: starts on a fresh line, spans coloured by tone, ends with a newline.
    pub fn notice(&mut self, spans: &[Span]) {
        let mut s = String::new();
        if self.term.grid().cursor.point.column.0 != 0 {
            s.push_str("\r\n");
        }
        for sp in spans {
            s.push_str(tone_sgr(sp.tone));
            let mut prev_cr = false;
            for ch in sp.text.chars() {
                if ch == '\n' && !prev_cr {
                    s.push('\r');
                }
                prev_cr = ch == '\r';
                s.push(ch);
            }
        }
        s.push_str("\x1b[0m\r\n");
        self.write(s.as_bytes());
        self.last_cr = true;
    }

    pub fn selection_text(&self) -> Option<String> {
        self.term.selection_to_string().filter(|t| !t.is_empty())
    }

    pub fn clear_selection(&mut self) {
        self.term.selection = None;
    }

    pub fn has_selection(&self) -> bool {
        self.term.selection.is_some()
    }

    pub fn select_all(&mut self) {
        let start = Point::new(self.term.topmost_line(), Column(0));
        let end = Point::new(self.term.bottommost_line(), self.term.last_column());
        let mut sel = Selection::new(SelectionType::Simple, start, Side::Left);
        sel.update(end, Side::Right);
        self.term.selection = Some(sel);
    }

    pub fn clear_scrollback(&mut self) {
        self.term.grid_mut().clear_history();
        self.term.scroll_display(Scroll::Bottom);
        self.term.selection = None;
        self.generation += 1;
    }

    pub fn scroll(&mut self, s: Scroll) {
        self.term.scroll_display(s);
    }

    pub fn display_offset(&self) -> usize {
        self.term.grid().display_offset()
    }

    /// Bytes for a paste: line breaks become CR (what Enter sends), wrapped in the bracketed paste
    /// markers when the remote enabled that mode. Control bytes that could end the paste early are dropped.
    pub fn paste_bytes(&self, text: &str) -> Vec<u8> {
        let bracketed = self.term.mode().contains(TermMode::BRACKETED_PASTE);
        let mut t = text.replace("\r\n", "\r").replace('\n', "\r");
        if bracketed {
            t = t.replace('\x1b', "");
        }
        let mut out = Vec::with_capacity(t.len() + 12);
        if bracketed {
            out.extend_from_slice(b"\x1b[200~");
        }
        out.extend_from_slice(t.as_bytes());
        if bracketed {
            out.extend_from_slice(b"\x1b[201~");
        }
        out
    }

    /// Plain text of the visible screen rows, for tests and diagnostics.
    #[cfg(test)]
    pub fn screen_text(&self) -> Vec<String> {
        use alacritty_terminal::index::Line;
        (0..self.term.screen_lines())
            .map(|r| {
                let row = &self.term.grid()[Line(r as i32)];
                let s: String = (0..self.term.columns())
                    .filter(|c| {
                        !row[Column(*c)].flags.contains(alacritty_terminal::term::cell::Flags::WIDE_CHAR_SPACER)
                    })
                    .map(|c| match row[Column(c)].c {
                        '\0' => ' ',
                        c => c,
                    })
                    .collect();
                s.trim_end().to_string()
            })
            .collect()
    }
}
