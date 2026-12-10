//! Tests of the whole view: bytes in, grid/selection/search out, and what a frame draws.

use eframe::egui::{self, epaint::Shape, Color32, Context, Event, ImeEvent, Pos2, Rect};
use tw_core::session_state::{Span, Tone};

use super::*;

fn view() -> TermView {
    TermView::new(TermOptions { scrollback: 1000, ..TermOptions::default() })
}

fn spans(t: Tone, s: &str) -> Vec<Span> {
    vec![Span { tone: t, text: s.to_owned() }]
}

fn text(v: &TermView) -> Vec<String> {
    v.screen.screen_text()
}

// ---- grid ---------------------------------------------------------------------------------------

#[test]
fn feed_writes_text_and_colours_into_the_grid() {
    let mut v = view();
    v.feed("hello\r\nworld \x1b[31mred\x1b[0m");
    let t = text(&v);
    assert_eq!(t[0], "hello");
    assert_eq!(t[1], "world red");
}

#[test]
fn lone_lf_only_moves_down_unless_convert_eol() {
    let mut v = view();
    v.feed("ab\ncd");
    assert_eq!(&text(&v)[..2], ["ab", "  cd"]);
    let mut v = TermView::new(TermOptions { convert_eol: true, ..TermOptions::default() });
    v.feed("ab\ncd\r\nef\r");
    v.feed("\ngh");
    assert_eq!(&text(&v)[..4], ["ab", "cd", "ef", "gh"]);
}

#[test]
fn title_from_osc_0_and_2() {
    let mut v = view();
    assert_eq!(v.title(), None);
    v.feed("\x1b]0;first\x07");
    assert_eq!(v.title(), Some("first"));
    v.feed("\x1b]2;second\x1b\\");
    assert_eq!(v.title(), Some("second"));
}

#[test]
fn notice_starts_on_a_fresh_line_and_is_coloured() {
    let mut v = view();
    v.feed("login: ");
    v.notice(&spans(Tone::Ok, "Connected"));
    v.notice(&spans(Tone::Error, "Lost"));
    let t = text(&v);
    assert_eq!(&t[..3], ["login:", "Connected", "Lost"]);
    use alacritty_terminal::index::{Column, Line};
    use alacritty_terminal::vte::ansi::{Color, NamedColor};
    let g = v.screen.term().grid();
    assert_eq!(g[Line(1)][Column(0)].fg, Color::Named(NamedColor::Green));
    assert_eq!(g[Line(2)][Column(0)].fg, Color::Named(NamedColor::Red));
    // The cursor is back at the start of a line, so the next notice does not add a blank line.
    v.notice(&spans(Tone::Dim, "x"));
    assert_eq!(text(&v)[3], "x");
}

#[test]
fn paste_is_bracketed_only_when_the_remote_asked() {
    let mut v = view();
    assert_eq!(v.paste_bytes("a\nb"), b"a\rb");
    v.feed("\x1b[?2004h");
    assert_eq!(v.paste_bytes("a\r\nb"), b"\x1b[200~a\rb\x1b[201~");
    v.feed("\x1b[?2004l");
    assert_eq!(v.paste_bytes("x"), b"x");
}

#[test]
fn device_reports_become_bytes_for_the_remote() {
    let mut v = view();
    v.feed("ab\x1b[6n");
    assert_eq!(v.screen.take_replies(), b"\x1b[1;3R");
}

#[test]
fn selection_text_and_select_all() {
    let mut v = view();
    v.feed("one\r\ntwo\r\nthree");
    assert_eq!(v.selection_text(), None);
    v.select_all();
    let t = v.selection_text().unwrap();
    assert!(t.starts_with("one\ntwo\nthree"), "{t:?}");
}

#[test]
fn scrollback_is_kept_and_cleared() {
    let mut v = view();
    for i in 0..100 {
        v.feed(&format!("line {i}\r\n"));
    }
    use alacritty_terminal::grid::Dimensions;
    assert!(v.screen.term().history_size() >= 70);
    v.clear_scrollback();
    assert_eq!(v.screen.term().history_size(), 0);
    assert_eq!(v.screen.display_offset(), 0);
}

