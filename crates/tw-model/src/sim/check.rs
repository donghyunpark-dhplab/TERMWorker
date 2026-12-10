//! Rule checking (`simulator.ts` lines 385-519): every problem of a rule set and
//! where it is.

use std::collections::HashMap;

use super::text::{parse_send_hex, parse_text, pattern_bytes, Part};
use super::{Action, SimFile, TriggerKind, LIMIT_COUNT, LIMIT_SLEEP_MS, LIMIT_TIMEOUT_MS, LOOP_VARS, MAX_DEPTH};
use crate::msg::Msg;

/// Where a problem is: `rule` (0-based), action `path` (indices from the top
/// list; `None` for the trigger), `field`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub rule: usize,
    pub path: Option<Vec<usize>>,
    pub field: String,
    pub message: Msg,
}

/// Key of a field in the map [`problem_map`] returns: `rule/path/field`.
pub fn field_key(rule: usize, path: Option<&[usize]>, field: &str) -> String {
    let p = match path {
        Some(p) => p.iter().map(usize::to_string).collect::<Vec<_>>().join("."),
        None => "-".to_string(),
    };
    format!("{rule}/{p}/{field}")
}

/// Length of `{rx}` where an action runs: a number, or unknown (a Wait for in a loop).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RxLen {
    Known(i64),
    Unknown,
}

/// `toLocaleString("en-US")` of a whole number.
fn group(n: f64) -> String {
    let s = format!("{}", n as i64);
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The ids of what a number field asks for: "Enter …" (none: the field may be empty) and "… is a whole number".
struct What {
    enter: Option<&'static str>,
    whole: &'static str,
}

const WHAT_MS: What = What { enter: Some("model.sim_enter_ms"), whole: "model.sim_whole_ms" };
const WHAT_TIMEOUT: What = What { enter: Some("model.sim_enter_timeout"), whole: "model.sim_whole_timeout" };
const WHAT_COUNT: What = What { enter: Some("model.sim_enter_count"), whole: "model.sim_whole_count" };
const WHAT_MAX: What = What { enter: None, whole: "model.sim_whole_max" };

fn check_number(v: Option<f64>, (min, max): (f64, f64), what: &What) -> Option<Msg> {
    let Some(v) = v.filter(|v| !v.is_nan()) else {
        return what.enter.map(Msg::new);
    };
    if v.fract() != 0.0 || v.is_infinite() {
        return Some(Msg::new(what.whole));
    }
    if v < min || v > max {
        return Some(Msg::new("model.sim_between").with("min", group(min)).with("max", group(max)));
    }
    None
}

fn check_parts(parts: &[Part], depth: usize, rx: RxLen) -> Option<Msg> {
    for p in parts {
        if let Part::Loop { depth: d, .. } = p {
            if *d >= depth {
                let name = LOOP_VARS[*d];
                let name = format!("{{{name}}}");
                return Some(if depth == 0 {
                    Msg::new("model.sim_loop_outside").with("name", name)
                } else if depth == 1 {
                    Msg::new("model.sim_loop_depth_one").with("name", name).with_str("n", d + 1)
                } else {
                    Msg::new("model.sim_loop_depth").with("name", name).with_str("n", d + 1).with_str("depth", depth)
                });
            }
        }
        if matches!(p, Part::Rx | Part::RxAt(_) | Part::RxSlice(..)) {
            if rx == RxLen::Known(0) {
                return Some(Msg::new("model.sim_rx_empty").with("rx", "{rx}"));
            }
            if let (Part::RxAt(n), RxLen::Known(len)) = (p, rx) {
                let i = if *n < 0 { len + n } else { *n };
                if i < 0 || i >= len {
                    let bytes = if len == 1 {
                        Msg::new("model.sim_one_byte_count")
                    } else {
                        Msg::new("model.sim_n_bytes").with_str("n", len)
                    };
                    return Some(
                        Msg::new("model.sim_rx_range")
                            .with("place", format!("{{rx[{n}]}}"))
                            .with("bytes", bytes)
                            .with_str("last", len - 1)
                            .with_str("len", len),
                    );
                }
            }
        }
    }
    None
}

/// Every problem of the rules, enabled or not.
pub fn check(f: &SimFile) -> Vec<Problem> {
    let mut out = Vec::new();
    for (r, rule) in f.rules.iter().enumerate() {
        // On start: nothing received yet. A bad pattern: unknown (its own problem is enough).
        let mut rx = RxLen::Known(0);
        if rule.trigger.kind != TriggerKind::Start {
            let p = pattern_bytes(&rule.trigger.pattern().expect("not start"));
            match p {
                Err(e) => {
                    out.push(Problem { rule: r, path: None, field: "trigger".into(), message: e });
                    rx = RxLen::Unknown;
                }
                Ok(b) => rx = RxLen::Known(b.len() as i64),
            }
        }
        walk(&rule.actions, &[], 0, rx, &mut Some((r, &mut out)));
    }
    out
}

/// Where problems go; `None` ignores them (the probe walk).
type Sink<'a> = Option<(usize, &'a mut Vec<Problem>)>;

