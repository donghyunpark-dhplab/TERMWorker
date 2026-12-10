// GENERATED FILE — do not edit by hand. Regenerate with:
//   node tools/gen-icon-font.mjs --source <lucide-static package folder>
//
// source-package: lucide-static 1.82.0 (npm), font/lucide.ttf
// source-sha256: ea5e58bc0c46660e3cb17be23634aa1289d376196d1ee20d596e070d4a435a40
// output: assets/lucide-subset.ttf
// output-sha256: f53c15d9cc5b8559d9b68d40892ec9061ba2f84e278f15c1d1d41d750cb95727
// output-bytes: 5392
// licence: ISC, some icons MIT (Feather); assets/LICENSE-lucide.txt
// icons (15; variant = lucide name, codepoint):
//   Check = check U+E06C
//   ChevronUp = chevron-up U+E070
//   Ellipsis = ellipsis U+E0B6
//   Network = network U+E125
//   PanelLeft = panel-left U+E12A
//   Plus = plus U+E13D
//   RefreshCw = refresh-cw U+E145
//   Search = search U+E151
//   Terminal = terminal U+E181
//   Trash = trash U+E18D
//   Zap = zap U+E1B4
//   Pencil = pencil U+E1F9
//   Usb = usb U+E356
//   Plug = plug U+E37F
//   CaseSensitive = case-sensitive U+E3D9

/// Lucide icons in the embedded subset font.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Icon {
    Check,
    ChevronUp,
    Ellipsis,
    Network,
    PanelLeft,
    Plus,
    RefreshCw,
    Search,
    Terminal,
    Trash,
    Zap,
    Pencil,
    Usb,
    Plug,
    CaseSensitive,
}

impl Icon {
    pub const ALL: [Icon; 15] = [
        Icon::Check,
        Icon::ChevronUp,
        Icon::Ellipsis,
        Icon::Network,
        Icon::PanelLeft,
        Icon::Plus,
        Icon::RefreshCw,
        Icon::Search,
        Icon::Terminal,
        Icon::Trash,
        Icon::Zap,
        Icon::Pencil,
        Icon::Usb,
        Icon::Plug,
        Icon::CaseSensitive,
    ];

    /// Codepoint of the glyph in the subset font (lucide's own codepoint).
    pub const fn char(self) -> char {
        match self {
            Icon::Check => '\u{E06C}',
            Icon::ChevronUp => '\u{E070}',
            Icon::Ellipsis => '\u{E0B6}',
            Icon::Network => '\u{E125}',
            Icon::PanelLeft => '\u{E12A}',
            Icon::Plus => '\u{E13D}',
            Icon::RefreshCw => '\u{E145}',
            Icon::Search => '\u{E151}',
            Icon::Terminal => '\u{E181}',
            Icon::Trash => '\u{E18D}',
            Icon::Zap => '\u{E1B4}',
            Icon::Pencil => '\u{E1F9}',
            Icon::Usb => '\u{E356}',
            Icon::Plug => '\u{E37F}',
            Icon::CaseSensitive => '\u{E3D9}',
        }
    }

    /// lucide icon name (glyph name in the font).
    pub const fn lucide_name(self) -> &'static str {
        match self {
            Icon::Check => "check",
            Icon::ChevronUp => "chevron-up",
            Icon::Ellipsis => "ellipsis",
            Icon::Network => "network",
            Icon::PanelLeft => "panel-left",
            Icon::Plus => "plus",
            Icon::RefreshCw => "refresh-cw",
            Icon::Search => "search",
            Icon::Terminal => "terminal",
            Icon::Trash => "trash",
            Icon::Zap => "zap",
            Icon::Pencil => "pencil",
            Icon::Usb => "usb",
            Icon::Plug => "plug",
            Icon::CaseSensitive => "case-sensitive",
        }
    }
}