#[test]
fn scrollback_limit_follows_the_options() {
    use alacritty_terminal::grid::Dimensions;
    let mut v = TermView::new(TermOptions { scrollback: 50, ..TermOptions::default() });
    for i in 0..500 {
        v.feed(&format!("{i}\r\n"));
    }
    assert!(v.screen.term().history_size() <= 50);
    assert_eq!(TermOptions::default().scrollback, 20_000);
}

#[test]
fn wide_characters_take_two_cells_and_the_cursor_follows() {
    let mut v = view();
    v.feed("a\u{d55c}\u{ae00}b");
    assert_eq!(text(&v)[0], "a\u{d55c}\u{ae00}b");
    assert_eq!(v.screen.term().grid().cursor.point.column.0, 1 + 2 + 2 + 1);
}

// ---- find ---------------------------------------------------------------------------------------

#[test]
fn find_steps_through_matches_wraps_and_scrolls() {
    let mut v = view();
    for i in 0..120 {
        v.feed(&format!("row {i} Needle\r\n"));
    }
    assert!(v.find("needle", false, false));
    let first = v.find.as_ref().unwrap().current.unwrap();
    assert!(v.find("needle", false, false));
    let second = v.find.as_ref().unwrap().current.unwrap();
    assert!(second.start.line > first.start.line);
    assert!(v.find("needle", false, true));
    assert_eq!(v.find.as_ref().unwrap().current.unwrap(), first);
    // Backwards from the first goes into the scrollback; from the oldest it wraps to the newest.
    assert!(v.find("needle", false, true));
    assert!(v.find.as_ref().unwrap().current.unwrap().start.line < first.start.line);
    for _ in 0..200 {
        v.find("needle", false, true);
    }
    let newest = v.find.as_ref().unwrap().current.unwrap();
    assert!(newest.start.line.0 >= first.start.line.0 || newest.start.line.0 < 0);
    // The match is on screen.
    let m = v.find.as_ref().unwrap().current.unwrap();
    let off = v.screen.display_offset() as i32;
    assert!(m.start.line.0 + off >= 0 && m.start.line.0 + off < v.size().1 as i32);
}

#[test]
fn find_case_toggle_and_no_match() {
    let mut v = view();
    v.feed("Alpha alpha");
    assert!(v.find("ALPHA", false, false));
    assert!(!v.find("ALPHA", true, false));
    assert!(v.find("alpha", true, false));
    assert_eq!(v.find.as_ref().unwrap().current.unwrap().start.column.0, 6);
    assert!(!v.find("zzz", false, false));
    v.clear_find();
    assert!(v.find.is_none());
}

#[test]
fn find_matches_hangul_and_wide_columns() {
    let mut v = view();
    v.feed("x\u{d55c}\u{ae00}y");
    assert!(v.find("\u{ae00}y", false, false));
    let m = v.find.as_ref().unwrap().current.unwrap();
    assert_eq!((m.start.column.0, m.end.column.0), (3, 5));
}

// ---- frames -------------------------------------------------------------------------------------

fn ctx() -> Context {
    let ctx = Context::default();
    worker_ui::fonts::install(&ctx, None);
    ctx
}

fn frame(ctx: &Context, v: &mut TermView, events: Vec<Event>, enabled: bool) -> (egui::FullOutput, TermOutput) {
    let raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(800.0, 400.0))),
        events,
        focused: true,
        ..Default::default()
    };
    let mut res = None;
    let mut out = ctx.run_ui(raw, |ui| {
        res = Some(v.show(ui, enabled));
    });
    out.textures_delta.clear();
    (out, res.unwrap())
}

fn flatten<'a>(s: &'a Shape, out: &mut Vec<&'a Shape>) {
    match s {
        Shape::Vec(v) => v.iter().for_each(|s| flatten(s, out)),
        s => out.push(s),
    }
}