fn add(sink: &mut Sink, path: &[usize], field: &str, message: Option<Msg>) {
    if let (Some((rule, out)), Some(message)) = (sink.as_mut(), message) {
        out.push(Problem { rule: *rule, path: Some(path.to_vec()), field: field.into(), message });
    }
}

/// Checks `list`; returns the length of `{rx}` after it.
fn walk(list: &[Action], at: &[usize], depth: usize, mut rx: RxLen, sink: &mut Sink) -> RxLen {
    for (i, a) in list.iter().enumerate() {
        let mut path = at.to_vec();
        path.push(i);
        match a {
            Action::SendText { text } | Action::Log { text } => {
                if text.is_empty() {
                    let m = if matches!(a, Action::Log { .. }) {
                        "model.sim_enter_message"
                    } else {
                        "model.sim_enter_send_text"
                    };
                    add(sink, &path, "text", Some(Msg::new(m)));
                    continue;
                }
                let m = match parse_text(text, true) {
                    Err(e) => Some(e),
                    Ok(parts) => check_parts(&parts, depth, rx),
                };
                add(sink, &path, "text", m);
            }
            Action::SendHex { hex } => {
                let m = match parse_send_hex(hex) {
                    Err(e) => Some(e),
                    Ok(parts) => check_parts(&parts, depth, rx),
                };
                add(sink, &path, "hex", m);
            }
            Action::Sleep { ms } => add(sink, &path, "ms", check_number(*ms, LIMIT_SLEEP_MS, &WHAT_MS)),
            Action::WaitFor { pattern, timeout_ms } => {
                let p = pattern_bytes(pattern);
                add(sink, &path, "pattern", p.as_ref().err().cloned());
                add(sink, &path, "timeoutMs", check_number(*timeout_ms, LIMIT_TIMEOUT_MS, &WHAT_TIMEOUT));
                rx = match p {
                    Err(_) => RxLen::Unknown,
                    Ok(b) => RxLen::Known(b.len() as i64),
                };
            }
            Action::Repeat { .. } | Action::RepeatUntil { .. } => {
                if depth >= MAX_DEPTH {
                    add(
                        sink,
                        &path,
                        "type",
                        Some(Msg::new("model.sim_nest_max").with_str("max", MAX_DEPTH).with("vars", "{i}, {j}, {k}")),
                    );
                }
                match a {
                    Action::Repeat { count, .. } => {
                        add(sink, &path, "count", check_number(*count, LIMIT_COUNT, &WHAT_COUNT))
                    }
                    Action::RepeatUntil { until, pattern, max, .. } => {
                        if *until == super::Until::Received {
                            add(sink, &path, "pattern", pattern_bytes(pattern).err());
                        }
                        add(sink, &path, "max", check_number(*max, LIMIT_COUNT, &WHAT_MAX));
                    }
                    _ => {}
                }
                // A Wait for inside changes {rx} for the turns after the first.
                let children = a.children();
                let probe = walk(children, &path, depth + 1, rx, &mut None);
                let entry = if probe == rx { rx } else { RxLen::Unknown };
                let end = walk(children, &path, depth + 1, entry, sink);
                // Repeat N runs at least once; Repeat until may not run at all.
                rx = if matches!(a, Action::Repeat { .. }) {
                    end
                } else if end == rx {
                    rx
                } else {
                    RxLen::Unknown
                };
            }
            Action::Stop => {}
        }
    }
    rx
}

/// Problems by field key, for marking fields (the first problem of a field wins).
pub fn problem_map(problems: &[Problem]) -> HashMap<String, Msg> {
    let mut m = HashMap::new();
    for p in problems {
        m.entry(field_key(p.rule, p.path.as_deref(), &p.field)).or_insert_with(|| p.message.clone());
    }
    m
}

/// Problems that keep the simulator from starting: those of enabled rules.
pub fn blocking(f: &SimFile, problems: &[Problem]) -> Vec<Problem> {
    problems.iter().filter(|p| f.rules.get(p.rule).is_some_and(|r| r.enabled)).cloned().collect()
}
