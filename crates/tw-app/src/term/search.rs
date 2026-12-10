//! Find over the whole buffer (scrollback and screen): plain text, case toggle, per row.

use alacritty_terminal::event::EventListener;
use alacritty_terminal::grid::{Dimensions, Scroll};
use alacritty_terminal::index::{Column, Line, Point};
use alacritty_terminal::term::cell::Flags;
use alacritty_terminal::term::Term;

/// One match: both ends on the same grid line, columns inclusive (a wide char ends on its second cell).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Match {
    pub start: Point,
    pub end: Point,
}

impl Match {
    pub fn contains(&self, p: Point) -> bool {
        p.line == self.start.line && p.column >= self.start.column && p.column <= self.end.column
    }
}

#[derive(Clone, Debug, Default)]
pub struct Find {
    pub query: String,
    pub case_sensitive: bool,
    pub current: Option<Match>,
    /// All matches of (query, case, grid generation), so repeated calls do not rescan the buffer.
    pub(super) cache: Option<(String, bool, u64, Vec<Match>)>,
}

fn fold(c: char, case_sensitive: bool) -> char {
    let c = if c == '\0' { ' ' } else { c };
    if case_sensitive {
        c
    } else {
        c.to_lowercase().next().unwrap_or(c)
    }
}

/// Searchable chars of one grid line: (folded char, first column, width). Wide-char spacers are skipped.
fn line_chars<T>(term: &Term<T>, line: Line, case_sensitive: bool) -> Vec<(char, usize, usize)> {
    let row = &term.grid()[line];
    let mut out = Vec::with_capacity(term.columns());
    for c in 0..term.columns() {
        let cell = &row[Column(c)];
        if cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
            continue;
        }
        let w = if cell.flags.contains(Flags::WIDE_CHAR) { 2 } else { 1 };
        out.push((fold(cell.c, case_sensitive), c, w));
    }
    out
}

fn matches_in_line<T>(term: &Term<T>, line: Line, needle: &[char], case_sensitive: bool, out: &mut Vec<Match>) {
    let chars = line_chars(term, line, case_sensitive);
    if chars.len() < needle.len() {
        return;
    }
    let mut i = 0;
    while i + needle.len() <= chars.len() {
        if chars[i..i + needle.len()].iter().zip(needle).all(|(a, b)| a.0 == *b) {
            let last = chars[i + needle.len() - 1];
            out.push(Match {
                start: Point::new(line, Column(chars[i].1)),
                end: Point::new(line, Column(last.1 + last.2 - 1)),
            });
            i += needle.len();
        } else {
            i += 1;
        }
    }
}

fn needle_of(find: &Find) -> Vec<char> {
    find.query.chars().map(|c| fold(c, find.case_sensitive)).collect()
}

/// Matches on the rows currently shown (for highlighting).
pub fn visible_matches<T>(term: &Term<T>, find: &Find) -> Vec<Match> {
    let needle = needle_of(find);
    let mut out = Vec::new();
    if needle.is_empty() {
        return out;
    }
    let off = term.grid().display_offset() as i32;
    for r in 0..term.screen_lines() as i32 {
        matches_in_line(term, Line(r - off), &needle, find.case_sensitive, &mut out);
    }
    out
}

/// All matches in the buffer, top to bottom.
pub fn all_matches<T>(term: &Term<T>, find: &Find) -> Vec<Match> {
    let needle = needle_of(find);
    let mut out = Vec::new();
    if needle.is_empty() {
        return out;
    }
    let mut l = term.topmost_line().0;
    let last = term.bottommost_line().0;
    while l <= last && out.len() < 200_000 {
        matches_in_line(term, Line(l), &needle, find.case_sensitive, &mut out);
        l += 1;
    }
    out
}

/// Moves `find` to the next (or previous) match and scrolls it into view. A changed query keeps the
/// current match when it still matches (incremental typing). False when nothing matches.
pub fn step<T: EventListener>(
    term: &mut Term<T>,
    find: &mut Find,
    generation: u64,
    query: &str,
    case_sensitive: bool,
    backwards: bool,
) -> bool {
    let changed = find.query != query || find.case_sensitive != case_sensitive;
    find.query = query.to_owned();
    find.case_sensitive = case_sensitive;
    let fresh = matches!(&find.cache, Some((q, c, g, _)) if q == query && *c == case_sensitive && *g == generation);
    if !fresh {
        let v = all_matches(term, find);
        find.cache = Some((query.to_owned(), case_sensitive, generation, v));
    }
    let (cq, cc, cg, all) = find.cache.take().expect("cache was just filled");
    if all.is_empty() {
        find.current = None;
        find.cache = Some((cq, cc, cg, all));
        return false;
    }
    let key = |m: &Match| (m.start.line.0, m.start.column.0);
    let pick = match (find.current, backwards) {
        (Some(cur), false) if changed => all.iter().find(|m| key(m) >= key(&cur)).or(all.first()),
        (Some(cur), false) => all.iter().find(|m| key(m) > key(&cur)).or(all.first()),
        (Some(cur), true) => all.iter().rev().find(|m| key(m) < key(&cur)).or(all.last()),
        (None, false) => {
            let top = -(term.grid().display_offset() as i32);
            all.iter().find(|m| m.start.line.0 >= top).or(all.first())
        }
        (None, true) => {
            let bottom = term.screen_lines() as i32 - 1 - term.grid().display_offset() as i32;
            all.iter().rev().find(|m| m.start.line.0 <= bottom).or(all.last())
        }
    };
    let m = *pick.expect("matches are not empty");
    find.cache = Some((cq, cc, cg, all));
    find.current = Some(m);
    scroll_to(term, m.start.line);
    true
}

/// Scrolls so that grid line `line` is visible (about a third from the top when it was not).
pub fn scroll_to<T: EventListener>(term: &mut Term<T>, line: Line) {
    let off = term.grid().display_offset() as i32;
    let rows = term.screen_lines() as i32;
    if line.0 >= -off && line.0 < rows - off {
        return;
    }
    let want = (rows / 3 - line.0).clamp(0, term.history_size() as i32);
    term.scroll_display(Scroll::Delta(want - off));
}