fn shapes(out: &egui::FullOutput) -> Vec<Shape> {
    let mut all = Vec::new();
    for cs in &out.shapes {
        let mut v = Vec::new();
        flatten(&cs.shape, &mut v);
        all.extend(v.into_iter().cloned());
    }
    all
}

fn warm(ctx: &Context, v: &mut TermView) -> egui::FullOutput {
    let mut last = frame(ctx, v, vec![], true).0;
    for _ in 0..2 {
        last = frame(ctx, v, vec![], true).0;
    }
    last
}

#[test]
fn first_frame_reports_the_grid_size_and_later_ones_do_not() {
    let ctx = ctx();
    let mut v = view();
    let (_, o) = frame(&ctx, &mut v, vec![], true);
    let (c, r) = o.resized.expect("size reported");
    assert!(c > 40 && r > 10, "{c}x{r}");
    assert_eq!(v.size(), (c, r));
    let (_, o) = frame(&ctx, &mut v, vec![], true);
    assert!(o.resized.is_none());
}

#[test]
fn box_characters_are_drawn_as_rects_not_text() {
    let ctx = ctx();
    let mut v = view();
    v.feed("\u{250C}\u{2500}\u{2500}\u{2510}\r\n\u{2502}  \u{2502}\r\n\u{2514}\u{2500}\u{2500}\u{2518}\r\n\u{2588}\u{2584}");
    let out = warm(&ctx, &mut v);
    let all = shapes(&out);
    let texts: String = all
        .iter()
        .filter_map(|s| if let Shape::Text(t) = s { Some(t.galley.text().to_owned()) } else { None })
        .collect();
    assert!(!texts.chars().any(|c| ('\u{2500}'..='\u{259F}').contains(&c)), "{texts:?}");
    let fg = v.theme.fg;
    let rects = all.iter().filter(|s| matches!(s, Shape::Rect(r) if r.fill == fg)).count();
    assert!(rects >= 12, "{rects}");
}

#[test]
fn stacked_block_characters_leave_no_gap() {
    let ctx = ctx();
    let mut v = view();
    v.feed("\u{2588}\r\n\u{2588}\r\n\u{2588}");
    let all = shapes(&warm(&ctx, &mut v));
    let fg = v.theme.fg;
    let mut r: Vec<Rect> = all
        .iter()
        .filter_map(|s| if let Shape::Rect(r) = s { (r.fill == fg).then_some(r.rect) } else { None })
        .collect();
    r.sort_by(|a, b| a.min.y.total_cmp(&b.min.y));
    assert_eq!(r.len(), 3);
    assert_eq!(r[0].max.y, r[1].min.y);
    assert_eq!(r[1].max.y, r[2].min.y);
}

#[test]
fn latin_runs_are_single_galleys_and_text_is_drawn() {
    let ctx = ctx();
    let mut v = view();
    v.feed("hello world");
    let all = shapes(&warm(&ctx, &mut v));
    let texts: Vec<String> = all
        .iter()
        .filter_map(|s| if let Shape::Text(t) = s { Some(t.galley.text().to_owned()) } else { None })
        .collect();
    assert!(texts.iter().any(|t| t == "hello world"), "{texts:?}");
}

#[test]
fn block_cursor_is_a_filled_cell_at_the_cursor_and_follows_wide_chars() {
    let ctx = ctx();
    let mut v = view();
    v.feed("a\u{d55c}");
    let all = shapes(&warm(&ctx, &mut v));
    let m = {
        let mut m = None;
        let mut o = ctx.run_ui(egui::RawInput::default(), |ui| m = Some(render::Metrics::new(ui.painter(), 14.0)));
        o.textures_delta.clear();
        m.unwrap()
    };
    let cur = v.theme.cursor;
    let r = all
        .iter()
        .find_map(|s| if let Shape::Rect(r) = s { (r.fill == cur).then_some(r.rect) } else { None })
        .expect("cursor drawn");
    // After 'a' (1 cell) and a wide char (2 cells): column 3.
    let expect_x = m.col_x(0.0, 3);
    assert!((r.min.x - expect_x).abs() < 1.5, "{} vs {}", r.min.x, expect_x);
    assert!((r.width() - m.cw).abs() < 1.5);
}

