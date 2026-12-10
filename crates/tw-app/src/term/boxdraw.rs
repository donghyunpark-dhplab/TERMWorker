//! Box drawing (U+2500-257F), block elements (U+2580-259F) and braille (U+2800-28FF) drawn as
//! shapes instead of font glyphs, so they fill their cell exactly and neighbouring cells meet
//! without gaps. All geometry is whole physical pixels inside the cell, which the caller snaps to
//! the pixel grid.

use eframe::egui::{Pos2, Rect};

/// One thing to paint.
#[derive(Clone, Debug, PartialEq)]
pub enum Prim {
    /// Filled rectangle; the number is the share of the glyph colour over the background (1 = solid).
    Rect(Rect, f32),
    /// Straight stroke with a width in points.
    Line([Pos2; 2], f32),
    /// Quadratic curve (start, control, end) with a width in points.
    Arc([Pos2; 3], f32),
}

/// True for the characters this module draws.
pub fn handles(c: char) -> bool {
    matches!(c as u32, 0x2500..=0x259F | 0x2800..=0x28FF)
}

/// Cell rectangle in physical pixels.
#[derive(Clone, Copy, Debug)]
struct Px {
    x0: i32,
    y0: i32,
    w: i32,
    h: i32,
    ppp: f32,
}

impl Px {
    fn rect(&self, ax0: i32, ay0: i32, ax1: i32, ay1: i32) -> Rect {
        Rect::from_min_max(
            Pos2::new(ax0 as f32 / self.ppp, ay0 as f32 / self.ppp),
            Pos2::new(ax1 as f32 / self.ppp, ay1 as f32 / self.ppp),
        )
    }
    fn pt(&self, x: f32, y: f32) -> Pos2 {
        Pos2::new(x / self.ppp, y / self.ppp)
    }
}

/// The shapes of `c` inside `cell` (points). `None` when `c` is not drawn by this module.
pub fn prims(c: char, cell: Rect, ppp: f32) -> Option<Vec<Prim>> {
    if !handles(c) {
        return None;
    }
    let x0 = (cell.min.x * ppp).round() as i32;
    let y0 = (cell.min.y * ppp).round() as i32;
    let px = Px {
        x0,
        y0,
        w: ((cell.max.x * ppp).round() as i32 - x0).max(1),
        h: ((cell.max.y * ppp).round() as i32 - y0).max(1),
        ppp,
    };
    let u = c as u32;
    Some(match u {
        0x2500..=0x257F => box_char(u, px),
        0x2580..=0x259F => block_char(u, px),
        _ => braille(u, px),
    })
}

// ---- box drawing ------------------------------------------------------------------------------

/// Arm styles: 0 none, 1 light, 2 heavy, 3 double.
type Arms = [u8; 4]; // left, right, up, down

