//! The Simulator's rule table and the action editor under it (0.3.2 `SimulatorPanel.tsx`, `RuleTable` and
//! `ActionEditor`). They edit the rules of a `SimTab` in place; what needs the app (delete with a question)
//! is returned as a [`SimAction`]. The order of rows and actions is changed after the frame, so a frame never
//! draws a list it is changing.

use std::collections::HashMap;

use eframe::egui::{self, Label, Rect, RichText, Sense, Ui};
use tw_model::sim::{
    field_key, new_action, new_rule, summary_msg, trigger_msg, Action, ActionType, IfRunning, PatternKind, Rule,
    TriggerKind, Until, CONTROL_CHARS, LIMIT_COUNT, LIMIT_SLEEP_MS,
};
use tw_model::simstore::SimTab;
use worker_ui::icons::{Icon as WIcon, ICON_SMALL};
use worker_ui::theme::palette_of;
use worker_ui::widgets::{icon_only_button, text_input};

use crate::i18n::{t, tf};
use crate::icons::Icon;
use crate::ui::sim_panel::SimAction;

/// The fixed columns of the table take about this much; "Do" gets what is left.
const FIXED_COLUMNS: f32 = 730.0;
/// The width of a pattern, text and hex field.
const VALUE_WIDTH: f32 = 170.0;
const TEXT_WIDTH: f32 = 280.0;
const NUMBER_WIDTH: f32 = 90.0;
/// How far a nested action is indented, per level.
const INDENT: f32 = 22.0;

/// Problems by field (`field_key`), for marking fields.
pub type Marks = HashMap<String, String>;

pub fn trigger_label(kind: TriggerKind) -> &'static str {
    match kind {
        TriggerKind::Text => t("sim.kind_text"),
        TriggerKind::Char => t("sim.kind_char"),
        TriggerKind::Hex => t("sim.kind_hex"),
        TriggerKind::Byte => t("sim.kind_byte"),
        TriggerKind::Start => t("sim.kind_start"),
    }
}

fn pattern_label(kind: PatternKind) -> &'static str {
    match kind {
        PatternKind::Text => t("sim.kind_text"),
        PatternKind::Char => t("sim.kind_char"),
        PatternKind::Hex => t("sim.kind_hex"),
        PatternKind::Byte => t("sim.kind_byte"),
    }
}

pub fn action_label(a: ActionType) -> &'static str {
    match a {
        ActionType::SendText => t("sim.act_send_text"),
        ActionType::SendHex => t("sim.act_send_hex"),
        ActionType::Sleep => t("sim.act_sleep"),
        ActionType::Repeat => t("sim.act_repeat"),
        ActionType::RepeatUntil => t("sim.act_repeat_until"),
        ActionType::WaitFor => t("sim.act_wait_for"),
        ActionType::Log => t("sim.act_log"),
        ActionType::Stop => t("sim.act_stop"),
    }
}

fn action_hint(a: ActionType) -> &'static str {
    match a {
        ActionType::SendText => t("sim.hint_send_text"),
        ActionType::SendHex => t("sim.hint_send_hex"),
        ActionType::Sleep => t("sim.hint_sleep"),
        ActionType::Repeat => t("sim.hint_repeat"),
        ActionType::RepeatUntil => t("sim.hint_repeat_until"),
        ActionType::WaitFor => t("sim.hint_wait_for"),
        ActionType::Log => t("sim.hint_log"),
        ActionType::Stop => t("sim.hint_stop"),
    }
}

/// The type of an action, for its label.
pub fn type_of(a: &Action) -> ActionType {
    match a {
        Action::SendText { .. } => ActionType::SendText,
        Action::SendHex { .. } => ActionType::SendHex,
        Action::Sleep { .. } => ActionType::Sleep,
        Action::Repeat { .. } => ActionType::Repeat,
        Action::RepeatUntil { .. } => ActionType::RepeatUntil,
        Action::WaitFor { .. } => ActionType::WaitFor,
        Action::Log { .. } => ActionType::Log,
        Action::Stop => ActionType::Stop,
    }
}

fn value_hint(kind: TriggerKind) -> &'static str {
    match kind {
        TriggerKind::Text => t("sim.hint_text"),
        TriggerKind::Char => t("sim.hint_char"),
        TriggerKind::Hex => t("sim.hint_hex"),
        TriggerKind::Byte => t("sim.hint_byte"),
        TriggerKind::Start => t("sim.hint_start"),
    }
}

