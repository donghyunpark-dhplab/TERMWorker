//! The in-app path entry: what a file dialog falls back to when the system has none (Linux without an XDG
//! desktop portal). A small modal with a text field for the path, a hint of what is wanted, [Cancel] and
//! [OK]; OK answers through the dialog's own `reply` closure (see `files::Ask`). The modal itself is plain
//! egui, so it works on every OS and the tests force it on Windows.

use std::path::{Path, PathBuf};

use eframe::egui::{self, Context, Key, RichText, TextEdit};
use worker_ui::dialog::{Answer, Dialog, DialogButtons};

use crate::files::{Ask, Pick};
use crate::i18n::{t, tf};

const WIDTH: f32 = 520.0;

/// What the user did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AskAnswer {
    /// The paths typed (never empty).
    Ok(Vec<PathBuf>),
    Cancel,
}

/// One open question: the request and what has been typed.
pub struct PathAsk {
    pub ask: Ask,
    pub text: String,
    /// What the field started with: its problem is not shown until the user changes the text.
    initial: String,
    focus: bool,
}

impl PathAsk {
    pub fn new(ask: Ask) -> PathAsk {
        let text = initial_text(&ask);
        PathAsk { ask, initial: text.clone(), text, focus: true }
    }
}

/// The field starts at the folder the dialog would start in (a save: at the suggested path).
fn initial_text(ask: &Ask) -> String {
    let start = ask.start.clone().or_else(|| dirs::document_dir().or_else(dirs::home_dir)).unwrap_or_default();
    let mut text = start.display().to_string();
    if !matches!(ask.kind, Pick::Save) && !text.is_empty() && !text.ends_with(std::path::MAIN_SEPARATOR) {
        text.push(std::path::MAIN_SEPARATOR);
    }
    text
}

fn hint_key(kind: Pick) -> &'static str {
    match kind {
        Pick::Open { multiple: true } => "files.ask_hint_files",
        Pick::Open { multiple: false } => "files.ask_hint_file",
        Pick::Save => "files.ask_hint_save",
        Pick::Folder => "files.ask_hint_folder",
    }
}

/// The paths in `text` for a dialog of `kind`, or the dictionary key of what is wrong with them.
pub fn parse(kind: Pick, text: &str) -> Result<Vec<PathBuf>, &'static str> {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    if lines.is_empty() {
        return Err("files.ask_empty");
    }
    let lines = match kind {
        Pick::Open { multiple: true } => lines,
        _ => lines[..1].to_vec(),
    };
    let mut out = Vec::new();
    for line in lines {
        let path = PathBuf::from(line.trim_matches('"'));
        match kind {
            Pick::Open { .. } if !path.is_file() => return Err("files.ask_not_file"),
            Pick::Folder if !path.is_dir() => return Err("files.ask_not_folder"),
            Pick::Save if path.is_dir() => return Err("files.ask_is_folder"),
            Pick::Save if !parent_exists(&path) => return Err("files.ask_no_folder"),
            _ => {}
        }
        out.push(path);
    }
    Ok(out)
}

fn parent_exists(path: &Path) -> bool {
    path.parent().is_none_or(|p| p.as_os_str().is_empty() || p.is_dir())
}

/// Draws the modal; `Some` when the user answered.
pub fn show(ctx: &Context, ask: &mut PathAsk) -> Option<AskAnswer> {
    let kind = ask.ask.kind;
    let parsed = parse(kind, &ask.text);
    let why = parsed.as_ref().err().map(|k| t(k));
    let buttons = DialogButtons::new(t("files.btn_ok"), t("common.btn_cancel")).blocked(why);
    let mut open = true;
    let mut enter = false;
    let multiline = matches!(kind, Pick::Open { multiple: true });
    let title = ask.ask.title.clone();
    let focus = &mut ask.focus;
    let text = &mut ask.text;
    let untouched = *text == ask.initial;
    let shown = Dialog::new("path-ask", &title, WIDTH).show(ctx, &mut open, &buttons, |ui| {
        let text_key = if ask.ask.note.is_some() { "files.ask_text_failed" } else { "files.ask_text" };
        ui.add(egui::Label::new(t(text_key)).wrap());
        if let Some(note) = &ask.ask.note {
            let line = tf("files.ask_note", &[("reason", note)]);
            ui.add(egui::Label::new(RichText::new(line).small().weak()).truncate());
        }
        let edit = if multiline {
            ui.add(worker_ui::widgets::text_edit(
                ui,
                TextEdit::multiline(text).desired_rows(3).desired_width(ui.available_width()).code_editor(),
                false,
            ))
        } else {
            ui.add(worker_ui::widgets::text_edit(
                ui,
                TextEdit::singleline(text).desired_width(ui.available_width()).font(egui::TextStyle::Monospace),
                false,
            ))
        };
        super::prompts::hold_focus(ui, &edit, focus);
        if !multiline && edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            enter = true;
            edit.request_focus();
        }
        ui.add(egui::Label::new(RichText::new(t(hint_key(kind))).small().weak()).wrap());
        if let (Err(key), false, false) = (&parsed, text.trim().is_empty(), untouched) {
            let colour = ui.visuals().error_fg_color;
            ui.add(egui::Label::new(RichText::new(t(key)).small().color(colour)).wrap());
        }
    })?;
    match (shown.answer, enter) {
        (Some(Answer::Primary), _) | (None, true) => parse(kind, &ask.text).ok().map(AskAnswer::Ok),
        (Some(Answer::Cancel), _) => Some(AskAnswer::Cancel),
        (None, false) => None,
    }
}

#[cfg(test)]
#[path = "path_ask_tests.rs"]
mod tests;