fn arms_of(u: u32) -> Option<Arms> {
    let a = |l, r, up, d| Some([l, r, up, d]);
    match u {
        0x2500 => a(1, 1, 0, 0),
        0x2501 => a(2, 2, 0, 0),
        0x2502 => a(0, 0, 1, 1),
        0x2503 => a(0, 0, 2, 2),
        0x250C..=0x254B => {
            // Corners, tees and crosses in Unicode order: right-down, left-down, right-up, left-up,
            // then the tees and crosses.
            const T: [[u8; 4]; 64] = [
                [0, 1, 0, 1],
                [0, 2, 0, 1],
                [0, 1, 0, 2],
                [0, 2, 0, 2], // 250C-250F
                [1, 0, 0, 1],
                [2, 0, 0, 1],
                [1, 0, 0, 2],
                [2, 0, 0, 2], // 2510-2513
                [0, 1, 1, 0],
                [0, 2, 1, 0],
                [0, 1, 2, 0],
                [0, 2, 2, 0], // 2514-2517
                [1, 0, 1, 0],
                [2, 0, 1, 0],
                [1, 0, 2, 0],
                [2, 0, 2, 0], // 2518-251B
                [0, 1, 1, 1],
                [0, 2, 1, 1],
                [0, 1, 2, 1],
                [0, 1, 1, 2], // 251C-251F
                [0, 1, 2, 2],
                [0, 2, 2, 1],
                [0, 2, 1, 2],
                [0, 2, 2, 2], // 2520-2523
                [1, 0, 1, 1],
                [2, 0, 1, 1],
                [1, 0, 2, 1],
                [1, 0, 1, 2], // 2524-2527
                [1, 0, 2, 2],
                [2, 0, 2, 1],
                [2, 0, 1, 2],
                [2, 0, 2, 2], // 2528-252B
                [1, 1, 0, 1],
                [2, 1, 0, 1],
                [1, 2, 0, 1],
                [2, 2, 0, 1], // 252C-252F
                [1, 1, 0, 2],
                [2, 1, 0, 2],
                [1, 2, 0, 2],
                [2, 2, 0, 2], // 2530-2533
                [1, 1, 1, 0],
                [2, 1, 1, 0],
                [1, 2, 1, 0],
                [2, 2, 1, 0], // 2534-2537
                [1, 1, 2, 0],
                [2, 1, 2, 0],
                [1, 2, 2, 0],
                [2, 2, 2, 0], // 2538-253B
                [1, 1, 1, 1],
                [2, 1, 1, 1],
                [1, 2, 1, 1],
                [2, 2, 1, 1], // 253C-253F
                [1, 1, 2, 1],
                [1, 1, 1, 2],
                [1, 1, 2, 2],
                [2, 1, 2, 1], // 2540-2543
                [1, 2, 2, 1],
                [2, 1, 1, 2],
                [1, 2, 1, 2],
                [2, 2, 2, 1], // 2544-2547
                [2, 2, 1, 2],
                [2, 1, 2, 2],
                [1, 2, 2, 2],
                [2, 2, 2, 2], // 2548-254B
            ];
            Some(T[(u - 0x250C) as usize])
        }
        0x2550..=0x256C => {
            const T: [[u8; 4]; 29] = [
                [3, 3, 0, 0],
                [0, 0, 3, 3], // 2550 2551
                [0, 3, 0, 1],
                [0, 1, 0, 3],
                [0, 3, 0, 3], // 2552-2554
                [3, 0, 0, 1],
                [1, 0, 0, 3],
                [3, 0, 0, 3], // 2555-2557
                [0, 3, 1, 0],
                [0, 1, 3, 0],
                [0, 3, 3, 0], // 2558-255A
                [3, 0, 1, 0],
                [1, 0, 3, 0],
                [3, 0, 3, 0], // 255B-255D
                [0, 3, 1, 1],
                [0, 1, 3, 3],
                [0, 3, 3, 3], // 255E-2560
                [3, 0, 1, 1],
                [1, 0, 3, 3],
                [3, 0, 3, 3], // 2561-2563
                [3, 3, 0, 1],
                [1, 1, 0, 3],
                [3, 3, 0, 3], // 2564-2566
                [3, 3, 1, 0],
                [1, 1, 3, 0],
                [3, 3, 3, 0], // 2567-2569
                [3, 3, 1, 1],
                [1, 1, 3, 3],
                [3, 3, 3, 3], // 256A-256C
            ];
            Some(T[(u - 0x2550) as usize])
        }
        0x2574 => a(1, 0, 0, 0),
        0x2575 => a(0, 0, 1, 0),
        0x2576 => a(0, 1, 0, 0),
        0x2577 => a(0, 0, 0, 1),
        0x2578 => a(2, 0, 0, 0),
        0x2579 => a(0, 0, 2, 0),
        0x257A => a(0, 2, 0, 0),
        0x257B => a(0, 0, 0, 2),
        0x257C => a(1, 2, 0, 0),
        0x257D => a(0, 0, 1, 2),
        0x257E => a(2, 1, 0, 0),
        0x257F => a(0, 0, 2, 1),
        _ => None,
    }
}

