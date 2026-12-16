//! Helpers for the screen tests: egui runs without a window (`worker_ui::test_support::run_frame`'s way,
//! with a window size) and a test reads what was drawn from the accessibility tree.

use eframe::egui::{self, Context, Event, FullOutput, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Role, Vec2};

/// A context with the fonts, the theme and the accessibility tree on.
pub fn ctx() -> Context {
    let ctx = Context::default();
    crate::icons::install_fonts(&ctx);
    crate::theme::apply(&ctx);
    ctx.enable_accesskit();
    ctx
}

/// One pass in a window `size` big.
pub fn frame(ctx: &Context, size: Vec2, events: Vec<Event>, run_ui: impl FnMut(&mut egui::Ui)) -> FullOutput {
    let input = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), events, ..Default::default() };
    let mut out = ctx.run_ui(input, run_ui);
    out.textures_delta.clear();
    out
}

/// The nodes of the tree: (role, label, bounds, disabled).
pub fn nodes(out: &FullOutput) -> Vec<(Role, Option<String>, Rect, bool)> {
    let Some(update) = out.platform_output.accesskit_update.as_ref() else { return Vec::new() };
    update
        .nodes
        .iter()
        .map(|(_, n)| {
            let b = n.bounds().unwrap_or_default();
            let rect = Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32));
            (n.role(), n.label().map(str::to_owned), rect, n.is_disabled())
        })
        .collect()
}

/// Every label and value text of the tree.
pub fn texts(out: &FullOutput) -> Vec<String> {
    let Some(update) = out.platform_output.accesskit_update.as_ref() else { return Vec::new() };
    let mut v = Vec::new();
    for (_, n) in &update.nodes {
        if let Some(l) = n.label() {
            v.push(l.to_owned());
        }
        if let Some(l) = n.value() {
            v.push(l.to_owned());
        }
    }
    v
}

pub fn has_text(out: &FullOutput, text: &str) -> bool {
    texts(out).iter().any(|t| t == text || t.contains(text))
}

/// A label without the icon glyph (private use area) in front, trimmed.
fn plain(label: &str) -> String {
    label.chars().filter(|c| !(''..='').contains(c)).collect::<String>().trim().to_string()
}

/// The button named `name` (its label with the icon glyph left out, or followed by a shortcut text): its
/// centre and whether it is disabled.
/// A button whose whole name is `name` comes first, so "Save" does not find "Save and connect".
pub fn button(out: &FullOutput, name: &str) -> Option<(Pos2, bool)> {
    let all = nodes(out);
    let named = |exact: bool| {
        all.iter().find(|(role, label, _, _)| {
            *role == Role::Button
                && label
                    .as_deref()
                    .map(plain)
                    .is_some_and(|l| l == name || (!exact && l.starts_with(&format!("{name} "))))
        })
    };
    named(true).or_else(|| named(false)).map(|(_, _, r, disabled)| (r.center(), *disabled))
}

/// The top left corner of the first node whose label is `text`.
pub fn position_of(out: &FullOutput, text: &str, left_of: f32) -> Option<Pos2> {
    nodes(out)
        .into_iter()
        .find(|(_, label, r, _)| label.as_deref() == Some(text) && r.left() < left_of)
        .map(|(_, _, r, _)| r.min)
}

pub fn pointer_click(at: Pos2) -> Vec<Vec<Event>> {
    [true, false]
        .into_iter()
        .map(|pressed| {
            vec![
                Event::PointerMoved(at),
                Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE },
            ]
        })
        .collect()
}

/// A key press and release with `modifiers`.
pub fn key(key: Key, modifiers: Modifiers) -> Vec<Vec<Event>> {
    [true, false]
        .into_iter()
        .map(|pressed| vec![Event::Key { key, physical_key: Some(key), pressed, repeat: false, modifiers }])
        .collect()
}

/// Every node that has a label or a value text, with that text and its bounds (a Label's text is its value).
pub fn text_rects(out: &FullOutput) -> Vec<(String, Rect)> {
    let Some(update) = out.platform_output.accesskit_update.as_ref() else { return Vec::new() };
    let mut v = Vec::new();
    for (_, n) in &update.nodes {
        let b = n.bounds().unwrap_or_default();
        let rect = Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32));
        for text in [n.label(), n.value()].into_iter().flatten() {
            v.push((text.to_owned(), rect));
        }
    }
    v
}

/// Typing `text` the way a keyboard does: for each character one frame with the key press and its text,
/// then one frame with the release.
pub fn typing(text: &str) -> Vec<Vec<Event>> {
    let mut frames = Vec::new();
    for c in text.chars() {
        let key = Key::from_name(&c.to_ascii_uppercase().to_string());
        let mut down = Vec::new();
        if let Some(key) = key {
            down.push(Event::Key {
                key,
                physical_key: Some(key),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
        }
        down.push(Event::Text(c.to_string()));
        frames.push(down);
        frames.push(
            key.map(|key| Event::Key {
                key,
                physical_key: Some(key),
                pressed: false,
                repeat: false,
                modifiers: Modifiers::NONE,
            })
            .into_iter()
            .collect(),
        );
    }
    frames
}

/// Like [`button`], but the last of the buttons named `name`: a dialog is drawn after (over) the screen
/// behind it, which may have a button of the same name.
pub fn top_button(out: &FullOutput, name: &str) -> Option<(Pos2, bool)> {
    // Everything behind an open dialog is disabled, so when two buttons share the name the enabled one is the
    // dialog's (the node order of an update is not the drawing order).
    let all: Vec<(Pos2, bool)> = nodes(out)
        .into_iter()
        .filter(|(role, label, _, _)| {
            *role == Role::Button
                && label.as_deref().map(plain).is_some_and(|l| l == name || l.starts_with(&format!("{name} ")))
        })
        .map(|(_, _, r, disabled)| (r.center(), disabled))
        .collect();
    all.iter().rev().find(|(_, disabled)| !disabled).or(all.last()).copied()
}
