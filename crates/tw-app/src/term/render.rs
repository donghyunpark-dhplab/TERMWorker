//! Drawing the grid with the egui painter: cell geometry, backgrounds, text runs, glyphs placed on
//! a shared baseline, box and block characters as shapes, cursor, selection, find highlights and
//! the IME preedit.

use alacritty_terminal::grid::Dimensions;
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::vte::ansi::CursorShape;
use eframe::egui::epaint::QuadraticBezierShape;
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{Color32, FontId, Galley, Painter, Pos2, Rect, Stroke, StrokeKind, Vec2};
use unicode_width::UnicodeWidthChar;

use super::boxdraw::{self, Prim};
use super::colors::{blend, Theme};
use super::screen::Screen;
use super::search::{Find, Match};

/// Line height of 0.3.2 (xterm.js `lineHeight`), applied to the font's own row height.
pub const LINE_HEIGHT: f32 = 1.12;

/// Cell geometry for one font size and pixel density.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub font_size: f32,
    pub ppp: f32,
    /// Advance of one cell (points, not rounded: text runs advance by exactly this).
    pub cw: f32,
    /// Height of a row (points, whole pixels).
    pub ch: f32,
    /// Distance from the top of a row to the text baseline (points, whole pixels).
    pub baseline: f32,
}

impl Metrics {
    pub fn new(painter: &Painter, font_size: f32) -> Self {
        let ppp = painter.ctx().pixels_per_point();
        let font = FontId::monospace(font_size);
        let cw = painter.ctx().fonts_mut(|f| f.glyph_width(&font, 'M'));
        let g = painter.layout_no_wrap("M".to_owned(), font, Color32::WHITE);
        let row_h = g.size().y;
        let base = glyph_baseline(&g);
        let ch = (row_h * LINE_HEIGHT * ppp).ceil() / ppp;
        let baseline = (((ch - row_h) / 2.0 + base) * ppp).round() / ppp;
        Self { font_size, ppp, cw: cw.max(1.0), ch: ch.max(1.0), baseline }
    }

    pub fn snap(&self, v: f32) -> f32 {
        (v * self.ppp).round() / self.ppp
    }

    /// Left edge of column `c` (pixel-aligned; shared by the cells on both sides).
    pub fn col_x(&self, origin: f32, c: usize) -> f32 {
        self.snap(origin + c as f32 * self.cw)
    }

    pub fn row_y(&self, origin: f32, r: usize) -> f32 {
        self.snap(origin + r as f32 * self.ch)
    }

    /// Grid size that fits `size`.
    pub fn grid_for(&self, size: Vec2) -> (u16, u16) {
        let cols = ((size.x / self.cw).floor() as i64).clamp(2, 1000) as u16;
        let rows = ((size.y / self.ch).floor() as i64).clamp(1, 500) as u16;
        (cols, rows)
    }
}

/// Baseline of the first glyph of a laid-out galley, from the galley's top (points).
pub fn glyph_baseline(g: &Galley) -> f32 {
    g.rows.first().and_then(|r| r.glyphs.first().map(|gl| r.pos.y + gl.pos.y)).unwrap_or(0.0)
}

/// What the view needs to know after a draw.
pub struct DrawInfo {
    /// Where the IME candidate window should go (left edge after the preedit, top of the row).
    pub ime_pos: Option<Pos2>,
}

pub struct DrawParams<'a> {
    pub rect: Rect,
    pub metrics: Metrics,
    pub theme: &'a Theme,
    pub focused: bool,
    pub cursor_visible: bool,
    pub find: Option<&'a Find>,
    pub matches: &'a [Match],
    pub preedit: &'a str,
}

fn text_galley(painter: &Painter, text: String, font: &FontId, color: Color32, italic: bool) -> std::sync::Arc<Galley> {
    let mut job = LayoutJob::default();
    job.append(&text, 0.0, TextFormat { font_id: font.clone(), color, italics: italic, ..Default::default() });
    painter.layout_job(job)
}

/// Draws `g` so that its baseline sits at `baseline_y` and its left edge at `x`.
fn put(painter: &Painter, g: std::sync::Arc<Galley>, x: f32, baseline_y: f32, color: Color32, bold: bool, ppp: f32) {
    let y = baseline_y - glyph_baseline(&g);
    if bold {
        painter.galley(Pos2::new(x + 0.5 / ppp, y), g.clone(), color);
    }
    painter.galley(Pos2::new(x, y), g, color);
}

