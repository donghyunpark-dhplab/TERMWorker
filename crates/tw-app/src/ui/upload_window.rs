//! The result window of "Upload to board": an in-app window of its own per run (not modal, the terminal stays
//! usable). It lists the picked files, one block per step (status, exit code, stdout and stderr apart), the
//! SCP progress and the overall result, with [Stop] while it runs and [Run again] and [Close] after it.
//! Nothing is written into the shell tab.

use chrono::{DateTime, Local};
use eframe::egui::{self, Color32, Context, Id, RichText, ScrollArea, TextStyle, TextWrapMode, Ui};
use tw_core::upload::Phase;
use worker_ui::dialog::right_row;
use worker_ui::widgets::{paint_dot, state_color, StateColor};

use crate::i18n::{t, tf};
use crate::upload_run::{lossy, size_text, Outcome, RunView, StepRow, StepStatus};

/// What the user chose in the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UploadAction {
    Stop,
    RunAgain,
    Close,
}

/// The height an output may take before it scrolls.
const OUTPUT_HEIGHT: f32 = 96.0;

fn status_dot(s: StepStatus) -> StateColor {
    match s {
        StepStatus::Ok => StateColor::Green,
        StepStatus::Running | StepStatus::Continued => StateColor::Yellow,
        StepStatus::Failed => StateColor::Red,
        StepStatus::NotRun | StepStatus::Stopped => StateColor::Gray,
    }
}

fn status_text(row: &StepRow) -> &'static str {
    match row.status {
        StepStatus::NotRun => t("upload.step_not_run"),
        StepStatus::Running => t("upload.step_running"),
        StepStatus::Ok => t("upload.step_ok"),
        StepStatus::Failed => t("upload.step_failed"),
        StepStatus::Continued => t("upload.step_continued"),
        StepStatus::Stopped => t("upload.step_stopped"),
    }
}

/// Draws the window of `run`. `run_again_blocked`: why [Run again] cannot be pressed now (none: it can).
pub fn show(ctx: &Context, run: &RunView, run_again_blocked: Option<&str>) -> Vec<UploadAction> {
    let mut actions = Vec::new();
    let title = tf("upload.title", &[("tab", &run.tab_title)]);
    let running = run.running();
    let mut open = true;
    // Inside the app window: opens centred, never taller or wider than it, so the buttons stay in view.
    let area = ctx.content_rect().shrink(8.0);
    let size = egui::vec2(580.0f32.min(area.width()), 420.0f32.min(area.height()));
    let mut window = egui::Window::new(title)
        .id(Id::unique(("upload-window", run.uid)))
        .default_size(size)
        .default_pos(area.center() - size / 2.0)
        .max_size(area.size())
        .constrain_to(area)
        .resizable(true)
        .collapsible(true);
    // The title bar's close button only when nothing runs.
    if !running {
        window = window.open(&mut open);
    }
    window.show(ctx, |ui| {
        let buttons_h = 76.0;
        let room = (ui.available_height() - buttons_h).max(120.0);
        ScrollArea::vertical().id_salt("upload-body").auto_shrink([false, false]).max_height(room).show(ui, |ui| {
            body(ui, run);
        });
        ui.separator();
        result_row(ui, run);
        right_row(ui, |ui| {
            let close =
                ui.add_enabled(!running, egui::Button::new(worker_ui::widgets::button_text(ui, t("common.btn_close"))));
            let close = if running { close.on_disabled_hover_text(t("upload.close_wait")) } else { close };
            if close.clicked() {
                actions.push(UploadAction::Close);
            }
            let again = ui.add_enabled(
                run_again_blocked.is_none() && !running,
                egui::Button::new(worker_ui::widgets::button_text(ui, t("upload.btn_run_again"))),
            );
            let again = match (running, run_again_blocked) {
                (true, _) => again.on_disabled_hover_text(t("upload.run_again_wait")),
                (false, Some(why)) => again.on_disabled_hover_text(why),
                (false, None) => again,
            };
            if again.clicked() {
                actions.push(UploadAction::RunAgain);
            }
            if running && worker_ui::widgets::button(ui, t("tftp.btn_stop")).clicked() {
                actions.push(UploadAction::Stop);
            }
        });
    });
    if !open && !running {
        actions.push(UploadAction::Close);
    }
    actions
}