fn value_placeholder(kind: TriggerKind) -> &'static str {
    match kind {
        TriggerKind::Text => "AT\\r",
        TriggerKind::Char => t("sim.ph_char"),
        TriggerKind::Hex => "AA 55 ?? 01",
        TriggerKind::Byte => "05",
        TriggerKind::Start => "",
    }
}

fn pattern_trigger_kind(kind: PatternKind) -> TriggerKind {
    match kind {
        PatternKind::Text => TriggerKind::Text,
        PatternKind::Char => TriggerKind::Char,
        PatternKind::Hex => TriggerKind::Hex,
        PatternKind::Byte => TriggerKind::Byte,
    }
}

/// A text field of fixed `width`, with the error border and the problem (or the hint) as its tooltip.
fn field(ui: &mut Ui, value: &mut String, hint: &str, error: Option<&str>, tip: &str, width: f32) -> egui::Response {
    ui.allocate_ui(egui::vec2(width, ui.spacing().interact_size.y), |ui| {
        text_input(ui, value, hint, error.is_some()).on_hover_text(error.unwrap_or(tip))
    })
    .inner
}

/// A number that may be missing. The text being typed lives in the context's memory; it is read again from
/// the value whenever the two disagree (the value changed elsewhere). Empty or not a number: no value, which
/// the checker reports.
fn number_field(ui: &mut Ui, salt: &str, value: &mut Option<f64>, error: Option<&str>, hint: &str, tip: &str) -> bool {
    fn show(v: Option<f64>) -> String {
        match v {
            None => String::new(),
            Some(x) if x.fract() == 0.0 && x.abs() < 9.0e15 => format!("{}", x as i64),
            Some(x) => format!("{x}"),
        }
    }
    fn parse(s: &str) -> Option<f64> {
        s.trim().parse::<f64>().ok().filter(|x| x.is_finite())
    }
    let id = ui.make_persistent_id(("sim-number", salt));
    let mut buf = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| show(*value));
    if parse(&buf) != *value {
        buf = show(*value);
    }
    let r = ui.push_id(id, |ui| field(ui, &mut buf, hint, error, tip, NUMBER_WIDTH)).inner;
    let changed = r.changed();
    if changed {
        *value = parse(&buf);
    }
    ui.data_mut(|d| d.insert_temp(id, buf));
    changed
}

fn unit(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).weak());
}

// ------------------------------------------------------------------ the rule table