fn paint_prims(painter: &Painter, prims: &[Prim], fg: Color32, bg: Color32) {
    for p in prims {
        match p {
            Prim::Rect(r, share) => {
                let c = if *share >= 1.0 { fg } else { blend(bg, fg, *share) };
                painter.rect_filled(*r, 0.0, c);
            }
            Prim::Line(pts, w) => {
                painter.line_segment(*pts, Stroke::new(*w, fg));
            }
            Prim::Arc(pts, w) => {
                painter.add(QuadraticBezierShape::from_points_stroke(
                    *pts,
                    false,
                    Color32::TRANSPARENT,
                    Stroke::new(*w, fg),
                ));
            }
        }
    }
}

struct Run {
    col: usize,
    cols: usize,
    fg: Color32,
    bold: bool,
    italic: bool,
    text: String,
}

fn in_run(c: char) -> bool {
    c.is_ascii_graphic()
}

pub fn draw(painter: &Painter, screen: &Screen, p: &DrawParams) -> DrawInfo {
    let m = p.metrics;
    let theme = p.theme;
    let term = screen.term();
    let origin = p.rect.min;
    let font = FontId::monospace(m.font_size);
    let rows = term.screen_lines();
    let cols = term.columns();
    let content = term.renderable_content();
    let off = content.display_offset as i32;
    let sel = content.selection;
    let cursor = content.cursor;
    let overrides = content.colors;
    painter.rect_filled(p.rect, 0.0, theme.bg);

    let sel_bg = if p.focused { theme.selection } else { theme.selection_inactive };
    let cur_row = cursor.point.line.0 + off;
    let cursor_on_screen = cur_row >= 0 && (cur_row as usize) < rows;
    let block_cursor = cursor_on_screen && cursor.shape == CursorShape::Block && p.focused && p.cursor_visible;
    let cur_col = cursor.point.column.0;
    let blank_row_underline = (m.ppp * 1.0).max(1.0) / m.ppp;

    // Backgrounds first (all rows), then foregrounds, so overhanging glyphs are never covered.
    struct Fg {
        row: usize,
        col: usize,
        wide: bool,
        text: String,
        fg: Color32,
        bold: bool,
        italic: bool,
    }
    let mut runs: Vec<(usize, Run)> = Vec::new();
    let mut singles: Vec<Fg> = Vec::new();
    let mut boxes: Vec<(Rect, char, Color32, Color32)> = Vec::new();
    let mut decos: Vec<(usize, usize, Color32, bool)> = Vec::new(); // row, col, colour, strike
    let mut match_cols: Vec<(usize, usize, bool)> = Vec::new();

    for r in 0..rows {
        let line = Line(r as i32 - off);
        let row = &term.grid()[line];
        let y0 = m.row_y(origin.y, r);
        let y1 = m.row_y(origin.y, r + 1);
        match_cols.clear();
        for mt in p.matches {
            if mt.start.line == line {
                let cur = p.find.and_then(|f| f.current) == Some(*mt);
                match_cols.push((mt.start.column.0, mt.end.column.0, cur));
            }
        }
        let mut bg_span: Option<(usize, Color32)> = None; // start col, colour
        let mut cur_run: Option<Run> = None;
        let mut pending_spaces = 0usize;
        let flush_run = |run: &mut Option<Run>, runs: &mut Vec<(usize, Run)>| {
            if let Some(rn) = run.take() {
                runs.push((r, rn));
            }
        };
        for c in 0..=cols {
            // One extra step closes the last background span.
            let cell = if c < cols { Some(&row[Column(c)]) } else { None };
            let mut bg_here = theme.bg;
            if let Some(cell) = cell {
                let fl = cell.flags;
                let bold = fl.contains(Flags::BOLD);
                let mut fg = theme.resolve(cell.fg, overrides, true, bold, fl.contains(Flags::DIM));
                bg_here = theme.resolve(cell.bg, overrides, false, false, false);
                if fl.contains(Flags::INVERSE) {
                    std::mem::swap(&mut fg, &mut bg_here);
                }
                let pt = Point::new(line, Column(c));
                if sel.is_some_and(|s| s.contains(pt)) {
                    bg_here = sel_bg;
                }
                if let Some(&(_, _, curm)) = match_cols.iter().find(|(a, b, _)| c >= *a && c <= *b) {
                    bg_here = if curm { theme.find_current } else { theme.find_match };
                }
                let wide = fl.contains(Flags::WIDE_CHAR);
                let on_cursor_row = block_cursor && r == cur_row as usize;
                if on_cursor_row && c == cur_col {
                    bg_here = theme.cursor;
                    fg = theme.cursor_text;
                }
                // The second half of a wide cursor cell.
                if on_cursor_row && fl.contains(Flags::WIDE_CHAR_SPACER) && c > 0 && c - 1 == cur_col {
                    bg_here = theme.cursor;
                }
                // ---- foreground ----
                if fl.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                    // nothing to draw
                } else {
                    if fl.intersects(Flags::ALL_UNDERLINES) {
                        decos.push((r, c, fg, false));
                    }
                    if fl.contains(Flags::STRIKEOUT) {
                        decos.push((r, c, fg, true));
                    }
                    let ch = cell.c;
                    let blank = ch == ' ' || ch == '\0' || fl.contains(Flags::HIDDEN);
                    if blank {
                        if cur_run.is_some() {
                            pending_spaces += 1;
                        }
                    } else if in_run(ch) {
                        let italic = fl.contains(Flags::ITALIC);
                        let same = cur_run.as_ref().is_some_and(|rn| {
                            rn.fg == fg
                                && rn.bold == bold
                                && rn.italic == italic
                                && rn.col + rn.cols + pending_spaces == c
                        });
                        if same {
                            let rn = cur_run.as_mut().unwrap();
                            for _ in 0..pending_spaces {
                                rn.text.push(' ');
                                rn.cols += 1;
                            }
                            rn.text.push(ch);
                            rn.cols += 1;
                        } else {
                            flush_run(&mut cur_run, &mut runs);
                            cur_run = Some(Run { col: c, cols: 1, fg, bold, italic, text: ch.to_string() });
                        }
                        pending_spaces = 0;
                    } else {
                        flush_run(&mut cur_run, &mut runs);
                        pending_spaces = 0;
                        if boxdraw::handles(ch) {
                            let x0 = m.col_x(origin.x, c);
                            let x1 = m.col_x(origin.x, c + 1);
                            boxes.push((Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1)), ch, fg, bg_here));
                        } else {
                            let mut text = ch.to_string();
                            if let Some(z) = cell.zerowidth() {
                                text.extend(z.iter());
                            }
                            let w = if wide { 2 } else { ch.width().unwrap_or(1).max(1) };
                            singles.push(Fg {
                                row: r,
                                col: c,
                                wide: w >= 2,
                                text,
                                fg,
                                bold,
                                italic: fl.contains(Flags::ITALIC),
                            });
                        }
                    }
                }
            } else {
                flush_run(&mut cur_run, &mut runs);
            }
            // ---- background spans ----
            match bg_span {
                Some((_, col)) if col == bg_here && c < cols => {}
                Some((start, col)) => {
                    if col != theme.bg {
                        let rect = Rect::from_min_max(
                            Pos2::new(m.col_x(origin.x, start), y0),
                            Pos2::new(m.col_x(origin.x, c), y1),
                        );
                        painter.rect_filled(rect, 0.0, col);
                    }
                    bg_span = if c < cols { Some((c, bg_here)) } else { None };
                }
                None => {
                    if c < cols {
                        bg_span = Some((c, bg_here));
                    }
                }
            }
        }
    }

    // ---- foregrounds ----
    for (rect, ch, fg, bg) in boxes {
        if let Some(prims) = boxdraw::prims(ch, rect, m.ppp) {
            paint_prims(painter, &prims, fg, bg);
        }
    }
    for (r, rn) in runs {
        let g = text_galley(painter, rn.text, &font, rn.fg, rn.italic);
        let base = m.row_y(origin.y, r) + m.baseline;
        put(painter, g, origin.x + rn.col as f32 * m.cw, base, rn.fg, rn.bold, m.ppp);
    }
    for s in singles {
        let g = text_galley(painter, s.text, &font, s.fg, s.italic);
        let cell_w = if s.wide { 2.0 * m.cw } else { m.cw };
        let x = origin.x + s.col as f32 * m.cw + (cell_w - g.size().x) * 0.5;
        let base = m.row_y(origin.y, s.row) + m.baseline;
        put(painter, g, x, base, s.fg, s.bold, m.ppp);
    }
    let thick = blank_row_underline;
    for (r, c, color, strike) in decos {
        let top = m.row_y(origin.y, r);
        let y = if strike {
            m.snap(top + m.baseline - m.font_size * 0.3)
        } else {
            m.snap(top + m.baseline + (m.ch - m.baseline).min(m.font_size * 0.12).max(1.0 / m.ppp))
        };
        let x0 = m.col_x(origin.x, c);
        let x1 = m.col_x(origin.x, c + 1);
        painter.rect_filled(Rect::from_min_max(Pos2::new(x0, y), Pos2::new(x1, y + thick)), 0.0, color);
    }

    // ---- cursor and preedit ----
    let mut ime_pos = None;
    if cursor_on_screen && cursor.shape != CursorShape::Hidden {
        let r = cur_row as usize;
        let cx = m.col_x(origin.x, cur_col);
        let cy = m.row_y(origin.y, r);
        let cell_w = m.col_x(origin.x, cur_col + 1) - cx;
        let cell_h = m.row_y(origin.y, r + 1) - cy;
        let wide = term.grid()[Line(cursor.point.line.0)][Column(cur_col)].flags.contains(Flags::WIDE_CHAR);
        let cell_w = if wide { m.col_x(origin.x, cur_col + 2) - cx } else { cell_w };
        let mut x_after = cx;
        if p.focused && !p.preedit.is_empty() {
            let mut x = cx;
            let mut col = cur_col;
            let total: usize = p.preedit.chars().map(|c| c.width().unwrap_or(1)).sum();
            let end = m.col_x(origin.x, cur_col + total);
            painter.rect_filled(
                Rect::from_min_max(Pos2::new(cx, cy), Pos2::new(end, cy + cell_h)),
                0.0,
                theme.preedit_bg,
            );
            for c in p.preedit.chars() {
                let w = c.width().unwrap_or(1).max(1);
                let cw_px = w as f32 * m.cw;
                let g = text_galley(painter, c.to_string(), &font, theme.fg, false);
                let gx = origin.x + col as f32 * m.cw + (cw_px - g.size().x) * 0.5;
                put(painter, g, gx, cy + m.baseline, theme.fg, false, m.ppp);
                col += w;
                x = m.col_x(origin.x, col);
            }
            let uy = cy + cell_h - m.snap(1.0 / m.ppp).max(1.0 / m.ppp);
            painter.rect_filled(Rect::from_min_max(Pos2::new(cx, uy), Pos2::new(x, uy + 1.0 / m.ppp)), 0.0, theme.fg);
            x_after = x;
            if p.cursor_visible {
                painter.rect_filled(
                    Rect::from_min_size(Pos2::new(x_after, cy), Vec2::new(2.0_f32.max(1.0 / m.ppp), cell_h)),
                    0.0,
                    theme.cursor,
                );
            }
        } else if p.focused {
            if p.cursor_visible {
                match cursor.shape {
                    CursorShape::Underline => {
                        let t = (2.0_f32).max(1.0 / m.ppp);
                        painter.rect_filled(
                            Rect::from_min_size(Pos2::new(cx, cy + cell_h - t), Vec2::new(cell_w, t)),
                            0.0,
                            theme.cursor,
                        );
                    }
                    CursorShape::Beam => {
                        painter.rect_filled(
                            Rect::from_min_size(Pos2::new(cx, cy), Vec2::new(2.0_f32.max(1.0 / m.ppp), cell_h)),
                            0.0,
                            theme.cursor,
                        );
                    }
                    CursorShape::HollowBlock => {
                        painter.rect_stroke(
                            Rect::from_min_size(Pos2::new(cx, cy), Vec2::new(cell_w, cell_h)),
                            0.0,
                            Stroke::new(1.0, theme.cursor),
                            StrokeKind::Inside,
                        );
                    }
                    _ => {}
                }
            }
        } else {
            painter.rect_stroke(
                Rect::from_min_size(Pos2::new(cx, cy), Vec2::new(cell_w, cell_h)),
                0.0,
                Stroke::new(1.0, theme.cursor),
                StrokeKind::Inside,
            );
        }
        ime_pos = Some(Pos2::new(x_after, cy));
    }
    DrawInfo { ime_pos }
}
