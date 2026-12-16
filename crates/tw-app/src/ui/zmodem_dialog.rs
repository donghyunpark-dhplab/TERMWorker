//! The question of a ZMODEM request (0.3.2 `ZmodemDialog`): the remote side ran `sz` (we receive: the dialog
//! offers a folder, remembered even when the request is declined) or `rz` (we send: it asks for the files).

use eframe::egui::{self, Context, RichText, TextEdit};
use worker_ui::dialog::{Answer, Dialog, DialogButtons};
use worker_ui::icons::{Icon as WIcon, ICON_SMALL};
use worker_ui::widgets::icon_only_button;

use crate::i18n::t;
use crate::xfer::ZmodemUi;

pub const WIDTH: f32 = 480.0;

/// What the user did with the question this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZmodemAnswer {
    /// Receive into the folder shown, or go on to choose the files to send.
    Accept,
    /// Turned down (the button, the close button or Escape).
    Decline,
    /// The folder button: choose another folder.
    PickFolder,
}

/// The dialog while the request waits. `remote_sends`: the remote side sends (we receive).
pub fn show(ctx: &Context, remote_sends: bool, state: &ZmodemUi) -> Option<ZmodemAnswer> {
    let title = t(if remote_sends { "zmodem.title_receive" } else { "zmodem.title_send" });
    let primary = t(if remote_sends { "zmodem.btn_receive" } else { "zmodem.btn_choose" });
    let no_dir = remote_sends && state.dir.as_deref().is_none_or(str::is_empty);
    let blocked = if state.picking {
        Some(t("zmodem.picking_tip"))
    } else if no_dir {
        Some(t("zmodem.save_to"))
    } else {
        None
    };
    let buttons = DialogButtons::new(primary, t("zmodem.btn_decline")).blocked(blocked);
    let mut open = true;
    let mut folder = false;
    let shown = Dialog::new(("zmodem", remote_sends), title, WIDTH).show(ctx, &mut open, &buttons, |ui| {
        ui.add(egui::Label::new(t(if remote_sends { "zmodem.text_receive" } else { "zmodem.text_send" })).wrap());
        if remote_sends {
            ui.label(RichText::new(t("zmodem.save_to")).strong());
            ui.horizontal(|ui| {
                let mut dir = state.dir.clone().unwrap_or_default();
                let button = ui.spacing().interact_size.y + ui.spacing().item_spacing.x;
                ui.add(worker_ui::widgets::text_edit(
                    ui,
                    TextEdit::singleline(&mut dir)
                        .interactive(false)
                        .font(egui::TextStyle::Monospace)
                        .desired_width((ui.available_width() - button).max(80.0)),
                    false,
                ));
                ui.add_enabled_ui(!state.picking, |ui| {
                    if icon_only_button(ui, WIcon::FolderOpen, ICON_SMALL, t("zmodem.choose_folder_tip")).clicked() {
                        folder = true;
                    }
                });
            });
            ui.add(egui::Label::new(RichText::new(t("zmodem.hint_keep")).small().weak()).wrap());
        }
    })?;
    match shown.answer {
        Some(Answer::Primary) => Some(ZmodemAnswer::Accept),
        Some(Answer::Cancel) => Some(ZmodemAnswer::Decline),
        None if folder => Some(ZmodemAnswer::PickFolder),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{self, Lang};
    use crate::testkit;
    use eframe::egui::vec2;

    fn run(
        ctx: &Context,
        remote_sends: bool,
        state: &ZmodemUi,
        events: Vec<egui::Event>,
    ) -> (Option<ZmodemAnswer>, egui::FullOutput) {
        let mut answer = None;
        let out = testkit::frame(ctx, vec2(900.0, 600.0), events, |ui| {
            answer = answer.or(show(ui.ctx(), remote_sends, state));
        });
        (answer, out)
    }

    fn settle(ctx: &Context, remote_sends: bool, state: &ZmodemUi) -> egui::FullOutput {
        let mut out = run(ctx, remote_sends, state, Vec::new()).1;
        for _ in 0..2 {
            out = run(ctx, remote_sends, state, Vec::new()).1;
        }
        out
    }

    #[test]
    fn the_receive_question_shows_the_folder_and_the_send_question_asks_for_files() {
        for lang in [Lang::En, Lang::Ko] {
            let _l = i18n::test_lang(lang);
            let ctx = testkit::ctx();
            let state = ZmodemUi { dir: Some(r"D:Received".into()), picking: false };
            let out = settle(&ctx, true, &state);
            for key in ["zmodem.title_receive", "zmodem.text_receive", "zmodem.save_to", "zmodem.hint_keep"] {
                assert!(testkit::has_text(&out, i18n::t(key)), "{lang:?} {key}: {:?}", testkit::texts(&out));
            }
            assert!(testkit::has_text(&out, r"D:Received"));
            assert!(testkit::button(&out, i18n::t("zmodem.btn_receive")).is_some_and(|(_, off)| !off));
            assert!(testkit::button(&out, i18n::t("zmodem.choose_folder_tip")).is_some());
            // BTN-3: the cancelling answer is left of the primary one.
            let decline = testkit::button(&out, i18n::t("zmodem.btn_decline")).unwrap().0;
            let receive = testkit::button(&out, i18n::t("zmodem.btn_receive")).unwrap().0;
            assert!(decline.x < receive.x, "{lang:?}");

            let out = settle(&ctx, false, &state);
            assert!(testkit::has_text(&out, i18n::t("zmodem.title_send")), "{lang:?}");
            assert!(testkit::has_text(&out, i18n::t("zmodem.text_send")));
            assert!(testkit::button(&out, i18n::t("zmodem.btn_choose")).is_some());
            assert!(
                testkit::button(&out, i18n::t("zmodem.choose_folder_tip")).is_none(),
                "no folder to choose when sending"
            );
        }
    }

    #[test]
    fn the_buttons_answer_and_a_dialog_that_is_open_blocks_a_second_one() {
        let _l = i18n::test_lang(Lang::En);
        let state = ZmodemUi { dir: Some("/srv/received".into()), picking: false };
        for (name, want) in [
            ("Decline", ZmodemAnswer::Decline),
            ("Receive", ZmodemAnswer::Accept),
            ("Choose folder", ZmodemAnswer::PickFolder),
        ] {
            let ctx = testkit::ctx();
            let out = settle(&ctx, true, &state);
            let (at, _) = testkit::button(&out, name).unwrap_or_else(|| panic!("{name}: {:?}", testkit::texts(&out)));
            let mut got = None;
            for events in testkit::pointer_click(at) {
                got = got.or(run(&ctx, true, &state, events).0);
            }
            assert_eq!(got, Some(want), "{name}");
        }
        // While a dialog is open (`picking`) Receive and the folder button are held.
        let busy = ZmodemUi { picking: true, ..state.clone() };
        let ctx = testkit::ctx();
        let out = settle(&ctx, true, &busy);
        assert!(testkit::button(&out, "Receive").unwrap().1, "Receive is disabled while a dialog is open");
        // No folder known: Receive waits too.
        let none = ZmodemUi::default();
        let out = settle(&ctx, true, &none);
        assert!(testkit::button(&out, "Receive").unwrap().1);
    }
}
