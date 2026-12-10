//! Terminal colours: the 0.3.2 dark theme, the xterm 256-colour cube and cell colour resolution.

use alacritty_terminal::term::color::Colors;
use alacritty_terminal::vte::ansi::{Color, NamedColor, Rgb};
use eframe::egui::Color32;

const fn hex(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Colours of one terminal view (0.3.2 `darkTheme`).
#[derive(Clone, Debug)]
pub struct Theme {
    pub bg: Color32,
    pub fg: Color32,
    pub cursor: Color32,
    pub cursor_text: Color32,
    pub selection: Color32,
    pub selection_inactive: Color32,
    pub find_match: Color32,
    pub find_current: Color32,
    pub preedit_bg: Color32,
    pub ansi: [Color32; 16],
}

impl Theme {
    pub const fn dark() -> Self {
        Self {
            bg: hex(0x101217),
            fg: hex(0xd6dbe4),
            cursor: hex(0x8fb6ff),
            cursor_text: hex(0x101217),
            selection: hex(0x2f4a7a),
            selection_inactive: hex(0x283246),
            find_match: hex(0x5c4a1c),
            find_current: hex(0xb07a1a),
            preedit_bg: hex(0x23304a),
            ansi: [
                hex(0x1b1f27),
                hex(0xf0727a),
                hex(0x8fd18b),
                hex(0xe8c46b),
                hex(0x6ea8ff),
                hex(0xc89bf5),
                hex(0x62cbd8),
                hex(0xc9ced8),
                hex(0x5b6475),
                hex(0xff8c93),
                hex(0xa8e3a3),
                hex(0xf5d78e),
                hex(0x94bfff),
                hex(0xdab6ff),
                hex(0x86dde8),
                hex(0xf2f4f8),
            ],
        }
    }

    /// Palette entry 0-255 (16 theme colours, 6x6x6 cube, 24 greys).
    pub fn indexed(&self, i: u8) -> Color32 {
        let i = i as usize;
        if i < 16 {
            self.ansi[i]
        } else if i < 232 {
            let n = i - 16;
            let f = |v: usize| if v == 0 { 0 } else { (55 + v * 40) as u8 };
            Color32::from_rgb(f(n / 36), f((n / 6) % 6), f(n % 6))
        } else {
            let v = (8 + (i - 232) * 10) as u8;
            Color32::from_rgb(v, v, v)
        }
    }

    /// The colour a cell colour stands for. `overrides` holds colours the remote changed (OSC 4/10/11).
    pub fn resolve(&self, c: Color, overrides: &Colors, is_fg: bool, bold: bool, dim: bool) -> Color32 {
        let col = match c {
            Color::Spec(r) => rgb(r),
            Color::Indexed(i) => match overrides[i as usize] {
                Some(r) => rgb(r),
                None => self.indexed(if bold && i < 8 && is_fg { i + 8 } else { i }),
            },
            Color::Named(n) => match overrides[n as usize] {
                Some(r) => rgb(r),
                None => self.named(n, is_fg, bold),
            },
        };
        if dim && is_fg {
            blend(col, self.bg, 0.5)
        } else {
            col
        }
    }

    fn named(&self, n: NamedColor, is_fg: bool, bold: bool) -> Color32 {
        use NamedColor as N;
        let base = |i: u8| self.indexed(if bold && i < 8 && is_fg { i + 8 } else { i });
        match n {
            N::Foreground => self.fg,
            N::BrightForeground => self.indexed(15),
            N::DimForeground => blend(self.fg, self.bg, 0.5),
            N::Background => self.bg,
            N::Cursor => self.cursor,
            N::DimBlack => dim(self.ansi[0], self.bg),
            N::DimRed => dim(self.ansi[1], self.bg),
            N::DimGreen => dim(self.ansi[2], self.bg),
            N::DimYellow => dim(self.ansi[3], self.bg),
            N::DimBlue => dim(self.ansi[4], self.bg),
            N::DimMagenta => dim(self.ansi[5], self.bg),
            N::DimCyan => dim(self.ansi[6], self.bg),
            N::DimWhite => dim(self.ansi[7], self.bg),
            other => base(other as usize as u8),
        }
    }
}

fn dim(c: Color32, bg: Color32) -> Color32 {
    blend(c, bg, 0.5)
}

pub fn rgb(c: Rgb) -> Color32 {
    Color32::from_rgb(c.r, c.g, c.b)
}

pub fn to_rgb(c: Color32) -> Rgb {
    Rgb { r: c.r(), g: c.g(), b: c.b() }
}

/// `a` over `b` with `t` the share of `b`.
pub fn blend(a: Color32, b: Color32, t: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 * (1.0 - t) + y as f32 * t).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bold_makes_the_eight_colours_bright() {
        let t = Theme::dark();
        let c = Colors::default();
        let red = Color::Named(NamedColor::Red);
        assert_eq!(t.resolve(red, &c, true, false, false), t.ansi[1]);
        assert_eq!(t.resolve(red, &c, true, true, false), t.ansi[9]);
        assert_eq!(t.resolve(red, &c, false, true, false), t.ansi[1]);
        assert_eq!(t.resolve(Color::Indexed(2), &c, true, true, false), t.ansi[10]);
    }

    #[test]
    fn cube_and_grey_ramp() {
        let t = Theme::dark();
        assert_eq!(t.indexed(16), Color32::from_rgb(0, 0, 0));
        assert_eq!(t.indexed(196), Color32::from_rgb(255, 0, 0));
        assert_eq!(t.indexed(232), Color32::from_rgb(8, 8, 8));
        assert_eq!(t.indexed(255), Color32::from_rgb(238, 238, 238));
    }
}