/// Perpendicular extent (start, end) of the lines of one arm, relative to the cell centre.
fn lines_of(style: u8, lt: i32, ht: i32) -> Vec<(i32, i32)> {
    match style {
        1 => vec![(-(lt / 2), -(lt / 2) + lt)],
        2 => vec![(-(ht / 2), -(ht / 2) + ht)],
        3 => {
            let s = -((3 * lt) / 2);
            vec![(s, s + lt), (s + 2 * lt, s + 3 * lt)]
        }
        _ => vec![],
    }
}

/// Rectangles (along start, along end, perpendicular start, perpendicular end), centre-relative,
/// of the two arms on one axis. `pn`/`pp` are the arms of the other axis, which the lines meet.
#[allow(clippy::too_many_arguments)]
fn axis_rects(neg: u8, pos: u8, pn: u8, pp: u8, lo: i32, hi: i32, lt: i32, ht: i32) -> Vec<(i32, i32, i32, i32)> {
    let mut out = Vec::new();
    let mut v = lines_of(pn, lt, ht);
    v.extend(lines_of(pp, lt, ht));
    let vmin = v.iter().map(|l| l.0).min();
    let vmax = v.iter().map(|l| l.1).max();
    let v_first_end = v.iter().map(|l| l.1).min();
    let v_last_start = v.iter().map(|l| l.0).max();
    let multi = v.len() > 2 || (v.len() == 2 && (pn == 3 || pp == 3));
    let both_perp = pn != 0 && pp != 0;
    let side_has = |centre2: i32| {
        if centre2 < 0 {
            pn != 0
        } else if centre2 > 0 {
            pp != 0
        } else {
            false
        }
    };
    let side_double = |centre2: i32| (centre2 < 0 && pn == 3) || (centre2 > 0 && pp == 3);
    // Lines of the perpendicular arm on the side of `centre2` (for the cut of a through line).
    let side_lines = |centre2: i32| lines_of(if centre2 < 0 { pn } else { pp }, lt, ht);

    if pos != 0 {
        for (s, e) in lines_of(pos, lt, ht) {
            let c2 = s + e;
            if neg == pos {
                if c2 != 0 && side_has(c2) && side_double(c2) {
                    let sl = side_lines(c2);
                    let cut0 = sl.iter().map(|l| l.1).min().unwrap_or(0);
                    let cut1 = sl.iter().map(|l| l.0).max().unwrap_or(0);
                    out.push((lo, cut0, s, e));
                    out.push((cut1, hi, s, e));
                } else {
                    out.push((lo, hi, s, e));
                }
            } else {
                let a = match (vmin, v_last_start) {
                    (Some(vmin), Some(last)) => {
                        if c2 == 0 {
                            if both_perp && multi {
                                last
                            } else {
                                vmin
                            }
                        } else if side_has(c2) {
                            last
                        } else {
                            vmin
                        }
                    }
                    _ => {
                        if neg != 0 {
                            0
                        } else {
                            -((e - s) / 2)
                        }
                    }
                };
                out.push((a, hi, s, e));
            }
        }
    }
    if neg != 0 {
        for (s, e) in lines_of(neg, lt, ht) {
            let c2 = s + e;
            if neg == pos {
                continue; // drawn by the other arm
            }
            let b = match (vmax, v_first_end) {
                (Some(vmax), Some(first)) => {
                    if c2 == 0 {
                        if both_perp && multi {
                            first
                        } else {
                            vmax
                        }
                    } else if side_has(c2) {
                        first
                    } else {
                        vmax
                    }
                }
                _ => {
                    if pos != 0 {
                        0
                    } else {
                        (e - s + 1) / 2
                    }
                }
            };
            out.push((lo, b, s, e));
        }
    }
    out
}