/// The rule table. Hits are shown for enabled rules while a run is known.
pub fn rule_table(ui: &mut Ui, tab: &mut SimTab, marks: &Marks, out: &mut Vec<SimAction>) {
    // The rows hold input fields (34): the combo boxes and the other cells take that height too, so a
    // row's cells line up at the top and the bottom.
    ui.spacing_mut().interact_size.y = worker_ui::theme::FIELD_HEIGHT;
    let error = palette_of(ui).error_text;
    let do_w = (ui.available_width() - FIXED_COLUMNS).clamp(140.0, 640.0);
    let show_hits = tab.run.is_some();
    let SimTab { file, selected, hits, .. } = tab;
    let rules = &mut file.rules;
    let mut mv: Option<(usize, isize)> = None;
    let mut delete: Option<usize> = None;
    let mut pick: Option<usize> = None;
    // Each row's area (the union of its cells): a click anywhere on a row selects its rule, as the
    // 0.3.2 table row did.
    let mut rows: Vec<Rect> = Vec::new();
    egui::Grid::new("sim-rules").num_columns(7).spacing([8.0, 4.0]).show(ui, |ui| {
        ui.label(RichText::new(t("sim.col_on")).strong()).on_hover_text(t("sim.col_on_tip"));
        ui.label(RichText::new("#").strong());
        ui.label(RichText::new(t("sim.col_when")).strong());
        ui.label(RichText::new(t("sim.col_do")).strong());
        ui.label(RichText::new(t("sim.col_if")).strong());
        ui.label(RichText::new(t("sim.col_hits")).strong());
        ui.label("");
        ui.end_row();
        let n = rules.len();
        for (i, r) in rules.iter_mut().enumerate() {
            let on = *selected == Some(i);
            let bad = marks.keys().any(|k| k.starts_with(&format!("{i}/")));
            let trigger_error = marks.get(&field_key(i, None, "trigger")).cloned();
            let sum = crate::i18n::model_msg(&summary_msg(&r.actions));
            let was = r.enabled;
            let mut en = r.enabled;
            let cb = worker_ui::widgets::checkbox(ui, &mut en, "").on_hover_text(t("sim.col_on_tip"));
            cb.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::CheckBox, true, was, format!("{} {}", t("sim.col_on"), i + 1))
            });
            r.enabled = en;
            let mut row = cb.rect;
            let mut num = RichText::new((i + 1).to_string());
            if bad {
                num = num.color(error);
            }
            let number = ui.selectable_label(on, num);
            if number.clicked() {
                pick = Some(i);
            }
            row = row.union(number.rect);
            // When received
            let when = ui.horizontal(|ui| {
                let before = r.trigger.kind;
                egui::ComboBox::from_id_salt(("sim-kind", i))
                    .selected_text(trigger_label(before))
                    .width(120.0)
                    .show_ui(ui, |ui| {
                        worker_ui::widgets::menu_items(ui);
                        for k in [
                            TriggerKind::Text,
                            TriggerKind::Char,
                            TriggerKind::Hex,
                            TriggerKind::Byte,
                            TriggerKind::Start,
                        ] {
                            ui.selectable_value(&mut r.trigger.kind, k, trigger_label(k));
                        }
                    });
                if r.trigger.kind != TriggerKind::Start {
                    let kind = r.trigger.kind;
                    value_field(ui, kind, &mut r.trigger.value, trigger_error.as_deref());
                }
            });
            row = row.union(when.response.rect);
            // Do
            let what = ui.allocate_ui(egui::vec2(do_w, ui.spacing().interact_size.y), |ui| {
                ui.set_min_width(do_w);
                let l = ui.add(Label::new(crate::theme::data(ui, sum.as_str())).truncate().sense(Sense::click()));
                if l.clicked() {
                    pick = Some(i);
                }
                l.on_hover_text(&sum);
            });
            row = row.union(what.response.rect);
            // If running
            let queue = ui.add_enabled_ui(r.trigger.kind != TriggerKind::Start, |ui| {
                let label = match r.if_running {
                    IfRunning::Ignore => t("sim.if_ignore"),
                    IfRunning::Queue => t("sim.if_queue"),
                };
                egui::ComboBox::from_id_salt(("sim-if", i))
                    .selected_text(label)
                    .width(110.0)
                    .show_ui(ui, |ui| {
                        worker_ui::widgets::menu_items(ui);
                        ui.selectable_value(&mut r.if_running, IfRunning::Ignore, t("sim.if_ignore"));
                        ui.selectable_value(&mut r.if_running, IfRunning::Queue, t("sim.if_queue"));
                    })
                    .response
                    .on_hover_text(t("sim.if_tip"));
            });
            row = row.union(queue.response.rect);
            // Hits
            let hit = if show_hits && r.enabled {
                hits.get(&(i + 1)).copied().unwrap_or(0).to_string()
            } else {
                "–".into()
            };
            row = row.union(ui.label(crate::theme::data(ui, hit).monospace()).rect);
            // Move up, down, delete
            let tools = ui.horizontal(|ui| {
                ui.add_enabled_ui(i > 0, |ui| {
                    if icon_only_button(ui, Icon::ChevronUp, ICON_SMALL, t("sim.rule_up_tip")).clicked() {
                        mv = Some((i, -1));
                    }
                });
                ui.add_enabled_ui(i + 1 < n, |ui| {
                    if icon_only_button(ui, WIcon::ChevronDown, ICON_SMALL, t("sim.rule_down_tip")).clicked() {
                        mv = Some((i, 1));
                    }
                });
                if icon_only_button(ui, Icon::Trash, ICON_SMALL, t("sim.rule_delete_tip")).clicked() {
                    delete = Some(i);
                }
            });
            rows.push(row.union(tools.response.rect));
            ui.end_row();
        }
    });
    // A click on a row, on this layer (not on an open drop-down list above the table).
    let clicked_at = ui.input(|i| if i.pointer.primary_clicked() { i.pointer.interact_pos() } else { None });
    if let Some(at) = clicked_at.filter(|at| ui.ctx().layer_id_at(*at) == Some(ui.layer_id())) {
        if let Some(i) = rows.iter().position(|r| r.contains(at)) {
            pick = pick.or(Some(i));
        }
    }
    // Selected first, so that a move or delete clicked on another row follows that row.
    if let Some(i) = pick {
        *selected = Some(i);
    }
    if let Some((i, d)) = mv {
        let j = i as isize + d;
        if j >= 0 && (j as usize) < rules.len() {
            let j = j as usize;
            rules.swap(i, j);
            if *selected == Some(i) {
                *selected = Some(j);
            } else if *selected == Some(j) {
                *selected = Some(i);
            }
        }
    }
    if let Some(i) = delete {
        if rules.get(i).is_some_and(|r| r.actions.is_empty()) {
            remove_rule(tab, i);
        } else {
            out.push(SimAction::DeleteRule(i));
        }
    }
}

