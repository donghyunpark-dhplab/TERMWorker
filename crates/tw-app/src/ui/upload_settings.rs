//! The "Upload to board" group of the session dialog (SSH only): the files to upload, the board folder and the
//! steps before and after the copy. The group is a fold under the terminal options; pressing
//! [Upload to board] without settings opens the dialog with it unfolded and scrolled into view.

use std::path::PathBuf;

use eframe::egui::{self, Align, RichText, TextEdit, Ui};
use tw_model::upload::{UploadConfig, UploadStep};
use worker_ui::fold::Fold;
use worker_ui::icons::{Icon as WIcon, ICON_SMALL};
use worker_ui::widgets::{icon_only_button, text_input, text_width, FormGrid};

use crate::i18n::t;
use crate::icons::Icon;

/// What the group keeps besides the settings: the text of the files field (a half-typed line stays as typed),
/// and what the app has to do for it.
#[derive(Debug, Default)]
pub struct UploadUi {
    files_text: String,
    /// Unfold the group and scroll to it (the frame after this is set).
    pub focus: bool,
    /// [Browse…] was pressed: the app opens the file dialog and answers with [`UploadUi::add_files`].
    pub browse: bool,
}

impl UploadUi {
    pub fn new(config: &UploadConfig) -> UploadUi {
        UploadUi { files_text: config.files.join("\n"), focus: false, browse: false }
    }

    /// The files of the dialog's answer are added under the lines there.
    pub fn add_files(&mut self, config: &mut UploadConfig, paths: &[PathBuf]) {
        for p in paths {
            let line = p.display().to_string();
            if !self.files_text.lines().any(|l| l.trim() == line) {
                if !self.files_text.is_empty() && !self.files_text.ends_with('\n') {
                    self.files_text.push('\n');
                }
                self.files_text.push_str(&line);
            }
        }
        config.files = lines_of(&self.files_text);
    }
}

fn lines_of(text: &str) -> Vec<String> {
    text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect()
}

/// Draws the group inside the form of the dialog. `grid` is the form's grid (its label column).
pub fn group(ui: &mut Ui, state: &mut UploadUi, config: &mut UploadConfig, grid: &FormGrid) {
    let open = state.focus.then_some(true);
    let shown = Fold::new(t("upload.group")).id_salt("upload-group").open(open).show(ui, |ui| {
        // The fold indents its body; the grid is as wide as the room left.
        let inner = FormGrid::new(grid.label_width, grid.input_width - 18.0);
        inner.row(ui, t("upload.files"), None, None, |ui| {
            let edit = worker_ui::widgets::text_edit(
                ui,
                TextEdit::multiline(&mut state.files_text)
                    .desired_rows(3)
                    .desired_width(ui.available_width())
                    .hint_text(t("upload.files_ph"))
                    .font(egui::TextStyle::Monospace),
                false,
            );
            if ui.add(edit).changed() {
                config.files = lines_of(&state.files_text);
            }
        });
        inner.below(ui, |ui| {
            ui.add(egui::Label::new(RichText::new(t("upload.files_hint")).small().weak()).wrap());
            if crate::files::SUPPORTED && worker_ui::widgets::button(ui, t("upload.btn_browse")).clicked() {
                state.browse = true;
            }
        });
        inner.row(ui, t("upload.remote_dir"), None, None, |ui| {
            text_input(ui, &mut config.remote_dir, "/tmp", false);
        });
        ui.add_space(6.0);
        // One width for the command fields of both tables, taken once from the room of the group.
        let command_w = command_width(ui);
        steps(ui, "upload-before", t("upload.before"), &mut config.before, command_w);
        ui.add_space(6.0);
        steps(ui, "upload-after", t("upload.after"), &mut config.after, command_w);
        ui.add_space(4.0);
        ui.add(egui::Label::new(RichText::new(t("upload.help")).small().weak()).wrap());
        ui.add(egui::Label::new(RichText::new(t("upload.placeholders")).small().weak()).wrap());
    });
    if state.focus {
        state.focus = false;
        shown.header.scroll_to_me(Some(Align::TOP));
    }
}

/// The width of a command field: what is left of the group's width after the other widgets of a step row.
fn command_width(ui: &Ui) -> f32 {
    let sp = ui.spacing().item_spacing.x;
    let box_w = ui.spacing().interact_size.x.clamp(20.0, 24.0);
    let cont_w = text_width(ui, t("upload.continue"), egui::TextStyle::Body) + 30.0;
    (ui.available_width() - box_w - cont_w - 3.0 * crate::util::icon_button_side(ui, ICON_SMALL) - 6.0 * sp).max(80.0)
}

/// One table of steps: enabled, command, "Continue on failure", up, down, delete; [Add step] under it.
fn steps(ui: &mut Ui, id: &str, title: &str, list: &mut Vec<UploadStep>, command_w: f32) {
    ui.push_id(id, |ui| {
        let h = worker_ui::theme::FIELD_HEIGHT;
        ui.label(RichText::new(title).strong());
        let mut mv: Option<(usize, isize)> = None;
        let mut delete: Option<usize> = None;
        if list.is_empty() {
            ui.label(RichText::new(t("upload.steps_empty")).weak());
        }
        let n = list.len();
        for (i, step) in list.iter_mut().enumerate() {
            ui.push_id(i, |ui| {
                ui.horizontal(|ui| {
                    let was = step.enabled;
                    let on =
                        worker_ui::widgets::checkbox(ui, &mut step.enabled, "").on_hover_text(t("upload.step_on_tip"));
                    on.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::CheckBox,
                            true,
                            was,
                            format!("{} {}", t("upload.step_on_tip"), i + 1),
                        )
                    });
                    ui.allocate_ui(egui::vec2(command_w, h), |ui| {
                        ui.add_enabled_ui(step.enabled, |ui| {
                            text_input(ui, &mut step.command, t("upload.cmd_ph"), false);
                        });
                    });
                    worker_ui::widgets::checkbox(ui, &mut step.continue_on_fail, t("upload.continue"))
                        .on_hover_text(t("upload.continue_tip"));
                    ui.add_enabled_ui(i > 0, |ui| {
                        if icon_only_button(ui, Icon::ChevronUp, ICON_SMALL, t("upload.step_up_tip")).clicked() {
                            mv = Some((i, -1));
                        }
                    });
                    ui.add_enabled_ui(i + 1 < n, |ui| {
                        if icon_only_button(ui, WIcon::ChevronDown, ICON_SMALL, t("upload.step_down_tip")).clicked() {
                            mv = Some((i, 1));
                        }
                    });
                    if icon_only_button(ui, Icon::Trash, ICON_SMALL, t("upload.step_delete_tip")).clicked() {
                        delete = Some(i);
                    }
                });
            });
        }
        if let Some((i, d)) = mv {
            let j = i as isize + d;
            if j >= 0 && (j as usize) < list.len() {
                list.swap(i, j as usize);
            }
        }
        if let Some(i) = delete {
            list.remove(i);
        }
        if worker_ui::widgets::button(ui, t("upload.btn_add_step")).clicked() {
            list.push(UploadStep::default());
        }
    });
}