fn box_char(u: u32, px: Px) -> Vec<Prim> {
    let lt = ((px.w as f32 / 9.0).round() as i32).max(1);
    let ht = lt * 2;
    let mut out = Vec::new();
    let cx = px.w / 2;
    let cy = px.h / 2;
    let solid = |r: Rect| Prim::Rect(r, 1.0);

    // Dashed lines.
    let dashed = match u {
        0x2504 | 0x2505 | 0x2508 | 0x2509 | 0x254C | 0x254D => Some((true, u)),
        0x2506 | 0x2507 | 0x250A | 0x250B | 0x254E | 0x254F => Some((false, u)),
        _ => None,
    };
    if let Some((horizontal, u)) = dashed {
        let (n, heavy) = match u {
            0x2504 | 0x2506 => (3, false),
            0x2505 | 0x2507 => (3, true),
            0x2508 | 0x250A => (4, false),
            0x2509 | 0x250B => (4, true),
            0x254C | 0x254E => (2, false),
            _ => (2, true),
        };
        let t = if heavy { ht } else { lt };
        let len = if horizontal { px.w } else { px.h };
        for i in 0..n {
            let a = (len as f32 * i as f32 / n as f32 + len as f32 / (n as f32 * 6.0)).round() as i32;
            let b = (len as f32 * (i + 1) as f32 / n as f32 - len as f32 / (n as f32 * 6.0)).round() as i32;
            if horizontal {
                let y = cy - t / 2;
                out.push(solid(px.rect(px.x0 + a, px.y0 + y, px.x0 + b.max(a + 1), px.y0 + y + t)));
            } else {
                let x = cx - t / 2;
                out.push(solid(px.rect(px.x0 + x, px.y0 + a, px.x0 + x + t, px.y0 + b.max(a + 1))));
            }
        }
        return out;
    }
    // Rounded corners.
    if (0x256D..=0x2570).contains(&u) {
        let (right, down) = match u {
            0x256D => (true, true),
            0x256E => (false, true),
            0x256F => (false, false),
            _ => (true, false),
        };
        let fx = px.x0 as f32 + cx as f32 - (lt / 2) as f32 + lt as f32 / 2.0;
        let fy = px.y0 as f32 + cy as f32 - (lt / 2) as f32 + lt as f32 / 2.0;
        let ex = if right { (px.x0 + px.w) as f32 } else { px.x0 as f32 };
        let ey = if down { (px.y0 + px.h) as f32 } else { px.y0 as f32 };
        out.push(Prim::Arc([px.pt(fx, ey), px.pt(fx, fy), px.pt(ex, fy)], lt as f32 / px.ppp));
        return out;
    }
    // Diagonals.
    if (0x2571..=0x2573).contains(&u) {
        let w = lt as f32 / px.ppp;
        let (x0, y0, x1, y1) = (px.x0 as f32, px.y0 as f32, (px.x0 + px.w) as f32, (px.y0 + px.h) as f32);
        if u != 0x2572 {
            out.push(Prim::Line([px.pt(x1, y0), px.pt(x0, y1)], w));
        }
        if u != 0x2571 {
            out.push(Prim::Line([px.pt(x0, y0), px.pt(x1, y1)], w));
        }
        return out;
    }
    let Some([l, r, up, d]) = arms_of(u) else { return out };
    for (a0, a1, s0, s1) in axis_rects(l, r, up, d, -cx, px.w - cx, lt, ht) {
        out.push(solid(px.rect(px.x0 + cx + a0, px.y0 + cy + s0, px.x0 + cx + a1, px.y0 + cy + s1)));
    }
    for (a0, a1, s0, s1) in axis_rects(up, d, l, r, -cy, px.h - cy, lt, ht) {
        out.push(solid(px.rect(px.x0 + cx + s0, px.y0 + cy + a0, px.x0 + cx + s1, px.y0 + cy + a1)));
    }
    out
}

// ---- block elements ---------------------------------------------------------------------------