#[test]
fn preedit_is_drawn_inline_with_an_underline_and_the_ime_rect_follows() {
    let ctx = ctx();
    let mut v = view();
    v.feed("ab");
    warm(&ctx, &mut v);
    let ev = Event::Ime(ImeEvent::Preedit { text: "\u{d55c}".into(), active_range_chars: None });
    let (out, o) = frame(&ctx, &mut v, vec![ev], true);
    assert!(o.send.is_empty(), "preedit is not sent");
    let all = shapes(&out);
    let bg = v.theme.preedit_bg;
    let pre = all
        .iter()
        .find_map(|s| if let Shape::Rect(r) = s { (r.fill == bg).then_some(r.rect) } else { None })
        .expect("preedit background");
    assert!(pre.width() > 10.0, "two cells wide: {pre:?}");
    let texts: Vec<String> = all
        .iter()
        .filter_map(|s| if let Shape::Text(t) = s { Some(t.galley.text().to_owned()) } else { None })
        .collect();
    assert!(texts.iter().any(|t| t == "\u{d55c}"), "{texts:?}");
    let ime = out.platform_output.ime.expect("ime rect");
    assert!((ime.cursor_rect.min.x - pre.max.x).abs() < 1.5);
    // Commit becomes bytes and clears the preedit.
    let ev = Event::Ime(ImeEvent::Commit("\u{d55c}".into()));
    let (_, o) = frame(&ctx, &mut v, vec![ev], true);
    assert_eq!(o.send, "\u{d55c}".as_bytes());
    assert!(v.input.preedit.is_empty());
}

#[test]
fn typed_keys_become_send_bytes_and_disabled_input_does_not() {
    let ctx = ctx();
    let mut v = view();
    warm(&ctx, &mut v);
    let (_, o) = frame(&ctx, &mut v, vec![Event::Text("ls".into())], true);
    assert_eq!(o.send, b"ls");
    let (_, o) = frame(&ctx, &mut v, vec![Event::Text("ls".into())], false);
    assert!(o.send.is_empty());
}

#[test]
fn find_highlights_are_drawn() {
    let ctx = ctx();
    let mut v = view();
    v.feed("find me find");
    assert!(v.find("find", false, false));
    let all = shapes(&warm(&ctx, &mut v));
    let n = all
        .iter()
        .filter(|s| matches!(s, Shape::Rect(r) if r.fill == v.theme.find_match || r.fill == v.theme.find_current))
        .count();
    assert!(n >= 2, "{n}");
}

// ---- baseline alignment (fix 2) -----------------------------------------------------------------

/// Ink top and bottom (points) of the glyph quads of a text shape.
fn ink(t: &egui::epaint::TextShape) -> (f32, f32) {
    let mut lo = f32::MAX;
    let mut hi = f32::MIN;
    for row in &t.galley.rows {
        for p in &row.visuals.mesh.vertices {
            lo = lo.min(p.pos.y + t.pos.y + row.pos.y);
            hi = hi.max(p.pos.y + t.pos.y + row.pos.y);
        }
    }
    (lo, hi)
}

#[test]
fn hangul_and_latin_share_a_baseline() {
    let ctx = ctx();
    let mut v = view();
    // Same row: Latin 'H' and Hangul; compare the ink bottoms (both sit on the baseline).
    v.feed("HHH \u{ac00}\u{b098}\u{b2e4}");
    let all = shapes(&warm(&ctx, &mut v));
    let mut latin = None;
    let mut hangul = Vec::new();
    for s in &all {
        if let Shape::Text(t) = s {
            let g = t.galley.text();
            if g.starts_with("HHH") {
                latin = Some(ink(t));
            } else if g.chars().next().is_some_and(|c| ('\u{ac00}'..='\u{d7a3}').contains(&c)) {
                hangul.push(ink(t));
            }
        }
    }
    let (_, lb) = latin.expect("latin run");
    println!("latin ink bottom {lb:.2}; hangul ink bottoms {:?}", hangul.iter().map(|h| h.1).collect::<Vec<_>>());
    assert_eq!(hangul.len(), 3);
    for (_, hb) in hangul {
        assert!((hb - lb).abs() <= 3.0, "hangul bottom {hb} vs latin {lb}");
    }
}