fn body(ui: &mut Ui, run: &RunView) {
    ui.label(RichText::new(t("upload.file_heading")).strong());
    if run.picked.is_empty() {
        let text = if run.running() { t("upload.file_waiting") } else { t("upload.no_output") };
        ui.label(RichText::new(text).weak());
    }
    for p in &run.picked {
        let name =
            p.path.file_name().map_or_else(|| p.path.display().to_string(), |n| n.to_string_lossy().into_owned());
        ui.add(egui::Label::new(crate::theme::data(ui, name).monospace()).wrap())
            .on_hover_text(p.path.display().to_string());
        let time: DateTime<Local> = p.modified.into();
        let mut info = format!("{} · {}", time.format("%Y-%m-%d %H:%M:%S"), size_text(p.size));
        let shown = p.path.display().to_string();
        if p.pattern != shown && !p.pattern.is_empty() {
            info = format!("{info} · {}", tf("upload.file_pattern", &[("pattern", &p.pattern)]));
        }
        ui.label(RichText::new(info).small().weak());
    }
    ui.add_space(6.0);
    for row in run.steps.iter().filter(|s| s.phase == Phase::Before) {
        step(ui, row);
    }
    copies(ui, run);
    for row in run.steps.iter().filter(|s| s.phase == Phase::After) {
        step(ui, row);
    }
}

fn step(ui: &mut Ui, row: &StepRow) {
    ui.push_id((row.phase as u8, row.index), |ui| {
        ui.horizontal(|ui| {
            paint_dot(ui, status_dot(row.status));
            let name = match row.phase {
                Phase::Before => tf("upload.before_n", &[("n", &(row.index + 1).to_string())]),
                Phase::After => tf("upload.after_n", &[("n", &(row.index + 1).to_string())]),
            };
            ui.label(RichText::new(name).strong());
            ui.label(crate::theme::data(ui, status_text(row)));
            if row.no_code {
                if row.status != StepStatus::NotRun && row.status != StepStatus::Running {
                    ui.label(RichText::new(t("upload.no_exit_code")).color(state_color(StateColor::Red)));
                }
            } else if let Some(code) = row.code {
                ui.label(RichText::new(tf("upload.exit_code", &[("code", &code.to_string())])).weak());
            }
        });
        if !row.command.is_empty() {
            ui.add(egui::Label::new(RichText::new(&row.command).monospace().weak()).wrap_mode(TextWrapMode::Extend));
        }
        output(ui, "stdout", t("upload.stdout"), &row.stdout, ui.visuals().text_color());
        output(ui, "stderr", t("upload.stderr"), &row.stderr, state_color(StateColor::Red));
        if row.cut {
            ui.label(RichText::new(t("upload.output_cut")).small().weak());
        }
        ui.add_space(4.0);
    });
}

/// One stream of a step in a box of its own that scrolls; nothing when the stream has no bytes.
fn output(ui: &mut Ui, id: &str, name: &str, bytes: &[u8], colour: Color32) {
    if bytes.is_empty() {
        return;
    }
    ui.label(RichText::new(name).small().weak());
    let text = lossy(bytes);
    let font = TextStyle::Monospace.resolve(ui.style());
    ScrollArea::both().id_salt(id).max_height(OUTPUT_HEIGHT).auto_shrink([true, true]).show(ui, |ui| {
        ui.add(
            egui::Label::new(RichText::new(text).font(font).color(colour))
                .selectable(true)
                .wrap_mode(TextWrapMode::Extend),
        );
    });
}

fn copies(ui: &mut Ui, run: &RunView) {
    if run.copies.is_empty() {
        return;
    }
    ui.label(RichText::new(tf("upload.copy_heading", &[("dir", &run.config.remote_dir)])).strong());
    for c in &run.copies {
        let frac = if c.total == 0 { 0.0 } else { (c.sent as f32 / c.total as f32).clamp(0.0, 1.0) };
        ui.label(crate::theme::data(ui, format!("{} · {} / {}", c.file, size_text(c.sent), size_text(c.total))));
        ui.add(egui::ProgressBar::new(frac).desired_width(ui.available_width().min(520.0)).show_percentage());
        if let Some(path) = &c.remote_path {
            ui.label(RichText::new(format!("\u{2192} {path}")).monospace().weak());
        }
    }
    ui.add_space(4.0);
}

fn result_row(ui: &mut Ui, run: &RunView) {
    ui.horizontal(|ui| {
        let (dot, text) = match &run.outcome {
            Outcome::Running => (StateColor::Yellow, t("upload.result_running").to_string()),
            Outcome::Ok => (StateColor::Green, t("upload.result_ok").to_string()),
            Outcome::Stopped => (StateColor::Gray, t("upload.result_stopped").to_string()),
            Outcome::Failed(error) => {
                let why = error.as_ref().map(crate::i18n::msg).or_else(|| {
                    run.failed_step().map(|s| {
                        let n = (s.index + 1).to_string();
                        let key = if s.phase == Phase::Before { "upload.before_n" } else { "upload.after_n" };
                        tf(key, &[("n", &n)])
                    })
                });
                let text = match why {
                    Some(reason) => tf("upload.result_failed_why", &[("reason", &reason)]),
                    None => t("upload.result_failed").to_string(),
                };
                (StateColor::Red, text)
            }
        };
        paint_dot(ui, dot);
        ui.label(RichText::new(text).strong());
    });
    if matches!(run.outcome, Outcome::Stopped) {
        ui.add(egui::Label::new(RichText::new(t("upload.stopped_note")).small().weak()).wrap());
    }
}