/// [Add rule] and the hint, under the rule table and outside its scroll area, so the button is never cut.
pub fn add_rule_row(ui: &mut Ui, tab: &mut SimTab) {
    ui.horizontal(|ui| {
        if worker_ui::widgets::button(ui, t("sim.btn_add_rule")).clicked() {
            tab.file.rules.push(new_rule());
            tab.selected = Some(tab.file.rules.len() - 1);
        }
        if tab.file.rules.len() > 1 {
            ui.label(RichText::new(t("sim.rules_hint")).small().weak());
        }
    });
}

/// Deletes rule `i`, keeping a sensible selection.
pub fn remove_rule(tab: &mut SimTab, i: usize) {
    if i >= tab.file.rules.len() {
        return;
    }
    tab.file.rules.remove(i);
    let n = tab.file.rules.len();
    if tab.selected.is_some_and(|s| s >= n) {
        tab.selected = n.checked_sub(1);
    }
}

// ------------------------------------------------------------------ the action editor

enum Op {
    Up,
    Down,
    Indent,
    Outdent,
    Delete,
    /// Append inside the repeat at the path.
    Add(Action),
}

/// The editor of the selected rule: its title, the add menu and the nested actions.
pub fn action_editor(ui: &mut Ui, tab: &mut SimTab, marks: &Marks) {
    let selected = tab.selected.filter(|i| *i < tab.file.rules.len());
    let Some(index) = selected else {
        let key = if tab.file.rules.is_empty() { "sim.empty_none" } else { "sim.empty_select" };
        ui.label(RichText::new(t(key)).weak());
        return;
    };
    let rule: &mut Rule = &mut tab.file.rules[index];
    let title = if rule.trigger.kind == TriggerKind::Start {
        tf("sim.editor_title_start", &[("n", &(index + 1).to_string())])
    } else {
        tf(
            "sim.editor_title",
            &[("n", &(index + 1).to_string()), ("what", &crate::i18n::model_msg(&trigger_msg(&rule.trigger)))],
        )
    };
    let mut ops: Vec<(Vec<usize>, Op)> = Vec::new();
    ui.horizontal(|ui| {
        ui.add(Label::new(RichText::new(&title).strong()).truncate()).on_hover_text(&title);
        add_menu(ui, t("sim.btn_add_action"), |a| ops.push((Vec::new(), Op::Add(a))));
    });
    ui.label(RichText::new(t("sim.placeholders")).small().weak());
    ui.add_space(2.0);
    if rule.actions.is_empty() {
        ui.label(RichText::new(t("sim.no_actions")).weak());
    }
    let mut path = Vec::new();
    list_ui(ui, &mut rule.actions, &mut path, index, marks, &mut ops);
    if let Some((path, op)) = ops.into_iter().next() {
        apply(&mut rule.actions, &path, op);
    }
}

fn add_menu(ui: &mut Ui, label: &str, mut add: impl FnMut(Action)) {
    ui.menu_button(worker_ui::widgets::button_text(ui, label), |ui| {
        worker_ui::widgets::menu_items(ui);
        for ty in ActionType::ALL {
            if worker_ui::widgets::button(ui, action_label(ty)).on_hover_text(action_hint(ty)).clicked() {
                add(new_action(ty));
                ui.close();
            }
        }
    });
}

