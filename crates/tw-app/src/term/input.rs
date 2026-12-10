//! Keyboard, IME, paste and mouse-report encoding: egui events in, bytes for the remote out.

use alacritty_terminal::grid::Scroll;
use alacritty_terminal::term::TermMode;
use eframe::egui::{Event, ImeEvent, Key, Modifiers};

use super::screen::Screen;

#[derive(Default)]
pub struct InputState {
    /// IME composition in progress (drawn inline at the cursor).
    pub preedit: String,
    /// A key press already produced the bytes of the text event that follows (Alt combinations).
    suppress_text: bool,
}

/// What a batch of events asks of the view besides bytes.
#[derive(Default, Debug, PartialEq, Eq)]
pub struct Actions {
    /// Something was typed or pasted (the view jumps to the bottom and restarts the blink).
    pub typed: bool,
}

/// xterm modifier parameter: 1 + shift + 2 alt + 4 ctrl.
fn modifier_param(m: Modifiers) -> u8 {
    1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.ctrl as u8
}

/// The escape sequence of a non-text key, or `None` when the key has none.
pub fn key_bytes(key: Key, m: Modifiers, mode: TermMode) -> Option<Vec<u8>> {
    let app = mode.contains(TermMode::APP_CURSOR);
    let md = modifier_param(m);
    let csi = |c: char| -> Vec<u8> {
        if md > 1 {
            format!("\x1b[1;{md}{c}").into_bytes()
        } else if app {
            format!("\x1bO{c}").into_bytes()
        } else {
            format!("\x1b[{c}").into_bytes()
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if md > 1 {
            format!("\x1b[{n};{md}~").into_bytes()
        } else {
            format!("\x1b[{n}~").into_bytes()
        }
    };
    let ss3 = |c: char| -> Vec<u8> {
        if md > 1 {
            format!("\x1b[1;{md}{c}").into_bytes()
        } else {
            format!("\x1bO{c}").into_bytes()
        }
    };
    Some(match key {
        Key::Enter => b"\r".to_vec(),
        Key::Backspace => {
            if m.ctrl {
                vec![0x08]
            } else {
                vec![0x7f]
            }
        }
        Key::Tab => {
            if m.shift {
                b"\x1b[Z".to_vec()
            } else {
                b"\t".to_vec()
            }
        }
        Key::Escape => vec![0x1b],
        Key::ArrowUp => csi('A'),
        Key::ArrowDown => csi('B'),
        Key::ArrowRight => csi('C'),
        Key::ArrowLeft => csi('D'),
        Key::Home => csi('H'),
        Key::End => csi('F'),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::F1 => ss3('P'),
        Key::F2 => ss3('Q'),
        Key::F3 => ss3('R'),
        Key::F4 => ss3('S'),
        Key::F5 => tilde(15),
        Key::F6 => tilde(17),
        Key::F7 => tilde(18),
        Key::F8 => tilde(19),
        Key::F9 => tilde(20),
        Key::F10 => tilde(21),
        Key::F11 => tilde(23),
        Key::F12 => tilde(24),
        _ => {
            if m.ctrl {
                let name = key.name();
                let ch = name.chars().next()?;
                if name.len() == 1 && ch.is_ascii_alphabetic() {
                    return Some(vec![ch.to_ascii_uppercase() as u8 - b'A' + 1]);
                }
                return match key {
                    Key::OpenBracket => Some(vec![0x1b]),
                    Key::Backslash => Some(vec![0x1c]),
                    Key::CloseBracket => Some(vec![0x1d]),
                    Key::Space | Key::Num2 => Some(vec![0]),
                    Key::Num6 => Some(vec![0x1e]),
                    Key::Minus | Key::Slash => Some(vec![0x1f]),
                    _ => None,
                };
            }
            return None;
        }
    })
}

/// Mouse report for the remote. `button`: 0 left, 1 middle, 2 right, 64/65 wheel up/down, plus 32
/// for motion. `col`/`row` are zero-based cells.
pub fn mouse_report(mode: TermMode, button: u8, mods: Modifiers, col: usize, row: usize, press: bool) -> Vec<u8> {
    let b = button + if mods.alt { 8 } else { 0 } + if mods.ctrl { 16 } else { 0 };
    if mode.contains(TermMode::SGR_MOUSE) {
        format!("\x1b[<{};{};{}{}", b, col + 1, row + 1, if press { 'M' } else { 'm' }).into_bytes()
    } else {
        let b = if press { b } else { 3 + (b & !3) };
        let enc = |v: usize| (32 + v + 1).min(255) as u8;
        vec![0x1b, b'[', b'M', 32 + b, enc(col), enc(row)]
    }
}

/// Turns one frame of egui events into bytes (`out`) and view actions. Keys that scroll the
/// scrollback act on `screen` directly.
pub fn process(
    events: &[Event],
    st: &mut InputState,
    screen: &mut Screen,
    input_enabled: bool,
    out: &mut Vec<u8>,
) -> Actions {
    let mut act = Actions::default();
    st.suppress_text = false;
    for ev in events {
        match ev {
            Event::Text(t) => {
                if st.suppress_text {
                    st.suppress_text = false;
                    continue;
                }
                if input_enabled && !t.chars().all(|c| c.is_control()) {
                    out.extend_from_slice(t.as_bytes());
                    act.typed = true;
                }
            }
            Event::Ime(ImeEvent::Preedit { text, .. }) => st.preedit = text.clone(),
            Event::Ime(ImeEvent::Commit(t)) => {
                st.preedit.clear();
                if input_enabled {
                    out.extend_from_slice(t.as_bytes());
                    act.typed = true;
                }
            }
            Event::Ime(_) => {}
            // Paste, Copy and Cut events belong to the app (paste_bytes, selection_text).
            Event::Key { key, pressed: true, modifiers, .. } => {
                if !st.preedit.is_empty() {
                    continue; // the keys belong to the IME while composing
                }
                let m = *modifiers;
                let (key, ctrl_only) = (*key, m.ctrl && !m.alt);
                if m.shift && !m.ctrl && !m.alt {
                    let s = match key {
                        Key::PageUp => Some(Scroll::PageUp),
                        Key::PageDown => Some(Scroll::PageDown),
                        Key::Home => Some(Scroll::Top),
                        Key::End => Some(Scroll::Bottom),
                        _ => None,
                    };
                    if let Some(s) = s {
                        screen.scroll(s);
                        continue;
                    }
                }
                // Copy and paste chords are the app's; plain Ctrl+C / Ctrl+V stay ^C / ^V.
                if (m.ctrl && m.shift && matches!(key, Key::C | Key::V))
                    || (m.shift && !m.ctrl && key == Key::Insert)
                    || (m.ctrl && !m.shift && key == Key::Insert)
                {
                    continue;
                }
                if !input_enabled {
                    continue;
                }
                // AltGr arrives as Ctrl+Alt and also produces a Text event: let the text through.
                if m.ctrl && m.alt && key.name().len() == 1 {
                    continue;
                }
                let _ = ctrl_only;
                if let Some(mut b) = key_bytes(key, m, screen.mode()) {
                    if m.alt && !m.ctrl && b.len() == 1 {
                        b.insert(0, 0x1b); // Alt as ESC prefix (Alt+Backspace, Alt+Enter, ...)
                    }
                    out.extend(b);
                    act.typed = true;
                } else if m.alt && !m.ctrl {
                    let name = key.name();
                    if name.chars().count() == 1 {
                        let c = if m.shift { name.to_uppercase() } else { name.to_lowercase() };
                        out.push(0x1b);
                        out.extend_from_slice(c.as_bytes());
                        st.suppress_text = true;
                        act.typed = true;
                    }
                }
            }
            _ => {}
        }
    }
    act
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::Modifiers as M;

    const PLAIN: M = M::NONE;

    fn key(k: Key, m: M) -> Event {
        Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: m }
    }

    fn run(events: &[Event], screen: &mut Screen) -> (Vec<u8>, Actions) {
        let mut st = InputState::default();
        let mut out = Vec::new();
        let a = process(events, &mut st, screen, true, &mut out);
        (out, a)
    }

    #[test]
    fn cursor_keys_follow_application_mode() {
        let none = TermMode::empty();
        assert_eq!(key_bytes(Key::ArrowUp, PLAIN, none).unwrap(), b"\x1b[A");
        assert_eq!(key_bytes(Key::ArrowUp, PLAIN, TermMode::APP_CURSOR).unwrap(), b"\x1bOA");
        assert_eq!(key_bytes(Key::Home, PLAIN, none).unwrap(), b"\x1b[H");
        assert_eq!(key_bytes(Key::End, PLAIN, TermMode::APP_CURSOR).unwrap(), b"\x1bOF");
        assert_eq!(key_bytes(Key::ArrowRight, M::CTRL, none).unwrap(), b"\x1b[1;5C");
        assert_eq!(key_bytes(Key::ArrowLeft, M::SHIFT | M::ALT, none).unwrap(), b"\x1b[1;4D");
    }

    #[test]
    fn page_and_function_keys() {
        let none = TermMode::empty();
        assert_eq!(key_bytes(Key::PageUp, PLAIN, none).unwrap(), b"\x1b[5~");
        assert_eq!(key_bytes(Key::PageDown, PLAIN, none).unwrap(), b"\x1b[6~");
        assert_eq!(key_bytes(Key::Delete, PLAIN, none).unwrap(), b"\x1b[3~");
        assert_eq!(key_bytes(Key::F1, PLAIN, none).unwrap(), b"\x1bOP");
        assert_eq!(key_bytes(Key::F5, PLAIN, none).unwrap(), b"\x1b[15~");
        assert_eq!(key_bytes(Key::F12, PLAIN, none).unwrap(), b"\x1b[24~");
        assert_eq!(key_bytes(Key::F5, M::SHIFT, none).unwrap(), b"\x1b[15;2~");
        assert_eq!(key_bytes(Key::Tab, M::SHIFT, none).unwrap(), b"\x1b[Z");
        assert_eq!(key_bytes(Key::Enter, PLAIN, none).unwrap(), b"\r");
        assert_eq!(key_bytes(Key::Backspace, PLAIN, none).unwrap(), [0x7f]);
    }

    #[test]
    fn ctrl_letters_and_alt_prefix() {
        let mut s = Screen::new(100, false);
        assert_eq!(run(&[key(Key::C, M::CTRL)], &mut s).0, [3]);
        assert_eq!(run(&[key(Key::A, M::CTRL)], &mut s).0, [1]);
        assert_eq!(run(&[key(Key::Z, M::CTRL)], &mut s).0, [26]);
        assert_eq!(run(&[key(Key::OpenBracket, M::CTRL)], &mut s).0, [0x1b]);
        assert_eq!(run(&[key(Key::X, M::ALT)], &mut s).0, b"\x1bx");
        assert_eq!(run(&[key(Key::X, M::ALT | M::SHIFT)], &mut s).0, b"\x1bX");
        assert_eq!(run(&[key(Key::Backspace, M::ALT)], &mut s).0, [0x1b, 0x7f]);
        // The text event of an Alt combination is not sent twice.
        assert_eq!(run(&[key(Key::X, M::ALT), Event::Text("x".into())], &mut s).0, b"\x1bx");
        // AltGr (Ctrl+Alt) leaves the text to the text event.
        let ev = [key(Key::Q, M::CTRL | M::ALT), Event::Text("@".into())];
        assert_eq!(run(&ev, &mut s).0, b"@");
    }

    #[test]
    fn text_and_ime_commit_are_bytes() {
        let mut s = Screen::new(100, false);
        assert_eq!(run(&[Event::Text("ab".into())], &mut s).0, b"ab");
        assert_eq!(run(&[Event::Text("\r".into())], &mut s).0, b"");
        let (out, a) = run(&[Event::Ime(ImeEvent::Commit("\u{d55c}\u{ae00}".into()))], &mut s);
        assert_eq!(out, "\u{d55c}\u{ae00}".as_bytes());
        assert!(a.typed);
    }

    #[test]
    fn keys_wait_while_the_ime_composes() {
        let mut s = Screen::new(100, false);
        let mut st = InputState::default();
        let mut out = Vec::new();
        let pre = Event::Ime(ImeEvent::Preedit { text: "\u{d55c}".into(), active_range_chars: None });
        process(&[pre], &mut st, &mut s, true, &mut out);
        assert_eq!(st.preedit, "\u{d55c}");
        process(&[key(Key::Enter, PLAIN)], &mut st, &mut s, true, &mut out);
        assert!(out.is_empty());
        process(&[Event::Ime(ImeEvent::Commit("\u{d55c}".into()))], &mut st, &mut s, true, &mut out);
        assert!(st.preedit.is_empty());
        assert_eq!(out, "\u{d55c}".as_bytes());
    }

    #[test]
    fn disabled_input_sends_nothing() {
        let mut s = Screen::new(100, false);
        let mut st = InputState::default();
        let mut out = Vec::new();
        let ev = [Event::Text("a".into()), key(Key::Enter, PLAIN)];
        process(&ev, &mut st, &mut s, false, &mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn copy_and_paste_chords_are_left_to_the_app() {
        let mut s = Screen::new(100, false);
        for m in [M::CTRL | M::SHIFT] {
            for k in [Key::C, Key::V] {
                assert!(run(&[key(k, m), Event::Paste("hi".into()), Event::Copy], &mut s).0.is_empty());
            }
        }
        assert_eq!(run(&[key(Key::V, M::CTRL)], &mut s).0, [0x16]);
        assert_eq!(run(&[key(Key::C, M::CTRL)], &mut s).0, [3]);
    }

    #[test]
    fn mouse_reports() {
        let sgr = TermMode::SGR_MOUSE;
        assert_eq!(mouse_report(sgr, 0, PLAIN, 4, 2, true), b"\x1b[<0;5;3M");
        assert_eq!(mouse_report(sgr, 0, PLAIN, 4, 2, false), b"\x1b[<0;5;3m");
        assert_eq!(mouse_report(sgr, 64, PLAIN, 0, 0, true), b"\x1b[<64;1;1M");
        assert_eq!(mouse_report(sgr, 0, M::CTRL, 0, 0, true), b"\x1b[<16;1;1M");
        let legacy = TermMode::empty();
        assert_eq!(mouse_report(legacy, 0, PLAIN, 0, 0, true), [0x1b, b'[', b'M', 32, 33, 33]);
        assert_eq!(mouse_report(legacy, 0, PLAIN, 0, 0, false), [0x1b, b'[', b'M', 35, 33, 33]);
    }
}
