//! The questions a script asks (`ui.prompt`, `ui.password`, `ui.confirm`, `ui.choose`), one at a time, the
//! script's name as the title. A confirmation has [Cancel] focused (RULES WIN-3), so Enter does not say
//! yes by itself; Escape and a click outside are a No.

use eframe::egui::{self, Context, Key, RichText, TextEdit};
use worker_ui::dialog::{confirm_with_focus, right_row, Answer, ConfirmFocus, ConfirmTexts, Dialog, DialogButtons};

use crate::i18n::t;
use crate::script_host::{DialogKind, ScriptDialog};
use crate::ui::prompts::hold_focus;

const WIDTH: f32 = 440.0;

/// What the user did with the question.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DialogAnswer {
    /// The text of a prompt or a password.
    Text(String),
    /// A confirmation was agreed to.
    Yes(bool),
    /// The option chosen.
    Choice(String),
    /// Cancelled, closed, or Escape: a confirmation is then No, the others `null`.
    Dismissed,
}

/// Shows `d` until it is answered; `None` while it waits.
pub fn show(ctx: &Context, d: &mut ScriptDialog) -> Option<DialogAnswer> {
    let salt = ("script-dialog", d.run, d.id);
    match d.kind {
        DialogKind::Confirm => {
            let texts = ConfirmTexts {
                title: &d.script,
                text: &d.message,
                primary: t("files.btn_ok"),
                cancel: t("common.btn_cancel"),
            };
            match confirm_with_focus(ctx, salt, &texts, ConfirmFocus::Cancel).answer {
                Some(Answer::Primary) => Some(DialogAnswer::Yes(true)),
                Some(Answer::Cancel) => Some(DialogAnswer::Dismissed),
                None => None,
            }
        }
        DialogKind::Choose => choose(ctx, d, salt),
        DialogKind::Prompt | DialogKind::Password => text_question(ctx, d, salt),
    }
}

fn text_question(ctx: &Context, d: &mut ScriptDialog, salt: (&str, u64, u64)) -> Option<DialogAnswer> {
    let buttons = DialogButtons::new(t("files.btn_ok"), t("common.btn_cancel"));
    let password = d.kind == DialogKind::Password;
    let mut open = true;
    let mut enter = false;
    let ScriptDialog { script, message, value, focus, .. } = d;
    let shown = Dialog::new(salt, script, WIDTH).show(ctx, &mut open, &buttons, |ui| {
        ui.add(egui::Label::new(message.as_str()).wrap());
        let edit = ui.add(TextEdit::singleline(value).password(password).desired_width(ui.available_width()));
        hold_focus(ui, &edit, focus);
        if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            enter = true;
        }
    })?;
    match shown.answer {
        Some(Answer::Primary) => Some(DialogAnswer::Text(d.value.clone())),
        Some(Answer::Cancel) => Some(DialogAnswer::Dismissed),
        None if enter => Some(DialogAnswer::Text(d.value.clone())),
        None => None,
    }
}

fn choose(ctx: &Context, d: &mut ScriptDialog, salt: (&str, u64, u64)) -> Option<DialogAnswer> {
    let mut open = true;
    let mut picked = None;
    let mut cancel = false;
    let first = std::mem::take(&mut d.focus);
    let shown = Dialog::new(salt, &d.script, WIDTH).show_plain(ctx, &mut open, |ui| {
        ui.add(egui::Label::new(d.message.as_str()).wrap());
        ui.add_space(4.0);
        for (i, option) in d.options.iter().enumerate() {
            let r = ui.add(egui::Button::new(RichText::new(option)).min_size(egui::vec2(ui.available_width(), 0.0)));
            if i == 0 && first {
                r.request_focus();
            }
            if r.clicked() {
                picked = Some(option.clone());
            }
        }
        ui.add_space(4.0);
        right_row(ui, |ui| {
            if ui.button(t("common.btn_cancel")).clicked() {
                cancel = true;
            }
        });
    })?;
    match picked {
        Some(p) => Some(DialogAnswer::Choice(p)),
        None if cancel || shown.closed => Some(DialogAnswer::Dismissed),
        None => None,
    }
}