fn list_ui(
    ui: &mut Ui,
    list: &mut [Action],
    path: &mut Vec<usize>,
    rule: usize,
    marks: &Marks,
    ops: &mut Vec<(Vec<usize>, Op)>,
) {
    let depth = path.len();
    let len = list.len();
    let prev_is_repeat: Vec<bool> = (0..len).map(|i| i > 0 && list[i - 1].is_repeat()).collect();
    for (i, a) in list.iter_mut().enumerate() {
        path.push(i);
        let here = path.clone();
        let err = |f: &str| marks.get(&field_key(rule, Some(&here), f)).cloned();
        let errors: Vec<String> = ["type", "text", "hex", "ms", "count", "max", "pattern", "timeoutMs"]
            .iter()
            .filter_map(|f| err(f))
            .collect();
        let bad_type = err("type").is_some();
        let error_colour = palette_of(ui).error_text;
        ui.push_id(path.clone(), |ui| {
            ui.horizontal(|ui| {
                ui.add_space(depth as f32 * INDENT);
                let mut label = RichText::new(action_label(type_of(a))).strong();
                if bad_type {
                    label = label.color(error_colour);
                }
                ui.label(label);
                fields(ui, a, &err);
                // Tools
                ui.add_enabled_ui(i > 0, |ui| {
                    if icon_only_button(ui, Icon::ChevronUp, ICON_SMALL, t("sim.up_tip")).clicked() {
                        ops.push((path.clone(), Op::Up));
                    }
                });
                ui.add_enabled_ui(i + 1 < len, |ui| {
                    if icon_only_button(ui, WIcon::ChevronDown, ICON_SMALL, t("sim.down_tip")).clicked() {
                        ops.push((path.clone(), Op::Down));
                    }
                });
                ui.add_enabled_ui(prev_is_repeat[i], |ui| {
                    if icon_only_button(ui, WIcon::ChevronRight, ICON_SMALL, t("sim.in_tip")).clicked() {
                        ops.push((path.clone(), Op::Indent));
                    }
                });
                ui.add_enabled_ui(depth > 0, |ui| {
                    if icon_only_button(ui, WIcon::ChevronLeft, ICON_SMALL, t("sim.out_tip")).clicked() {
                        ops.push((path.clone(), Op::Outdent));
                    }
                });
                if icon_only_button(ui, Icon::Trash, ICON_SMALL, t("sim.delete_tip")).clicked() {
                    ops.push((path.clone(), Op::Delete));
                }
            });
            for m in &errors {
                ui.horizontal(|ui| {
                    ui.add_space(depth as f32 * INDENT);
                    ui.add(Label::new(RichText::new(m).small().color(error_colour)).wrap());
                });
            }
            if a.is_repeat() {
                let empty = a.children().is_empty();
                if let Action::Repeat { actions, .. } | Action::RepeatUntil { actions, .. } = a {
                    list_ui(ui, actions, path, rule, marks, ops);
                }
                ui.horizontal(|ui| {
                    ui.add_space((depth + 1) as f32 * INDENT);
                    let here = path.clone();
                    add_menu(ui, t("sim.btn_add_inside"), |x| ops.push((here.clone(), Op::Add(x))));
                    if empty {
                        ui.label(RichText::new(t("sim.add_inside_empty")).small().weak());
                    }
                });
            }
        });
        path.pop();
    }
}

/// The fields of one action, in a row.
fn fields(ui: &mut Ui, a: &mut Action, err: &dyn Fn(&str) -> Option<String>) {
    match a {
        Action::SendText { text } => {
            field(ui, text, "OK\\r\\n", err("text").as_deref(), t("sim.hint_send_text"), TEXT_WIDTH);
        }
        Action::Log { text } => {
            field(ui, text, "got {rx}", err("text").as_deref(), t("sim.hint_log"), TEXT_WIDTH);
        }
        Action::SendHex { hex } => {
            field(ui, hex, t("sim.ph_send_hex"), err("hex").as_deref(), t("sim.hint_send_hex"), TEXT_WIDTH);
        }
        Action::Sleep { ms } => {
            number_field(ui, "ms", ms, err("ms").as_deref(), "", &limit_tip(LIMIT_SLEEP_MS));
            unit(ui, "ms");
        }
        Action::Repeat { count, .. } => {
            number_field(ui, "count", count, err("count").as_deref(), "", &limit_tip(LIMIT_COUNT));
            unit(ui, t("sim.unit_times"));
        }
        Action::RepeatUntil { until, pattern, max, .. } => {
            let label = |u: Until| if u == Until::Received { t("sim.until_received") } else { t("sim.until_stopped") };
            egui::ComboBox::from_id_salt("until").selected_text(label(*until)).width(100.0).show_ui(ui, |ui| {
                worker_ui::widgets::menu_items(ui);
                for u in [Until::Received, Until::Stopped] {
                    ui.selectable_value(until, u, label(u));
                }
            });
            if *until == Until::Received {
                pattern_fields(ui, "pattern", &mut pattern.kind, &mut pattern.value, err("pattern").as_deref());
            }
            unit(ui, t("sim.unit_at_most"));
            number_field(ui, "max", max, err("max").as_deref(), t("sim.no_limit"), &limit_tip(LIMIT_COUNT));
            unit(ui, t("sim.unit_times"));
        }
        Action::WaitFor { pattern, timeout_ms } => {
            pattern_fields(ui, "pattern", &mut pattern.kind, &mut pattern.value, err("pattern").as_deref());
            unit(ui, t("sim.unit_timeout"));
            number_field(ui, "timeout", timeout_ms, err("timeoutMs").as_deref(), "", t("sim.timeout_tip"));
            unit(ui, "ms");
        }
        Action::Stop => {
            ui.label(RichText::new(t("sim.hint_stop")).weak());
        }
    }
}