fn block_char(u: u32, px: Px) -> Vec<Prim> {
    let fx = |f: f32| px.x0 + (px.w as f32 * f).round() as i32;
    let fy = |f: f32| px.y0 + (px.h as f32 * f).round() as i32;
    let (x1, y1) = (px.x0 + px.w, px.y0 + px.h);
    let r = |a: i32, b: i32, c: i32, d: i32| Prim::Rect(px.rect(a, b, c, d), 1.0);
    let q = |ul: bool, ur: bool, ll: bool, lr: bool| {
        let mut v = Vec::new();
        let (mx, my) = (fx(0.5), fy(0.5));
        if ul {
            v.push(r(px.x0, px.y0, mx, my));
        }
        if ur {
            v.push(r(mx, px.y0, x1, my));
        }
        if ll {
            v.push(r(px.x0, my, mx, y1));
        }
        if lr {
            v.push(r(mx, my, x1, y1));
        }
        v
    };
    match u {
        0x2580 => vec![r(px.x0, px.y0, x1, fy(0.5))],
        0x2581..=0x2587 => vec![r(px.x0, fy(1.0 - (u - 0x2580) as f32 / 8.0), x1, y1)],
        0x2588 => vec![r(px.x0, px.y0, x1, y1)],
        0x2589..=0x258F => vec![r(px.x0, px.y0, fx(1.0 - (u - 0x2588) as f32 / 8.0), y1)],
        0x2590 => vec![r(fx(0.5), px.y0, x1, y1)],
        0x2591 => vec![Prim::Rect(px.rect(px.x0, px.y0, x1, y1), 0.25)],
        0x2592 => vec![Prim::Rect(px.rect(px.x0, px.y0, x1, y1), 0.5)],
        0x2593 => vec![Prim::Rect(px.rect(px.x0, px.y0, x1, y1), 0.75)],
        0x2594 => vec![r(px.x0, px.y0, x1, fy(0.125))],
        0x2595 => vec![r(fx(0.875), px.y0, x1, y1)],
        0x2596 => q(false, false, true, false),
        0x2597 => q(false, false, false, true),
        0x2598 => q(true, false, false, false),
        0x2599 => q(true, false, true, true),
        0x259A => q(true, false, false, true),
        0x259B => q(true, true, true, false),
        0x259C => q(true, true, false, true),
        0x259D => q(false, true, false, false),
        0x259E => q(false, true, true, false),
        _ => q(false, true, true, true), // 259F
    }
}

// ---- braille ----------------------------------------------------------------------------------

