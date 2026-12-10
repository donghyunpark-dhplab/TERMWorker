//! One-line summaries of rules, the "Do" column (`simulator.ts` lines 521-572).

use super::text::parse_hex_pattern;
use super::{hex2, js_opt_num, js_trim, Action, Pattern, Trigger, TriggerKind, Until};
use crate::msg::Msg;

fn kind_msg(kind: TriggerKind, value: &str) -> Msg {
    match kind {
        TriggerKind::Start => Msg::new("model.sum_on_start"),
        TriggerKind::Text => Msg::text(format!("\"{value}\"")),
        TriggerKind::Hex | TriggerKind::Byte => Msg::text(normalize_hex(value)),
        // length is in UTF-16 units in the TS: one unit is one BMP character
        _ if value.encode_utf16().count() == 1 => Msg::text(format!("'{value}'")),
        _ => Msg::text(js_trim(value).to_uppercase()),
    }
}

/// What a rule waits for, as a message ("On start" is words, the rest is what was typed).
pub fn trigger_msg(t: &Trigger) -> Msg {
    kind_msg(t.kind, &t.value)
}

pub fn trigger_text(t: &Trigger) -> String {
    trigger_msg(t).english()
}

fn pattern_msg(p: &Pattern) -> Msg {
    trigger_msg(&Trigger::from(p))
}

pub(crate) fn pattern_text(p: &Pattern) -> String {
    pattern_msg(p).english()
}

/// Hex bytes as `AA ?? 01`; a pattern that does not parse is only trimmed.
pub(crate) fn normalize_hex(v: &str) -> String {
    match parse_hex_pattern(v) {
        Err(_) => js_trim(v).to_string(),
        Ok(p) => p.iter().map(|b| b.map_or_else(|| "??".to_string(), hex2)).collect::<Vec<_>>().join(" "),
    }
}

/// One action as a message: the text of its "Do" cell.
pub fn action_msg(a: &Action) -> Msg {
    match a {
        Action::SendText { text } => Msg::new("model.sum_send").with("text", text.as_str()),
        Action::SendHex { hex } => Msg::new("model.sum_send_hex").with("hex", js_trim(hex)),
        Action::Sleep { ms } => Msg::new("model.sum_sleep").with("ms", js_opt_num(*ms)),
        Action::Repeat { count, actions } => {
            Msg::new("model.sum_repeat").with("count", js_opt_num(*count)).with("inner", summary_msg(actions))
        }
        Action::RepeatUntil { until, pattern, max, actions } => {
            let max = match max {
                Some(m) if *m != 0.0 && !m.is_nan() => Msg::new("model.sum_max").with("n", js_opt_num(Some(*m))),
                _ => Msg::text(""),
            };
            let cond = if *until == Until::Stopped {
                Msg::new("model.sum_stopped")
            } else {
                Msg::new("model.sum_received").with("pattern", pattern_msg(pattern))
            };
            Msg::new("model.sum_repeat_until").with("cond", cond).with("max", max).with("inner", summary_msg(actions))
        }
        Action::WaitFor { pattern, timeout_ms } => {
            let t = match timeout_ms {
                Some(m) if *m != 0.0 && !m.is_nan() => Msg::new("model.sum_timeout").with("n", js_opt_num(Some(*m))),
                _ => Msg::text(""),
            };
            Msg::new("model.sum_wait").with("pattern", pattern_msg(pattern)).with("timeout", t)
        }
        Action::Log { text } => Msg::new("model.sum_log").with("text", text.as_str()),
        Action::Stop => Msg::new("model.sum_stop"),
    }
}

/// One line as a message: what the rule does.
pub fn summary_msg(actions: &[Action]) -> Msg {
    let mut items = actions.iter().map(action_msg);
    let Some(first) = items.next() else { return Msg::new("model.sum_nothing") };
    items.fold(first, |acc, next| Msg::new("model.sum_join").with("a", acc).with("b", next))
}

pub fn action_text(a: &Action) -> String {
    action_msg(a).english()
}

/// One line: what the rule does (in English: the comments of the generated script).
pub fn summary(actions: &[Action]) -> String {
    summary_msg(actions).english()
}

pub fn count_actions(actions: &[Action]) -> usize {
    actions.iter().map(|a| 1 + count_actions(a.children())).sum()
}
