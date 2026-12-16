//! The questions a connecting tab asks: the password or key passphrase, and an unknown SSH host key
//! (trust on first use; a changed key is refused by the core and never reaches this dialog).

use eframe::egui::{self, Context, Key, RichText, TextEdit};
use tw_core::session_state::SecretKind;
use tw_core::transport::{HostKeyDecision, HostKeyPrompt};
use worker_ui::dialog::{Answer, Dialog, DialogButtons};
use worker_ui::value::fingerprint;
use worker_ui::widgets::{notice_band, NoticeKind};

use crate::i18n::{t, tf};
use crate::tab::Tab;
use tw_model::profiles::Connection;

const SECRET_WIDTH: f32 = 420.0;
const HOST_KEY_WIDTH: f32 = 540.0;

/// What the user did with a password question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretAnswer {
    Submit,
    Cancel,
}

fn who(tab: &Tab) -> String {
    match &tab.profile.connection {
        Connection::Ssh(c) => format!("{}@{}", c.username, c.host),
        _ => tab.title(),
    }
}

/// The password or passphrase question of `tab`; `None` while it waits.
pub fn secret_dialog(ctx: &Context, tab: &mut Tab) -> Option<SecretAnswer> {
    let prompt = tab.state.secret_prompt()?.clone();
    let passphrase = prompt.kind == SecretKind::Passphrase;
    let title = if passphrase { t("prompt.passphrase_title") } else { t("prompt.password_title") };
    let text = tf(if passphrase { "prompt.passphrase_text" } else { "prompt.password_text" }, &[("who", &who(tab))]);
    let hint = if passphrase { t("prompt.passphrase_hint") } else { t("prompt.password_hint") };
    let buttons = DialogButtons::new(t("session.btn_connect"), t("common.btn_cancel"));
    let mut open = true;
    let mut enter = false;
    let (secret, focus) = (&mut tab.secret_input, &mut tab.secret_focus);
    let shown =
        Dialog::new(("secret", prompt.error.is_some()), title, SECRET_WIDTH).show(ctx, &mut open, &buttons, |ui| {
            ui.add(egui::Label::new(text).wrap());
            if prompt.error.is_some() {
                notice_band(ui, NoticeKind::Warning, t("prompt.auth_failed"), |_| ());
            }
            let edit = ui.add(worker_ui::widgets::text_edit(
                ui,
                TextEdit::singleline(secret).password(true).hint_text(hint).desired_width(ui.available_width()),
                false,
            ));
            hold_focus(ui, &edit, focus);
            if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                enter = true;
            }
            ui.add(egui::Label::new(RichText::new(t("prompt.not_stored")).small().weak()).wrap());
        })?;
    match shown.answer {
        Some(Answer::Primary) => Some(SecretAnswer::Submit),
        Some(Answer::Cancel) => Some(SecretAnswer::Cancel),
        None if enter => Some(SecretAnswer::Submit),
        None => None,
    }
}

/// The unknown-host-key question of `tab`: the server's SHA-256 fingerprint to compare.
pub fn host_key_dialog(ctx: &Context, prompt: &HostKeyPrompt) -> Option<HostKeyDecision> {
    let buttons = DialogButtons::new(t("prompt.btn_trust"), t("common.btn_cancel"));
    let mut open = true;
    let mut once = false;
    let host = format!("{}:{}", prompt.host, prompt.port);
    let shown =
        Dialog::new("host-key", t("prompt.hostkey_title"), HOST_KEY_WIDTH).show(ctx, &mut open, &buttons, |ui| {
            ui.add(
                egui::Label::new(tf(
                    "prompt.hostkey_text",
                    &[("host", &prompt.host), ("port", &prompt.port.to_string())],
                ))
                .wrap(),
            );
            ui.label(RichText::new(tf("prompt.hostkey_fingerprint", &[("algorithm", &prompt.algorithm)])).strong());
            fingerprint(ui, RichText::new(&prompt.fingerprint).monospace(), 80, t("prompt.copy_fingerprint_tip"));
            ui.add(egui::Label::new(RichText::new(t("prompt.hostkey_compare")).small().weak()).wrap());
            if worker_ui::widgets::button(ui, t("prompt.btn_once")).clicked() {
                once = true;
            }
        });
    let _ = host;
    let shown = shown?;
    if once {
        return Some(HostKeyDecision::AcceptOnce);
    }
    match shown.answer {
        Some(Answer::Primary) => Some(HostKeyDecision::AcceptAndSave),
        Some(Answer::Cancel) => Some(HostKeyDecision::Reject),
        None => None,
    }
}

/// Keeps asking for the focus for `edit`, the field of a dialog that just opened, until the first pointer
/// release after the dialog was first drawn (and one frame more, as egui may drop the focus at the end of
/// the frame of the release), or Tab, or Enter/Escape in the field. A click that began before the dialog
/// opened, or the second click of a double click, would otherwise take the focus from the field.
/// `hold` is the dialog's flag: true while it still asks.
pub fn hold_focus(ui: &egui::Ui, edit: &egui::Response, hold: &mut bool) {
    if !*hold {
        return;
    }
    let (enter, esc, tab, released) = ui.input(|i| {
        (i.key_pressed(Key::Enter), i.key_pressed(Key::Escape), i.key_pressed(Key::Tab), i.pointer.any_released())
    });
    if tab || ((enter || esc) && edit.lost_focus()) {
        *hold = false;
        return;
    }
    let id = edit.id.with("hold-focus");
    let pass = ui.ctx().cumulative_pass_nr();
    // (first pass, last pass, a release was seen): a gap in the passes means an earlier dialog left it behind.
    let (first, _, seen) = ui
        .data(|d| d.get_temp::<(u64, u64, bool)>(id))
        .filter(|(_, l, _)| pass <= l + 3)
        .unwrap_or((pass, pass, false));
    if !edit.has_focus() {
        edit.request_focus();
    }
    if seen {
        *hold = false;
        ui.data_mut(|d| d.remove::<(u64, u64, bool)>(id));
    } else {
        ui.data_mut(|d| d.insert_temp(id, (first, pass, pass > first && released)));
    }
}