fn braille(u: u32, px: Px) -> Vec<Prim> {
    let bits = u - 0x2800;
    let dot = ((px.w as f32 / 4.0).round() as i32).max(1);
    // (bit, column, row)
    const DOTS: [(u32, i32, i32); 8] = [
        (0x01, 0, 0),
        (0x02, 0, 1),
        (0x04, 0, 2),
        (0x40, 0, 3),
        (0x08, 1, 0),
        (0x10, 1, 1),
        (0x20, 1, 2),
        (0x80, 1, 3),
    ];
    let mut out = Vec::new();
    for (bit, col, row) in DOTS {
        if bits & bit != 0 {
            let cx = px.x0 + (px.w as f32 * (2 * col + 1) as f32 / 4.0).round() as i32;
            let cy = px.y0 + (px.h as f32 * (2 * row + 1) as f32 / 8.0).round() as i32;
            let (x, y) = (cx - dot / 2, cy - dot / 2);
            out.push(Prim::Rect(px.rect(x, y, x + dot, y + dot), 1.0));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell() -> Rect {
        Rect::from_min_max(Pos2::new(10.0, 20.0), Pos2::new(18.0, 36.0))
    }

    fn union(p: &[Prim]) -> Rect {
        let mut r = Rect::NOTHING;
        for q in p {
            if let Prim::Rect(x, _) = q {
                r = r.union(*x);
            }
        }
        r
    }

    #[test]
    fn full_block_is_the_cell() {
        let p = prims('\u{2588}', cell(), 1.0).unwrap();
        assert_eq!(p, vec![Prim::Rect(cell(), 1.0)]);
    }

    #[test]
    fn half_and_eighth_blocks() {
        let p = prims('\u{2584}', cell(), 1.0).unwrap();
        assert_eq!(union(&p), Rect::from_min_max(Pos2::new(10.0, 28.0), Pos2::new(18.0, 36.0)));
        let p = prims('\u{258F}', cell(), 1.0).unwrap();
        assert_eq!(union(&p), Rect::from_min_max(Pos2::new(10.0, 20.0), Pos2::new(11.0, 36.0)));
    }

    #[test]
    fn horizontal_line_reaches_both_cell_edges_at_any_scale() {
        for ppp in [1.0f32, 1.25, 1.5, 2.0] {
            let c = Rect::from_min_max(Pos2::new(10.0, 20.0), Pos2::new(10.0 + 8.4, 20.0 + 17.0));
            let snap = |v: f32| (v * ppp).round() / ppp;
            let c =
                Rect::from_min_max(Pos2::new(snap(c.min.x), snap(c.min.y)), Pos2::new(snap(c.max.x), snap(c.max.y)));
            let p = prims('\u{2500}', c, ppp).unwrap();
            let u = union(&p);
            assert!((u.min.x - c.min.x).abs() < 1e-3 && (u.max.x - c.max.x).abs() < 1e-3, "{ppp}: {u:?} {c:?}");
            assert!(u.height() > 0.0 && u.height() < c.height() / 2.0);
        }
    }

    #[test]
    fn vertical_neighbours_touch() {
        // The same line in two stacked cells meets at the shared edge.
        let a = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(8.0, 16.0));
        let b = Rect::from_min_max(Pos2::new(0.0, 16.0), Pos2::new(8.0, 32.0));
        let ua = union(&prims('\u{2502}', a, 1.0).unwrap());
        let ub = union(&prims('\u{2502}', b, 1.0).unwrap());
        assert_eq!(ua.max.y, 16.0);
        assert_eq!(ub.min.y, 16.0);
        assert_eq!(ua.min.x, ub.min.x);
    }

    #[test]
    fn corner_joins_at_the_centre() {
        let p = prims('\u{250C}', cell(), 1.0).unwrap(); // down and right
        let u = union(&p);
        assert_eq!(u.max.x, 18.0);
        assert_eq!(u.max.y, 36.0);
        assert!(u.min.x >= 10.0 + 3.0 && u.min.y >= 20.0 + 7.0, "{u:?}");
    }

    #[test]
    fn double_cross_has_a_hole_in_the_middle() {
        let c = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(16.0, 32.0));
        let p = prims('\u{256C}', c, 1.0).unwrap();
        let centre = Pos2::new(8.5, 16.5);
        assert!(!p.iter().any(|q| matches!(q, Prim::Rect(r, _) if r.contains(centre))));
        assert!(p.len() >= 8);
    }

    #[test]
    fn rounded_corner_is_an_arc_and_diagonal_a_line() {
        assert!(matches!(prims('\u{256D}', cell(), 1.0).unwrap()[0], Prim::Arc(..)));
        assert!(matches!(prims('\u{2571}', cell(), 1.0).unwrap()[0], Prim::Line(..)));
        assert_eq!(prims('\u{2573}', cell(), 1.0).unwrap().len(), 2);
    }

    #[test]
    fn shades_and_quadrants() {
        assert_eq!(prims('\u{2592}', cell(), 1.0).unwrap(), vec![Prim::Rect(cell(), 0.5)]);
        assert_eq!(prims('\u{259A}', cell(), 1.0).unwrap().len(), 2);
        assert_eq!(prims('\u{2599}', cell(), 1.0).unwrap().len(), 3);
    }

    #[test]
    fn braille_dots() {
        assert_eq!(prims('\u{28FF}', cell(), 1.0).unwrap().len(), 8);
        assert_eq!(prims('\u{2800}', cell(), 1.0).unwrap().len(), 0);
        assert_eq!(prims('\u{2801}', cell(), 1.0).unwrap().len(), 1);
    }

    #[test]
    fn every_box_char_gives_something() {
        for u in 0x2500u32..=0x259F {
            let c = char::from_u32(u).unwrap();
            let p = prims(c, cell(), 1.0).unwrap();
            assert!(!p.is_empty(), "U+{u:04X}");
        }
        assert!(prims('A', cell(), 1.0).is_none());
    }
}