#[test]
fn colours_match_the_035_dark_theme() {
    let t = Theme::dark();
    assert_eq!(t.bg, Color32::from_rgb(0x10, 0x12, 0x17));
    assert_eq!(t.fg, Color32::from_rgb(0xd6, 0xdb, 0xe4));
}

/// Fix 2 in numbers: the vertical ink offset of Hangul against Latin when both are laid out at
/// the same top (the spike) and when placed on the shared baseline (the widget).
#[test]
fn baseline_offset_before_and_after() {
    use eframe::egui::{FontId, Painter};
    let ctx = ctx();
    let mut report = Vec::new();
    for size in [12.0f32, 14.0, 16.0, 20.0] {
        let mut res = None;
        let mut o = ctx.run_ui(egui::RawInput::default(), |ui| {
            let p: &Painter = ui.painter();
            let f = FontId::monospace(size);
            let m = render::Metrics::new(p, size);
            let ink_of = |s: &str, top: f32| {
                let g = p.layout_no_wrap(s.to_owned(), f.clone(), Color32::WHITE);
                let y = top; // spike: galley top at the row top
                let b = |g: &egui::Galley| {
                    let mut hi = f32::MIN;
                    let mut lo = f32::MAX;
                    for r in &g.rows {
                        for v in &r.visuals.mesh.vertices {
                            hi = hi.max(v.pos.y + r.pos.y);
                            lo = lo.min(v.pos.y + r.pos.y);
                        }
                    }
                    (lo, hi)
                };
                let (lo, hi) = b(&g);
                let base = render::glyph_baseline(&g);
                (y + lo, y + hi, y, base)
            };
            // Before: both at the row top. After: top = baseline - glyph baseline.
            let h_b = ink_of("H", 0.0);
            let k_b = ink_of("\u{ac00}", 0.0);
            let h_a = ink_of("H", m.baseline - h_b.3);
            let k_a = ink_of("\u{ac00}", m.baseline - k_b.3);
            res = Some((h_b, k_b, h_a, k_a));
        });
        o.textures_delta.clear();
        let (h_b, k_b, h_a, k_a) = res.unwrap();
        report.push(format!(
            "size {size}: before: H bottom {:.1} / \u{ac00} bottom {:.1} (diff {:.1}); after: {:.1} / {:.1} (diff {:.1})",
            h_b.1, k_b.1, k_b.1 - h_b.1, h_a.1, k_a.1, k_a.1 - h_a.1
        ));
        assert!((k_a.1 - h_a.1).abs() <= (k_b.1 - h_b.1).abs() + 0.01);
    }
    println!("{}", report.join("\n"));
}

#[test]
fn repeated_find_reuses_the_match_list_until_the_grid_changes() {
    let mut v = view();
    for i in 0..300 {
        v.feed(&format!("line {i} key\r\n"));
    }
    assert!(v.find("key", false, false));
    let g0 = v.find.as_ref().unwrap().cache.as_ref().unwrap().2;
    assert!(v.find("key", false, false));
    assert_eq!(v.find.as_ref().unwrap().cache.as_ref().unwrap().2, g0);
    v.feed("more key\r\n");
    assert!(v.find("key", false, false));
    assert_ne!(v.find.as_ref().unwrap().cache.as_ref().unwrap().2, g0);
    // Growing the query keeps the current match when it still matches.
    assert!(v.find("k", false, false));
    let a = v.find.as_ref().unwrap().current.unwrap();
    assert!(v.find("ke", false, false));
    assert_eq!(v.find.as_ref().unwrap().current.unwrap().start, a.start);
}