fn limit_tip((min, max): (f64, f64)) -> String {
    format!("{} – {}", min as i64, max as i64)
}

fn pattern_fields(ui: &mut Ui, salt: &str, kind: &mut PatternKind, value: &mut String, error: Option<&str>) {
    egui::ComboBox::from_id_salt((salt, "kind")).selected_text(pattern_label(*kind)).width(120.0).show_ui(ui, |ui| {
        worker_ui::widgets::menu_items(ui);
        for k in [PatternKind::Text, PatternKind::Char, PatternKind::Hex, PatternKind::Byte] {
            ui.selectable_value(kind, k, pattern_label(k));
        }
    });
    value_field(ui, pattern_trigger_kind(*kind), value, error);
}

/// The value field of a trigger or a wait pattern; a Char value offers the control character names.
fn value_field(ui: &mut Ui, kind: TriggerKind, value: &mut String, error: Option<&str>) {
    let r = field(ui, value, value_placeholder(kind), error, value_hint(kind), VALUE_WIDTH);
    if kind == TriggerKind::Char {
        control_names(ui, &r, value);
    }
}

/// The names of CONTROL_CHARS that fit what is typed (any part, any case), as the 0.3.2 field's
/// `<datalist>` offered them; empty once the value is a whole name.
pub fn control_name_matches(typed: &str) -> Vec<&'static str> {
    let typed = typed.trim().to_ascii_uppercase();
    if CONTROL_CHARS.iter().any(|(n, _)| *n == typed) {
        return Vec::new();
    }
    CONTROL_CHARS.iter().map(|(n, _)| *n).filter(|n| n.contains(typed.as_str())).collect()
}

/// A list under the field while it has the keyboard (and while the pointer is on the list, so that a
/// click on a name lands): a click puts the name in the field.
fn control_names(ui: &mut Ui, field: &egui::Response, value: &mut String) {
    let id = field.id.with("control-names");
    let names = control_name_matches(value);
    let ctx = ui.ctx().clone();
    let last: Option<Rect> = ctx.data(|d| d.get_temp(id));
    let on_list = last.is_some_and(|rect| ctx.input(|i| i.pointer.latest_pos().is_some_and(|p| rect.contains(p))));
    if names.is_empty() || !(field.has_focus() || on_list) {
        ctx.data_mut(|d| d.remove::<Rect>(id));
        return;
    }
    let mut picked = None;
    let shown = egui::Area::new(id)
        .order(egui::Order::Foreground)
        .fixed_pos(field.rect.left_bottom() + egui::vec2(0.0, 2.0))
        .show(&ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(field.rect.width());
                egui::ScrollArea::vertical().max_height(200.0).show(ui, |ui| {
                    for name in &names {
                        let item = ui.selectable_label(false, RichText::new(*name).monospace());
                        if item.clicked() {
                            picked = Some(*name);
                        }
                    }
                });
            });
        });
    if let Some(name) = picked {
        *value = name.to_string();
        ctx.data_mut(|d| d.remove::<Rect>(id));
    } else {
        ctx.data_mut(|d| d.insert_temp(id, shown.response.rect));
    }
}

// ------------------------------------------------------------------ changing the lists

fn list_at<'a>(mut list: &'a mut Vec<Action>, parent: &[usize]) -> Option<&'a mut Vec<Action>> {
    for &i in parent {
        list = match list.get_mut(i)? {
            Action::Repeat { actions, .. } | Action::RepeatUntil { actions, .. } => actions,
            _ => return None,
        };
    }
    Some(list)
}

fn apply(top: &mut Vec<Action>, path: &[usize], op: Op) {
    if let Op::Add(a) = op {
        if let Some(list) = list_at(top, path) {
            list.push(a);
        }
        return;
    }
    let Some((&i, parent)) = path.split_last() else { return };
    match op {
        Op::Up => {
            if let Some(list) = list_at(top, parent).filter(|l| i > 0 && i < l.len()) {
                list.swap(i, i - 1);
            }
        }
        Op::Down => {
            if let Some(list) = list_at(top, parent).filter(|l| i + 1 < l.len()) {
                list.swap(i, i + 1);
            }
        }
        Op::Delete => {
            if let Some(list) = list_at(top, parent).filter(|l| i < l.len()) {
                list.remove(i);
            }
        }
        Op::Indent => {
            let Some(list) = list_at(top, parent).filter(|l| i > 0 && i < l.len()) else { return };
            if !list[i - 1].is_repeat() {
                return;
            }
            let a = list.remove(i);
            if let Action::Repeat { actions, .. } | Action::RepeatUntil { actions, .. } = &mut list[i - 1] {
                actions.push(a);
            }
        }
        Op::Outdent => {
            let Some((&at, outer)) = parent.split_last() else { return };
            let a = match list_at(top, parent).filter(|l| i < l.len()) {
                Some(list) => list.remove(i),
                None => return,
            };
            if let Some(list) = list_at(top, outer) {
                list.insert((at + 1).min(list.len()), a);
            }
        }
        Op::Add(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(s: &str) -> Action {
        Action::SendText { text: s.into() }
    }

    fn repeat(children: Vec<Action>) -> Action {
        Action::Repeat { count: Some(2.0), actions: children }
    }

    #[test]
    fn actions_move_up_and_down_and_in_and_out_of_repeats() {
        let mut top = vec![text("a"), repeat(vec![text("b")]), text("c")];
        // c is moved into the repeat above it
        apply(&mut top, &[2], Op::Indent);
        assert_eq!(top, vec![text("a"), repeat(vec![text("b"), text("c")])]);
        // a cannot go into a repeat that is not above it
        apply(&mut top, &[0], Op::Indent);
        assert_eq!(top.len(), 2);
        // b moves down inside, then out of the repeat, after it
        apply(&mut top, &[1, 0], Op::Down);
        assert_eq!(top[1], repeat(vec![text("c"), text("b")]));
        apply(&mut top, &[1, 0], Op::Outdent);
        assert_eq!(top, vec![text("a"), repeat(vec![text("b")]), text("c")]);
        apply(&mut top, &[2], Op::Up);
        assert_eq!(top, vec![text("a"), text("c"), repeat(vec![text("b")])]);
        apply(&mut top, &[0], Op::Delete);
        assert_eq!(top.len(), 2);
        // add inside the repeat at path [1]
        apply(&mut top, &[1], Op::Add(Action::Stop));
        assert_eq!(top[1], repeat(vec![text("b"), Action::Stop]));
        // a path that is gone changes nothing
        apply(&mut top, &[9], Op::Delete);
        apply(&mut top, &[0, 3], Op::Up);
        assert_eq!(top.len(), 2);
    }

    #[test]
    fn a_rule_is_removed_with_a_sensible_selection() {
        let mut tab_file = tw_model::sim::new_file();
        tab_file.rules = vec![new_rule(), new_rule(), new_rule()];
        let mut store = tw_model::simstore::SimStore::new(Vec::new());
        let tab = store.get("t");
        tab.file = tab_file;
        tab.selected = Some(2);
        remove_rule(tab, 2);
        assert_eq!((tab.file.rules.len(), tab.selected), (2, Some(1)));
        remove_rule(tab, 0);
        remove_rule(tab, 0);
        assert_eq!((tab.file.rules.len(), tab.selected), (0, None));
        remove_rule(tab, 0);
    }

    #[test]
    fn the_do_column_text_is_the_models_summary() {
        let a = Action::Sleep { ms: Some(5.0) };
        assert_eq!(tw_model::sim::action_text(&a), "Sleep 5 ms");
    }
}
